//! Real worker/Relay TCP integration and adversarial server validation.
use std::{io, net::SocketAddr, time::Duration};

use dual_net_client::{ClientPhase, CloseReason, CommandError, ConfirmedView, Event, OnlineWorker};
use dual_protocol::online::{
    self, Arena, CanonicalInput, DeadlinePolicy, DisconnectCode as Code, FrameKey, Hello, Input,
    Message, SessionReady, Side,
};
use dual_relay::{RelayConfig, serve};
use dual_sim::{LONGBOW_CHARGE_FRAMES, PlayerInput};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time::{sleep, timeout},
};

const BUDGET: Duration = Duration::from_secs(4);
const FAKE_ID: u128 = 42;
const FAKE_SEED: u64 = 123;

async fn next(worker: &mut OnlineWorker) -> Event {
    timeout(BUDGET, async {
        loop {
            if let Some(event) = worker.try_event() {
                return event;
            }
            sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("worker event deadline")
}

async fn ready(worker: &mut OnlineWorker) -> ConfirmedView {
    let Event::Ready(view) = next(worker).await else {
        panic!("expected ready")
    };
    assert_eq!(worker.phase(), ClientPhase::ReadyForFrame);
    assert_eq!(view.key.frame, 0);
    assert_eq!(view.key.generation, 0);
    view
}

async fn frame(worker: &mut OnlineWorker) -> ConfirmedView {
    let Event::Frame(view) = next(worker).await else {
        panic!("expected confirmed frame")
    };
    view
}

async fn finish(worker: &mut OnlineWorker, expected: CloseReason) {
    assert_eq!(next(worker).await, Event::Closed(expected));
    assert_eq!(worker.phase(), ClientPhase::Closed);
    assert!(worker.try_event().is_none());
    timeout(BUDGET, async {
        while !worker.is_finished() {
            sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("worker thread exit");
}

struct Server {
    addr: SocketAddr,
    task: JoinHandle<io::Result<()>>,
}

impl Server {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        Self {
            addr,
            task: tokio::spawn(serve(listener, RelayConfig::default())),
        }
    }

    async fn pair(&self) -> ([OnlineWorker; 2], [ConfirmedView; 2]) {
        let mut workers = [
            OnlineWorker::connect(self.addr, 1).unwrap(),
            OnlineWorker::connect(self.addr, 2).unwrap(),
        ];
        let views = [ready(&mut workers[0]).await, ready(&mut workers[1]).await];
        assert_ne!(views[0].assigned_side, views[1].assigned_side);
        assert_eq!(views[0].key, views[1].key);
        assert_eq!(views[0].state_digest, views[1].state_digest);
        (workers, views)
    }

    async fn stop(self) {
        self.task.abort();
        assert!(self.task.await.unwrap_err().is_cancelled());
    }
}

fn local(side: Side, held: bool) -> PlayerInput {
    PlayerInput {
        longbow: side == Side::One && held,
        aim_angle: Some(if side == Side::One {
            -std::f32::consts::FRAC_PI_2
        } else {
            std::f32::consts::FRAC_PI_2
        }),
        ..PlayerInput::empty()
    }
}

#[tokio::test]
async fn workers_play_three_confirmed_rounds_and_authorize_rematch() {
    let server = Server::start().await;
    let (mut workers, mut views) = server.pair().await;
    let seed = views[0].snapshot.seed;
    for round in 1..=3u8 {
        let mut terminal = false;
        for tick in 1..=u64::from(LONGBOW_CHARGE_FRAMES) + 60 {
            let held = tick <= u64::from(LONGBOW_CHARGE_FRAMES);
            workers[0]
                .try_submit(local(views[0].assigned_side, held))
                .unwrap();
            assert_eq!(
                workers[0].try_submit(PlayerInput::empty()),
                Err(CommandError::WrongPhase)
            );
            if tick == 1 && round == 1 {
                sleep(Duration::from_millis(30)).await;
                assert!(
                    workers[0].try_event().is_none(),
                    "cannot confirm without peer input"
                );
            }
            workers[1]
                .try_submit(local(views[1].assigned_side, held))
                .unwrap();
            views = [frame(&mut workers[0]).await, frame(&mut workers[1]).await];
            assert_eq!(views[0].key, views[1].key);
            assert_eq!(views[0].key.frame, tick);
            assert_eq!(views[0].key.generation, u64::from(round - 1));
            assert_eq!(views[0].snapshot, views[1].snapshot);
            assert_eq!(views[0].state_digest, views[1].state_digest);
            assert_eq!(views[0].tactical_openings, views[1].tactical_openings);
            if let Some(result) = views[0].snapshot.round_result {
                assert_eq!(result.player_one_wins(), round);
                assert_eq!(result.match_complete(), round == 3);
                terminal = true;
                break;
            }
        }
        assert!(terminal);
        for worker in &workers {
            assert_eq!(worker.phase(), ClientPhase::Terminal);
        }
        workers[0].try_reset().unwrap();
        sleep(Duration::from_millis(30)).await;
        assert!(
            workers[0].try_event().is_none(),
            "unilateral reset cannot commit"
        );
        workers[1].try_reset().unwrap();
        for (worker, view) in workers.iter_mut().zip(&mut views) {
            let Event::Reset(reset) = next(worker).await else {
                panic!("expected confirmed reset")
            };
            assert_eq!(reset.key.generation, u64::from(round));
            assert_eq!(reset.key.frame, 0);
            assert_eq!(
                reset.snapshot.seed,
                if round == 3 {
                    seed.wrapping_add(1)
                } else {
                    seed
                }
            );
            assert_eq!(
                reset.snapshot.score.player_one_wins,
                if round == 3 { 0 } else { round }
            );
            assert!(reset.snapshot.events.is_empty());
            *view = reset;
        }
        assert_eq!(views[0].state_digest, views[1].state_digest);
    }
    workers[0].stop();
    finish(&mut workers[0], CloseReason::Cancelled).await;
    finish(&mut workers[1], CloseReason::Remote(Code::PeerDisconnected)).await;
    server.stop().await;
}

#[tokio::test]
async fn cancel_during_pending_frame_releases_pair_and_admits_new_session() {
    let server = Server::start().await;
    let (mut workers, views) = server.pair().await;
    let old_id = views[0].key.session_id;
    assert_eq!(workers[0].try_reset(), Err(CommandError::WrongPhase));
    assert_eq!(
        workers[0].try_submit(PlayerInput {
            intercept_aim: true,
            ..PlayerInput::empty()
        }),
        Err(CommandError::InvalidInput)
    );
    assert_eq!(
        workers[0].try_submit(PlayerInput {
            aim_angle: Some(f32::INFINITY),
            ..PlayerInput::empty()
        }),
        Err(CommandError::InvalidInput)
    );
    workers[0].try_submit(PlayerInput::empty()).unwrap();
    workers[0].stop();
    workers[0].stop();
    finish(&mut workers[0], CloseReason::Cancelled).await;
    finish(&mut workers[1], CloseReason::Remote(Code::PeerDisconnected)).await;
    let (mut workers, views) = server.pair().await;
    assert_ne!(views[0].key.session_id, old_id);
    workers[0].stop();
    finish(&mut workers[0], CloseReason::Cancelled).await;
    finish(&mut workers[1], CloseReason::Remote(Code::PeerDisconnected)).await;
    server.stop().await;
}

#[test]
fn rejects_nonloopback_and_zero_port_before_starting() {
    for endpoint in ["0.0.0.0:4100", "192.0.2.1:4100", "127.0.0.1:0"] {
        assert!(
            matches!(OnlineWorker::connect(endpoint.parse().unwrap(), 1),
            Err(e) if e.kind() == io::ErrorKind::InvalidInput)
        );
    }
}

async fn listener() -> (TcpListener, OnlineWorker) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let worker = OnlineWorker::connect(listener.local_addr().unwrap(), 7).unwrap();
    (listener, worker)
}

async fn send(socket: &mut TcpStream, message: Message) {
    let bytes = online::encode(message).unwrap();
    timeout(BUDGET, socket.write_all(&bytes))
        .await
        .unwrap()
        .unwrap();
}

async fn read(socket: &mut TcpStream) -> Message {
    timeout(BUDGET, async {
        let mut header = [0; online::HEADER_LEN];
        socket.read_exact(&mut header).await.unwrap();
        let size = online::envelope_len(header).unwrap();
        let mut bytes = vec![0; size];
        bytes[..header.len()].copy_from_slice(&header);
        socket.read_exact(&mut bytes[header.len()..]).await.unwrap();
        online::decode(&bytes).unwrap()
    })
    .await
    .unwrap()
}

async fn receive_eof(socket: &mut TcpStream) {
    let mut byte = [0];
    match timeout(BUDGET, socket.read(&mut byte)).await.unwrap() {
        Ok(0) => {}
        Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
        other => panic!("expected EOF or reset: {other:?}"),
    }
}

async fn fake_ready(listener: TcpListener, rounds: u8) -> TcpStream {
    let (mut socket, _) = listener.accept().await.unwrap();
    assert_eq!(
        read(&mut socket).await,
        Message::Hello(Hello {
            protocol_version: 1,
            client_nonce: 7,
            rules_version: 1,
        })
    );
    send(
        &mut socket,
        Message::SessionReady(SessionReady {
            session_id: FAKE_ID,
            generation: 0,
            seed: FAKE_SEED,
            arena: Arena::Open,
            rounds_to_win: rounds,
            fixed_rate: 60,
            deadline_policy: DeadlinePolicy::FiveSeconds,
            assigned_side: Side::One,
        }),
    )
    .await;
    assert_eq!(
        read(&mut socket).await,
        Message::ReadyAck {
            session_id: FAKE_ID,
            generation: 0,
        }
    );
    socket
}

fn ready_ack() -> Message {
    Message::ReadyAck {
        session_id: FAKE_ID,
        generation: 0,
    }
}

#[tokio::test]
async fn wrong_handshake_confirmation_never_publishes_ready() {
    let (listener, mut worker) = listener().await;
    let server = tokio::spawn(async move {
        let mut socket = fake_ready(listener, 3).await;
        send(
            &mut socket,
            Message::ReadyAck {
                session_id: 43,
                generation: 0,
            },
        )
        .await;
        receive_eof(&mut socket).await;
    });
    finish(&mut worker, CloseReason::Protocol(Code::IdentityMismatch)).await;
    server.await.unwrap();
}

#[tokio::test]
async fn malformed_oversized_header_and_truncated_payload_are_fatal() {
    for bytes in [vec![0x20, 0x04, 0x01], vec![0x11, 0, 38, 0]] {
        let (listener, mut worker) = listener().await;
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = read(&mut socket).await;
            socket.write_all(&bytes).await.unwrap();
            socket.shutdown().await.unwrap();
            receive_eof(&mut socket).await;
        });
        finish(&mut worker, CloseReason::Protocol(Code::MalformedEnvelope)).await;
        server.await.unwrap();
    }
}

async fn fake_pair(socket: &mut TcpStream) -> FrameKey {
    let Message::Input(own) = read(socket).await else {
        panic!("expected local input")
    };
    assert_eq!(own.side, Side::One);
    let peer = Input {
        key: own.key,
        side: Side::Two,
        intent: CanonicalInput::new(0, 0x4000).unwrap(),
    };
    send(socket, Message::Input(own)).await;
    send(socket, Message::Input(peer)).await;
    own.key
}

#[tokio::test]
async fn forged_own_echo_and_wrong_frame_are_rejected() {
    for variant in 0..3 {
        let (listener, mut worker) = listener().await;
        let server = tokio::spawn(async move {
            let mut socket = fake_ready(listener, 3).await;
            send(&mut socket, ready_ack()).await;
            let Message::Input(mut own) = read(&mut socket).await else {
                panic!("expected input")
            };
            match variant {
                0 => own.intent = CanonicalInput::new(8, 0).unwrap(),
                1 => own.key.frame += 1,
                _ => own.side = Side::Two,
            }
            send(&mut socket, Message::Input(own)).await;
            receive_eof(&mut socket).await;
        });
        ready(&mut worker).await;
        worker.try_submit(PlayerInput::empty()).unwrap();
        let reason = [
            Code::ConflictingDuplicate,
            Code::FrameOrder,
            Code::InvalidSide,
        ][variant];
        finish(&mut worker, CloseReason::Protocol(reason)).await;
        server.await.unwrap();
    }
}

#[tokio::test]
async fn frame_is_not_published_before_matching_digest_confirmation() {
    let (listener, mut worker) = listener().await;
    let (report_tx, report_rx) = tokio::sync::oneshot::channel();
    let (allow_tx, allow_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let mut socket = fake_ready(listener, 3).await;
        send(&mut socket, ready_ack()).await;
        let key = fake_pair(&mut socket).await;
        let Message::FrameReport(mut report) = read(&mut socket).await else {
            panic!("expected report")
        };
        assert_eq!(report.key, key);
        report_tx.send(()).unwrap();
        allow_rx.await.unwrap();
        report.state_digest ^= 1;
        send(&mut socket, Message::FrameResult(report)).await;
        receive_eof(&mut socket).await;
    });
    let initial = ready(&mut worker).await;
    worker.try_submit(PlayerInput::empty()).unwrap();
    report_rx.await.unwrap();
    assert_eq!(initial.key.frame, 0);
    assert_eq!(worker.phase(), ClientPhase::WaitingFrame);
    assert!(worker.try_event().is_none());
    allow_tx.send(()).unwrap();
    finish(&mut worker, CloseReason::Protocol(Code::DigestMismatch)).await;
    server.await.unwrap();
}

#[tokio::test]
async fn terminal_result_and_reset_commit_are_checked_before_publication() {
    for bad_round in [true, false] {
        let (listener, mut worker) = listener().await;
        let server = tokio::spawn(async move {
            let mut socket = fake_ready(listener, 1).await;
            send(&mut socket, ready_ack()).await;
            loop {
                let key = fake_pair(&mut socket).await;
                let Message::FrameReport(report) = read(&mut socket).await else {
                    panic!("expected report")
                };
                assert_eq!(report.key, key);
                if !report.terminal {
                    send(&mut socket, Message::FrameResult(report)).await;
                    continue;
                }
                let Message::RoundResult(mut round) = read(&mut socket).await else {
                    panic!("expected result")
                };
                send(&mut socket, Message::FrameResult(report)).await;
                if bad_round {
                    round.winner = Side::Two;
                    round.score_one = 0;
                    round.score_two = 1;
                }
                send(&mut socket, Message::RoundResult(round)).await;
                if bad_round {
                    break;
                }
                let Message::ResetRequest(request) = read(&mut socket).await else {
                    panic!("expected reset request")
                };
                assert_eq!(request.key, key);
                assert_eq!(request.transition, online::Transition::Rematch);
                assert_eq!(request.seed, Some(FAKE_SEED + 1));
                send(&mut socket, Message::ResetRequest(request)).await;
                let Message::ResetAck(ack) = read(&mut socket).await else {
                    panic!("expected ack")
                };
                send(
                    &mut socket,
                    Message::ResetCommit(online::ResetCommit {
                        session_id: FAKE_ID,
                        next_generation: ack.next_generation,
                        transition: ack.transition,
                        seed: FAKE_SEED + 2,
                    }),
                )
                .await;
                break;
            }
            receive_eof(&mut socket).await;
        });
        let view = ready(&mut worker).await;
        let mut ended = false;
        for tick in 1..=u64::from(LONGBOW_CHARGE_FRAMES) + 60 {
            worker
                .try_submit(local(
                    view.assigned_side,
                    tick <= u64::from(LONGBOW_CHARGE_FRAMES),
                ))
                .unwrap();
            match next(&mut worker).await {
                Event::Frame(frame) if frame.snapshot.round_result.is_some() => {
                    assert!(!bad_round, "invalid terminal confirmation was published");
                    worker.try_reset().unwrap();
                    finish(&mut worker, CloseReason::Protocol(Code::ResetNotAuthorized)).await;
                    ended = true;
                    break;
                }
                Event::Frame(_) => {}
                Event::Closed(reason) => {
                    assert!(bad_round);
                    assert_eq!(reason, CloseReason::Protocol(Code::DigestMismatch));
                    ended = true;
                    break;
                }
                event => panic!("unexpected event {event:?}"),
            }
        }
        assert!(ended);
        server.await.unwrap();
    }
}

#[tokio::test]
async fn close_after_ready_preserves_event_order_and_idle_disconnect() {
    let (listener, mut worker) = listener().await;
    let server = tokio::spawn(async move {
        let mut socket = fake_ready(listener, 3).await;
        let bytes: Vec<u8> = [ready_ack(), Message::Disconnect(Code::Timeout)]
            .into_iter()
            .flat_map(|m| online::encode(m).unwrap())
            .collect();
        socket.write_all(&bytes).await.unwrap();
        receive_eof(&mut socket).await;
    });
    timeout(BUDGET, async {
        while !worker.is_finished() {
            sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();
    assert!(matches!(worker.try_event(), Some(Event::Ready(_))));
    finish(&mut worker, CloseReason::Remote(Code::Timeout)).await;
    server.await.unwrap();
}

#[tokio::test]
async fn cancellation_during_handshake_closes_socket_without_waiting_for_timeout() {
    let (listener, mut worker) = listener().await;
    let (mut socket, _) = listener.accept().await.unwrap();
    assert!(matches!(read(&mut socket).await, Message::Hello(_)));
    worker.stop();
    receive_eof(&mut socket).await;
    finish(&mut worker, CloseReason::Cancelled).await;
}
