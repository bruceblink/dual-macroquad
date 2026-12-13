# M4-1 Online Session Contract

Status: V1 wire codec, bounded input pairing, full rule-state digest and
Relay connection state machine and bounded loopback Tokio TCP transport implemented.
M4-4B integrates the Macroquad online client and verifies basic dual-window
movement and disconnect on loopback. This protocol is independent of Java.

## Scope

The online adapter drives dual-session; it does not mutate dual-sim directly.
The Relay authenticates connection ownership of a side, forwards paired inputs
and compares client results. It is not an authoritative gameplay simulator.

All integers are unsigned big-endian. The envelope is:

~~~text
[type: u8][payload_length: u16][payload]
~~~

Maximum payload length: 1024 bytes. The V1 codec additionally requires the exact
length for each type. Unknown types, reserved values, malformed fields or lengths
are rejected. The receiver checks the three-byte header before allocating or
waiting for its payload. TCP fragments are not messages; incomplete prefixes
must be buffered up to the validated length, and concatenated messages decoded
one at a time. A malformed message terminates the session.

## Session identity and handshake

Protocol version = 1, rules version = 1. Only this pair is supported. HELLO
decodes version values before negotiation, so unsupported versions can receive
DISCONNECT(2). All other typed fields require the V1 values below.

- 0x10 HELLO (12 bytes): protocol version u16, client nonce u64, requested rules version u16.
- 0x11 SESSION_READY (38 bytes): session identifier u128, generation u64,
  seed u64, arena u8, rounds-to-win u8, fixed rate u16, deadline policy u8,
  assigned side u8.
- 0x12 READY_ACK (24 bytes): session identifier u128, generation u64.
  Client acknowledgement and Relay barrier confirmation use the same encoding.
- 0x13 DISCONNECT (1 byte): error code u8.

Session identifier is nonzero and unique across independent online sessions.
It remains unchanged across authorized round transitions and rematches within
the same live connection pair; generation increases for every reset. A new
session after disconnect must receive a new identifier. Both clients start at
(generation=0, frame=0). Generation in SESSION_READY and READY_ACK must be zero.

The Relay assigns distinct sides (0 = one, 1 = two) to the two connections.
SESSION_READY differs only by its final assigned-side byte; the rest is identical
for both peers. Arena 0 = open, 1 = central cover; rounds-to-win is 1..=128;
fixed rate is 60; deadline policy 1 = five seconds. V1 uses the standard rule
spawn positions, not arbitrary remote positions. Client nonce is opaque, not
an authentication credential. The Relay starts frame mode only after both valid READY_ACK messages and
broadcasts READY_ACK as an explicit barrier confirmation. Clients must wait
for this confirmation before submitting INPUT. Hello and Ready share one
five-second handshake deadline starting when the connection pair is admitted.

## Canonical input and frame identity

- 0x20 INPUT (36 bytes): session identifier u128, generation u64, frame u64,
  source side u8, button flags u8, aim u16.

Frame numbers start at 1. Flags: bit 0 up, 1 down, 2 left, 3 right, 4 shortbow,
5 longbow; bits 6 and 7 must be zero. Aim is a u16 turn fraction (65536 steps).
Zero is a valid angle. No optional aim flag exists. A client sends its last
explicitly selected angle when no new sample exists; initialize each side's
angle to its rule-state initial aim before sampling. AI-only intercept_aim
never crosses the wire. CanonicalInput::to_rule_input converts to the existing
rule input representation without changing the legacy wire codec.

The Relay validates source side against the assigned connection, session ID,
generation and exact next frame. It holds at most one input per side. It
forwards the two agreed INPUT messages to both clients in side-one/side-two
order only when both arrive. Each client then advances dual-session exactly
once with those canonical inputs. A missing input is never replaced with empty
input, and the local wall clock never advances network rules.

While the next frame is pending, repeated identical input is idempotent and
does not re-emit the pair. A conflicting duplicate is error 6. Stale or future
frame is error 5. Wrong session/generation is error 3; wrong assigned side is
error 4. The pairer rejects these errors without changing the cursor; the owning
connection closes and discards all pending input on a protocol violation.
Once a result commits, the previous frame is stale. The Relay does not accept
a new frame until the current pair and agreed reports commit.

## Results and lifecycle

- 0x26 FRAME_REPORT (41 bytes): client to Relay. Session identifier u128,
  generation u64, frame u64, state digest u64, terminal flag u8.
- 0x21 FRAME_RESULT (41 bytes): Relay to both clients. Same layout as FRAME_REPORT.
- 0x22 ROUND_RESULT (29 bytes): client report and Relay confirmation. Session
  identifier u128, generation u64, round u8, winner u8, side-one score u8,
  side-two score u8, match-complete u8.
- 0x23 RESET_REQUEST (33 or 41 bytes): session identifier u128, generation
  u64, frame u64, transition u8, seed u64 only for rematch.
- 0x24 RESET_ACK (25 bytes): session identifier u128, proposed next generation
  u64, transition u8.
- 0x25 RESET_COMMIT (33 bytes): session identifier u128, next generation u64,
  transition u8, seed u64.

Boolean values must be exactly 0 or 1. Frame identities in INPUT, FRAME_REPORT,
FRAME_RESULT and RESET_REQUEST must be positive. ROUND_RESULT must have a
positive round equal to the sum of scores, each score at most 128, and a
positive score for the declared winner. The connection state machine must
additionally verify score progression and match-complete against negotiated
rounds-to-win. Generation in RESET_ACK and RESET_COMMIT must be nonzero.

