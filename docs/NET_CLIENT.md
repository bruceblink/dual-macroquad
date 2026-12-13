# M4-4A V1 online client worker

## Scope

dual-net-client is a window-independent V1 client library. It owns a real
loopback TCP connection and an independent dual-session rule instance.
It has no Macroquad, renderer, audio, AI, or UI wall-clock dependency.
M4-4B integrates this library into the Macroquad window using OnlineRuntime.
The game is still a local loopback prototype, not a public network client.

## Nonblocking window interface

OnlineWorker::connect accepts a nonzero loopback SocketAddr and opaque u64
nonce. A dedicated thread runs a current-thread Tokio runtime. The window
thread does not await network I/O or join a running worker.

The handle exposes phase(), try_submit(PlayerInput), try_reset(),
try_event(), stop(), and is_finished(). Each command and confirmed-view
queue has capacity one. A second command is rejected until the corresponding
event is consumed. The terminal CloseReason uses a separate one-shot slot;
an already published view is delivered before the close event, except when
the caller explicitly stops and discards pending views.

State transitions:

- Connecting -> ReadyForFrame: only after the complete HELLO, SESSION_READY
  and echoed READY_ACK barrier. Event::Ready contains frame zero.
- ReadyForFrame -> WaitingFrame: one accepted local input. No clock advances
  the rules automatically.
- WaitingFrame -> ReadyForFrame or Terminal: Event::Frame only after exact
  FRAME_RESULT confirmation and, if terminal, exact ROUND_RESULT confirmation.
- Terminal -> WaitingReset: a local reset request. The peer must independently
  request the same transition.
- WaitingReset -> ReadyForFrame: Event::Reset only after matching proposal,
  RESET_ACK and exact RESET_COMMIT; generation increments, frame returns to zero.
- Any live state -> Closing -> Closed: stop or Drop signals cancellation.
  Remote disconnect, protocol failure, I/O failure or timeout closes the worker
  and emits Event::Closed once.

The window must consume each Event::Frame once for audio and visual events.
Retain the last ConfirmedView for rendering; never replay its embedded events
on every render. Ready/Reset snapshots contain the initial state of a round.
The view carries FrameKey, assigned side, arena, digest, FrameSnapshot and
both tactical-opening flags. The mutable Session and the speculative result
while awaiting confirmation remain private. A failure after private simulation
advance never publishes that unconfirmed state.

## Wire and lifecycle

The worker validates the Relay's exact handshake fields, ordered side-one
and side-two INPUT messages, session/generation/frame identity and its own
echoed canonical input. It rejects a changed own echo. Only then does it call
Session::advance and submit the complete state digest and optional terminal
round result. It checks the full returned report and round result before
publishing. It does not predict, interpolate, skip, or replay network frames.

Local input uses the six defined button bits. An explicitly supplied aim is
quantized to the canonical u16 representation; absent aim retains the last
selected quantized angle. Initialize aim from the assigned player's rule
state at handshake and reset. AI-only intercept_aim and non-finite explicit
aim are rejected by the handle without sending a command.

An incomplete match uses AdvanceRound and preserves the seed. A completed
match uses Rematch with the explicit seed equal to current seed plus one
(modulo 2^64). This is the deterministic policy for both V1 workers, not a
wire-format change or a credential. A mismatched proposal, generation,
transition or seed cannot mutate the confirmed round. Reset requires consent
from both sides; active-round restart is not supported.

## Resource and failure boundaries

One fixed 1027-byte read buffer is retained across cancelled read branches.
Header length is checked before reading the body; fragmented and coalesced
TCP messages are decoded individually. Partial writes are never resumed
after a failed or timed-out operation.

Client budgets: two seconds to connect, twelve seconds for handshake
(including the server's pair wait), six seconds for each input/report/reset
phase and active command wait, sixty-five seconds for terminal idle, and
one second maximum per write constrained by the phase deadline. The Relay's
five-second active deadlines and sixty-second terminal idle remain
authoritative; the client budgets are independent fail-safe limits.
While waiting for UI commands, unsolicited messages and disconnects are
still observed. UI backpressure closes rather than blocking or growing a
queue. Explicit cancellation drops the owned socket and private state even
during handshake or an outstanding frame; no automatic reconnect or stale
session reuse.

Both the Relay and worker are loopback-only. TLS, authentication, public
service, hostile-network load and cross-platform float equivalence remain
unverified and outside this prototype.

## Verification

From the repository root:

~~~bash
cargo test --locked -p dual-net-client
cargo test --locked --workspace
~~~

The worker tests drive two actual TCP clients through three complete rounds
and an authorized rematch against the real Relay. They also use a deliberately
invalid server to verify no premature confirmed view, identity and own-echo
checks, digest and round-result rejection, invalid reset rejection, malformed
framing, idle disconnect, and bounded cancellation. M4-4B verifies real Macroquad dual-window connection, assigned-side movement,
closure and local-mode restoration. M4-5 additionally verifies three terminal
reports, bilateral reset and rematch, independent virtual PCM, pairing timeout,
and fresh-session reconnection using two actual Release GUI processes on Linux
X11. Public networking and cross-architecture equivalence remain unverified.
See [M4-5 acceptance](acceptance/macroquad/2026-12-13-m45.md).
