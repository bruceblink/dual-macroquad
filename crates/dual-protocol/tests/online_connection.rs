use std::time::{Duration, Instant};

use dual_protocol::online::connection::{ConnectionSession, Delivery, Phase};
use dual_protocol::online::{
    Arena, CanonicalInput, DeadlinePolicy, DisconnectCode as Code, FIXED_RATE, FrameKey,
    FrameReport, Hello, Input, Message, PROTOCOL_VERSION, RULES_VERSION, ResetAck, ResetCommit,
    ResetRequest, RoundResult, SessionReady, Side, Transition,
};

const ID: u128 = 42;
const SEED: u64 = 123;

fn session(now: Instant, rounds: u8) -> ConnectionSession {
    ConnectionSession::new(ID, SEED, Arena::Open, rounds, now).unwrap()
}

fn hello(nonce: u64) -> Message {
    Message::Hello(Hello {
        protocol_version: PROTOCOL_VERSION,
        client_nonce: nonce,
        rules_version: RULES_VERSION,
    })
}

fn ack() -> Message {
    Message::ReadyAck {
        session_id: ID,
        generation: 0,
    }
}

fn handshake(s: &mut ConnectionSession, now: Instant, rounds: u8) {
    assert!(s.receive(Side::Two, hello(2), now).is_empty());
    assert!(s.receive(Side::Two, hello(2), now).is_empty());
    let ready = s.receive(Side::One, hello(1), now);
    let expected = [Side::One, Side::Two].map(|assigned_side| {
        Delivery::To(
            assigned_side,
            Message::SessionReady(SessionReady {
                session_id: ID,
                generation: 0,
                seed: SEED,
                arena: Arena::Open,
                rounds_to_win: rounds,
                fixed_rate: FIXED_RATE,
                deadline_policy: DeadlinePolicy::FiveSeconds,
                assigned_side,
            }),
        )
    });
    assert_eq!(ready, expected);
    assert_eq!(s.phase(), Phase::Ready);
    assert!(s.receive(Side::One, ack(), now).is_empty());
    assert!(s.receive(Side::One, ack(), now).is_empty());
    assert_eq!(
        s.receive(Side::Two, ack(), now),
        vec![Delivery::Both(ack())]
    );
    assert_eq!(s.phase(), Phase::Inputs);
}

fn next(s: &ConnectionSession) -> FrameKey {
    let cursor = s.cursor();
    FrameKey {
        frame: cursor.frame + 1,
        ..cursor
    }
}

fn input(key: FrameKey, side: Side, buttons: u8) -> Message {
    Message::Input(Input {
        key,
        side,
        intent: CanonicalInput::new(buttons, 0).unwrap(),
    })
}

fn pair(s: &mut ConnectionSession, now: Instant) -> FrameKey {
    let key = next(s);
    let one = input(key, Side::One, 1);
    let two = input(key, Side::Two, 2);
    assert!(s.receive(Side::Two, two, now).is_empty());
    assert!(s.receive(Side::Two, two, now).is_empty());
    assert_eq!(
        s.receive(Side::One, one, now),
        vec![Delivery::Both(one), Delivery::Both(two)]
    );
    assert!(s.receive(Side::One, one, now).is_empty());
    assert_eq!(s.phase(), Phase::Reports);
    key
}

fn report(key: FrameKey, digest: u64, terminal: bool) -> FrameReport {
    FrameReport {
        key,
        state_digest: digest,
        terminal,
    }
}

fn round(key: FrameKey, one: u8, two: u8, winner: Side, complete: bool) -> RoundResult {
    RoundResult {
        session_id: key.session_id,
        generation: key.generation,
        round: one + two,
        winner,
        score_one: one,
        score_two: two,
        match_complete: complete,
    }
}

fn terminal(s: &mut ConnectionSession, now: Instant, result: RoundResult, key: FrameKey) {
    let r = report(key, 7, true);
    assert!(
        s.receive(Side::One, Message::FrameReport(r), now)
            .is_empty()
    );
    assert!(
        s.receive(Side::One, Message::RoundResult(result), now)
            .is_empty()
    );
    assert!(
        s.receive(Side::Two, Message::FrameReport(r), now)
            .is_empty()
    );
    assert_eq!(
        s.receive(Side::Two, Message::RoundResult(result), now),
        vec![
            Delivery::Both(Message::FrameResult(r)),
            Delivery::Both(Message::RoundResult(result)),
        ]
    );
    assert_eq!(s.phase(), Phase::Terminal);
    assert_eq!(s.cursor(), key);
    assert_eq!(s.score(), [result.score_one, result.score_two]);
}

