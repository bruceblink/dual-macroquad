//! Bounded, single-match TCP Relay prototype.
//!
//! All gameplay decisions remain in the protocol coordinator. No worker tasks
//! or unbounded channels are spawned for peers. A blocked write closes the
//! pair; socket read progress is retained across cancelled select branches.
use std::{
    io,
    time::{Duration, Instant},
};

use dual_protocol::online::{
    self, Arena, DisconnectCode as Code, HEADER_LEN, MAX_PAYLOAD, Message, Side,
    connection::{ConnectionSession, Delivery, Phase},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::{sleep_until, timeout, timeout_at},
};

const MAX_ENVELOPE: usize = HEADER_LEN + MAX_PAYLOAD;

#[derive(Clone, Copy, Debug)]
pub struct RelayConfig {
    pub arena: Arena,
    pub rounds_to_win: u8,
    /// Maximum time the first admitted socket waits for its opponent.
    pub pair_timeout: Duration,
    /// Maximum time to remain at a confirmed terminal result without a request.
    pub terminal_idle: Duration,
    /// Maximum time for one ordered delivery batch, including both recipients.
    pub write_timeout: Duration,
}

impl Default for RelayConfig {
    fn default() -> Self {
        Self {
            arena: Arena::Open,
            rounds_to_win: 3,
            pair_timeout: Duration::from_secs(5),
            terminal_idle: Duration::from_secs(60),
            write_timeout: Duration::from_secs(1),
        }
    }
}

impl RelayConfig {
    fn validate(self) -> io::Result<()> {
        if !(1..=128).contains(&self.rounds_to_win)
            || [self.pair_timeout, self.terminal_idle, self.write_timeout]
                .iter()
                .any(|d| d.is_zero() || *d > Duration::from_secs(3600))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid Relay configuration",
            ));
        }
        Ok(())
    }
}

#[derive(Debug)]
enum ReadFailure {
    Malformed,
    Closed,
}

/// Fixed storage for exactly one envelope. Each awaited read is cancellation
/// safe; the completed byte count is stored before the next await. Dropping a
/// select branch therefore cannot discard a partial header or payload.
struct EnvelopeReader {
    bytes: [u8; MAX_ENVELOPE],
    used: usize,
    target: usize,
}

impl Default for EnvelopeReader {
    fn default() -> Self {
        Self {
            bytes: [0; MAX_ENVELOPE],
            used: 0,
            target: HEADER_LEN,
        }
    }
}

impl EnvelopeReader {
    async fn next(
        &mut self,
        socket: &mut (impl AsyncRead + Unpin),
    ) -> Result<Message, ReadFailure> {
        loop {
            if self.used == self.target {
                if self.target == HEADER_LEN {
                    let header = self.bytes[..HEADER_LEN].try_into().expect("fixed header");
                    self.target =
                        online::envelope_len(header).map_err(|_| ReadFailure::Malformed)?;
                }
                if self.used == self.target {
                    let result = online::decode(&self.bytes[..self.target])
                        .map_err(|_| ReadFailure::Malformed);
                    self.used = 0;
                    self.target = HEADER_LEN;
                    return result;
                }
            }
            let read = socket
                .read(&mut self.bytes[self.used..self.target])
                .await
                .map_err(|_| ReadFailure::Closed)?;
            if read == 0 {
                return Err(if self.used == 0 {
                    ReadFailure::Closed
                } else {
                    ReadFailure::Malformed
                });
            }
            self.used += read;
        }
    }
}

async fn write_message(socket: &mut (impl AsyncWrite + Unpin), message: Message) -> io::Result<()> {
    let bytes = online::encode(message).map_err(io::Error::other)?;
    socket.write_all(&bytes).await
}

