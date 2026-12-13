use std::{net::SocketAddr, time::Duration};

use dual_protocol::online::{
    Arena, CanonicalInput, DisconnectCode as Code, FrameKey, FrameReport, Hello, Input, Message,
    PROTOCOL_VERSION, RULES_VERSION, ResetAck, ResetCommit, ResetRequest, RoundResult,
    SessionReady, Side, Transition,
};
use dual_protocol::{WinnerSide, quantize_aim_angle};
use dual_session::{FrameId, PairedInput, Reset, Session};
use dual_sim::{ArenaKind, FrameSnapshot, PlayerInput, SimulationConfig};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep_until},
};

use crate::{CloseReason, Command, ConfirmedView, Event, transport::Transport};

const HANDSHAKE_BUDGET: Duration = Duration::from_secs(12);
const PHASE_BUDGET: Duration = Duration::from_secs(6);
const TERMINAL_IDLE_BUDGET: Duration = Duration::from_secs(65);

struct OnlineSession {
    transport: Transport,
    config: SessionReady,
    session: Session,
    last_aim: u16,
}

pub(super) async fn run(
    addr: SocketAddr,
    nonce: u64,
    commands: mpsc::Receiver<Command>,
    events: mpsc::Sender<Event>,
) -> CloseReason {
    match run_inner(addr, nonce, commands, events).await {
        Ok(()) => CloseReason::Cancelled,
        Err(reason) => reason,
    }
}

async fn run_inner(
    addr: SocketAddr,
    nonce: u64,
    mut commands: mpsc::Receiver<Command>,
    events: mpsc::Sender<Event>,
) -> Result<(), CloseReason> {
    let mut client = OnlineSession::connect(addr, nonce).await?;
    publish(&events, Event::Ready(client.view()))?;
    loop {
        let terminal = client.session.simulation().round_result().is_some();
        let deadline = Instant::now()
            + if terminal {
                TERMINAL_IDLE_BUDGET
            } else {
                PHASE_BUDGET
            };
        // Observe remote disconnect and malformed unsolicited messages even
        // when the window has not yet submitted its next command.
        let command = tokio::select! {
            biased;
            _ = sleep_until(deadline) => return Err(CloseReason::Timeout),
            message = client.transport.receive() => {
                return Err(match message {
                    Err(reason) => reason,
                    Ok(_) => protocol(Code::MalformedEnvelope),
                });
            }
            command = commands.recv() => command,
        };
        match (terminal, command) {
            (_, None) => return Ok(()),
            (false, Some(Command::Frame(input))) => {
                let view = client.frame(input).await?;
                publish(&events, Event::Frame(view))?;
            }
            (true, Some(Command::Reset)) => {
                let view = client.reset().await?;
                publish(&events, Event::Reset(view))?;
            }
            _ => return Err(protocol(Code::ResetNotAuthorized)),
        }
    }
}

fn publish(events: &mpsc::Sender<Event>, event: Event) -> Result<(), CloseReason> {
    events.try_send(event).map_err(|error| match error {
        mpsc::error::TrySendError::Full(_) => CloseReason::UiBackpressure,
        mpsc::error::TrySendError::Closed(_) => CloseReason::Cancelled,
    })
}

fn protocol(code: Code) -> CloseReason {
    CloseReason::Protocol(code)
}

fn same_key(expected: FrameKey, actual: FrameKey) -> Result<(), CloseReason> {
    if expected.session_id != actual.session_id || expected.generation != actual.generation {
        return Err(protocol(Code::IdentityMismatch));
    }
    if expected.frame != actual.frame {
        return Err(protocol(Code::FrameOrder));
    }
    Ok(())
}

fn canonical(input: PlayerInput, last_aim: &mut u16) -> Result<CanonicalInput, CloseReason> {
    if input.intercept_aim {
        return Err(protocol(Code::MalformedEnvelope));
    }
    let aim = match input.aim_angle {
        Some(angle) => quantize_aim_angle(angle).map_err(|_| protocol(Code::MalformedEnvelope))?,
        None => *last_aim,
    };
    let buttons = u8::from(input.up)
        | (u8::from(input.down) << 1)
        | (u8::from(input.left) << 2)
        | (u8::from(input.right) << 3)
        | (u8::from(input.shortbow) << 4)
        | (u8::from(input.longbow) << 5);
    let canonical =
        CanonicalInput::new(buttons, aim).map_err(|_| protocol(Code::MalformedEnvelope))?;
    *last_aim = aim;
    Ok(canonical)
}

