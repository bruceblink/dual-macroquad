//! Real loopback TCP clients using the V1 codec and independent rule sessions.
use std::{io, net::SocketAddr, time::Duration};

use dual_protocol::online::{
    self, Arena, CanonicalInput, DisconnectCode as Code, FrameKey, FrameReport, Hello, Input,
    Message, ResetAck, ResetRequest, RoundResult, SessionReady, Side, Transition,
};
use dual_relay::{RelayConfig, serve};
use dual_session::{FrameId, PairedInput, Reset, Session};
use dual_sim::{ArenaKind, LONGBOW_CHARGE_FRAMES, PlayerInput, SimulationConfig};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time::{sleep, timeout},
};

const IO_BUDGET: Duration = Duration::from_secs(2);

struct Server {
    addr: SocketAddr,
    task: JoinHandle<io::Result<()>>,
}

impl Server {
    async fn start(config: RelayConfig) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        Self {
            addr,
            task: tokio::spawn(serve(listener, config)),
        }
    }

    async fn connect(&self) -> TcpStream {
        let socket = timeout(IO_BUDGET, TcpStream::connect(self.addr))
            .await
            .unwrap()
            .unwrap();
        socket.set_nodelay(true).unwrap();
        socket
    }

    async fn stop(self) {
        self.task.abort();
        assert!(self.task.await.unwrap_err().is_cancelled());
    }
}

async fn send(socket: &mut TcpStream, message: Message) {
    let bytes = online::encode(message).unwrap();
    timeout(IO_BUDGET, socket.write_all(&bytes))
        .await
        .unwrap()
        .unwrap();
}

async fn send_coalesced(socket: &mut TcpStream, messages: &[Message]) {
    let bytes: Vec<u8> = messages
        .iter()
        .flat_map(|m| online::encode(*m).unwrap())
        .collect();
    timeout(IO_BUDGET, socket.write_all(&bytes))
        .await
        .unwrap()
        .unwrap();
}

async fn read_with(socket: &mut TcpStream, budget: Duration) -> Message {
    timeout(budget, async {
        let mut header = [0; online::HEADER_LEN];
        socket.read_exact(&mut header).await.unwrap();
        let total = online::envelope_len(header).unwrap();
        let mut bytes = vec![0; total];
        bytes[..header.len()].copy_from_slice(&header);
        socket.read_exact(&mut bytes[header.len()..]).await.unwrap();
        online::decode(&bytes).unwrap()
    })
    .await
    .expect("missing Relay response")
}

async fn read(socket: &mut TcpStream) -> Message {
    read_with(socket, IO_BUDGET).await
}

async fn read_both(sockets: &mut [TcpStream; 2], expected: Message) {
    let [one, two] = sockets;
    let (a, b) = tokio::join!(read(one), read(two));
    assert_eq!(a, expected);
    assert_eq!(b, expected);
}

async fn closed(socket: &mut TcpStream) {
    let mut byte = [0];
    let result = timeout(IO_BUDGET, socket.read(&mut byte)).await.unwrap();
    match result {
        Ok(0) => {}
        Err(e) if e.kind() == io::ErrorKind::ConnectionReset => {}
        other => panic!("expected closed TCP stream: {other:?}"),
    }
}

fn hello(nonce: u64) -> Message {
    Message::Hello(Hello {
        protocol_version: 1,
        client_nonce: nonce,
        rules_version: 1,
    })
}

async fn ready(sockets: &mut [TcpStream; 2]) -> [SessionReady; 2] {
    let mut configs = Vec::new();
    for socket in sockets.iter_mut() {
        let Message::SessionReady(config) = read(socket).await else {
            panic!("expected SESSION_READY")
        };
        configs.push(config);
    }
    let [one, two]: [SessionReady; 2] = configs.try_into().unwrap();
    assert_eq!(one.assigned_side, Side::One);
    assert_eq!(two.assigned_side, Side::Two);
    assert_eq!(
        one,
        SessionReady {
            assigned_side: Side::One,
            ..two
        }
    );
    assert_ne!(one.session_id, 0);
    let ack = Message::ReadyAck {
        session_id: one.session_id,
        generation: 0,
    };
    send(&mut sockets[1], ack).await;
    send(&mut sockets[0], ack).await;
    read_both(sockets, ack).await;
    [one, two]
}

