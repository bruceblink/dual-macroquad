//! Actual rule sessions driven by encoded messages through the Relay coordinator.
//! This deliberately uses no sockets; transport delivery is simulated in order.
use std::time::Instant;

use dual_protocol::online::connection::{ConnectionSession, Delivery, Phase};
use dual_protocol::online::{
    self, Arena, CanonicalInput, DisconnectCode, FrameKey, FrameReport, Hello, Input, Message,
    ResetAck, ResetCommit, ResetRequest, RoundResult, Side, Transition,
};
use dual_session::{FrameId, PairedInput, Reset, Session};
use dual_sim::{LONGBOW_CHARGE_FRAMES, PlayerInput, SimulationConfig};

const ID: u128 = 0x1234;
const SEED: u64 = 123;

fn wire(message: Message) -> Message {
    online::decode(&online::encode(message).unwrap()).unwrap()
}

fn send(
    relay: &mut ConnectionSession,
    side: Side,
    message: Message,
    now: Instant,
) -> Vec<Delivery> {
    relay
        .receive(side, wire(message), now)
        .into_iter()
        .map(|delivery| match delivery {
            Delivery::Both(msg) => Delivery::Both(wire(msg)),
            Delivery::To(side, msg) => Delivery::To(side, wire(msg)),
        })
        .collect()
}

fn setup(now: Instant) -> (ConnectionSession, [Session; 2]) {
    let mut relay = ConnectionSession::new(ID, SEED, Arena::Open, 3, now).unwrap();
    assert!(
        send(
            &mut relay,
            Side::One,
            Message::Hello(Hello {
                protocol_version: 1,
                client_nonce: 1,
                rules_version: 1
            }),
            now
        )
        .is_empty()
    );
    let ready = send(
        &mut relay,
        Side::Two,
        Message::Hello(Hello {
            protocol_version: 1,
            client_nonce: 2,
            rules_version: 1,
        }),
        now,
    );
    let mut clients = Vec::new();
    for (index, delivery) in ready.into_iter().enumerate() {
        let Delivery::To(side, Message::SessionReady(config)) = delivery else {
            panic!("expected SESSION_READY")
        };
        assert_eq!(side as usize, index);
        assert_eq!(side, config.assigned_side);
        assert_eq!(config.session_id, ID);
        clients.push(
            Session::new(
                SimulationConfig {
                    rounds_to_win: config.rounds_to_win,
                    ..SimulationConfig::default()
                },
                config.seed,
            )
            .unwrap(),
        );
    }
    let ack = Message::ReadyAck {
        session_id: ID,
        generation: 0,
    };
    assert!(send(&mut relay, Side::Two, ack, now).is_empty());
    assert_eq!(
        send(&mut relay, Side::One, ack, now),
        vec![Delivery::Both(ack)]
    );
    (relay, clients.try_into().ok().expect("two clients"))
}

fn paired(relay: &mut ConnectionSession, key: FrameKey, held: bool, now: Instant) -> PairedInput {
    let one = Message::Input(Input {
        key,
        side: Side::One,
        intent: CanonicalInput::new(if held { 32 } else { 0 }, 0xc000).unwrap(),
    });
    let two = Message::Input(Input {
        key,
        side: Side::Two,
        intent: CanonicalInput::new(0, 0x4000).unwrap(),
    });
    assert!(send(relay, Side::Two, two, now).is_empty());
    assert!(send(relay, Side::Two, two, now).is_empty());
    let messages = send(relay, Side::One, one, now);
    assert_eq!(messages, vec![Delivery::Both(one), Delivery::Both(two)]);
    let mut inputs = [PlayerInput::empty(); 2];
    for (index, delivery) in messages.into_iter().enumerate() {
        let Delivery::Both(Message::Input(input)) = delivery else {
            panic!("expected INPUT")
        };
        assert_eq!(input.key, key);
        assert_eq!(input.side as usize, index);
        inputs[index] = PlayerInput::from_protocol(input.intent.to_rule_input());
    }
    PairedInput {
        id: FrameId {
            generation: key.generation,
            frame: key.frame,
        },
        players: inputs,
    }
}

