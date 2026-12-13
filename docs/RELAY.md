# M4-3 Tokio TCP Relay prototype

## Scope

The Rust executable dual-relay is a local development transport for the V1
protocol. It runs a single admitted match (two connections) at a time.
It does not simulate rules, authenticate users, provide TLS, matchmaking
rooms, public Internet service or integrate the Macroquad UI.

Both the executable and serve API reject non-loopback listeners. Do not
expose this prototype through port forwarding or a public reverse proxy.
The operating system's listening backlog is not an application queue.

## Run and test

From the repository root:

```bash
cargo run --locked -p dual-relay --release -- 127.0.0.1:4100
cargo test --locked -p dual-relay
```

The optional socket address defaults to 127.0.0.1:4100. Port 0 chooses an
available port; the executable prints the actual listener address. Ctrl+C
cancels the server future, dropping the listener and any owned sockets.
The server uses one current-thread Tokio runtime.

## Admission and state

The first accepted socket is side one, the second side two. The first waits
at most five seconds for a second accepted connection. A timeout sends
DISCONNECT(8) best effort and releases the first socket. The pair then uses
the coordinator's shared five-second handshake deadline.

A session ID starts from a nonzero OS-random u128 and increments without
wrapping across admitted pairs within one process. Across restarts the random
start gives probabilistic, not absolute, global uniqueness. An independent
u64 seed comes from OS randomness. Neither value is a credential.

The server passes the assigned connection side to ConnectionSession and
follows ordered Delivery instructions. It does not trust the side asserted
by an input message. Rule state remains in the clients.

## Framing and resource bounds

Each connection has one fixed 1027-byte envelope buffer. Header length
and message type are validated before reading the body. Completed read
progress is retained across select cancellation; TCP fragmentation and
coalescence do not alter message boundaries. EOF at an envelope boundary
is PeerDisconnected; EOF within an envelope is MalformedEnvelope.

There are no per-peer background tasks and no application message queues.
The coordinator emits bounded batches; the transport writes in order with
one deadline for the entire batch, default one second, also constrained by
the current active phase deadline. Both recipients are attempted concurrently
for broadcasts, even if one fails. A partial or failed delivery closes both
streams and abandons the pair: a cancelled write is never resumed, and no
further envelope is appended after partial-write failure. Disconnect
notification is best effort, not guaranteed over a broken stream.

The coordinator's active phases each have a five-second deadline. The
terminal idle interval defaults to sixty seconds starting after final result
delivery; reset negotiation then follows the coordinator's five-second
deadlines. No application-level active match duration limit is imposed in
this local prototype. A host that never requests reset cannot keep the
terminal idle indefinitely. A closed pair releases all owned state before
the next pair is admitted.

## Graphical acceptance and remaining boundaries

M4-4A implements the bounded [network client worker](NET_CLIENT.md) and
verifies real dual-worker TCP matches. M4-4B integrates it into the actual
Macroquad client and verifies basic real dual-window operation. M4-5 verifies
complete local three-round graphical matches, bilateral lifecycle transitions,
virtual PCM, pairing timeout and fresh-session reconnection. LAN/public exposure,
multi-match concurrency, encrypted transport, identity/authentication,
anti-cheat, resource limits under hostile traffic and cross-platform
floating-point determinism remain separate gates.
