//! Version 1 online wire codec. Historical Java messages are separate.
//! This module performs stateless validation, not connection authorization.

pub mod connection;
pub mod pairing;

pub const PROTOCOL_VERSION: u16 = 1;
pub const RULES_VERSION: u16 = 1;
pub const MAX_PAYLOAD: usize = 1024;
pub const HEADER_LEN: usize = 3;
pub const FIXED_RATE: u16 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Side {
    One = 0,
    Two = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Arena {
    Open = 0,
    CentralCover = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DeadlinePolicy {
    FiveSeconds = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Transition {
    RestartActiveRound = 1,
    AdvanceRound = 2,
    Rematch = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DisconnectCode {
    MalformedEnvelope = 1,
    UnsupportedVersion = 2,
    IdentityMismatch = 3,
    InvalidSide = 4,
    FrameOrder = 5,
    ConflictingDuplicate = 6,
    ResetNotAuthorized = 7,
    Timeout = 8,
    PeerDisconnected = 9,
    DigestMismatch = 10,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireError {
    Incomplete,
    TrailingBytes,
    OversizedPayload { actual: usize },
    UnknownType(u8),
    InvalidLength { kind: u8, actual: usize },
    InvalidField(&'static str),
    UnsupportedVersion,
}

impl std::fmt::Display for WireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for WireError {}

macro_rules! byte_enum {
    ($ty:ident, $field:literal, {$($n:literal => $variant:ident),+ $(,)?}) => {
        impl TryFrom<u8> for $ty {
            type Error = WireError;

            fn try_from(value: u8) -> Result<Self, WireError> {
                match value {
                    $($n => Ok(Self::$variant),)+
                    _ => Err(WireError::InvalidField($field)),
                }
            }
        }
    };
}

byte_enum!(Side, "side", {0 => One, 1 => Two});
byte_enum!(Arena, "arena", {0 => Open, 1 => CentralCover});
byte_enum!(DeadlinePolicy, "deadline_policy", {1 => FiveSeconds});
byte_enum!(Transition, "transition", {1 => RestartActiveRound, 2 => AdvanceRound, 3 => Rematch});
byte_enum!(DisconnectCode, "disconnect_code", {
    1 => MalformedEnvelope, 2 => UnsupportedVersion, 3 => IdentityMismatch,
    4 => InvalidSide, 5 => FrameOrder, 6 => ConflictingDuplicate,
    7 => ResetNotAuthorized, 8 => Timeout, 9 => PeerDisconnected, 10 => DigestMismatch
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hello {
    pub protocol_version: u16,
    pub client_nonce: u64,
    pub rules_version: u16,
}

impl Hello {
    /// Unsupported versions remain decodable so the peer can report error 2.
    pub fn negotiate(self) -> Result<(), WireError> {
        if self.protocol_version == PROTOCOL_VERSION && self.rules_version == RULES_VERSION {
            Ok(())
        } else {
            Err(WireError::UnsupportedVersion)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionReady {
    pub session_id: u128,
    pub generation: u64,
    pub seed: u64,
    pub arena: Arena,
    pub rounds_to_win: u8,
    pub fixed_rate: u16,
    pub deadline_policy: DeadlinePolicy,
    /// Per-recipient assignment; both clients otherwise receive the same fields.
    pub assigned_side: Side,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameKey {
    pub session_id: u128,
    pub generation: u64,
    pub frame: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CanonicalInput {
    buttons: u8,
    pub aim: u16,
}

impl CanonicalInput {
    pub fn new(buttons: u8, aim: u16) -> Result<Self, WireError> {
        if buttons & !0x3f != 0 {
            return Err(WireError::InvalidField("buttons"));
        }
        Ok(Self { buttons, aim })
    }

    pub const fn buttons(self) -> u8 {
        self.buttons
    }

    /// Canonical aim is always present, including the valid zero angle.
    /// The historical flag and AI intercept intent cannot enter this value.
    pub fn to_rule_input(self) -> crate::InputFrame {
        crate::InputFrame::new(
            self.buttons & 1 != 0,
            self.buttons & 2 != 0,
            self.buttons & 4 != 0,
            self.buttons & 8 != 0,
            self.buttons & 16 != 0,
            self.buttons & 32 != 0,
            Some(crate::dequantize_aim_angle(self.aim)),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Input {
    pub key: FrameKey,
    pub side: Side,
    pub intent: CanonicalInput,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameReport {
    pub key: FrameKey,
    pub state_digest: u64,
    pub terminal: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoundResult {
    pub session_id: u128,
    pub generation: u64,
    pub round: u8,
    pub winner: Side,
    pub score_one: u8,
    pub score_two: u8,
    pub match_complete: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResetRequest {
    pub key: FrameKey,
    pub transition: Transition,
    pub seed: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResetAck {
    pub session_id: u128,
    pub next_generation: u64,
    pub transition: Transition,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResetCommit {
    pub session_id: u128,
    pub next_generation: u64,
    pub transition: Transition,
    pub seed: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Message {
    Hello(Hello),
    SessionReady(SessionReady),
    ReadyAck { session_id: u128, generation: u64 },
    Disconnect(DisconnectCode),
    Input(Input),
    FrameResult(FrameReport),
    RoundResult(RoundResult),
    ResetRequest(ResetRequest),
    ResetAck(ResetAck),
    ResetCommit(ResetCommit),
    FrameReport(FrameReport),
}

impl Message {
    pub const fn kind(self) -> u8 {
        match self {
            Self::Hello(_) => 0x10,
            Self::SessionReady(_) => 0x11,
            Self::ReadyAck { .. } => 0x12,
            Self::Disconnect(_) => 0x13,
            Self::Input(_) => 0x20,
            Self::FrameResult(_) => 0x21,
            Self::RoundResult(_) => 0x22,
            Self::ResetRequest(_) => 0x23,
            Self::ResetAck(_) => 0x24,
            Self::ResetCommit(_) => 0x25,
            Self::FrameReport(_) => 0x26,
        }
    }

    fn validate(self) -> Result<(), WireError> {
        match self {
            Self::Hello(_) | Self::Disconnect(_) => Ok(()),
            Self::SessionReady(v) => {
                require_id(v.session_id)?;
                require(v.generation == 0, "initial_generation")?;
                require((1..=128).contains(&v.rounds_to_win), "rounds_to_win")?;
                require(v.fixed_rate == FIXED_RATE, "fixed_rate")
            }
            Self::ReadyAck {
                session_id,
                generation,
            } => {
                require_id(session_id)?;
                require(generation == 0, "initial_generation")
            }
            Self::Input(v) => validate_key(v.key),
            Self::FrameReport(v) | Self::FrameResult(v) => validate_key(v.key),
            Self::RoundResult(v) => {
                require_id(v.session_id)?;
                require(v.score_one <= 128 && v.score_two <= 128, "score")?;
                require(
                    v.round != 0
                        && u16::from(v.round) == u16::from(v.score_one) + u16::from(v.score_two),
                    "round_score",
                )?;
                require(
                    match v.winner {
                        Side::One => v.score_one > 0,
                        Side::Two => v.score_two > 0,
                    },
                    "winner_score",
                )
            }
            Self::ResetRequest(v) => {
                validate_key(v.key)?;
                require(
                    (v.transition == Transition::Rematch) == v.seed.is_some(),
                    "reset_seed",
                )
            }
            Self::ResetAck(v) => {
                require_id(v.session_id)?;
                require(v.next_generation != 0, "next_generation")
            }
            Self::ResetCommit(v) => {
                require_id(v.session_id)?;
                require(v.next_generation != 0, "next_generation")
            }
        }
    }
}

fn require(condition: bool, field: &'static str) -> Result<(), WireError> {
    if condition {
        Ok(())
    } else {
        Err(WireError::InvalidField(field))
    }
}

fn require_id(id: u128) -> Result<(), WireError> {
    require(id != 0, "session_id")
}

fn validate_key(key: FrameKey) -> Result<(), WireError> {
    require_id(key.session_id)?;
    require(key.frame != 0, "frame")
}

fn put_key(out: &mut Vec<u8>, key: FrameKey) {
    out.extend_from_slice(&key.session_id.to_be_bytes());
    out.extend_from_slice(&key.generation.to_be_bytes());
    out.extend_from_slice(&key.frame.to_be_bytes());
}

/// Encodes a validated message including its three-byte envelope.
pub fn encode(message: Message) -> Result<Vec<u8>, WireError> {
    message.validate()?;
    let mut out = vec![message.kind(), 0, 0];
    match message {
        Message::Hello(v) => {
            out.extend_from_slice(&v.protocol_version.to_be_bytes());
            out.extend_from_slice(&v.client_nonce.to_be_bytes());
            out.extend_from_slice(&v.rules_version.to_be_bytes());
        }
        Message::SessionReady(v) => {
            out.extend_from_slice(&v.session_id.to_be_bytes());
            out.extend_from_slice(&v.generation.to_be_bytes());
            out.extend_from_slice(&v.seed.to_be_bytes());
            out.extend_from_slice(&[v.arena as u8, v.rounds_to_win]);
            out.extend_from_slice(&v.fixed_rate.to_be_bytes());
            out.extend_from_slice(&[v.deadline_policy as u8, v.assigned_side as u8]);
        }
        Message::ReadyAck {
            session_id,
            generation,
        } => {
            out.extend_from_slice(&session_id.to_be_bytes());
            out.extend_from_slice(&generation.to_be_bytes());
        }
        Message::Disconnect(v) => out.push(v as u8),
        Message::Input(v) => {
            put_key(&mut out, v.key);
            out.extend_from_slice(&[v.side as u8, v.intent.buttons()]);
            out.extend_from_slice(&v.intent.aim.to_be_bytes());
        }
        Message::FrameResult(v) | Message::FrameReport(v) => {
            put_key(&mut out, v.key);
            out.extend_from_slice(&v.state_digest.to_be_bytes());
            out.push(u8::from(v.terminal));
        }
        Message::RoundResult(v) => {
            out.extend_from_slice(&v.session_id.to_be_bytes());
            out.extend_from_slice(&v.generation.to_be_bytes());
            out.extend_from_slice(&[
                v.round,
                v.winner as u8,
                v.score_one,
                v.score_two,
                u8::from(v.match_complete),
            ]);
        }
        Message::ResetRequest(v) => {
            put_key(&mut out, v.key);
            out.push(v.transition as u8);
            if let Some(seed) = v.seed {
                out.extend_from_slice(&seed.to_be_bytes());
            }
        }
        Message::ResetAck(v) => {
            out.extend_from_slice(&v.session_id.to_be_bytes());
            out.extend_from_slice(&v.next_generation.to_be_bytes());
            out.push(v.transition as u8);
        }
        Message::ResetCommit(v) => {
            out.extend_from_slice(&v.session_id.to_be_bytes());
            out.extend_from_slice(&v.next_generation.to_be_bytes());
            out.push(v.transition as u8);
            out.extend_from_slice(&v.seed.to_be_bytes());
        }
    }
    let payload_len = (out.len() - HEADER_LEN) as u16;
    out[1..3].copy_from_slice(&payload_len.to_be_bytes());
    Ok(out)
}

fn validate_length(kind: u8, len: usize) -> Result<(), WireError> {
    if len > MAX_PAYLOAD {
        return Err(WireError::OversizedPayload { actual: len });
    }
    let valid = match kind {
        0x10 => len == 12,
        0x11 => len == 38,
        0x12 => len == 24,
        0x13 => len == 1,
        0x20 => len == 36,
        0x21 | 0x26 => len == 41,
        0x22 => len == 29,
        0x23 => len == 33 || len == 41,
        0x24 => len == 25,
        0x25 => len == 33,
        _ => return Err(WireError::UnknownType(kind)),
    };
    if valid {
        Ok(())
    } else {
        Err(WireError::InvalidLength { kind, actual: len })
    }
}

/// Inspects a complete header, rejecting invalid types or lengths before
/// a transport allocates or waits for an attacker-controlled payload.
pub fn envelope_len(header: [u8; HEADER_LEN]) -> Result<usize, WireError> {
    let len = usize::from(u16::from_be_bytes([header[1], header[2]]));
    validate_length(header[0], len)?;
    Ok(HEADER_LEN + len)
}

/// Decode one envelope from a stream prefix, without consuming partial data.
/// Invalid headers fail immediately, even if the advertised body has not arrived.
pub fn decode_prefix(bytes: &[u8]) -> Result<Option<(Message, usize)>, WireError> {
    let Some(header) = bytes.get(..HEADER_LEN) else {
        return Ok(None);
    };
    let total = envelope_len(header.try_into().map_err(|_| WireError::Incomplete)?)?;
    let Some(payload) = bytes.get(HEADER_LEN..total) else {
        return Ok(None);
    };
    let message = decode_payload(header[0], payload)?;
    message.validate()?;
    Ok(Some((message, total)))
}

/// Decode exactly one envelope. Reject truncation and concatenated/trailing data.
pub fn decode(bytes: &[u8]) -> Result<Message, WireError> {
    match decode_prefix(bytes)? {
        Some((message, used)) if used == bytes.len() => Ok(message),
        Some(_) => Err(WireError::TrailingBytes),
        None => Err(WireError::Incomplete),
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn array<const N: usize>(&mut self) -> Result<[u8; N], WireError> {
        let (head, tail) = self.0.split_at_checked(N).ok_or(WireError::Incomplete)?;
        self.0 = tail;
        head.try_into().map_err(|_| WireError::Incomplete)
    }

    fn u8(&mut self) -> Result<u8, WireError> {
        Ok(self.array::<1>()?[0])
    }
    fn u16(&mut self) -> Result<u16, WireError> {
        Ok(u16::from_be_bytes(self.array()?))
    }
    fn u64(&mut self) -> Result<u64, WireError> {
        Ok(u64::from_be_bytes(self.array()?))
    }
    fn u128(&mut self) -> Result<u128, WireError> {
        Ok(u128::from_be_bytes(self.array()?))
    }
    fn boolean(&mut self) -> Result<bool, WireError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(WireError::InvalidField("boolean")),
        }
    }
    fn key(&mut self) -> Result<FrameKey, WireError> {
        Ok(FrameKey {
            session_id: self.u128()?,
            generation: self.u64()?,
            frame: self.u64()?,
        })
    }
}

fn decode_payload(kind: u8, payload: &[u8]) -> Result<Message, WireError> {
    let mut r = Reader(payload);
    let message = match kind {
        0x10 => Message::Hello(Hello {
            protocol_version: r.u16()?,
            client_nonce: r.u64()?,
            rules_version: r.u16()?,
        }),
        0x11 => Message::SessionReady(SessionReady {
            session_id: r.u128()?,
            generation: r.u64()?,
            seed: r.u64()?,
            arena: r.u8()?.try_into()?,
            rounds_to_win: r.u8()?,
            fixed_rate: r.u16()?,
            deadline_policy: r.u8()?.try_into()?,
            assigned_side: r.u8()?.try_into()?,
        }),
        0x12 => Message::ReadyAck {
            session_id: r.u128()?,
            generation: r.u64()?,
        },
        0x13 => Message::Disconnect(r.u8()?.try_into()?),
        0x20 => Message::Input(Input {
            key: r.key()?,
            side: r.u8()?.try_into()?,
            intent: CanonicalInput::new(r.u8()?, r.u16()?)?,
        }),
        0x21 | 0x26 => {
            let v = FrameReport {
                key: r.key()?,
                state_digest: r.u64()?,
                terminal: r.boolean()?,
            };
            if kind == 0x21 {
                Message::FrameResult(v)
            } else {
                Message::FrameReport(v)
            }
        }
        0x22 => Message::RoundResult(RoundResult {
            session_id: r.u128()?,
            generation: r.u64()?,
            round: r.u8()?,
            winner: r.u8()?.try_into()?,
            score_one: r.u8()?,
            score_two: r.u8()?,
            match_complete: r.boolean()?,
        }),
        0x23 => {
            let key = r.key()?;
            let transition = r.u8()?.try_into()?;
            let seed = if r.0.is_empty() { None } else { Some(r.u64()?) };
            Message::ResetRequest(ResetRequest {
                key,
                transition,
                seed,
            })
        }
        0x24 => Message::ResetAck(ResetAck {
            session_id: r.u128()?,
            next_generation: r.u64()?,
            transition: r.u8()?.try_into()?,
        }),
        0x25 => Message::ResetCommit(ResetCommit {
            session_id: r.u128()?,
            next_generation: r.u64()?,
            transition: r.u8()?.try_into()?,
            seed: r.u64()?,
        }),
        _ => return Err(WireError::UnknownType(kind)),
    };
    if !r.0.is_empty() {
        return Err(WireError::TrailingBytes);
    }
    Ok(message)
}