#[test]
fn complete_match_and_rematch_through_connection_barriers() {
    let now = Instant::now();
    let (mut relay, mut clients) = setup(now);
    for round in 1..=3u8 {
        let mut terminal = false;
        for frame in 1..=u64::from(LONGBOW_CHARGE_FRAMES) + 60 {
            let key = FrameKey {
                session_id: ID,
                generation: u64::from(round - 1),
                frame,
            };
            let pair = paired(
                &mut relay,
                key,
                frame <= u64::from(LONGBOW_CHARGE_FRAMES),
                now,
            );
            let before = relay.cursor();
            let mut agreed = Vec::new();
            for side in [Side::One, Side::Two] {
                let session = &mut clients[side as usize];
                let outcome = session.advance(pair).unwrap();
                let result = outcome.snapshot.round_result;
                let report = Message::FrameReport(FrameReport {
                    key,
                    state_digest: session.state_digest_v1(),
                    terminal: result.is_some(),
                });
                let mut delivery = send(&mut relay, side, report, now);
                if let Some(result) = result {
                    terminal = true;
                    assert!(delivery.is_empty());
                    delivery = send(
                        &mut relay,
                        side,
                        Message::RoundResult(RoundResult {
                            session_id: ID,
                            generation: key.generation,
                            round: result.round_number(),
                            winner: match result.winner() {
                                dual_protocol::WinnerSide::SideOne => Side::One,
                                dual_protocol::WinnerSide::SideTwo => Side::Two,
                            },
                            score_one: result.player_one_wins(),
                            score_two: result.player_two_wins(),
                            match_complete: result.match_complete(),
                        }),
                        now,
                    );
                }
                if side == Side::One {
                    assert!(delivery.is_empty());
                    assert_eq!(relay.cursor(), before);
                } else {
                    agreed = delivery;
                }
            }
            assert_eq!(clients[0].state_digest_v1(), clients[1].state_digest_v1());
            assert_eq!(relay.cursor(), key);
            assert!(matches!(
                agreed.first(),
                Some(Delivery::Both(Message::FrameResult(_)))
            ));
            if terminal {
                assert!(matches!(
                    agreed.get(1),
                    Some(Delivery::Both(Message::RoundResult(_)))
                ));
                assert_eq!(relay.phase(), Phase::Terminal);
                assert_eq!(relay.score(), [round, 0]);
                break;
            }
            assert_eq!(agreed.len(), 1);
        }
        assert!(terminal);
        let request = ResetRequest {
            key: relay.cursor(),
            transition: if round < 3 {
                Transition::AdvanceRound
            } else {
                Transition::Rematch
            },
            seed: if round < 3 { None } else { Some(321) },
        };
        assert!(send(&mut relay, Side::One, Message::ResetRequest(request), now).is_empty());
        assert_eq!(
            send(&mut relay, Side::Two, Message::ResetRequest(request), now),
            vec![Delivery::Both(Message::ResetRequest(request))]
        );
        let ack = Message::ResetAck(ResetAck {
            session_id: ID,
            next_generation: u64::from(round),
            transition: request.transition,
        });
        assert!(send(&mut relay, Side::Two, ack, now).is_empty());
        let delivered = send(&mut relay, Side::One, ack, now);
        let [
            Delivery::Both(Message::ResetCommit(ResetCommit {
                session_id,
                next_generation,
                transition,
                seed,
            })),
        ] = delivered.as_slice()
        else {
            panic!("expected commit")
        };
        assert_eq!(*session_id, ID);
        assert_eq!(*next_generation, u64::from(round));
        for session in &mut clients {
            let at = session.cursor();
            let reset = match transition {
                Transition::AdvanceRound => Reset::AdvanceRound,
                Transition::Rematch => Reset::Rematch { seed: *seed },
                Transition::RestartActiveRound => panic!("invalid online reset"),
            };
            assert_eq!(
                session.reset(at, reset).unwrap(),
                FrameId {
                    generation: *next_generation,
                    frame: 0
                }
            );
        }
        assert_eq!(clients[0].state_digest_v1(), clients[1].state_digest_v1());
        assert_eq!(relay.cursor().frame, 0);
    }
    assert_eq!(relay.score(), [0, 0]);
    assert_eq!(clients[0].simulation().seed(), 321);
    assert_eq!(clients[1].simulation().seed(), 321);
}

#[test]
fn real_rule_state_divergence_closes_before_relay_commit() {
    let now = Instant::now();
    let (mut relay, mut clients) = setup(now);
    let before = relay.cursor();
    let key = FrameKey { frame: 1, ..before };
    let pair = paired(&mut relay, key, false, now);
    clients[0].advance(pair).unwrap();
    let mut changed = pair;
    changed.players[0].right = true;
    clients[1].advance(changed).unwrap();
    let a = Message::FrameReport(FrameReport {
        key,
        state_digest: clients[0].state_digest_v1(),
        terminal: false,
    });
    let b = Message::FrameReport(FrameReport {
        key,
        state_digest: clients[1].state_digest_v1(),
        terminal: false,
    });
    assert_ne!(a, b);
    assert!(send(&mut relay, Side::One, a, now).is_empty());
    assert_eq!(
        send(&mut relay, Side::Two, b, now),
        vec![Delivery::Both(Message::Disconnect(
            DisconnectCode::DigestMismatch
        ))]
    );
    assert_eq!(relay.cursor(), before);
    assert_eq!(relay.phase(), Phase::Closed);
}
