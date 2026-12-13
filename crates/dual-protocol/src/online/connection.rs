//! Transport-independent Relay state machine. The transport owns exactly two
//! authenticated-by-connection side assignments and supplies monotonic time.
//! This coordinator compares reports; it never simulates gameplay.
use std::time::{Duration, Instant};

use super::pairing::{InputPairer, PairError, Submit};
use super::{
    Arena, DeadlinePolicy, DisconnectCode, FIXED_RATE, FrameKey, FrameReport, Hello, Input,
    Message, ResetAck, ResetCommit, ResetRequest, RoundResult, SessionReady, Side, Transition,
    WireError,
};

const DEADLINE: Duration = Duration::from_secs(5);
type Code = DisconnectCode;

/// An ordered delivery instruction. Both means enqueue the same message to
/// both connections; transport failure must terminate the whole session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    To(Side, Message),
    Both(Message),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Hello,
    Ready,
    Inputs,
    Reports,
    Terminal,
    ResetRequests,
    ResetAcks,
    Closed,
}

pub struct ConnectionSession {
    phase: Phase,
    phase_started: Instant,
    pairer: InputPairer,
    arena: Arena,
    seed: u64,
    rounds_to_win: u8,
    hello: [Option<Hello>; 2],
    ready: [bool; 2],
    reports: [Option<FrameReport>; 2],
    round_reports: [Option<RoundResult>; 2],
    score: [u8; 2],
    last_round: Option<RoundResult>,
    requests: [Option<ResetRequest>; 2],
    acks: [bool; 2],
    closed_reason: Option<Code>,
}

impl ConnectionSession {
    pub fn new(
        session_id: u128,
        seed: u64,
        arena: Arena,
        rounds_to_win: u8,
        now: Instant,
    ) -> Result<Self, WireError> {
        Message::SessionReady(SessionReady {
            session_id,
            generation: 0,
            seed,
            arena,
            rounds_to_win,
            fixed_rate: FIXED_RATE,
            deadline_policy: DeadlinePolicy::FiveSeconds,
            assigned_side: Side::One,
        })
        .validate()?;
        Ok(Self {
            phase: Phase::Hello,
            phase_started: now,
            pairer: InputPairer::new(session_id)?,
            arena,
            seed,
            rounds_to_win,
            hello: [None; 2],
            ready: [false; 2],
            reports: [None; 2],
            round_reports: [None; 2],
            score: [0; 2],
            last_round: None,
            requests: [None; 2],
            acks: [false; 2],
            closed_reason: None,
        })
    }

    pub const fn phase(&self) -> Phase {
        self.phase
    }
    pub const fn cursor(&self) -> FrameKey {
        self.pairer.cursor()
    }
    pub const fn score(&self) -> [u8; 2] {
        self.score
    }
    pub const fn closed_reason(&self) -> Option<Code> {
        self.closed_reason
    }

    /// Idle terminal UI has no reset timer until the first request arrives.
    /// Hello and Ready share one deadline; duplicates never extend deadlines.
    pub fn deadline(&self) -> Option<Instant> {
        match self.phase {
            Phase::Closed | Phase::Terminal => None,
            _ => self.phase_started.checked_add(DEADLINE),
        }
    }

    pub fn poll(&mut self, now: Instant) -> Vec<Delivery> {
        if !matches!(self.phase, Phase::Closed | Phase::Terminal)
            && now.saturating_duration_since(self.phase_started) >= DEADLINE
        {
            self.abort(Code::Timeout)
        } else {
            Vec::new()
        }
    }

    /// For EOF, socket/write failure or a decoder error at the transport boundary.
    /// Idempotent: only the first terminal notification is emitted.
    pub fn abort(&mut self, reason: Code) -> Vec<Delivery> {
        if self.phase == Phase::Closed {
            return Vec::new();
        }
        self.phase = Phase::Closed;
        self.closed_reason = Some(reason);
        self.pairer.discard_pending();
        self.hello = [None; 2];
        self.ready = [false; 2];
        self.reports = [None; 2];
        self.round_reports = [None; 2];
        self.requests = [None; 2];
        self.acks = [false; 2];
        vec![Delivery::Both(Message::Disconnect(reason))]
    }

    /// Caller supplies the connection's assigned side, not the message's side.
    /// All protocol violations close the session without committing a new cursor.
    pub fn receive(&mut self, side: Side, message: Message, now: Instant) -> Vec<Delivery> {
        let timed_out = self.poll(now);
        if self.phase == Phase::Closed {
            return timed_out;
        }
        if message.validate().is_err() {
            return self.abort(Code::MalformedEnvelope);
        }
        if let Message::Disconnect(_) = message {
            return self.abort(Code::PeerDisconnected);
        }
        match self.process(side, message, now) {
            Ok(deliveries) => deliveries,
            Err(reason) => self.abort(reason),
        }
    }