After advancing the paired frame, both clients report the exact same key,
digest and terminal flag. For a terminal frame each client sends ROUND_RESULT after its own FRAME_REPORT.
The coordinator accepts round reports only from a side whose frame report was
terminal. Exactly one win must be added to the previously confirmed score.
The Relay commits and broadcasts FRAME_RESULT only after both reports agree;
on terminal frames the round reports must agree before commit, and the Relay
then sends the confirmed ROUND_RESULT. Clients must not submit a new frame
until the confirmed result. A disagreement stops the session with error 10.
Client reports are not proof of honest simulation.

Transition 1 = restart active round (reserved for local compatibility; never
authorized online in V1), 2 = advance round, 3 = rematch. ReplaceMatch is local
only. A reset requires both matching RESET_REQUEST messages at the exact
confirmed terminal cursor. Advance requires an incomplete match and no
request seed. Rematch requires a completed match and matching explicit seeds.
The Relay forwards the agreed request to both clients as the proposal. Both
must ACK the next generation and transition after validating the proposal;
only then does the Relay send RESET_COMMIT. The commit seed is the current seed
for advance, or the agreed request seed for rematch. No unilateral or active
round reset. Clients apply the authorized reset, clear old inputs and resume
at frame zero of generation + 1. Counters never wrap.

InputPairer implements only next-frame slots, source/key checks, pair readiness,
explicit commit and terminal generation advance. Commit and generation advance
are trusted internal calls after the connection layer has compared reports or
authorized the reset. They are not public network commands. The ConnectionSession coordinator implements the handshake, report comparison,
score progression, reset authorization, timeout and disconnect state machine
above this pairer. It emits ordered Delivery instructions. M4-3 maps these to two admitted
loopback TCP connections with bounded delivery; see [RELAY.md](RELAY.md).

## Errors and deadlines

Stable V1 codes:

1. Malformed envelope or invalid typed field.
2. Unsupported protocol or rules version.
3. Session or generation identity mismatch.
4. Invalid assigned source side.
5. Stale or future frame.
6. Conflicting duplicate.
7. Reset not authorized.
8. Handshake or input/result/reset timeout.
9. Peer disconnected.
10. Result/digest disagreement.

The first and subsequent input deadlines are five seconds; result and reset
negotiation also use five-second deadlines per phase. Duplicate messages do not
extend any deadline. A terminal results screen may remain idle until the first
valid RESET_REQUEST; only then does the reset-request deadline start. The
transport must separately bound idle connections and resources. At exactly
five seconds, the deadline has expired, even if a message arrives then. A transport timeout sends
DISCONNECT(8), closes the session and drops its pending inputs. A rejected
frame cannot be retried with a new identity or silently dropped. The coordinator rejects server-only and out-of-phase client messages, closes
on protocol errors, and emits exactly one disconnect instruction. It receives
monotonic Instant values from the transport, exposes deadline() and requires
poll(now) even without incoming data. EOF/write failures and malformed decoding
must invoke abort with the appropriate error. The transport must enqueue every
Delivery in order to the indicated side(s) or abort the whole session; no
partial delivery is considered a successful online match.

## Determinism boundary and next work

Canonical input and ordering are specified, not cross-architecture floating
point equivalence. M4-2A freezes the complete rule-state digest schema and
algorithm in [STATE_DIGEST.md](STATE_DIGEST.md). Session::state_digest_v1
produces the u64 for FRAME_REPORT and covers hidden simulation state.
Compare the full FrameKey, digest and terminal flag; a renderer snapshot
alone is not complete simulation state. Matching non-cryptographic digests
are not proof of honest clients.

M4-2B implements and tests the connection-state machine, including real rule
sessions exercised through in-memory encoded messages. M4-3 implements loopback TCP transport and real rule-session socket tests.
M4-4A implements the independent [V1 network client worker](NET_CLIENT.md)
and verifies real dual-worker TCP play, including confirmation and reset.
M4-4B integrates the worker into the actual Macroquad runtime and validates
basic dual-window operation. M4-5 completes local loopback three-round graphical
match and lifecycle acceptance, including terminal digests, bilateral reset,
rematch, pairing timeout, fresh-session reconnection and independent virtual
PCM. See [M4-5 acceptance](acceptance/macroquad/2026-12-13-m45.md).
Public networking and cross-platform determinism remain separate gates.

## Wire revision before first implementation

This slice resolves ambiguities in the design baseline: SESSION_READY adds a
recipient side byte (previously 37 bytes); FRAME_REPORT (0x26) and digest error
10 explicitly establish the report direction; rematches retain the live session
ID while incrementing generation; transition 1 is reserved online. The prior
document was design-only and had no deployed codec. These are deliberate V1
baseline corrections, not a compatibility promise to the previous draft.

The executable vectors in crates/dual-protocol/tests/online_v1.rs are independent
literal big-endian bytes for all eleven message types and both request lengths.

## M4-2B barrier clarification

READY_ACK is also a Relay-to-both barrier confirmation; without it a client
cannot tell whether its peer finished the handshake. This changes message
direction semantics, not bytes or version numbers; no deployed V1 client exists.
RESET_REQUEST is also the Relay proposal. Terminal idle time is distinct from
the reset-request negotiation timeout. Both choices are tested in memory.
