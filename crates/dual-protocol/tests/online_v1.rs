use dual_protocol::online::pairing::{InputPairer, PairError, PairedFrame, Submit};
use dual_protocol::online::{
    self, Arena, CanonicalInput, DeadlinePolicy, DisconnectCode, FrameKey, FrameReport, Hello,
    Input, Message, ResetAck, ResetCommit, ResetRequest, RoundResult, SessionReady, Side,
    Transition, WireError,
};

const ID: u128 = 0x0102030405060708090a0b0c0d0e0f10;
const GEN: u64 = 0x1112131415161718;
const FRAME: u64 = 0x2122232425262728;
const SEED: u64 = 0x3132333435363738;
const DIGEST: u64 = 0x4142434445464748;
const KEY: FrameKey = FrameKey {
    session_id: ID,
    generation: GEN,
    frame: FRAME,
};

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace()
        .map(|byte| u8::from_str_radix(byte, 16).unwrap())
        .collect()
}

// Independent literal wire vectors: no field bytes are derived by the encoder.
fn vectors() -> Vec<(Message, Vec<u8>)> {
    let report = FrameReport {
        key: KEY,
        state_digest: DIGEST,
        terminal: true,
    };
    vec![
        (
            Message::Hello(Hello {
                protocol_version: 1,
                client_nonce: SEED,
                rules_version: 1,
            }),
            hex("10 00 0c 00 01 31 32 33 34 35 36 37 38 00 01"),
        ),
        (
            Message::SessionReady(SessionReady {
                session_id: ID,
                generation: 0,
                seed: SEED,
                arena: Arena::CentralCover,
                rounds_to_win: 3,
                fixed_rate: 60,
                deadline_policy: DeadlinePolicy::FiveSeconds,
                assigned_side: Side::Two,
            }),
            hex("11 00 26 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f 10
                 00 00 00 00 00 00 00 00 31 32 33 34 35 36 37 38 01 03 00 3c 01 01"),
        ),
        (
            Message::ReadyAck {
                session_id: ID,
                generation: 0,
            },
            hex("12 00 18 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f 10
                 00 00 00 00 00 00 00 00"),
        ),
        (
            Message::Disconnect(DisconnectCode::DigestMismatch),
            hex("13 00 01 0a"),
        ),
        (
            Message::Input(Input {
                key: KEY,
                side: Side::Two,
                intent: CanonicalInput::new(0x3f, 0xc000).unwrap(),
            }),
            hex("20 00 24 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f 10
                 11 12 13 14 15 16 17 18 21 22 23 24 25 26 27 28 01 3f c0 00"),
        ),
        (
            Message::FrameResult(report),
            hex("21 00 29 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f 10
                 11 12 13 14 15 16 17 18 21 22 23 24 25 26 27 28
                 41 42 43 44 45 46 47 48 01"),
        ),
        (
            Message::RoundResult(RoundResult {
                session_id: ID,
                generation: GEN,
                round: 5,
                winner: Side::One,
                score_one: 3,
                score_two: 2,
                match_complete: true,
            }),
            hex("22 00 1d 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f 10
                 11 12 13 14 15 16 17 18 05 00 03 02 01"),
        ),
        (
            Message::ResetRequest(ResetRequest {
                key: KEY,
                transition: Transition::AdvanceRound,
                seed: None,
            }),
            hex("23 00 21 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f 10
                 11 12 13 14 15 16 17 18 21 22 23 24 25 26 27 28 02"),
        ),
        (
            Message::ResetRequest(ResetRequest {
                key: KEY,
                transition: Transition::Rematch,
                seed: Some(SEED),
            }),
            hex("23 00 29 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f 10
                 11 12 13 14 15 16 17 18 21 22 23 24 25 26 27 28 03
                 31 32 33 34 35 36 37 38"),
        ),
        (
            Message::ResetAck(ResetAck {
                session_id: ID,
                next_generation: GEN,
                transition: Transition::Rematch,
            }),
            hex("24 00 19 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f 10
                 11 12 13 14 15 16 17 18 03"),
        ),
        (
            Message::ResetCommit(ResetCommit {
                session_id: ID,
                next_generation: GEN,
                transition: Transition::Rematch,
                seed: SEED,
            }),
            hex("25 00 21 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f 10
                 11 12 13 14 15 16 17 18 03 31 32 33 34 35 36 37 38"),
        ),
        (
            Message::FrameReport(report),
            hex("26 00 29 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f 10
                 11 12 13 14 15 16 17 18 21 22 23 24 25 26 27 28
                 41 42 43 44 45 46 47 48 01"),
        ),
    ]
}

#[test]
fn golden_vectors_match_both_directions() {
    for (message, bytes) in vectors() {
        assert_eq!(online::encode(message).unwrap(), bytes);
        assert_eq!(online::decode(&bytes).unwrap(), message);
        assert_eq!(
            online::envelope_len(bytes[..3].try_into().unwrap()).unwrap(),
            bytes.len()
        );
    }
}

#[test]
fn every_truncated_prefix_is_incomplete() {
    for (_, bytes) in vectors() {
        for n in 0..bytes.len() {
            assert_eq!(online::decode_prefix(&bytes[..n]), Ok(None));
            assert_eq!(online::decode(&bytes[..n]), Err(WireError::Incomplete));
        }
    }
}

#[test]
fn concatenated_envelopes_preserve_boundaries() {
    let messages = vectors();
    let stream: Vec<u8> = messages
        .iter()
        .flat_map(|(_, bytes)| bytes.iter().copied())
        .collect();
    assert_eq!(online::decode(&stream), Err(WireError::TrailingBytes));
    let mut rest = stream.as_slice();
    for (message, bytes) in messages {
        let (decoded, consumed) = online::decode_prefix(rest).unwrap().unwrap();
        assert_eq!(decoded, message);
        assert_eq!(consumed, bytes.len());
        rest = &rest[consumed..];
    }
    assert!(rest.is_empty());
}

#[test]
fn bad_header_fails_before_payload_arrival() {
    assert_eq!(
        online::decode_prefix(&[0x20, 0x04, 0x01]),
        Err(WireError::OversizedPayload { actual: 1025 })
    );
    assert_eq!(
        online::decode_prefix(&[0xff, 0, 0]),
        Err(WireError::UnknownType(0xff))
    );
    for (msg, bytes) in vectors() {
        for len in [0u16, 1024] {
            let [a, b] = len.to_be_bytes();
            assert_eq!(
                online::decode_prefix(&[msg.kind(), a, b]),
                Err(WireError::InvalidLength {
                    kind: msg.kind(),
                    actual: len.into()
                })
            );
        }
        assert_eq!(online::decode(&bytes), Ok(msg));
    }
    assert!(online::decode(&[0x00, 0, 0, 0]).is_err()); // historical input is not online
}

#[test]
fn malformed_fields_are_strict() {
    let all = vectors();
    for (index, offset, byte, expected) in [
        (1, 19, 1, "initial_generation"),
        (1, 35, 2, "arena"),
        (1, 36, 0, "rounds_to_win"),
        (1, 38, 59, "fixed_rate"),
        (1, 39, 0, "deadline_policy"),
        (1, 40, 2, "side"),
        (2, 26, 1, "initial_generation"),
        (3, 3, 255, "disconnect_code"),
        (4, 35, 2, "side"),
        (4, 36, 0x80, "buttons"),
        (5, 43, 2, "boolean"),
        (6, 27, 0, "round_score"),
        (6, 28, 2, "side"),
        (6, 31, 2, "boolean"),
        (7, 35, 3, "reset_seed"),
        (8, 35, 2, "reset_seed"),
        (9, 27, 4, "transition"),
        (10, 27, 0, "transition"),
    ] {
        let mut bytes = all[index].1.clone();
        bytes[offset] = byte;
        assert_eq!(
            online::decode(&bytes),
            Err(WireError::InvalidField(expected)),
            "vector {index}, offset {offset}"
        );
    }
    let mut bytes = all[4].1.clone();
    bytes[3..19].fill(0);
    assert_eq!(
        online::decode(&bytes),
        Err(WireError::InvalidField("session_id"))
    );
    bytes = all[4].1.clone();
    bytes[27..35].fill(0);
    assert_eq!(
        online::decode(&bytes),
        Err(WireError::InvalidField("frame"))
    );
}

#[test]
fn encode_rejects_invalid_semantic_values() {
    assert_eq!(
        CanonicalInput::new(0x40, 0),
        Err(WireError::InvalidField("buttons"))
    );
    let mut invalid = KEY;
    invalid.frame = 0;
    assert_eq!(
        online::encode(Message::Input(Input {
            key: invalid,
            side: Side::One,
            intent: CanonicalInput::new(0, 0).unwrap()
        })),
        Err(WireError::InvalidField("frame"))
    );
    assert_eq!(
        online::encode(Message::ResetRequest(ResetRequest {
            key: KEY,
            transition: Transition::Rematch,
            seed: None
        })),
        Err(WireError::InvalidField("reset_seed"))
    );
    assert_eq!(
        online::encode(Message::ResetAck(ResetAck {
            session_id: ID,
            next_generation: 0,
            transition: Transition::AdvanceRound
        })),
        Err(WireError::InvalidField("next_generation"))
    );
    assert_eq!(
        online::encode(Message::RoundResult(RoundResult {
            session_id: ID,
            generation: 0,
            round: 1,
            winner: Side::One,
            score_one: 0,
            score_two: 1,
            match_complete: false
        })),
        Err(WireError::InvalidField("winner_score"))
    );
}

#[test]
fn hello_versions_negotiated_separately_from_decoding() {
    for (protocol_version, rules_version) in [(1, 1), (2, 1), (1, 2), (0, 0)] {
        let hello = Hello {
            protocol_version,
            rules_version,
            client_nonce: 0,
        };
        assert_eq!(
            online::decode(&online::encode(Message::Hello(hello)).unwrap()),
            Ok(Message::Hello(hello))
        );
        assert_eq!(
            hello.negotiate().is_ok(),
            (protocol_version, rules_version) == (1, 1)
        );
    }
}

#[test]
fn canonical_aim_and_buttons_do_not_reuse_legacy_flags() {
    for buttons in 0..=0x3f {
        for angle in [0, 1, 0x4000, 0x8000, 0xc000, 0xffff] {
            let intent = CanonicalInput::new(buttons, angle).unwrap();
            let rule = intent.to_rule_input();
            assert_eq!(rule.flags(), buttons | 0x40);
            assert_eq!(
                dual_protocol::quantize_aim_angle(rule.aim_angle().unwrap()).unwrap(),
                angle
            );
        }
    }
}

#[test]
fn score_boundaries_and_error_codes() {
    let end = Message::RoundResult(RoundResult {
        session_id: ID,
        generation: GEN,
        round: 255,
        winner: Side::One,
        score_one: 128,
        score_two: 127,
        match_complete: true,
    });
    assert_eq!(online::decode(&online::encode(end).unwrap()), Ok(end));
    for code in 1..=10 {
        let message = Message::Disconnect(DisconnectCode::try_from(code).unwrap());
        assert_eq!(online::decode(&[0x13, 0, 1, code]), Ok(message));
    }
}

fn next_input(pairer: &InputPairer, side: Side, buttons: u8) -> Input {
    let cursor = pairer.cursor();
    Input {
        key: FrameKey {
            frame: cursor.frame + 1,
            ..cursor
        },
        side,
        intent: CanonicalInput::new(buttons, 0).unwrap(),
    }
}

#[test]
fn pairing_is_bounded_and_order_independent() {
    for first in [Side::One, Side::Two] {
        let mut p = InputPairer::new(ID).unwrap();
        let one = next_input(&p, Side::One, 1);
        let two = next_input(&p, Side::Two, 2);
        let (a, b) = if first == Side::One {
            (one, two)
        } else {
            (two, one)
        };
        assert_eq!(p.submit(a.side, a), Ok(Submit::Waiting));
        assert_eq!(p.submit(a.side, a), Ok(Submit::Duplicate));
        assert_eq!(p.commit(a.key, false), Err(PairError::NotPaired));
        assert_eq!(p.cursor().frame, 0);
        let pair = PairedFrame {
            key: one.key,
            inputs: [one.intent, two.intent],
        };
        assert_eq!(p.submit(b.side, b), Ok(Submit::Ready(pair)));
        assert_eq!(p.submit(b.side, b), Ok(Submit::Duplicate));
        assert_eq!(p.cursor().frame, 0);
        p.commit(pair.key, false).unwrap();
        assert_eq!(p.cursor(), pair.key);
        assert_eq!(
            p.submit(a.side, a),
            Err(PairError::FrameOrder {
                expected: 2,
                actual: 1
            })
        );
        assert_eq!(
            p.commit(pair.key, false),
            Err(PairError::FrameOrder {
                expected: 2,
                actual: 1
            })
        );
    }
}

#[test]
fn rejected_input_leaves_pair_slots_and_cursor_unchanged() {
    let mut p = InputPairer::new(ID).unwrap();
    let one = next_input(&p, Side::One, 1);
    let two = next_input(&p, Side::Two, 2);
    assert_eq!(p.submit(Side::Two, one), Err(PairError::InvalidSource));
    for key in [
        FrameKey {
            session_id: 2,
            ..one.key
        },
        FrameKey {
            generation: 1,
            ..one.key
        },
    ] {
        assert_eq!(
            p.submit(Side::One, Input { key, ..one }),
            Err(PairError::IdentityMismatch)
        );
    }
    assert_eq!(
        p.submit(
            Side::One,
            Input {
                key: FrameKey {
                    frame: 2,
                    ..one.key
                },
                ..one
            }
        ),
        Err(PairError::FrameOrder {
            expected: 1,
            actual: 2
        })
    );
    assert_eq!(p.submit(Side::One, one), Ok(Submit::Waiting));
    assert_eq!(
        p.submit(
            Side::One,
            Input {
                intent: CanonicalInput::new(3, 0).unwrap(),
                ..one
            }
        ),
        Err(PairError::ConflictingDuplicate)
    );
    assert_eq!(
        p.submit(Side::Two, two),
        Ok(Submit::Ready(PairedFrame {
            key: one.key,
            inputs: [one.intent, two.intent]
        }))
    );
    assert_eq!(p.cursor().frame, 0);
}

#[test]
fn terminal_commit_and_generation_reset_reject_delayed_inputs() {
    let mut p = InputPairer::new(ID).unwrap();
    assert_eq!(
        p.begin_next_generation(p.cursor()),
        Err(PairError::NotTerminal)
    );
    let one = next_input(&p, Side::One, 1);
    let two = next_input(&p, Side::Two, 2);
    p.submit(one.side, one).unwrap();
    p.submit(two.side, two).unwrap();
    p.commit(one.key, true).unwrap();
    assert!(p.terminal());
    assert_eq!(p.submit(one.side, one), Err(PairError::Terminal));
    assert_eq!(
        p.begin_next_generation(FrameKey {
            frame: 0,
            ..one.key
        }),
        Err(PairError::FrameOrder {
            expected: 1,
            actual: 0
        })
    );
    let reset = p.begin_next_generation(one.key).unwrap();
    assert_eq!(
        reset,
        FrameKey {
            session_id: ID,
            generation: 1,
            frame: 0
        }
    );
    assert!(!p.terminal());
    assert_eq!(p.submit(one.side, one), Err(PairError::IdentityMismatch));
    let next = next_input(&p, Side::One, 1);
    assert_eq!(p.submit(next.side, next), Ok(Submit::Waiting));
}