impl OnlineSession {
    async fn connect(addr: SocketAddr, nonce: u64) -> Result<Self, CloseReason> {
        let mut transport = Transport::connect(addr).await?;
        let deadline = Instant::now() + HANDSHAKE_BUDGET;
        transport
            .send(
                Message::Hello(Hello {
                    protocol_version: PROTOCOL_VERSION,
                    client_nonce: nonce,
                    rules_version: RULES_VERSION,
                }),
                deadline,
            )
            .await?;
        let Message::SessionReady(config) = transport.receive_until(deadline).await? else {
            return Err(protocol(Code::MalformedEnvelope));
        };
        // The decoder has checked generation=0, rate, arena, side and score goal.
        let arena = match config.arena {
            Arena::Open => ArenaKind::Open,
            Arena::CentralCover => ArenaKind::CentralCover,
        };
        let session = Session::new(
            SimulationConfig {
                arena,
                rounds_to_win: config.rounds_to_win,
                ..SimulationConfig::default()
            },
            config.seed,
        )
        .map_err(|_| protocol(Code::MalformedEnvelope))?;
        let ack = Message::ReadyAck {
            session_id: config.session_id,
            generation: 0,
        };
        transport.send(ack, deadline).await?;
        let confirmed = transport.receive_until(deadline).await?;
        if !matches!(confirmed, Message::ReadyAck { .. }) {
            return Err(protocol(Code::MalformedEnvelope));
        }
        if confirmed != ack {
            return Err(protocol(Code::IdentityMismatch));
        }
        let mut client = Self {
            transport,
            config,
            session,
            last_aim: 0,
        };
        client.initialize_aim()?;
        Ok(client)
    }

    fn initialize_aim(&mut self) -> Result<(), CloseReason> {
        let player = self.session.simulation().players()[self.config.assigned_side as usize];
        self.last_aim =
            quantize_aim_angle(player.aim_angle).map_err(|_| protocol(Code::MalformedEnvelope))?;
        Ok(())
    }

    fn key(&self, id: FrameId) -> FrameKey {
        FrameKey {
            session_id: self.config.session_id,
            generation: id.generation,
            frame: id.frame,
        }
    }

    fn view(&self) -> ConfirmedView {
        self.view_from(
            self.session.simulation().snapshot(),
            self.session.state_digest_v1(),
        )
    }

    fn view_from(&self, snapshot: FrameSnapshot, state_digest: u64) -> ConfirmedView {
        let sim = self.session.simulation();
        ConfirmedView {
            key: self.key(self.session.cursor()),
            assigned_side: self.config.assigned_side,
            arena: self.config.arena,
            state_digest,
            snapshot,
            tactical_openings: [dual_sim::Side::One, dual_sim::Side::Two]
                .map(|side| sim.has_tactical_opening(side)),
        }
    }

    async fn frame(&mut self, local: PlayerInput) -> Result<ConfirmedView, CloseReason> {
        let id = self
            .session
            .next_frame()
            .map_err(|_| protocol(Code::FrameOrder))?;
        let key = self.key(id);
        let intent = canonical(local, &mut self.last_aim)?;
        let own = Input {
            key,
            side: self.config.assigned_side,
            intent,
        };
        let deadline = Instant::now() + PHASE_BUDGET;
        self.transport.send(Message::Input(own), deadline).await?;
        let mut players = [PlayerInput::empty(); 2];
        for side in [Side::One, Side::Two] {
            let Message::Input(input) = self.transport.receive_until(deadline).await? else {
                return Err(protocol(Code::MalformedEnvelope));
            };
            same_key(key, input.key)?;
            if input.side != side {
                return Err(protocol(Code::InvalidSide));
            }
            if side == own.side && input != own {
                return Err(protocol(Code::ConflictingDuplicate));
            }
            players[side as usize] = PlayerInput::from_protocol(input.intent.to_rule_input());
        }
        let outcome = self
            .session
            .advance(PairedInput { id, players })
            .map_err(|_| protocol(Code::FrameOrder))?;
        let round = outcome.snapshot.round_result.map(|result| RoundResult {
            session_id: key.session_id,
            generation: key.generation,
            round: result.round_number(),
            winner: match result.winner() {
                WinnerSide::SideOne => Side::One,
                WinnerSide::SideTwo => Side::Two,
            },
            score_one: result.player_one_wins(),
            score_two: result.player_two_wins(),
            match_complete: result.match_complete(),
        });
        let report = FrameReport {
            key,
            state_digest: self.session.state_digest_v1(),
            terminal: round.is_some(),
        };
        let deadline = Instant::now() + PHASE_BUDGET;
        self.transport
            .send(Message::FrameReport(report), deadline)
            .await?;
        if let Some(round) = round {
            self.transport
                .send(Message::RoundResult(round), deadline)
                .await?;
        }
        let Message::FrameResult(confirmed) = self.transport.receive_until(deadline).await? else {
            return Err(protocol(Code::MalformedEnvelope));
        };
        same_key(key, confirmed.key)?;
        if confirmed != report {
            return Err(protocol(Code::DigestMismatch));
        }
        if let Some(round) = round {
            if self.transport.receive_until(deadline).await? != Message::RoundResult(round) {
                return Err(protocol(Code::DigestMismatch));
            }
        }
        // Only this success path exposes the newly advanced private session.
        Ok(self.view_from(outcome.snapshot, report.state_digest))
    }