async fn handshake(server: &Server) -> ([TcpStream; 2], SessionReady) {
    let mut sockets = [server.connect().await, server.connect().await];
    // Deliberately fragment one peer's HELLO while the other has a complete
    // message. The select loop must preserve the partially read prefix.
    let bytes = online::encode(hello(11)).unwrap();
    sockets[0].write_all(&bytes[..1]).await.unwrap();
    send(&mut sockets[1], hello(22)).await;
    sleep(Duration::from_millis(5)).await;
    sockets[0].write_all(&bytes[1..5]).await.unwrap();
    sleep(Duration::from_millis(5)).await;
    sockets[0].write_all(&bytes[5..]).await.unwrap();
    let [one, _] = ready(&mut sockets).await;
    (sockets, one)
}

fn make_session(config: SessionReady) -> Session {
    let arena = match config.arena {
        Arena::Open => ArenaKind::Open,
        Arena::CentralCover => ArenaKind::CentralCover,
    };
    Session::new(
        SimulationConfig {
            arena,
            rounds_to_win: config.rounds_to_win,
            ..SimulationConfig::default()
        },
        config.seed,
    )
    .unwrap()
}

fn input(key: FrameKey, side: Side, held: bool) -> Message {
    Message::Input(Input {
        key,
        side,
        intent: CanonicalInput::new(
            if side == Side::One && held { 32 } else { 0 },
            if side == Side::One { 0xc000 } else { 0x4000 },
        )
        .unwrap(),
    })
}

async fn pair(sockets: &mut [TcpStream; 2], key: FrameKey, held: bool) -> PairedInput {
    let one = input(key, Side::One, held);
    let two = input(key, Side::Two, held);
    // One TCP write contains two distinct protocol envelopes; identical input
    // retries must not cause a second pair delivery.
    send_coalesced(&mut sockets[1], &[two, two]).await;
    send(&mut sockets[0], one).await;
    read_both(sockets, one).await;
    read_both(sockets, two).await;
    let players = [one, two].map(|message| {
        let Message::Input(value) = message else {
            unreachable!()
        };
        PlayerInput::from_protocol(value.intent.to_rule_input())
    });
    PairedInput {
        id: FrameId {
            generation: key.generation,
            frame: key.frame,
        },
        players,
    }
}

fn round_report(key: FrameKey, result: dual_protocol::RoundResult) -> RoundResult {
    RoundResult {
        session_id: key.session_id,
        generation: key.generation,
        round: result.round_number(),
        winner: match result.winner() {
            dual_protocol::WinnerSide::SideOne => Side::One,
            dual_protocol::WinnerSide::SideTwo => Side::Two,
        },
        score_one: result.player_one_wins(),
        score_two: result.player_two_wins(),
        match_complete: result.match_complete(),
    }
}