async fn dispatch<W: AsyncWrite + Unpin>(
    sockets: &mut [W; 2],
    deliveries: &[Delivery],
    budget: Duration,
) -> io::Result<()> {
    if deliveries.is_empty() {
        return Ok(());
    }
    // A single budget for the entire batch. Do not resume any cancelled
    // write_all: a prefix may have been written. The caller closes both peers.
    timeout(budget, async {
        for delivery in deliveries {
            match *delivery {
                Delivery::To(side, message) => {
                    write_message(&mut sockets[side as usize], message).await?
                }
                Delivery::Both(message) => {
                    let [one, two] = sockets;
                    // Try both recipients even if one has already disconnected.
                    // The outer timeout still bounds the whole batch.
                    let (a, b) =
                        tokio::join!(write_message(one, message), write_message(two, message));
                    a?;
                    b?;
                }
            }
        }
        Ok(())
    })
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "Relay delivery deadline"))?
}

fn random_bytes<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(bytes)
}

struct SessionIds(u128);

impl SessionIds {
    fn new() -> io::Result<Self> {
        Ok(Self(u128::from_be_bytes(random_bytes()?).max(1)))
    }

    fn allocate(&mut self) -> io::Result<u128> {
        let id = self.0;
        self.0 = id
            .checked_add(1)
            .ok_or_else(|| io::Error::other("session ID exhausted"))?;
        Ok(id)
    }
}

async fn notify(socket: &mut TcpStream, reason: Code, budget: Duration) {
    let _ = timeout(budget, write_message(socket, Message::Disconnect(reason))).await;
}

/// Serve exactly one admitted pair at a time. There are no background peer
/// tasks; cancellation of this future drops every owned active socket.
/// The OS listen backlog is not an application matchmaking queue.
pub async fn serve(listener: TcpListener, config: RelayConfig) -> io::Result<()> {
    config.validate()?;
    if !listener.local_addr()?.ip().is_loopback() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "prototype Relay requires a loopback listener",
        ));
    }
    let mut ids = SessionIds::new()?;
    loop {
        let (mut one, _) = listener.accept().await?;
        let two = match timeout(config.pair_timeout, listener.accept()).await {
            Ok(Ok((socket, _))) => socket,
            Ok(Err(error)) => return Err(error),
            Err(_) => {
                notify(&mut one, Code::Timeout, config.write_timeout).await;
                continue;
            }
        };
        let id = ids.allocate()?;
        let seed = u64::from_be_bytes(random_bytes()?);
        let sockets = [one, two];
        // Socket option failure only terminates the admitted pair.
        if sockets
            .iter()
            .any(|socket| socket.set_nodelay(true).is_err())
        {
            continue;
        }
        run_pair(sockets, config, id, seed).await;
    }
}