    fn enter(&mut self, phase: Phase, now: Instant) {
        self.phase = phase;
        self.phase_started = now;
    }

    fn process(
        &mut self,
        side: Side,
        message: Message,
        now: Instant,
    ) -> Result<Vec<Delivery>, Code> {
        let i = side as usize;
        match (self.phase, message) {
            (Phase::Hello, Message::Hello(hello)) => {
                hello.negotiate().map_err(|_| Code::UnsupportedVersion)?;
                store(&mut self.hello[i], hello)?;
                if self.hello.iter().any(Option::is_none) {
                    return Ok(Vec::new());
                }
                // Keep the original handshake start time.
                self.phase = Phase::Ready;
                Ok([Side::One, Side::Two]
                    .into_iter()
                    .map(|assigned_side| {
                        Delivery::To(
                            assigned_side,
                            Message::SessionReady(SessionReady {
                                session_id: self.cursor().session_id,
                                generation: 0,
                                seed: self.seed,
                                arena: self.arena,
                                rounds_to_win: self.rounds_to_win,
                                fixed_rate: FIXED_RATE,
                                deadline_policy: DeadlinePolicy::FiveSeconds,
                                assigned_side,
                            }),
                        )
                    })
                    .collect())
            }
            (
                Phase::Ready,
                Message::ReadyAck {
                    session_id,
                    generation,
                },
            ) => {
                self.check_identity(session_id, generation, 0)?;
                self.ready[i] = true;
                if !self.ready.iter().all(|v| *v) {
                    return Ok(Vec::new());
                }
                self.enter(Phase::Inputs, now);
                // Explicit barrier: both peers wait for this confirmation.
                Ok(vec![Delivery::Both(Message::ReadyAck {
                    session_id,
                    generation,
                })])
            }
            (Phase::Inputs | Phase::Reports, Message::Input(input)) => {
                match self.pairer.submit(side, input).map_err(pair_code)? {
                    Submit::Waiting | Submit::Duplicate => Ok(Vec::new()),
                    Submit::Ready(pair) => {
                        self.enter(Phase::Reports, now);
                        Ok([Side::One, Side::Two]
                            .into_iter()
                            .map(|source| {
                                Delivery::Both(Message::Input(Input {
                                    key: pair.key,
                                    side: source,
                                    intent: pair.inputs[source as usize],
                                }))
                            })
                            .collect())
                    }
                }
            }
            (Phase::Reports, Message::FrameReport(report)) => {
                self.check_next(report.key)?;
                store(&mut self.reports[i], report)?;
                self.maybe_commit(now)
            }
            (Phase::Reports, Message::RoundResult(result)) => {
                self.check_identity(
                    result.session_id,
                    result.generation,
                    self.cursor().generation,
                )?;
                if !self.reports[i].is_some_and(|report| report.terminal) {
                    return Err(Code::DigestMismatch);
                }
                self.validate_round(result)?;
                store(&mut self.round_reports[i], result)?;
                self.maybe_commit(now)
            }
            (Phase::Terminal | Phase::ResetRequests, Message::ResetRequest(request)) => {
                self.validate_request(request)?;
                store(&mut self.requests[i], request)?;
                if self.phase == Phase::Terminal {
                    self.enter(Phase::ResetRequests, now);
                }
                let [Some(one), Some(two)] = self.requests else {
                    return Ok(Vec::new());
                };
                if one != two {
                    return Err(Code::ResetNotAuthorized);
                }
                self.enter(Phase::ResetAcks, now);
                Ok(vec![Delivery::Both(Message::ResetRequest(one))])
            }
            (Phase::ResetAcks, Message::ResetRequest(request)) => {
                // Identical retries while waiting for ACK do not resend proposal.
                self.validate_request(request)?;
                if self.requests[i] != Some(request) {
                    return Err(Code::ConflictingDuplicate);
                }
                Ok(Vec::new())
            }
            (Phase::ResetAcks, Message::ResetAck(ack)) => self.accept_reset_ack(i, ack, now),
            (_, Message::Input(_)) => Err(Code::FrameOrder),
            (_, Message::ResetRequest(_) | Message::ResetAck(_)) => Err(Code::ResetNotAuthorized),
            // Reject out-of-phase and server-only messages from clients.
            _ => Err(Code::MalformedEnvelope),
        }
    }

    fn check_identity(
        &self,
        id: u128,
        generation: u64,
        expected_generation: u64,
    ) -> Result<(), Code> {
        if id != self.cursor().session_id || generation != expected_generation {
            return Err(Code::IdentityMismatch);
        }
        Ok(())
    }

