//! End-to-end in-memory pairing through two independent rules sessions.
//! No sockets or cross-platform determinism claim.
use dual_protocol::online::pairing::{InputPairer, Submit};
use dual_protocol::online::{self, CanonicalInput, FrameKey, FrameReport, Input, Message, Side};
use dual_session::{FrameId, PairedInput, Reset, Session};
use dual_sim::{LONGBOW_CHARGE_FRAMES, PlayerInput, SimulationConfig};

#[test]
fn canonical_pairs_drive_two_independent_sessions_and_terminal_reset() {
    let mut pairer = InputPairer::new(42).unwrap();
    let mut a = Session::new(SimulationConfig::default(), 123).unwrap();
    let mut b = Session::new(SimulationConfig::default(), 123).unwrap();
    for round in 1..=3u64 {
        let mut terminal = false;
        for frame in 1..=u64::from(LONGBOW_CHARGE_FRAMES) + 60 {
            let key = FrameKey {
                session_id: 42,
                generation: round - 1,
                frame,
            };
            let one = Input {
                key,
                side: Side::One,
                intent: CanonicalInput::new(
                    if frame <= u64::from(LONGBOW_CHARGE_FRAMES) {
                        32
                    } else {
                        0
                    },
                    0xc000,
                )
                .unwrap(),
            };
            let two = Input {
                key,
                side: Side::Two,
                intent: CanonicalInput::new(0, 0x4000).unwrap(),
            };
            // Alternate arrival order; delivered pair is always side one then two.
            let [first, second] = if frame % 2 == 0 {
                [one, two]
            } else {
                [two, one]
            };
            assert_eq!(pairer.submit(first.side, first), Ok(Submit::Waiting));
            assert_eq!(pairer.submit(first.side, first), Ok(Submit::Duplicate));
            let Submit::Ready(pair) = pairer.submit(second.side, second).unwrap() else {
                panic!("missing pair")
            };
            let input = PairedInput {
                id: FrameId {
                    generation: pair.key.generation,
                    frame: pair.key.frame,
                },
                players: pair
                    .inputs
                    .map(|intent| PlayerInput::from_protocol(intent.to_rule_input())),
            };
            let left = a.advance(input).unwrap();
            let right = b.advance(input).unwrap();
            assert_eq!(left, right);
            terminal = left.snapshot.round_result.is_some();
            let a_report = Message::FrameReport(FrameReport {
                key,
                state_digest: a.state_digest_v1(),
                terminal,
            });
            let b_report = Message::FrameReport(FrameReport {
                key,
                state_digest: b.state_digest_v1(),
                terminal: right.snapshot.round_result.is_some(),
            });
            assert_eq!(a_report, b_report);
            let a_wire = online::encode(a_report).unwrap();
            assert_eq!(a_wire, online::encode(b_report).unwrap());
            assert_eq!(online::decode(&a_wire).unwrap(), a_report);
            pairer.commit(pair.key, terminal).unwrap();
            assert_eq!(a.cursor().frame, pairer.cursor().frame);
            if terminal {
                break;
            }
        }
        assert!(terminal, "round {round} did not finish");
        assert_eq!(a.simulation().score().player_one_wins, round as u8);
        let reset = if round < 3 {
            Reset::AdvanceRound
        } else {
            Reset::Rematch { seed: 321 }
        };
        let next = pairer.begin_next_generation(pairer.cursor()).unwrap();
        assert_eq!(
            a.reset(a.cursor(), reset).unwrap(),
            b.reset(b.cursor(), reset).unwrap()
        );
        assert_eq!(
            a.cursor(),
            FrameId {
                generation: next.generation,
                frame: 0
            }
        );
        assert_eq!(a.simulation().snapshot(), b.simulation().snapshot());
        assert_eq!(a.state_digest_v1(), b.state_digest_v1());
    }
    assert_eq!(a.simulation().score().player_one_wins, 0);
    assert_eq!(a.simulation().seed(), 321);
}

#[test]
fn different_inputs_at_same_frame_produce_different_reports() {
    let mut a = Session::new(SimulationConfig::default(), 123).unwrap();
    let mut b = Session::new(SimulationConfig::default(), 123).unwrap();
    assert_eq!(a.state_digest_v1(), b.state_digest_v1());
    let id = a.next_frame().unwrap();
    let key = FrameKey {
        session_id: 42,
        generation: id.generation,
        frame: id.frame,
    };
    let empty = PlayerInput::empty();
    a.advance(PairedInput {
        id,
        players: [empty, empty],
    })
    .unwrap();
    b.advance(PairedInput {
        id,
        players: [
            PlayerInput {
                right: true,
                ..empty
            },
            empty,
        ],
    })
    .unwrap();
    assert_eq!(a.cursor(), b.cursor());
    let report = |session: &Session| {
        Message::FrameReport(FrameReport {
            key,
            state_digest: session.state_digest_v1(),
            terminal: false,
        })
    };
    assert_ne!(report(&a), report(&b));
    assert_ne!(
        online::encode(report(&a)).unwrap(),
        online::encode(report(&b)).unwrap()
    );
}