async fn run_pair(mut sockets: [TcpStream; 2], config: RelayConfig, id: u128, seed: u64) {
    let mut session =
        ConnectionSession::new(id, seed, config.arena, config.rounds_to_win, Instant::now())
            .expect("validated Relay configuration and session ID");
    let mut readers = [EnvelopeReader::default(), EnvelopeReader::default()];
    let mut idle_since = None;
    loop {
        let now = Instant::now();
        let deadline = if session.phase() == Phase::Terminal {
            let start = *idle_since.get_or_insert(now);
            start + config.terminal_idle
        } else {
            idle_since = None;
            session.deadline().expect("active phase has deadline")
        };

        enum Event {
            Timer,
            Peer(Side, Result<Message, ReadFailure>),
        }
        let [one, two] = &mut sockets;
        let [a, b] = &mut readers;
        let event = tokio::select! {
            _ = sleep_until(deadline.into()) => Event::Timer,
            result = a.next(one) => Event::Peer(Side::One, result),
            result = b.next(two) => Event::Peer(Side::Two, result),
        };
        let now = Instant::now();
        let deliveries = if now >= deadline || matches!(event, Event::Timer) {
            session.abort(Code::Timeout)
        } else {
            match event {
                Event::Timer => unreachable!(),
                Event::Peer(side, Ok(message)) => session.receive(side, message, now),
                Event::Peer(_, Err(ReadFailure::Malformed)) => {
                    session.abort(Code::MalformedEnvelope)
                }
                Event::Peer(_, Err(ReadFailure::Closed)) => session.abort(Code::PeerDisconnected),
            }
        };
        let closed = session.phase() == Phase::Closed;
        // On normal delivery, a write must not outlive the current coordinator
        // phase. For a terminal/closing notification only the write budget applies.
        let write = if closed || session.deadline().is_none() {
            dispatch(&mut sockets, &deliveries, config.write_timeout).await
        } else {
            let phase_deadline = session.deadline().expect("active phase deadline");
            match timeout_at(
                phase_deadline.into(),
                dispatch(&mut sockets, &deliveries, config.write_timeout),
            )
            .await
            {
                Ok(result) => result,
                Err(_) => Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "phase delivery deadline",
                )),
            }
        };
        if let Err(error) = write {
            // The failed writer may contain a partial envelope; do not append
            // another message to that stream. Drop both sockets and all state.
            let reason = if error.kind() == io::ErrorKind::TimedOut {
                Code::Timeout
            } else {
                Code::PeerDisconnected
            };
            let _ = session.abort(reason);
            return;
        }
        if closed {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn partial_header_and_body_survive_cancelled_reads() {
        let (mut a, mut b) = tokio::io::duplex(64);
        let mut reader = EnvelopeReader::default();
        let msg = Message::Hello(online::Hello {
            protocol_version: 1,
            client_nonce: 7,
            rules_version: 1,
        });
        let bytes = online::encode(msg).unwrap();
        a.write_all(&bytes[..1]).await.unwrap();
        assert!(
            timeout(Duration::from_millis(10), reader.next(&mut b))
                .await
                .is_err()
        );
        assert_eq!(reader.used, 1);
        a.write_all(&bytes[1..5]).await.unwrap();
        assert!(
            timeout(Duration::from_millis(10), reader.next(&mut b))
                .await
                .is_err()
        );
        assert_eq!(reader.used, 5);
        a.write_all(&bytes[5..]).await.unwrap();
        assert_eq!(reader.next(&mut b).await.unwrap(), msg);
        assert_eq!(reader.used, 0);
    }

    #[tokio::test]
    async fn malformed_length_is_rejected_before_body() {
        let (mut a, mut b) = tokio::io::duplex(16);
        a.write_all(&[0x20, 0x04, 0x01]).await.unwrap();
        let mut reader = EnvelopeReader::default();
        assert!(matches!(
            timeout(Duration::from_millis(100), reader.next(&mut b))
                .await
                .unwrap(),
            Err(ReadFailure::Malformed)
        ));
    }

    #[tokio::test]
    async fn blocked_write_has_one_bounded_delivery_budget() {
        let (one, _unread_one) = tokio::io::duplex(1);
        let (two, _unread_two) = tokio::io::duplex(1);
        let mut writers = [one, two];
        let deliveries = [Delivery::Both(Message::Disconnect(Code::Timeout))];
        let result = dispatch(&mut writers, &deliveries, Duration::from_millis(20)).await;
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
    }

    #[tokio::test]
    async fn failed_writer_does_not_prevent_other_disconnect_notification() {
        let (one, peer_one) = tokio::io::duplex(16);
        let (two, mut peer_two) = tokio::io::duplex(16);
        drop(peer_one);
        let mut writers = [one, two];
        let message = Message::Disconnect(Code::PeerDisconnected);
        assert!(
            dispatch(
                &mut writers,
                &[Delivery::Both(message)],
                Duration::from_millis(100)
            )
            .await
            .is_err()
        );
        let mut reader = EnvelopeReader::default();
        assert_eq!(reader.next(&mut peer_two).await.unwrap(), message);
    }

    #[test]
    fn session_ids_are_nonzero_and_never_wrap() {
        let mut ids = SessionIds(1);
        assert_eq!(ids.allocate().unwrap(), 1);
        assert_eq!(ids.allocate().unwrap(), 2);
        let mut exhausted = SessionIds(u128::MAX);
        assert!(exhausted.allocate().is_err());
    }
}
