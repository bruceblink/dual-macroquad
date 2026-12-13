//! Window-independent online client. A dedicated cancellable worker owns the
//! socket and mutable rule session; the UI uses bounded nonblocking commands
//! and receives only Relay-confirmed snapshots. No local clock advances rules.
mod session;
mod transport;

use std::{io, net::SocketAddr, thread};

use dual_protocol::online::{Arena, DisconnectCode, FrameKey, Side};
use dual_sim::{FrameSnapshot, PlayerInput};
use tokio::sync::{mpsc, oneshot};

use session::run;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientPhase {
    Connecting,
    ReadyForFrame,
    WaitingFrame,
    Terminal,
    WaitingReset,
    Closing,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseReason {
    Cancelled,
    Remote(DisconnectCode),
    Protocol(DisconnectCode),
    Transport(io::ErrorKind),
    Timeout,
    UiBackpressure,
    WorkerLost,
}

impl std::fmt::Display for CloseReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for CloseReason {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandError {
    WrongPhase,
    InvalidInput,
    Busy,
    Closed,
}

/// Immutable confirmed view. Events inside snapshot belong to this frame
/// only; consume them on Event::Frame, not on repeated rendering of the view.
#[derive(Clone, Debug, PartialEq)]
pub struct ConfirmedView {
    pub key: FrameKey,
    pub assigned_side: Side,
    pub arena: Arena,
    pub state_digest: u64,
    pub snapshot: FrameSnapshot,
    pub tactical_openings: [bool; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Ready(ConfirmedView),
    Frame(ConfirmedView),
    Reset(ConfirmedView),
    Closed(CloseReason),
}

#[derive(Clone, Copy, Debug)]
enum Command {
    Frame(PlayerInput),
    Reset,
}

/// One worker, one socket, one outstanding command and one confirmed view
/// slot. The window thread never joins a running worker or blocks on I/O.
pub struct OnlineWorker {
    phase: ClientPhase,
    commands: mpsc::Sender<Command>,
    events: mpsc::Receiver<Event>,
    closed: oneshot::Receiver<CloseReason>,
    cancel: Option<oneshot::Sender<()>>,
    pending_close: Option<CloseReason>,
    thread: thread::JoinHandle<()>,
}

impl OnlineWorker {
    /// The V1 Relay prototype is loopback-only; reject other destinations
    /// before creating a thread. The nonce is opaque, not a credential.
    pub fn connect(addr: SocketAddr, nonce: u64) -> io::Result<Self> {
        if !addr.ip().is_loopback() || addr.port() == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "V1 client requires a nonzero loopback endpoint",
            ));
        }
        let (commands, command_rx) = mpsc::channel(1);
        let (event_tx, events) = mpsc::channel(1);
        let (close_tx, closed) = oneshot::channel();
        let (cancel, cancel_rx) = oneshot::channel();
        let thread = thread::Builder::new()
            .name("dual-online".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                let reason = match runtime {
                    Ok(runtime) => runtime.block_on(async {
                        tokio::select! {
                            biased;
                            _ = cancel_rx => CloseReason::Cancelled,
                            result = run(addr, nonce, command_rx, event_tx) => result,
                        }
                    }),
                    Err(error) => CloseReason::Transport(error.kind()),
                };
                let _ = close_tx.send(reason);
            })?;
        Ok(Self {
            phase: ClientPhase::Connecting,
            commands,
            events,
            closed,
            cancel: Some(cancel),
            pending_close: None,
            thread,
        })
    }

    pub const fn phase(&self) -> ClientPhase {
        self.phase
    }

    pub fn is_finished(&self) -> bool {
        self.thread.is_finished()
    }

    /// Submit one sampled local intent for the exact next rule frame.
    /// A second command is rejected until the confirmation event is consumed.
    pub fn try_submit(&mut self, input: PlayerInput) -> Result<(), CommandError> {
        if self.phase != ClientPhase::ReadyForFrame {
            return Err(CommandError::WrongPhase);
        }
        if input.intercept_aim || input.aim_angle.is_some_and(|angle| !angle.is_finite()) {
            return Err(CommandError::InvalidInput);
        }
        self.enqueue(Command::Frame(input))?;
        self.phase = ClientPhase::WaitingFrame;
        Ok(())
    }

    /// Request the only legal terminal transition. Both peers must do so.
    /// The deterministic rematch seed policy is agreed by this V1 adapter.
    pub fn try_reset(&mut self) -> Result<(), CommandError> {
        if self.phase != ClientPhase::Terminal {
            return Err(CommandError::WrongPhase);
        }
        self.enqueue(Command::Reset)?;
        self.phase = ClientPhase::WaitingReset;
        Ok(())
    }

    fn enqueue(&self, command: Command) -> Result<(), CommandError> {
        self.commands
            .try_send(command)
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => CommandError::Busy,
                mpsc::error::TrySendError::Closed(_) => CommandError::Closed,
            })
    }

    /// Poll exactly one event without waiting. A terminal reason uses a
    /// separate one-shot slot and cannot be lost behind a full view queue.
    pub fn try_event(&mut self) -> Option<Event> {
        if self.phase == ClientPhase::Closed {
            return None;
        }
        if let Some(event) = self.take_view_event() {
            return Some(event);
        }
        let reason = match self.pending_close.take() {
            Some(reason) => reason,
            None => match self.closed.try_recv() {
                Ok(reason) => reason,
                Err(oneshot::error::TryRecvError::Empty) => return None,
                Err(oneshot::error::TryRecvError::Closed) => CloseReason::WorkerLost,
            },
        };
        // A view can arrive between the first empty poll and the close
        // notification. The worker publishes its final view before closing;
        // recheck once after observing closure to preserve that ordering.
        if let Some(event) = self.take_view_event() {
            self.pending_close = Some(reason);
            return Some(event);
        }
        self.phase = ClientPhase::Closed;
        self.cancel = None;
        Some(Event::Closed(reason))
    }

    fn take_view_event(&mut self) -> Option<Event> {
        let event = self.events.try_recv().ok()?;
        if self.phase == ClientPhase::Closing {
            return None;
        }
        self.phase = match &event {
            Event::Ready(_) | Event::Reset(_) => ClientPhase::ReadyForFrame,
            Event::Frame(view) if view.snapshot.round_result.is_some() => ClientPhase::Terminal,
            Event::Frame(_) => ClientPhase::ReadyForFrame,
            Event::Closed(_) => ClientPhase::Closed,
        };
        Some(event)
    }

    /// Nonblocking, idempotent cancellation. The worker drops the owned
    /// socket even during connect, partial read, write or reset negotiation.
    pub fn stop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            self.phase = ClientPhase::Closing;
            let _ = cancel.send(());
        }
    }
}

impl Drop for OnlineWorker {
    fn drop(&mut self) {
        self.stop();
    }
}
