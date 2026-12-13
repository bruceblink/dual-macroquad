# M4-1 Online Session Contract

Status: design baseline for implementation. This document freezes the wire and lifecycle boundary for the first Rust online prototype. It does not claim that a Relay or online client already exists.

## Scope

The online adapter must drive the existing `dual-session` boundary. It must not mutate `dual-sim` directly. The Relay forwards session messages and validates framing. It does not become an authoritative gameplay simulator.

The Java protocol remains historical reference only. This contract is new and is not byte-compatible with the unversioned historical input stream.

## Session identity and handshake

All integers use unsigned big-endian encoding. Every connection starts with a length-delimited envelope:

``
[type: u8][payload_length: u16][payload]
```

The maximum payload length is 1024 bytes. A frame with an unknown type, an invalid length, or a payload larger than 1024 bytes terminates the session.

Message types for protocol version 1:

- `0x10 HELLO`: client to Relay. Payload: protocol version `u16`, client nonce `u64`, requested rules version `u16`.
- `0x11 SESSION_READY`: Relay to both clients. Payload: session identifier `u128`, generation `u64`, seed `u64`, arena `u8`, rounds-to-win `u8`, fixed rate `u16` (60), input deadline policy `u8`.
- `0x12 READY_ACK`: client to Relay. Payload: session identifier `u128`, generation `u64`.
- `0x13 DISCONNECT`: either side. Payload: error code `u8`.

The Relay sends `SESSION_READY` only after two clients negotiate the same protocol and rules version. Both clients must send `READY_ACK` for the session to enter frame mode. A handshake timeout is five seconds.

A session identifier is opaque and unique for the lifetime of the session. It is not a player identifier and is not reused after a rematch. `generation` starts at zero and changes on every accepted reset. The first committed rules state is `(generation=0, frame=0)`.

## Canonical input and frame identity

A frame input message is:

- `0x20 INPUT`: payload: session identifier `u128`, generation `u64`, frame `u64`, source side `u8`, button flags `u8`, aim angle `u16`.

Button flags are bit 0 up, bit 1 down, bit 2 left, bit 3 right, bit 4 shortbow, and bit 5 longbow. Bits 6 and 7 are reserved and must be zero. Aim is an unsigned turn fraction in 65536 steps. A separate flag is not used: `aim_angle=0` is a valid angle and the client sends the last explicitly selected angle when no new aim sample exists. The AI-only `intercept_aim` field never crosses the network.

The side value is exactly 0 for side one or 1 for side two. A client may send only its assigned side. The Relay must reject a mismatched side, session identifier, generation, or frame identity.

The Relay buffers at most one input per side for the next frame. The rules adapter calls `Session::advance` only after both sides have supplied the exact same `(generation, frame)`. A missing side is not replaced with an empty input, and the local wall clock never advances the rules frame.

Repeated identical input for the same identity is idempotent. A repeated identity with different bytes is a protocol error. A stale frame is rejected without changing state. A future frame is rejected without changing state. The initial accepted input is frame 1.

## Results and lifecycle

- `0x21 FRAME_RESULT`: Relay to both clients after the adapter commits a frame. Payload: session identifier `u128`, generation `u64`, frame `u64`, state digest `u64`, terminal flag `u8`.
- `0x22 ROUND_RESULT`: payload: session identifier `u128`, generation `u64`, round `u8`, winner `u8`, side-one score `u8`, side-two score `u8`, match-complete `u8`.
- `0x23 RESET_REQUEST`: client to Relay. Payload: session identifier `u128`, generation `u64`, frame `u64`, transition `u8`, optional seed `u64`.
- `0x24 RESET_ACK`: client to Relay. Payload: session identifier `u128`, proposed next generation `u64`, transition `u8`.
- `0x25 RESET_COMMIT`: Relay to both clients. Payload: session identifier `u128`, next generation `u64`, transition `u8`, seed `u64`.

Transition values are 1 restart active round, 2 advance round, and 3 rematch. `ReplaceMatch` is local-only and has no online message. A reset requires matching requests from both assigned clients at the exact terminal cursor. The Relay rejects unilateral resets, wrong-generation requests, and resets before a valid terminal state. After `RESET_COMMIT`, both clients clear delayed input and start at frame zero of the new generation.

The terminal frame is immutable. No further `INPUT` is accepted until a valid reset commits. A completed match requires the rematch transition. Disconnect ends the session and invalidates all buffered input.

## Error and timeout semantics

Error codes are stable within protocol version 1:

- `1` malformed envelope
- `2` unsupported protocol or rules version
- `3` identity mismatch
- `4` invalid source side
- `5` stale or future frame
- `6` conflicting duplicate
- `7` reset not authorized
- `8` handshake or input timeout
- `9` peer disconnected

The first missing input deadline is five seconds. A timeout sends `DISCONNECT(8)` and closes the session. The transport must not retry a frame with a new identity, and it must not silently drop a committed result.

## Determinism boundary

The contract guarantees frame ordering and canonical inputs. It does not yet promise bit-for-bit equality of floating-point snapshots across CPU architectures. Each committed `FRAME_RESULT` therefore carries a deterministic state digest produced by the agreed rules adapter. Digest disagreement is a session error and must stop the match rather than be hidden by rendering or prediction.

Implementation order after this document: protocol crate types and golden vectors, Relay framing and pairing, client network adapter, then real two-client tests. No online feature is complete until those stages and the reset/disconnect matrix pass.