#[tokio::test]
async fn two_tcp_clients_complete_three_rounds_and_rematch() {
    let server = Server::start(RelayConfig::default()).await;
    let (mut sockets, config) = handshake(&server).await;
    let mut sessions = [make_session(config), make_session(config)];
    for round in 1..=3u8 {
        let mut terminal_key = None;
        for frame in 1..=u64::from(LONGBOW_CHARGE_FRAMES) + 60 {
            let key = FrameKey {
                session_id: config.session_id,
                generation: u64::from(round - 1),
                frame,
            };
            let input = pair(&mut sockets, key, frame <= u64::from(LONGBOW_CHARGE_FRAMES)).await;
            let a = sessions[0].advance(input).unwrap();
            let b = sessions[1].advance(input).unwrap();
            assert_eq!(a, b);
            assert_eq!(sessions[0].state_digest_v1(), sessions[1].state_digest_v1());
            let report = FrameReport {
                key,
                state_digest: sessions[0].state_digest_v1(),
                terminal: a.snapshot.round_result.is_some(),
            };
            if let Some(result) = a.snapshot.round_result {
                let result = round_report(key, result);
                for socket in &mut sockets {
                    send_coalesced(
                        socket,
                        &[Message::FrameReport(report), Message::RoundResult(result)],
                    )
                    .await;
                }
                read_both(&mut sockets, Message::FrameResult(report)).await;
                read_both(&mut sockets, Message::RoundResult(result)).await;
                assert_eq!(result.score_one, round);
                assert_eq!(result.match_complete, round == 3);
                terminal_key = Some(key);
                break;
            }
            for socket in &mut sockets {
                send(socket, Message::FrameReport(report)).await;
            }
            read_both(&mut sockets, Message::FrameResult(report)).await;
        }
        let key = terminal_key.expect("terminal frame");
        let request = ResetRequest {
            key,
            transition: if round < 3 {
                Transition::AdvanceRound
            } else {
                Transition::Rematch
            },
            seed: if round < 3 { None } else { Some(321) },
        };
        for socket in &mut sockets {
            send(socket, Message::ResetRequest(request)).await;
        }
        read_both(&mut sockets, Message::ResetRequest(request)).await;
        let ack = ResetAck {
            session_id: config.session_id,
            next_generation: u64::from(round),
            transition: request.transition,
        };
        for socket in &mut sockets {
            send(socket, Message::ResetAck(ack)).await;
        }
        let expected_seed = if round < 3 { config.seed } else { 321 };
        let commit = online::ResetCommit {
            session_id: config.session_id,
            next_generation: u64::from(round),
            transition: request.transition,
            seed: expected_seed,
        };
        read_both(&mut sockets, Message::ResetCommit(commit)).await;
        for session in &mut sessions {
            let reset = if round < 3 {
                Reset::AdvanceRound
            } else {
                Reset::Rematch { seed: commit.seed }
            };
            assert_eq!(
                session.reset(session.cursor(), reset).unwrap(),
                FrameId {
                    generation: commit.next_generation,
                    frame: 0
                }
            );
        }
        assert_eq!(sessions[0].state_digest_v1(), sessions[1].state_digest_v1());
    }
    assert_eq!(sessions[0].simulation().score().player_one_wins, 0);
    assert_eq!(sessions[0].simulation().seed(), 321);
    send(&mut sockets[0], Message::Disconnect(Code::PeerDisconnected)).await;
    read_both(&mut sockets, Message::Disconnect(Code::PeerDisconnected)).await;
    for socket in &mut sockets {
        closed(socket).await;
    }
    // Re-admission must use a new session identity, even with the same peers.
    let (mut next, next_config) = handshake(&server).await;
    assert_ne!(next_config.session_id, config.session_id);
    send(&mut next[0], Message::Disconnect(Code::PeerDisconnected)).await;
    read_both(&mut next, Message::Disconnect(Code::PeerDisconnected)).await;
    server.stop().await;
}

#[tokio::test]
async fn divergent_actual_rules_close_both_tcp_streams() {
    let server = Server::start(RelayConfig::default()).await;
    let (mut sockets, config) = handshake(&server).await;
    let key = FrameKey {
        session_id: config.session_id,
        generation: 0,
        frame: 1,
    };
    let input = pair(&mut sockets, key, false).await;
    let mut a = make_session(config);
    let mut b = make_session(config);
    a.advance(input).unwrap();
    let mut altered = input;
    altered.players[0].right = true;
    b.advance(altered).unwrap();
    assert_ne!(a.state_digest_v1(), b.state_digest_v1());
    for (socket, state) in sockets.iter_mut().zip([a, b]) {
        send(
            socket,
            Message::FrameReport(FrameReport {
                key,
                state_digest: state.state_digest_v1(),
                terminal: false,
            }),
        )
        .await;
    }
    read_both(&mut sockets, Message::Disconnect(Code::DigestMismatch)).await;
    for socket in &mut sockets {
        closed(socket).await;
    }
    server.stop().await;
}

#[tokio::test]
async fn oversized_header_closes_pair_without_waiting_for_body() {
    let server = Server::start(RelayConfig::default()).await;
    let (mut sockets, _) = handshake(&server).await;
    sockets[0].write_all(&[0x20, 0x04, 0x01]).await.unwrap();
    read_both(&mut sockets, Message::Disconnect(Code::MalformedEnvelope)).await;
    for socket in &mut sockets {
        closed(socket).await;
    }
    server.stop().await;
}

#[tokio::test]
async fn partial_eof_releases_both_connections_and_allows_next_match() {
    let server = Server::start(RelayConfig::default()).await;
    let ([mut one, mut two], old) = handshake(&server).await;
    one.write_all(&[0x20, 0]).await.unwrap();
    one.shutdown().await.unwrap();
    assert_eq!(
        read(&mut two).await,
        Message::Disconnect(Code::MalformedEnvelope)
    );
    closed(&mut two).await;
    let (mut next, new) = handshake(&server).await;
    assert_ne!(old.session_id, new.session_id);
    send(&mut next[0], Message::Disconnect(Code::PeerDisconnected)).await;
    read_both(&mut next, Message::Disconnect(Code::PeerDisconnected)).await;
    server.stop().await;
}

