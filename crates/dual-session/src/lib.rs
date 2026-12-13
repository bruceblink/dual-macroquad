//! Transport- and clock-independent session boundary for deterministic Dual rules.
//!
//! Frame identities are scoped to one agreed session instance. Generation changes
//! on every accepted reset, including an active round restart. No wall clock,
//! input prediction, transport, rendering, or implicit frame advancement lives here.

use dual_sim::{FrameSnapshot, PlayerInput, Simulation, SimulationConfig};

/// Generation plus rule frame; frame zero describes the initial state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FrameId {
    pub generation: u64,
    pub frame: u64,
}

/// Both players' intents in canonical side-one/side-two order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PairedInput {
    pub id: FrameId,
    pub players: [PlayerInput; 2],
}

/// Only a committed frame produces an outcome. Events belong to this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameOutcome {
    pub id: FrameId,
    pub snapshot: FrameSnapshot,
}

/// Explicit lifecycle transition. Local-only restart/replacement must not be
/// exposed as unilateral network commands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reset {
    RestartActiveRound,
    AdvanceRound,
    Rematch { seed: u64 },
    ReplaceMatch { config: SimulationConfig, seed: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionError {
    InvalidConfig,
    UnexpectedFrame {
        expected: FrameId,
        actual: FrameId,
    },
    UnexpectedCursor {
        expected: FrameId,
        actual: FrameId,
    },
    RoundFinished,
    InvalidTransition,
    /// Player index in canonical side-one (0), side-two (1) order.
    NonFiniteAim {
        player: usize,
    },
    CounterExhausted,
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for SessionError {}

/// Owns the only mutable simulation; callers can inspect but cannot bypass the
/// frame and lifecycle checks through this interface.
pub struct Session {
    simulation: Simulation,
    generation: u64,
}

impl Session {
    pub fn new(config: SimulationConfig, seed: u64) -> Result<Self, SessionError> {
        validate_config(config)?;
        Ok(Self {
            simulation: Simulation::new(config, seed),
            generation: 0,
        })
    }

    /// Read-only access to the rules state for input production and HUD queries.
    pub fn simulation(&self) -> &Simulation {
        &self.simulation
    }

    /// Identity of the last committed state (zero before the first step).
    pub fn cursor(&self) -> FrameId {
        FrameId {
            generation: self.generation,
            frame: self.simulation.frame(),
        }
    }

    /// Full rule-state fingerprint at the current cursor. Generation and
    /// session identity are checked separately by the online FrameKey.
    pub fn state_digest_v1(&self) -> u64 {
        self.simulation.state_digest_v1()
    }

    /// The sole acceptable next input identity. Terminal states cannot step.
    pub fn next_frame(&self) -> Result<FrameId, SessionError> {
        if self.simulation.round_result().is_some() {
            return Err(SessionError::RoundFinished);
        }
        Ok(FrameId {
            generation: self.generation,
            frame: self
                .simulation
                .frame()
                .checked_add(1)
                .ok_or(SessionError::CounterExhausted)?,
        })
    }

    pub fn advance(&mut self, input: PairedInput) -> Result<FrameOutcome, SessionError> {
        let expected = self.next_frame()?;
        if input.id != expected {
            return Err(SessionError::UnexpectedFrame {
                expected,
                actual: input.id,
            });
        }
        for (player, intent) in input.players.iter().enumerate() {
            if intent.aim_angle.is_some_and(|angle| !angle.is_finite()) {
                return Err(SessionError::NonFiniteAim { player });
            }
        }
        self.simulation.step(input.players);
        debug_assert_eq!(self.cursor(), expected);
        Ok(FrameOutcome {
            id: expected,
            snapshot: self.simulation.snapshot(),
        })
    }

    /// A reset targets the exact currently committed cursor. All rejected
    /// operations leave rules state and generation unchanged.
    pub fn reset(&mut self, at: FrameId, transition: Reset) -> Result<FrameId, SessionError> {
        let expected = self.cursor();
        if at != expected {
            return Err(SessionError::UnexpectedCursor {
                expected,
                actual: at,
            });
        }
        let finished = self.simulation.round_result().is_some();
        let complete = self.simulation.score().is_complete();
        match transition {
            Reset::RestartActiveRound if !finished && !complete => {}
            Reset::AdvanceRound if finished && !complete => {}
            Reset::Rematch { .. } if finished && complete => {}
            Reset::ReplaceMatch { config, .. } => validate_config(config)?,
            _ => return Err(SessionError::InvalidTransition),
        }
        let generation = self
            .generation
            .checked_add(1)
            .ok_or(SessionError::CounterExhausted)?;
        match transition {
            Reset::RestartActiveRound | Reset::AdvanceRound => self.simulation.reset_round(),
            Reset::Rematch { seed } => {
                self.simulation = Simulation::new(self.simulation.config(), seed)
            }
            Reset::ReplaceMatch { config, seed } => self.simulation = Simulation::new(config, seed),
        }
        self.generation = generation;
        Ok(self.cursor())
    }
}

fn validate_config(config: SimulationConfig) -> Result<(), SessionError> {
    // First-to-128 can last 255 rounds, the largest round number representable
    // by the current rules' u8 round result. Do not admit overflow or NaN.
    if !(1..=128).contains(&config.rounds_to_win)
        || config
            .spawn_positions
            .iter()
            .any(|p| !p.x.is_finite() || !p.y.is_finite())
    {
        return Err(SessionError::InvalidConfig);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use dual_sim::{ArenaKind, LONGBOW_CHARGE_FRAMES, Side, SimEvent};

    fn new_session() -> Session {
        Session::new(SimulationConfig::default(), 42).unwrap()
    }

    fn step(session: &mut Session, players: [PlayerInput; 2]) -> FrameOutcome {
        session
            .advance(PairedInput {
                id: session.next_frame().unwrap(),
                players,
            })
            .unwrap()
    }

    fn empty() -> [PlayerInput; 2] {
        [PlayerInput::empty(); 2]
    }

    fn win_round(session: &mut Session) -> FrameOutcome {
        let held = PlayerInput {
            longbow: true,
            aim_angle: Some(-std::f32::consts::FRAC_PI_2),
            ..PlayerInput::empty()
        };
        for _ in 0..LONGBOW_CHARGE_FRAMES {
            step(session, [held, PlayerInput::empty()]);
        }
        for _ in 0..60 {
            let result = step(session, empty());
            if result.snapshot.round_result.is_some() {
                return result;
            }
        }
        panic!("expected terminal round")
    }

    #[test]
    fn paired_inputs_commit_exactly_one_frame_in_side_order() {
        let mut session = new_session();
        let start = session.simulation().snapshot();
        let left = PlayerInput {
            left: true,
            ..PlayerInput::empty()
        };
        let right = PlayerInput {
            right: true,
            ..PlayerInput::empty()
        };
        let outcome = step(&mut session, [left, right]);
        assert_eq!(
            outcome.id,
            FrameId {
                generation: 0,
                frame: 1
            }
        );
        assert_eq!(outcome.snapshot.frame, 1);
        assert!(outcome.snapshot.players[0].velocity.x < 0.0);
        assert!(outcome.snapshot.players[1].velocity.x > 0.0);
        assert_eq!(start.frame, 0);
    }

    #[test]
    fn duplicate_future_and_wrong_generation_do_not_mutate() {
        let mut session = new_session();
        step(&mut session, empty());
        let state = session.simulation().snapshot();
        let expected = session.next_frame().unwrap();
        for id in [
            session.cursor(),
            FrameId {
                frame: 3,
                ..expected
            },
            FrameId {
                generation: 1,
                ..expected
            },
        ] {
            assert_eq!(
                session.advance(PairedInput {
                    id,
                    players: empty()
                }),
                Err(SessionError::UnexpectedFrame {
                    expected,
                    actual: id
                })
            );
            assert_eq!(session.simulation().snapshot(), state);
            assert_eq!(session.next_frame().unwrap(), expected);
        }
    }

    #[test]
    fn invalid_input_is_atomic_and_retryable() {
        let mut session = new_session();
        let id = session.next_frame().unwrap();
        let before = session.simulation().snapshot();
        for angle in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let bad = PlayerInput {
                aim_angle: Some(angle),
                ..PlayerInput::empty()
            };
            assert_eq!(
                session.advance(PairedInput {
                    id,
                    players: [PlayerInput::empty(), bad]
                }),
                Err(SessionError::NonFiniteAim { player: 1 })
            );
            assert_eq!(session.simulation().snapshot(), before);
        }
        assert_eq!(step(&mut session, empty()).id, id);
    }

    #[test]
    fn active_restart_invalidates_old_frame_and_reset_requests() {
        let mut session = new_session();
        let old = step(&mut session, empty()).id;
        let delayed = session.next_frame().unwrap();
        let cursor = session.reset(old, Reset::RestartActiveRound).unwrap();
        assert_eq!(
            cursor,
            FrameId {
                generation: 1,
                frame: 0
            }
        );
        assert_eq!(
            session.reset(old, Reset::RestartActiveRound),
            Err(SessionError::UnexpectedCursor {
                expected: cursor,
                actual: old
            })
        );
        assert!(matches!(
            session.advance(PairedInput {
                id: delayed,
                players: empty()
            }),
            Err(SessionError::UnexpectedFrame { .. })
        ));
        assert_eq!(session.cursor(), cursor);
        assert_eq!(step(&mut session, empty()).id.frame, 1);
    }

    #[test]
    fn terminal_round_freezes_events_and_score_until_valid_transition() {
        let mut session = new_session();
        for round in 1..=3 {
            let terminal = win_round(&mut session);
            assert_eq!(terminal.snapshot.score.player_one_wins, round);
            assert!(terminal.snapshot.events.iter().any(|event| matches!(
                event,
                SimEvent::LongbowHit {
                    attacker: Side::One,
                    ..
                }
            )));
            assert_eq!(session.next_frame(), Err(SessionError::RoundFinished));
            assert_eq!(
                session.advance(PairedInput {
                    id: terminal.id,
                    players: empty()
                }),
                Err(SessionError::RoundFinished)
            );
            assert_eq!(session.simulation().snapshot(), terminal.snapshot);
            assert_eq!(
                session.reset(terminal.id, Reset::RestartActiveRound),
                Err(SessionError::InvalidTransition)
            );
            if round < 3 {
                assert_eq!(
                    session.reset(terminal.id, Reset::Rematch { seed: 9 }),
                    Err(SessionError::InvalidTransition)
                );
                let reset = session.reset(terminal.id, Reset::AdvanceRound).unwrap();
                assert_eq!(reset.frame, 0);
                assert_eq!(reset.generation, u64::from(round));
                assert_eq!(session.simulation().score().player_one_wins, round);
            } else {
                assert_eq!(
                    session.reset(terminal.id, Reset::AdvanceRound),
                    Err(SessionError::InvalidTransition)
                );
                let reset = session
                    .reset(terminal.id, Reset::Rematch { seed: 9 })
                    .unwrap();
                assert_eq!(
                    reset,
                    FrameId {
                        generation: 3,
                        frame: 0
                    }
                );
                assert_eq!(session.simulation().score().player_one_wins, 0);
                assert_eq!(session.simulation().seed(), 9);
            }
            assert!(session.simulation().events().is_empty());
            assert!(session.simulation().round_result().is_none());
        }
    }

    #[test]
    fn invalid_transition_and_configuration_do_not_mutate() {
        let mut session = new_session();
        let cursor = session.cursor();
        let state = session.simulation().snapshot();
        for transition in [Reset::AdvanceRound, Reset::Rematch { seed: 9 }] {
            assert_eq!(
                session.reset(cursor, transition),
                Err(SessionError::InvalidTransition)
            );
        }
        for rounds_to_win in [0, 129, 255] {
            let config = SimulationConfig {
                rounds_to_win,
                ..SimulationConfig::default()
            };
            assert!(matches!(
                Session::new(config, 42),
                Err(SessionError::InvalidConfig)
            ));
            assert_eq!(
                session.reset(cursor, Reset::ReplaceMatch { config, seed: 9 }),
                Err(SessionError::InvalidConfig)
            );
        }
        assert_eq!(session.cursor(), cursor);
        assert_eq!(session.simulation().snapshot(), state);
    }

    #[test]
    fn replacement_advances_generation_and_changes_config_seed() {
        let mut session = new_session();
        let at = step(&mut session, empty()).id;
        let config = SimulationConfig {
            arena: ArenaKind::CentralCover,
            ..SimulationConfig::default()
        };
        let reset = session
            .reset(at, Reset::ReplaceMatch { config, seed: 123 })
            .unwrap();
        assert_eq!(
            reset,
            FrameId {
                generation: 1,
                frame: 0
            }
        );
        assert_eq!(session.simulation().config(), config);
        assert_eq!(session.simulation().seed(), 123);
    }

    #[test]
    fn independent_sessions_replay_identically_from_agreed_pairs() {
        let mut a = new_session();
        let mut b = new_session();
        for i in 0..180 {
            let inputs = [
                PlayerInput {
                    right: i < 20,
                    shortbow: i % 29 == 0,
                    ..PlayerInput::empty()
                },
                PlayerInput {
                    left: i < 20,
                    shortbow: i % 31 == 0,
                    ..PlayerInput::empty()
                },
            ];
            let pair = PairedInput {
                id: a.next_frame().unwrap(),
                players: inputs,
            };
            assert_eq!(a.advance(pair).unwrap(), b.advance(pair).unwrap());
            if a.simulation().round_result().is_some() {
                break;
            }
        }
        assert_eq!(a.cursor(), b.cursor());
    }

    #[test]
    fn paired_session_preserves_direct_simulation_behavior() {
        for arena in [ArenaKind::Open, ArenaKind::CentralCover] {
            let config = SimulationConfig {
                arena,
                ..SimulationConfig::default()
            };
            let mut direct = Simulation::new(config, 42);
            let mut session = Session::new(config, 42).unwrap();
            for i in 0..360 {
                let inputs = [
                    PlayerInput {
                        right: i < 60,
                        shortbow: i % 17 == 0,
                        longbow: (100..135).contains(&i),
                        ..PlayerInput::empty()
                    },
                    PlayerInput {
                        left: i < 60,
                        shortbow: i % 19 == 0,
                        ..PlayerInput::empty()
                    },
                ];
                direct.step(inputs);
                assert_eq!(step(&mut session, inputs).snapshot, direct.snapshot());
                if direct.round_result().is_some() {
                    break;
                }
            }
        }
    }

    #[test]
    fn generation_exhaustion_cannot_wrap_or_reset_rules() {
        let mut session = new_session();
        session.generation = u64::MAX;
        let state = session.simulation().snapshot();
        assert_eq!(
            session.reset(session.cursor(), Reset::RestartActiveRound),
            Err(SessionError::CounterExhausted)
        );
        assert_eq!(session.simulation().snapshot(), state);
        assert_eq!(session.cursor().generation, u64::MAX);
    }
}
