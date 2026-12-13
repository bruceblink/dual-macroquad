use std::{io, net::SocketAddr, time::Duration};

use dual_protocol::online::{self, DisconnectCode, HEADER_LEN, MAX_PAYLOAD, Message};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::{Instant, timeout, timeout_at},
};

use crate::CloseReason;

const MAX_ENVELOPE: usize = HEADER_LEN + MAX_PAYLOAD;
const CONNECT_BUDGET: Duration = Duration::from_secs(2);
const WRITE_BUDGET: Duration = Duration::from_secs(1);

pub(super) struct Transport {
    socket: TcpStream,
    bytes: [u8; MAX_ENVELOPE],
    used: usize,
    target: usize,
}

impl Transport {
    pub(super) async fn connect(addr: SocketAddr) -> Result<Self, CloseReason> {
        let socket = timeout(CONNECT_BUDGET, TcpStream::connect(addr))
            .await
            .map_err(|_| CloseReason::Timeout)?
            .map_err(io_reason)?;
        socket.set_nodelay(true).map_err(io_reason)?;
        Ok(Self {
            socket,
            bytes: [0; MAX_ENVELOPE],
            used: 0,
            target: HEADER_LEN,
        })
    }

    /// Cancellation-safe reads: completed progress is kept in self before
    /// another await. The idle command select may cancel a read branch.
    pub(super) async fn receive(&mut self) -> Result<Message, CloseReason> {
        loop {
            if self.used == self.target {
                if self.target == HEADER_LEN {
                    let header = self.bytes[..HEADER_LEN].try_into().expect("fixed header");
                    self.target = online::envelope_len(header).map_err(|_| malformed())?;
                }
                if self.used == self.target {
                    let message =
                        online::decode(&self.bytes[..self.target]).map_err(|_| malformed())?;
                    self.used = 0;
                    self.target = HEADER_LEN;
                    return match message {
                        Message::Disconnect(reason) => Err(CloseReason::Remote(reason)),
                        _ => Ok(message),
                    };
                }
            }
            let count = self
                .socket
                .read(&mut self.bytes[self.used..self.target])
                .await
                .map_err(io_reason)?;
            if count == 0 {
                return Err(if self.used == 0 {
                    CloseReason::Transport(io::ErrorKind::UnexpectedEof)
                } else {
                    malformed()
                });
            }
            self.used += count;
        }
    }

    pub(super) async fn receive_until(
        &mut self,
        deadline: Instant,
    ) -> Result<Message, CloseReason> {
        timeout_at(deadline, self.receive())
            .await
            .map_err(|_| CloseReason::Timeout)?
    }

    /// A timed-out/failed write is fatal. The owning worker never resumes a
    /// partial envelope or attempts a new write after such a failure.
    pub(super) async fn send(
        &mut self,
        message: Message,
        deadline: Instant,
    ) -> Result<(), CloseReason> {
        let bytes = online::encode(message).map_err(|_| malformed())?;
        let deadline = deadline.min(Instant::now() + WRITE_BUDGET);
        timeout_at(deadline, self.socket.write_all(&bytes))
            .await
            .map_err(|_| CloseReason::Timeout)?
            .map_err(io_reason)
    }
}

fn io_reason(error: io::Error) -> CloseReason {
    CloseReason::Transport(error.kind())
}

fn malformed() -> CloseReason {
    CloseReason::Protocol(DisconnectCode::MalformedEnvelope)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn partial_reads_survive_cancelled_receive() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut transport = Transport::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (mut socket, _) = listener.accept().await.unwrap();
        let message = Message::ReadyAck {
            session_id: 42,
            generation: 0,
        };
        let bytes = online::encode(message).unwrap();
        socket.write_all(&bytes[..1]).await.unwrap();
        assert!(
            timeout(Duration::from_millis(20), transport.receive())
                .await
                .is_err()
        );
        assert_eq!(transport.used, 1);
        socket.write_all(&bytes[1..5]).await.unwrap();
        assert!(
            timeout(Duration::from_millis(20), transport.receive())
                .await
                .is_err()
        );
        assert_eq!(transport.used, 5);
        let mut tail = bytes[5..].to_vec();
        tail.extend(online::encode(message).unwrap());
        socket.write_all(&tail).await.unwrap();
        assert_eq!(
            transport
                .receive_until(Instant::now() + Duration::from_secs(2))
                .await,
            Ok(message)
        );
        assert_eq!(
            transport
                .receive_until(Instant::now() + Duration::from_secs(2))
                .await,
            Ok(message)
        );
        assert_eq!(transport.used, 0);
    }
}