fn request(key: FrameKey, transition: Transition, seed: Option<u64>) -> ResetRequest {
    ResetRequest {
        key,
        transition,
        seed,
    }
}

fn reset(s: &mut ConnectionSession, now: Instant, request: ResetRequest, seed: u64) {
    assert!(
        s.receive(Side::Two, Message::ResetRequest(request), now)
            .is_empty()
    );
    assert_eq!(s.phase(), Phase::ResetRequests);
    assert!(
        s.receive(Side::Two, Message::ResetRequest(request), now)
            .is_empty()
    );
    assert_eq!(
        s.receive(Side::One, Message::ResetRequest(request), now),
        vec![Delivery::Both(Message::ResetRequest(request))]
    );
    assert_eq!(s.phase(), Phase::ResetAcks);
    assert!(
        s.receive(Side::One, Message::ResetRequest(request), now)
            .is_empty()
    );
    let ack = ResetAck {
        session_id: ID,
        next_generation: request.key.generation + 1,
        transition: request.transition,
    };
    assert!(s.receive(Side::Two, Message::ResetAck(ack), now).is_empty());
    assert!(s.receive(Side::Two, Message::ResetAck(ack), now).is_empty());
    assert_eq!(s.cursor(), request.key);
    assert_eq!(
        s.receive(Side::One, Message::ResetAck(ack), now),
        vec![Delivery::Both(Message::ResetCommit(ResetCommit {
            session_id: ID,
            next_generation: ack.next_generation,
            transition: ack.transition,
            seed,
        }))]
    );
    assert_eq!(s.phase(), Phase::Inputs);
    assert_eq!(
        s.cursor(),
        FrameKey {
            session_id: ID,
            generation: ack.next_generation,
            frame: 0
        }
    );
}

fn closed(s: &ConnectionSession, reason: Code, deliveries: Vec<Delivery>, cursor: FrameKey) {
    assert_eq!(
        deliveries,
        vec![Delivery::Both(Message::Disconnect(reason))]
    );
    assert_eq!(s.phase(), Phase::Closed);
    assert_eq!(s.closed_reason(), Some(reason));
    assert_eq!(s.cursor(), cursor);
    assert!(s.deadline().is_none());
}

#[test]
fn handshake_and_frame_commit_barriers() {
    let now = Instant::now();
    let mut s = session(now, 3);
    handshake(&mut s, now, 3);
    let before = s.cursor();
    let key = pair(&mut s, now);
    let r = report(key, 7, false);
    assert_eq!(s.cursor(), before);
    assert!(
        s.receive(Side::Two, Message::FrameReport(r), now)
            .is_empty()
    );
    assert!(
        s.receive(Side::Two, Message::FrameReport(r), now)
            .is_empty()
    );
    assert_eq!(s.cursor(), before);
    assert_eq!(
        s.receive(Side::One, Message::FrameReport(r), now),
        vec![Delivery::Both(Message::FrameResult(r))]
    );
    assert_eq!(s.cursor(), key);
    assert_eq!(s.phase(), Phase::Inputs);
    assert_eq!(s.score(), [0, 0]);
}

#[test]
fn valid_round_advance_and_rematch_require_both_requests_and_acks() {
    let now = Instant::now();
    let mut s = session(now, 2);
    handshake(&mut s, now, 2);
    let key = pair(&mut s, now);
    terminal(&mut s, now, round(key, 1, 0, Side::One, false), key);
    // Players may read the results for longer than the negotiation deadline.
    let later = now + Duration::from_secs(60);
    assert!(s.poll(later).is_empty());
    assert!(s.deadline().is_none());
    reset(
        &mut s,
        later,
        request(key, Transition::AdvanceRound, None),
        SEED,
    );
    assert_eq!(s.score(), [1, 0]);
    let key = pair(&mut s, later);
    terminal(&mut s, later, round(key, 2, 0, Side::One, true), key);
    reset(
        &mut s,
        later,
        request(key, Transition::Rematch, Some(456)),
        456,
    );
    assert_eq!(s.score(), [0, 0]);
    assert_eq!(s.cursor().generation, 2);
}

#[test]
fn handshake_rejects_unsupported_and_early_input() {
    let now = Instant::now();
    let mut s = session(now, 3);
    let before = s.cursor();
    let delivery = s.receive(
        Side::One,
        Message::Hello(Hello {
            protocol_version: 2,
            client_nonce: 1,
            rules_version: RULES_VERSION,
        }),
        now,
    );
    closed(&s, Code::UnsupportedVersion, delivery, before);
    let mut s = session(now, 3);
    s.receive(Side::One, hello(1), now);
    s.receive(Side::Two, hello(2), now);
    s.receive(Side::One, ack(), now);
    let delivery = s.receive(Side::One, input(next(&s), Side::One, 0), now);
    closed(&s, Code::FrameOrder, delivery, before);
}