    fn check_next(&self, key: FrameKey) -> Result<(), Code> {
        let cursor = self.cursor();
        self.check_identity(key.session_id, key.generation, cursor.generation)?;
        if Some(key.frame) != cursor.frame.checked_add(1) {
            return Err(Code::FrameOrder);
        }
        Ok(())
    }

    fn validate_round(&self, result: RoundResult) -> Result<(), Code> {
        let mut expected = self.score;
        let winner = result.winner as usize;
        expected[winner] = expected[winner]
            .checked_add(1)
            .ok_or(Code::DigestMismatch)?;
        if expected.iter().any(|score| *score > self.rounds_to_win)
            || expected != [result.score_one, result.score_two]
            || result.match_complete != (expected[winner] == self.rounds_to_win)
            || u16::from(result.round) != u16::from(expected[0]) + u16::from(expected[1])
        {
            return Err(Code::DigestMismatch);
        }
        Ok(())
    }

    fn maybe_commit(&mut self, now: Instant) -> Result<Vec<Delivery>, Code> {
        let [Some(one), Some(two)] = self.reports else {
            return Ok(Vec::new());
        };
        if one != two {
            return Err(Code::DigestMismatch);
        }
        let round = if one.terminal {
            let [Some(a), Some(b)] = self.round_reports else {
                return Ok(Vec::new());
            };
            if a != b {
                return Err(Code::DigestMismatch);
            }
            Some(a)
        } else {
            None
        };
        self.pairer
            .commit(one.key, one.terminal)
            .map_err(pair_code)?;
        self.reports = [None; 2];
        self.round_reports = [None; 2];
        let mut deliveries = vec![Delivery::Both(Message::FrameResult(one))];
        if let Some(result) = round {
            self.score = [result.score_one, result.score_two];
            self.last_round = Some(result);
            self.enter(Phase::Terminal, now);
            deliveries.push(Delivery::Both(Message::RoundResult(result)));
        } else {
            self.enter(Phase::Inputs, now);
        }
        Ok(deliveries)
    }

    fn validate_request(&self, request: ResetRequest) -> Result<(), Code> {
        let cursor = self.cursor();
        self.check_identity(
            request.key.session_id,
            request.key.generation,
            cursor.generation,
        )?;
        if request.key.frame != cursor.frame {
            return Err(Code::FrameOrder);
        }
        let Some(round) = self.last_round else {
            return Err(Code::ResetNotAuthorized);
        };
        match (round.match_complete, request.transition, request.seed) {
            (false, Transition::AdvanceRound, None) | (true, Transition::Rematch, Some(_)) => {}
            _ => return Err(Code::ResetNotAuthorized),
        }
        cursor
            .generation
            .checked_add(1)
            .ok_or(Code::ResetNotAuthorized)?;
        Ok(())
    }

    fn accept_reset_ack(
        &mut self,
        index: usize,
        ack: ResetAck,
        now: Instant,
    ) -> Result<Vec<Delivery>, Code> {
        let request = self.requests[0].ok_or(Code::ResetNotAuthorized)?;
        let next = self
            .cursor()
            .generation
            .checked_add(1)
            .ok_or(Code::ResetNotAuthorized)?;
        self.check_identity(ack.session_id, ack.next_generation, next)?;
        if ack.transition != request.transition {
            return Err(Code::ResetNotAuthorized);
        }
        self.acks[index] = true;
        if !self.acks.iter().all(|v| *v) {
            return Ok(Vec::new());
        }
        let cursor = self
            .pairer
            .begin_next_generation(request.key)
            .map_err(pair_code)?;
        if let Some(seed) = request.seed {
            self.seed = seed;
            self.score = [0; 2];
        }
        self.last_round = None;
        self.requests = [None; 2];
        self.acks = [false; 2];
        self.enter(Phase::Inputs, now);
        Ok(vec![Delivery::Both(Message::ResetCommit(ResetCommit {
            session_id: cursor.session_id,
            next_generation: cursor.generation,
            transition: request.transition,
            seed: self.seed,
        }))])
    }
}

fn store<T: Copy + Eq>(slot: &mut Option<T>, value: T) -> Result<(), Code> {
    match slot {
        Some(previous) if *previous != value => Err(Code::ConflictingDuplicate),
        Some(_) => Ok(()),
        None => {
            *slot = Some(value);
            Ok(())
        }
    }
}

fn pair_code(error: PairError) -> Code {
    match error {
        PairError::IdentityMismatch => Code::IdentityMismatch,
        PairError::InvalidSource => Code::InvalidSide,
        PairError::ConflictingDuplicate => Code::ConflictingDuplicate,
        PairError::FrameOrder { .. } | PairError::Terminal | PairError::CounterExhausted => {
            Code::FrameOrder
        }
        PairError::NotPaired => Code::DigestMismatch,
        PairError::NotTerminal => Code::ResetNotAuthorized,
    }
}
