//! Canonical V1 rule-state digest. The encoding is independent of Rust memory
//! layout, pointer width, Hash implementations, and renderer snapshots.
//! See docs/STATE_DIGEST.md for the frozen schema and algorithm.

use super::{
    ArenaKind, ArrowKind, ArrowState, LethalHitSnapshot, MatchScore, PlayerCombatStats,
    PlayerPhase, PlayerState, RoundCombatStats, Side, SimEvent, Simulation, SimulationConfig,
    TacticalEvent, TacticalEventKind, Vec2,
};
use dual_protocol::{RoundResult, WinnerSide};

const DOMAIN: &[u8] = b"DUAL-STATE-V1\0";
const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const PRIME: u64 = 0x0000_0100_0000_01b3;

/// Streaming FNV-1a-64; no allocation or host-endian encoding.
struct Digest(u64);

impl Digest {
    fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(PRIME);
        }
    }

    fn u8(&mut self, value: u8) {
        self.bytes(&[value]);
    }
    fn bool(&mut self, value: bool) {
        self.u8(u8::from(value));
    }
    fn u16(&mut self, value: u16) {
        self.bytes(&value.to_be_bytes());
    }
    fn u32(&mut self, value: u32) {
        self.bytes(&value.to_be_bytes());
    }
    fn u64(&mut self, value: u64) {
        self.bytes(&value.to_be_bytes());
    }
    fn f32(&mut self, value: f32) {
        self.u32(value.to_bits());
    }
    fn vec2(&mut self, value: Vec2) {
        let Vec2 { x, y } = value;
        self.f32(x);
        self.f32(y);
    }

    fn side(&mut self, side: Side) {
        self.u8(match side {
            Side::One => 0,
            Side::Two => 1,
        });
    }

    fn config(&mut self, config: SimulationConfig) {
        let SimulationConfig {
            arena,
            rounds_to_win,
            spawn_positions,
        } = config;
        self.u8(match arena {
            ArenaKind::Open => 0,
            ArenaKind::CentralCover => 1,
        });
        self.u8(rounds_to_win);
        for position in spawn_positions {
            self.vec2(position);
        }
    }

    // Exhaustive destructuring intentionally rejects future unreviewed fields.
    fn player(&mut self, player: PlayerState) {
        let PlayerState {
            side,
            position,
            velocity,
            aim_angle,
            phase,
            shortbow_ammo,
            shortbow_recovery_frames,
            shortbow_cooldown_frames,
            shortbow_action_frames,
            longbow_charge_frames,
            longbow_recovery_frames,
            damage_remaining_frames,
            pressure_count,
            damage_end_feedback_frames,
        } = player;
        self.side(side);
        self.vec2(position);
        self.vec2(velocity);
        self.f32(aim_angle);
        self.u8(match phase {
            PlayerPhase::Move => 0,
            PlayerPhase::ShortbowAction => 1,
            PlayerPhase::LongbowCharge => 2,
            PlayerPhase::Damaged => 3,
            PlayerPhase::Dead => 4,
        });
        self.u8(shortbow_ammo);
        self.u16(shortbow_recovery_frames);
        self.u16(shortbow_cooldown_frames);
        self.u16(shortbow_action_frames);
        self.u16(longbow_charge_frames);
        self.u16(longbow_recovery_frames);
        self.u16(damage_remaining_frames);
        self.u8(pressure_count);
        self.u16(damage_end_feedback_frames);
    }

    fn arrow(&mut self, arrow: ArrowState) {
        let ArrowState {
            owner,
            kind,
            position,
            previous_position,
            launch_position,
            velocity,
            speed,
            rotation_angle,
            removed,
        } = arrow;
        self.side(owner);
        self.u8(match kind {
            ArrowKind::Shortbow => 0,
            ArrowKind::LongbowShaft => 1,
            ArrowKind::LongbowHead => 2,
        });
        self.vec2(position);
        self.vec2(previous_position);
        self.vec2(launch_position);
        self.vec2(velocity);
        self.f32(speed);
        self.f32(rotation_angle);
        self.bool(removed);
    }

    fn score(&mut self, score: MatchScore) {
        let MatchScore {
            rounds_to_win,
            player_one_wins,
            player_two_wins,
        } = score;
        self.u8(rounds_to_win);
        self.u8(player_one_wins);
        self.u8(player_two_wins);
    }

    fn result(&mut self, result: Option<RoundResult>) {
        self.bool(result.is_some());
        if let Some(result) = result {
            // Historical RoundResult is opaque; its explicit, stable accessors
            // describe the complete value. The wire encoding is not reused.
            self.u8(result.round_number());
            self.u8(match result.winner() {
                WinnerSide::SideOne => 0,
                WinnerSide::SideTwo => 1,
            });
            self.u8(result.player_one_wins());
            self.u8(result.player_two_wins());
            self.bool(result.match_complete());
        }
    }

    fn lethal(&mut self, hit: Option<LethalHitSnapshot>) {
        self.bool(hit.is_some());
        if let Some(LethalHitSnapshot {
            attacker,
            target,
            launch_position,
            impact_position,
            target_position,
        }) = hit
        {
            self.side(attacker);
            self.side(target);
            self.vec2(launch_position);
            self.vec2(impact_position);
            self.vec2(target_position);
        }
    }

    fn stats(&mut self, stats: RoundCombatStats) {
        let RoundCombatStats {
            active_frames,
            interception_count,
            players,
        } = stats;
        self.u32(active_frames);
        self.u32(interception_count);
        for PlayerCombatStats {
            shortbow_shots,
            shortbow_hits,
            longbow_shots,
            longbow_hits,
            charge_breaks,
        } in players
        {
            self.u32(shortbow_shots);
            self.u32(shortbow_hits);
            self.u32(longbow_shots);
            self.u32(longbow_hits);
            self.u32(charge_breaks);
        }
    }

    fn event(&mut self, event: SimEvent) {
        match event {
            SimEvent::ShortbowFired { attacker } => {
                self.u8(0);
                self.side(attacker);
            }
            SimEvent::LongbowFired { attacker } => {
                self.u8(1);
                self.side(attacker);
            }
            SimEvent::LongbowChargeReady { attacker } => {
                self.u8(2);
                self.side(attacker);
            }
            SimEvent::ShortbowHit { attacker, target } => {
                self.u8(3);
                self.side(attacker);
                self.side(target);
            }
            SimEvent::LongbowHit { attacker, target } => {
                self.u8(4);
                self.side(attacker);
                self.side(target);
            }
            SimEvent::Tactical(TacticalEvent {
                attacker,
                kind,
                frame,
            }) => {
                self.u8(5);
                self.bool(attacker.is_some());
                if let Some(side) = attacker {
                    self.side(side);
                }
                self.u8(match kind {
                    TacticalEventKind::Pressure => 0,
                    TacticalEventKind::Opening => 1,
                    TacticalEventKind::Disrupt => 2,
                    TacticalEventKind::Finish => 3,
                    TacticalEventKind::Intercept => 4,
                });
                self.u64(frame);
            }
            SimEvent::ArrowIntercepted { position } => {
                self.u8(6);
                self.vec2(position);
            }
            SimEvent::CoverImpact { position, normal } => {
                self.u8(7);
                self.vec2(position);
                self.vec2(normal);
            }
        }
    }
}