#[test]
fn exact_handshake_deadline_is_not_extended_by_ready_or_duplicates() {
    let now = Instant::now();
    let mut s = session(now, 3);
    let before = s.cursor();
    let near = now + Duration::from_millis(4999);
    s.receive(Side::One, hello(1), now);
    s.receive(Side::Two, hello(2), near);
    s.receive(Side::One, ack(), near);
    assert_eq!(s.deadline(), Some(now + Duration::from_secs(5)));
    assert!(s.poll(near).is_empty());
    let delivery = s.receive(Side::Two, ack(), now + Duration::from_secs(5));
    closed(&s, Code::Timeout, delivery, before);
}

#[test]
fn wrong_side_identity_future_and_conflicting_input_never_commit() {
    let now = Instant::now();
    for reason in [
        Code::InvalidSide,
        Code::IdentityMismatch,
        Code::FrameOrder,
        Code::ConflictingDuplicate,
    ] {
        let mut s = session(now, 3);
        handshake(&mut s, now, 3);
        let cursor = s.cursor();
        let key = next(&s);
        let (side, msg) = match reason {
            Code::InvalidSide => (Side::Two, input(key, Side::One, 0)),
            Code::IdentityMismatch => (
                Side::One,
                input(
                    FrameKey {
                        generation: 1,
                        ..key
                    },
                    Side::One,
                    0,
                ),
            ),
            Code::FrameOrder => (Side::One, input(FrameKey { frame: 2, ..key }, Side::One, 0)),
            Code::ConflictingDuplicate => {
                s.receive(Side::One, input(key, Side::One, 1), now);
                (Side::One, input(key, Side::One, 2))
            }
            _ => unreachable!(),
        };
        let delivery = s.receive(side, msg, now);
        closed(&s, reason, delivery, cursor);
    }
}

#[test]
fn disagreement_or_invalid_score_stops_without_committing_frame() {
    let now = Instant::now();
    for variant in 0..4 {
        let mut s = session(now, 3);
        handshake(&mut s, now, 3);
        let before = s.cursor();
        let key = pair(&mut s, now);
        let one = report(key, 7, variant >= 2);
        s.receive(Side::One, Message::FrameReport(one), now);
        let delivery = match variant {
            0 => s.receive(Side::Two, Message::FrameReport(report(key, 8, false)), now),
            1 => s.receive(Side::Two, Message::FrameReport(report(key, 7, true)), now),
            2 => s.receive(
                Side::One,
                Message::RoundResult(round(key, 2, 0, Side::One, false)),
                now,
            ),
            _ => {
                s.receive(Side::Two, Message::FrameReport(one), now);
                s.receive(
                    Side::One,
                    Message::RoundResult(round(key, 1, 0, Side::One, false)),
                    now,
                );
                s.receive(
                    Side::Two,
                    Message::RoundResult(round(key, 0, 1, Side::Two, false)),
                    now,
                )
            }
        };
        closed(&s, Code::DigestMismatch, delivery, before);
        assert_eq!(s.score(), [0, 0]);
    }
}

#[test]
fn wrong_phase_or_unilateral_reset_cannot_advance() {
    let now = Instant::now();
    let mut s = session(now, 3);
    handshake(&mut s, now, 3);
    let before = s.cursor();
    let r = request(next(&s), Transition::AdvanceRound, None);
    let delivery = s.receive(Side::One, Message::ResetRequest(r), now);
    closed(&s, Code::ResetNotAuthorized, delivery, before);

    let mut s = session(now, 3);
    handshake(&mut s, now, 3);
    let key = pair(&mut s, now);
    terminal(&mut s, now, round(key, 1, 0, Side::One, false), key);
    s.receive(
        Side::One,
        Message::ResetRequest(request(key, Transition::AdvanceRound, None)),
        now,
    );
    let delivery = s.receive(
        Side::One,
        Message::ResetAck(ResetAck {
            session_id: ID,
            next_generation: 1,
            transition: Transition::AdvanceRound,
        }),
        now,
    );
    closed(&s, Code::ResetNotAuthorized, delivery, key);
    assert_eq!(s.score(), [1, 0]);
}