    async fn reset(&mut self) -> Result<ConfirmedView, CloseReason> {
        let at = self.session.cursor();
        let key = self.key(at);
        let result = self
            .session
            .simulation()
            .round_result()
            .ok_or(protocol(Code::ResetNotAuthorized))?;
        let seed = self.session.simulation().seed();
        let (transition, requested_seed, reset, commit_seed) = if result.match_complete() {
            // V1 UI has no seed negotiation. Both peers derive the same
            // explicit rematch seed from the currently agreed rule seed.
            let next = seed.wrapping_add(1);
            (
                Transition::Rematch,
                Some(next),
                Reset::Rematch { seed: next },
                next,
            )
        } else {
            (Transition::AdvanceRound, None, Reset::AdvanceRound, seed)
        };
        let next_generation = at
            .generation
            .checked_add(1)
            .ok_or(protocol(Code::ResetNotAuthorized))?;
        let request = ResetRequest {
            key,
            transition,
            seed: requested_seed,
        };
        let deadline = Instant::now() + PHASE_BUDGET;
        self.transport
            .send(Message::ResetRequest(request), deadline)
            .await?;
        if self.transport.receive_until(deadline).await? != Message::ResetRequest(request) {
            return Err(protocol(Code::ResetNotAuthorized));
        }
        let deadline = Instant::now() + PHASE_BUDGET;
        self.transport
            .send(
                Message::ResetAck(ResetAck {
                    session_id: key.session_id,
                    next_generation,
                    transition,
                }),
                deadline,
            )
            .await?;
        let expected = Message::ResetCommit(ResetCommit {
            session_id: key.session_id,
            next_generation,
            transition,
            seed: commit_seed,
        });
        if self.transport.receive_until(deadline).await? != expected {
            return Err(protocol(Code::ResetNotAuthorized));
        }
        let cursor = self
            .session
            .reset(at, reset)
            .map_err(|_| protocol(Code::ResetNotAuthorized))?;
        if cursor
            != (FrameId {
                generation: next_generation,
                frame: 0,
            })
        {
            return Err(protocol(Code::ResetNotAuthorized));
        }
        self.initialize_aim()?;
        Ok(self.view())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantization_retains_last_explicit_aim_without_leaking_ai_flags() {
        let mut aim = 0;
        let a = canonical(
            PlayerInput {
                up: true,
                shortbow: true,
                aim_angle: Some(-std::f32::consts::FRAC_PI_2),
                ..PlayerInput::empty()
            },
            &mut aim,
        )
        .unwrap();
        assert_eq!(a, CanonicalInput::new(0x11, 0xc000).unwrap());
        let b = canonical(
            PlayerInput {
                right: true,
                ..PlayerInput::empty()
            },
            &mut aim,
        )
        .unwrap();
        assert_eq!(b, CanonicalInput::new(8, 0xc000).unwrap());
        assert!(
            canonical(
                PlayerInput {
                    intercept_aim: true,
                    ..PlayerInput::empty()
                },
                &mut aim
            )
            .is_err()
        );
        assert!(
            canonical(
                PlayerInput {
                    aim_angle: Some(f32::NAN),
                    ..PlayerInput::empty()
                },
                &mut aim
            )
            .is_err()
        );
        assert_eq!(aim, 0xc000);
    }
}