impl Simulation {
    /// Non-cryptographic divergence fingerprint of the complete V1 rule state.
    /// Compare only with the same rules version and external session/frame key.
    /// Raw IEEE-754 bits are retained; cross-platform float equivalence is not
    /// implied. No mutation or allocation occurs when computing this value.
    pub fn state_digest_v1(&self) -> u64 {
        let Self {
            config,
            seed,
            frame,
            players,
            arrows,
            score,
            last_round_result,
            lethal_hits,
            previous_shortbow,
            buffered_shortbow_frames,
            tactical_events,
            round_stats,
            events,
        } = self;
        let mut digest = Digest(OFFSET);
        digest.bytes(DOMAIN);
        digest.config(*config);
        digest.u64(*seed);
        digest.u64(*frame);
        for player in players {
            digest.player(*player);
        }
        digest.u64(arrows.len() as u64);
        for arrow in arrows {
            digest.arrow(*arrow);
        }
        digest.score(*score);
        digest.result(*last_round_result);
        for hit in lethal_hits {
            digest.lethal(*hit);
        }
        for pressed in previous_shortbow {
            digest.bool(*pressed);
        }
        for buffered in buffered_shortbow_frames {
            digest.u16(*buffered);
        }
        for sequence in tactical_events.digest_sequences_v1() {
            digest.bool(sequence.is_some());
            if let Some((pressure_frame, opening_recorded)) = sequence {
                digest.u64(pressure_frame);
                digest.bool(opening_recorded);
            }
        }
        digest.stats(*round_stats);
        digest.u64(events.len() as u64);
        for event in events {
            digest.event(*event);
        }
        digest.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PlayerInput;

    fn initial() -> Simulation {
        Simulation::new(SimulationConfig::default(), 0x0102_0304_0506_0708)
    }

    fn rich() -> Simulation {
        // Synthetic state deliberately covers private fields, every event variant,
        // signed-zero bits, nonempty options, and all three projectile variants.
        let mut s = initial();
        s.config.arena = ArenaKind::CentralCover;
        s.config.rounds_to_win = 2;
        s.frame = 37;
        s.players[0].velocity = Vec2::new(-2.0, 3.5);
        s.players[0].aim_angle = -0.0;
        s.players[0].phase = PlayerPhase::ShortbowAction;
        s.players[0].shortbow_ammo = 2;
        s.players[0].shortbow_recovery_frames = 12;
        s.players[0].shortbow_cooldown_frames = 3;
        s.players[0].shortbow_action_frames = 4;
        s.players[0].longbow_charge_frames = 5;
        s.players[0].longbow_recovery_frames = 6;
        s.players[0].damage_remaining_frames = 7;
        s.players[0].pressure_count = 1;
        s.players[0].damage_end_feedback_frames = 8;
        s.players[1].phase = PlayerPhase::Dead;
        for kind in [
            ArrowKind::Shortbow,
            ArrowKind::LongbowShaft,
            ArrowKind::LongbowHead,
        ] {
            s.arrows.push(ArrowState {
                owner: Side::Two,
                kind,
                position: Vec2::new(1.0, 2.0),
                previous_position: Vec2::new(3.0, 4.0),
                launch_position: Vec2::new(5.0, 6.0),
                velocity: Vec2::new(7.0, 8.0),
                speed: 9.0,
                rotation_angle: -1.0,
                removed: kind == ArrowKind::Shortbow,
            });
        }
        s.score = MatchScore {
            rounds_to_win: 2,
            player_one_wins: 2,
            player_two_wins: 1,
        };
        s.last_round_result = Some(RoundResult::new(3, WinnerSide::SideOne, 2, 1, true).unwrap());
        s.lethal_hits[0] = Some(LethalHitSnapshot {
            attacker: Side::One,
            target: Side::Two,
            launch_position: Vec2::new(10.0, 11.0),
            impact_position: Vec2::new(12.0, 13.0),
            target_position: Vec2::new(14.0, 15.0),
        });
        s.previous_shortbow = [true, false];
        s.buffered_shortbow_frames = [6, 2];
        s.tactical_events.record_pressure(Side::One, 17);
        s.tactical_events
            .record_longbow_charge_started(Side::One, 18);
        s.tactical_events.record_pressure(Side::Two, 19);
        s.round_stats = RoundCombatStats {
            active_frames: 37,
            interception_count: 5,
            players: [
                PlayerCombatStats {
                    shortbow_shots: 1,
                    shortbow_hits: 2,
                    longbow_shots: 3,
                    longbow_hits: 4,
                    charge_breaks: 5,
                },
                PlayerCombatStats {
                    shortbow_shots: 6,
                    shortbow_hits: 7,
                    longbow_shots: 8,
                    longbow_hits: 9,
                    charge_breaks: 10,
                },
            ],
        };
        s.events = vec![
            SimEvent::ShortbowFired {
                attacker: Side::One,
            },
            SimEvent::LongbowFired {
                attacker: Side::Two,
            },
            SimEvent::LongbowChargeReady {
                attacker: Side::One,
            },
            SimEvent::ShortbowHit {
                attacker: Side::Two,
                target: Side::One,
            },
            SimEvent::LongbowHit {
                attacker: Side::One,
                target: Side::Two,
            },
            SimEvent::Tactical(TacticalEvent::for_side(
                Side::One,
                TacticalEventKind::Opening,
                18,
            )),
            SimEvent::Tactical(TacticalEvent::intercept(21)),
            SimEvent::ArrowIntercepted {
                position: Vec2::new(16.0, 17.0),
            },
            SimEvent::CoverImpact {
                position: Vec2::new(18.0, 19.0),
                normal: Vec2::new(-1.0, 0.0),
            },
        ];
        s
    }

    #[test]
    fn initial_and_populated_state_golden_vectors() {
        assert_eq!(initial().state_digest_v1(), 0x8b2d4507e95a4988);
        assert_eq!(rich().state_digest_v1(), 0x03e79fa3478ce083);
    }

    #[test]
    fn hidden_state_changes_are_visible_even_when_snapshot_is_equal() {
        let base = initial();
        let snapshot = base.snapshot();
        let digest = base.state_digest_v1();
        let mutations: [fn(&mut Simulation); 5] = [
            |s| s.players[0].shortbow_action_frames = 1,
            |s| s.previous_shortbow[1] = true,
            |s| s.buffered_shortbow_frames[0] = 1,
            |s| {
                s.tactical_events.record_pressure(Side::One, 0);
            },
            |s| s.config.arena = ArenaKind::CentralCover,
        ];
        for mutate in mutations {
            let mut s = initial();
            mutate(&mut s);
            assert_eq!(s.snapshot(), snapshot);
            assert_ne!(s.state_digest_v1(), digest);
        }
    }

    #[test]
    fn projectile_internal_values_and_order_change_digest() {
        let base = rich();
        let mut s = rich();
        s.arrows[1].launch_position.x += 1.0;
        assert_eq!(s.snapshot(), base.snapshot());
        assert_ne!(s.state_digest_v1(), base.state_digest_v1());
        s = rich();
        s.arrows[1].speed += 1.0;
        assert_eq!(s.snapshot(), base.snapshot());
        assert_ne!(s.state_digest_v1(), base.state_digest_v1());
        s = rich();
        s.arrows.swap(0, 1);
        assert_ne!(s.state_digest_v1(), base.state_digest_v1());
        s = rich();
        s.events.swap(0, 1);
        assert_ne!(s.state_digest_v1(), base.state_digest_v1());
    }

    #[test]
    fn raw_float_bits_are_not_normalized() {
        let mut s = initial();
        let expected = s.state_digest_v1();
        s.players[0].aim_angle = -0.0;
        assert_ne!(s.state_digest_v1(), expected);
        s.players[0].aim_angle = f32::from_bits(0x7fc0_0001);
        let a = s.state_digest_v1();
        s.players[0].aim_angle = f32::from_bits(0x7fc0_0002);
        assert_ne!(s.state_digest_v1(), a);
    }

    #[test]
    fn repeated_reads_and_rule_replay_do_not_change_state() {
        let mut a = initial();
        let mut b = initial();
        for i in 0..90 {
            let input = [
                PlayerInput {
                    right: i < 20,
                    shortbow: i % 17 == 0,
                    ..PlayerInput::empty()
                },
                PlayerInput {
                    left: i < 20,
                    longbow: (30..62).contains(&i),
                    ..PlayerInput::empty()
                },
            ];
            a.step(input);
            b.step(input);
            let before = a.snapshot();
            let digest = a.state_digest_v1();
            assert_eq!(digest, b.state_digest_v1());
            assert_eq!(digest, a.state_digest_v1());
            assert_eq!(a.snapshot(), before);
        }
    }

    #[test]
    fn reset_clears_round_state_but_retains_score_and_seed() {
        let mut a = rich();
        // Nonterminal match result permits round reset.
        a.score.player_one_wins = 1;
        a.reset_round();
        let mut b = initial();
        b.config = a.config;
        b.score = a.score;
        assert_eq!(a.state_digest_v1(), b.state_digest_v1());
        a.reset_match();
        b.score = MatchScore {
            rounds_to_win: 2,
            player_one_wins: 0,
            player_two_wins: 0,
        };
        assert_eq!(a.state_digest_v1(), b.state_digest_v1());
    }
}