#[test]
fn rematch_seed_conflict_and_wrong_ack_are_rejected() {
    let now = Instant::now();
    for variant in 0..2 {
        let mut s = session(now, 1);
        handshake(&mut s, now, 1);
        let key = pair(&mut s, now);
        terminal(&mut s, now, round(key, 1, 0, Side::One, true), key);
        let req = request(key, Transition::Rematch, Some(456));
        s.receive(Side::One, Message::ResetRequest(req), now);
        let delivery = if variant == 0 {
            s.receive(
                Side::Two,
                Message::ResetRequest(request(key, Transition::Rematch, Some(457))),
                now,
            )
        } else {
            s.receive(Side::Two, Message::ResetRequest(req), now);
            s.receive(
                Side::One,
                Message::ResetAck(ResetAck {
                    session_id: ID,
                    next_generation: 2,
                    transition: Transition::Rematch,
                }),
                now,
            )
        };
        closed(
            &s,
            if variant == 0 {
                Code::ResetNotAuthorized
            } else {
                Code::IdentityMismatch
            },
            delivery,
            key,
        );
        assert_eq!(s.score(), [1, 0]);
    }
}

#[test]
fn each_active_phase_times_out_without_commit_and_without_duplicate_extension() {
    let now = Instant::now();
    for phase in [
        Phase::Inputs,
        Phase::Reports,
        Phase::ResetRequests,
        Phase::ResetAcks,
    ] {
        let mut s = session(now, 3);
        handshake(&mut s, now, 3);
        match phase {
            Phase::Inputs => {
                let msg = input(next(&s), Side::One, 0);
                s.receive(Side::One, msg, now);
                s.receive(Side::One, msg, now + Duration::from_secs(4));
            }
            Phase::Reports => {
                let key = pair(&mut s, now);
                let msg = Message::FrameReport(report(key, 7, false));
                s.receive(Side::One, msg, now);
                s.receive(Side::One, msg, now + Duration::from_secs(4));
            }
            Phase::ResetRequests | Phase::ResetAcks => {
                let key = pair(&mut s, now);
                terminal(&mut s, now, round(key, 1, 0, Side::One, false), key);
                let req = Message::ResetRequest(request(key, Transition::AdvanceRound, None));
                s.receive(Side::One, req, now);
                if phase == Phase::ResetAcks {
                    s.receive(Side::Two, req, now);
                    let msg = Message::ResetAck(ResetAck {
                        session_id: ID,
                        next_generation: 1,
                        transition: Transition::AdvanceRound,
                    });
                    s.receive(Side::One, msg, now);
                    s.receive(Side::One, msg, now + Duration::from_secs(4));
                } else {
                    s.receive(Side::One, req, now + Duration::from_secs(4));
                }
            }
            _ => unreachable!(),
        }
        assert_eq!(s.phase(), phase);
        let before = s.cursor();
        assert!(s.poll(now + Duration::from_millis(4999)).is_empty());
        let delivery = s.poll(now + Duration::from_secs(5));
        closed(&s, Code::Timeout, delivery, before);
        assert!(s.poll(now + Duration::from_secs(6)).is_empty());
    }
}

#[test]
fn disconnect_is_idempotent_and_cannot_be_resumed() {
    let now = Instant::now();
    let mut s = session(now, 3);
    handshake(&mut s, now, 3);
    let before = s.cursor();
    let key = next(&s);
    s.receive(Side::One, input(key, Side::One, 0), now);
    let delivery = s.receive(Side::Two, Message::Disconnect(Code::PeerDisconnected), now);
    closed(&s, Code::PeerDisconnected, delivery, before);
    assert!(
        s.receive(Side::Two, input(key, Side::Two, 0), now)
            .is_empty()
    );
    assert!(s.abort(Code::MalformedEnvelope).is_empty());
}

#[test]
fn server_only_messages_and_invalid_config_are_rejected() {
    let now = Instant::now();
    assert!(ConnectionSession::new(0, SEED, Arena::Open, 3, now).is_err());
    assert!(ConnectionSession::new(ID, SEED, Arena::Open, 0, now).is_err());
    let mut s = session(now, 3);
    handshake(&mut s, now, 3);
    let cursor = s.cursor();
    let msg = Message::FrameResult(report(next(&s), 7, false));
    let delivery = s.receive(Side::One, msg, now);
    closed(&s, Code::MalformedEnvelope, delivery, cursor);
}

#[test]
fn delayed_previous_generation_input_after_reset_is_rejected() {
    let now = Instant::now();
    let mut s = session(now, 3);
    handshake(&mut s, now, 3);
    let key = pair(&mut s, now);
    terminal(&mut s, now, round(key, 1, 0, Side::One, false), key);
    reset(
        &mut s,
        now,
        request(key, Transition::AdvanceRound, None),
        SEED,
    );
    let before = s.cursor();
    let delivery = s.receive(Side::One, input(key, Side::One, 0), now);
    closed(&s, Code::IdentityMismatch, delivery, before);
}