#[tokio::test]
async fn lone_socket_expires_then_next_pair_can_join() {
    let config = RelayConfig {
        pair_timeout: Duration::from_millis(250),
        ..RelayConfig::default()
    };
    let server = Server::start(config).await;
    let mut lone = server.connect().await;
    send(&mut lone, hello(1)).await;
    assert_eq!(read(&mut lone).await, Message::Disconnect(Code::Timeout));
    closed(&mut lone).await;
    let (mut sockets, _) = handshake(&server).await;
    send(&mut sockets[0], Message::Disconnect(Code::PeerDisconnected)).await;
    read_both(&mut sockets, Message::Disconnect(Code::PeerDisconnected)).await;
    server.stop().await;
}

#[tokio::test]
async fn incomplete_input_times_out_even_without_other_traffic() {
    let server = Server::start(RelayConfig::default()).await;
    let (mut sockets, _) = handshake(&server).await;
    sockets[0].write_all(&[0x20]).await.unwrap();
    let [one, two] = &mut sockets;
    let (a, b) = tokio::join!(
        read_with(one, Duration::from_secs(7)),
        read_with(two, Duration::from_secs(7))
    );
    assert_eq!(a, Message::Disconnect(Code::Timeout));
    assert_eq!(b, a);
    for socket in &mut sockets {
        closed(socket).await;
    }
    server.stop().await;
}

#[tokio::test]
async fn confirmed_terminal_idle_is_bounded() {
    let config = RelayConfig {
        rounds_to_win: 1,
        terminal_idle: Duration::from_millis(150),
        ..RelayConfig::default()
    };
    let server = Server::start(config).await;
    let (mut sockets, ready) = handshake(&server).await;
    let key = FrameKey {
        session_id: ready.session_id,
        generation: 0,
        frame: 1,
    };
    pair(&mut sockets, key, false).await;
    // This test deliberately supplies synthetic agreeing terminal reports:
    // the Relay validates score and agreement, not honest rule simulation.
    let report = FrameReport {
        key,
        state_digest: 7,
        terminal: true,
    };
    let result = RoundResult {
        session_id: key.session_id,
        generation: 0,
        round: 1,
        winner: Side::One,
        score_one: 1,
        score_two: 0,
        match_complete: true,
    };
    for socket in &mut sockets {
        send_coalesced(
            socket,
            &[Message::FrameReport(report), Message::RoundResult(result)],
        )
        .await;
    }
    read_both(&mut sockets, Message::FrameResult(report)).await;
    read_both(&mut sockets, Message::RoundResult(result)).await;
    read_both(&mut sockets, Message::Disconnect(Code::Timeout)).await;
    for socket in &mut sockets {
        closed(socket).await;
    }
    server.stop().await;
}

#[tokio::test]
async fn cancelling_server_releases_active_pair_and_listener() {
    let server = Server::start(RelayConfig::default()).await;
    let (mut sockets, _) = handshake(&server).await;
    let addr = server.addr;
    server.stop().await;
    for socket in &mut sockets {
        closed(socket).await;
    }
    assert!(TcpListener::bind(addr).await.is_ok());
}

#[tokio::test]
async fn clean_peer_eof_notifies_survivor_and_releases_session() {
    let server = Server::start(RelayConfig::default()).await;
    let ([one, mut two], old) = handshake(&server).await;
    drop(one);
    assert_eq!(
        read(&mut two).await,
        Message::Disconnect(Code::PeerDisconnected)
    );
    closed(&mut two).await;
    let (mut sockets, next) = handshake(&server).await;
    assert_ne!(old.session_id, next.session_id);
    send(&mut sockets[0], Message::Disconnect(Code::PeerDisconnected)).await;
    read_both(&mut sockets, Message::Disconnect(Code::PeerDisconnected)).await;
    server.stop().await;
}

#[test]
fn executable_rejects_non_loopback_bind_before_listening() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_dual-relay"))
        .arg("0.0.0.0:4100")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("loopback"));
}
