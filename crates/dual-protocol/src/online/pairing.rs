//! Bounded transport-independent pairing for the Relay. Authentication and
//! result/reset authorization belong to the connection state machine.

use super::{CanonicalInput, FrameKey, Input, Side, WireError, require_id};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairedFrame {
    pub key: FrameKey,
    /// Canonical side-one / side-two order, independent of arrival order.
    pub inputs: [CanonicalInput; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Submit {
    Waiting,
    Duplicate,
    Ready(PairedFrame),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairError {
    IdentityMismatch,
    InvalidSource,
    FrameOrder { expected: u64, actual: u64 },
    ConflictingDuplicate,
    Terminal,
    NotPaired,
    NotTerminal,
    CounterExhausted,
}

impl std::fmt::Display for PairError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for PairError {}

/// Exactly two pending slots. A pair does not advance the cursor by itself.
/// The caller must confirm the agreed result before committing the pair.
pub struct InputPairer {
    cursor: FrameKey,
    pending: [Option<CanonicalInput>; 2],
    terminal: bool,
}

impl InputPairer {
    pub fn new(session_id: u128) -> Result<Self, WireError> {
        require_id(session_id)?;
        Ok(Self {
            cursor: FrameKey {
                session_id,
                generation: 0,
                frame: 0,
            },
            pending: [None; 2],
            terminal: false,
        })
    }

    /// Drop uncommitted inputs when the owning connection closes.
    pub(super) fn discard_pending(&mut self) {
        self.pending = [None; 2];
    }

    pub const fn cursor(&self) -> FrameKey {
        self.cursor
    }

    pub const fn terminal(&self) -> bool {
        self.terminal
    }

    fn next_key(&self) -> Result<FrameKey, PairError> {
        if self.terminal {
            return Err(PairError::Terminal);
        }
        Ok(FrameKey {
            frame: self
                .cursor
                .frame
                .checked_add(1)
                .ok_or(PairError::CounterExhausted)?,
            ..self.cursor
        })
    }

    fn check_key(expected: FrameKey, actual: FrameKey) -> Result<(), PairError> {
        if expected.session_id != actual.session_id || expected.generation != actual.generation {
            return Err(PairError::IdentityMismatch);
        }
        if expected.frame != actual.frame {
            return Err(PairError::FrameOrder {
                expected: expected.frame,
                actual: actual.frame,
            });
        }
        Ok(())
    }

    pub fn submit(&mut self, assigned: Side, input: Input) -> Result<Submit, PairError> {
        if assigned != input.side {
            return Err(PairError::InvalidSource);
        }
        let key = self.next_key()?;
        Self::check_key(key, input.key)?;
        let slot = &mut self.pending[assigned as usize];
        if let Some(previous) = *slot {
            return if previous == input.intent {
                Ok(Submit::Duplicate)
            } else {
                Err(PairError::ConflictingDuplicate)
            };
        }
        *slot = Some(input.intent);
        if let [Some(one), Some(two)] = self.pending {
            Ok(Submit::Ready(PairedFrame {
                key,
                inputs: [one, two],
            }))
        } else {
            Ok(Submit::Waiting)
        }
    }

    /// Only after the connection layer has validated matching client reports.
    /// This function does not authenticate or compare digests itself.
    pub fn commit(&mut self, key: FrameKey, terminal: bool) -> Result<(), PairError> {
        Self::check_key(self.next_key()?, key)?;
        if self.pending.iter().any(Option::is_none) {
            return Err(PairError::NotPaired);
        }
        self.cursor = key;
        self.pending = [None; 2];
        self.terminal = terminal;
        Ok(())
    }

    /// Apply an already authorized terminal reset, not a request from a peer.
    /// The caller verifies matching requests, ACKs, and round/rematch legality.
    pub fn begin_next_generation(&mut self, at: FrameKey) -> Result<FrameKey, PairError> {
        Self::check_key(self.cursor, at)?;
        if !self.terminal {
            return Err(PairError::NotTerminal);
        }
        let generation = self
            .cursor
            .generation
            .checked_add(1)
            .ok_or(PairError::CounterExhausted)?;
        self.cursor = FrameKey {
            generation,
            frame: 0,
            ..self.cursor
        };
        self.pending = [None; 2];
        self.terminal = false;
        Ok(self.cursor)
    }
}
