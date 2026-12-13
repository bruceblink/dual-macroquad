//! Window-facing online mode. The worker owns rules and TCP; this layer owns
//! input sampling, confirmed presentation and a bounded submit cadence.
use std::net::SocketAddr;

use dual_net_client::{ClientPhase, CloseReason, CommandError, ConfirmedView, Event, OnlineWorker};
use dual_sim::{ARENA_HEIGHT, ARENA_WIDTH, ArenaKind, FPS, PlayerInput, Side, Vec2 as WorldVec2};
use macroquad::prelude::*;

use crate::{
    combat_feedback::CombatFeedback,
    effects::VisualEffects,
    hud::TacticalFeedback,
    local_input::{LocalInput, PhysicalFrame},
    match_flow::GameMode,
    renderer::{self, HudState},
    runtime::RuntimeAudio,
    settings::AudioSettings,
    viewport::{Viewport, point_in_button},
};

const STEP: f32 = 1.0 / FPS as f32;
const LEAVE_CENTER: WorldVec2 = WorldVec2::new(1180.0, 44.0);
const LEAVE_WIDTH: f32 = 152.0;
const LEAVE_HEIGHT: f32 = 40.0;

/// The local clock schedules requests only. Retain at most one tick of debt
/// after a submit, including fractional carry;
/// network confirmation, never elapsed render time, advances the rules.
#[derive(Default)]
struct SubmitClock(f32);

impl SubmitClock {
    fn advance(&mut self, seconds: f32) {
        let seconds = if seconds.is_finite() {
            seconds.clamp(0.0, 0.25)
        } else {
            0.0
        };
        self.0 = (self.0 + seconds).min(2.0 * STEP);
    }

    fn due(&self) -> bool {
        self.0 >= STEP
    }

    fn consume(&mut self) {
        self.0 = (self.0 - STEP).clamp(0.0, STEP);
    }

    fn reset(&mut self) {
        self.0 = 0.0;
    }
}

pub(super) struct OnlineRuntime {
    worker: Option<OnlineWorker>,
    endpoint: String,
    confirmed: Option<ConfirmedView>,
    failure: Option<String>,
    leaving: bool,
    clock: SubmitClock,
    input: LocalInput,
    effects: VisualEffects,
    combat: CombatFeedback,
    tactical: TacticalFeedback,
    audio_settings: AudioSettings,
    status: String,
}

impl OnlineRuntime {
    pub(super) fn connect(endpoint: String, audio_settings: AudioSettings) -> Self {
        let result = endpoint
            .parse::<SocketAddr>()
            .map_err(|_| "Invalid Relay address (expected IP:port)".to_owned())
            .and_then(|addr| {
                OnlineWorker::connect(addr, u64::from(std::process::id()))
                    .map_err(|error| error.to_string())
            });
        let (worker, failure) = match result {
            Ok(worker) => (Some(worker), None),
            Err(error) => (None, Some(error)),
        };
        Self {
            worker,
            endpoint,
            failure,
            confirmed: None,
            leaving: false,
            clock: SubmitClock::default(),
            input: LocalInput::default(),
            effects: VisualEffects::default(),
            combat: CombatFeedback::default(),
            tactical: TacticalFeedback::default(),
            audio_settings,
            status: String::new(),
        }
    }

    fn phase(&self) -> ClientPhase {
        self.worker
            .as_ref()
            .map_or(ClientPhase::Closed, OnlineWorker::phase)
    }

    fn fail(&mut self, reason: String, audio: &mut impl RuntimeAudio) {
        self.failure = Some(reason);
        self.clock.reset();
        self.input = LocalInput::default();
        audio.clear();
        if let Some(worker) = &mut self.worker {
            worker.stop();
        }
    }

    fn clear_round(&mut self, audio: &mut impl RuntimeAudio) {
        self.clock.reset();
        self.input = LocalInput::default();
        self.effects.clear();
        self.combat.clear();
        self.tactical.clear();
        audio.clear();
    }

    /// The sole presentation event consumption boundary. No render-time replay.
    fn consume(&mut self, event: Event, audio: &mut impl RuntimeAudio) -> bool {
        match event {
            Event::Ready(view) | Event::Reset(view) => {
                eprintln!(
                    "Dual online ready: side={} generation={} frame={} session={:032x} seed={} digest={:016x} score={}:{}",
                    view.assigned_side as u8 + 1,
                    view.key.generation,
                    view.key.frame,
                    view.key.session_id,
                    view.snapshot.seed,
                    view.state_digest,
                    view.snapshot.score.player_one_wins,
                    view.snapshot.score.player_two_wins,
                );
                self.clear_round(audio);
                self.confirmed = Some(view);
                true
            }
            Event::Frame(view) => {
                self.effects.advance(&view.snapshot);
                self.combat.record(&view.snapshot);
                self.tactical.record(&view.snapshot.events);
                audio.play_events(&view.snapshot.events);
                if let Some(result) = view.snapshot.round_result {
                    eprintln!(
                        "Dual online terminal: generation={} frame={} score={}:{} complete={} digest={:016x}",
                        view.key.generation,
                        view.key.frame,
                        result.player_one_wins(),
                        result.player_two_wins(),
                        result.match_complete(),
                        view.state_digest,
                    );
                    self.input = LocalInput::default();
                    self.clock.reset();
                }
                self.confirmed = Some(view);
                false
            }
            Event::Closed(reason) => {
                eprintln!("Dual online closed: {reason}");
                // Preserve the first local failure rather than replacing it with
                // the cancellation event caused by fail().
                if self.failure.is_none() && !self.leaving {
                    self.failure = Some(close_label(reason));
                }
                self.input = LocalInput::default();
                self.clock.reset();
                audio.clear();
                false
            }
        }
    }

    fn request_leave(&mut self, audio: &mut impl RuntimeAudio) {
        if self.leaving {
            return;
        }
        self.leaving = true;
        self.clock.reset();
        self.input = LocalInput::default();
        audio.clear();
        if let Some(worker) = &mut self.worker {
            worker.stop();
        }
    }

    /// Return true only after explicit leave and worker thread completion.
    /// Keep polling even when unfocused; do not treat focus loss as a pause.
    pub(super) fn advance(
        &mut self,
        seconds: f32,
        focused: bool,
        focus_lost: bool,
        frame: PhysicalFrame,
        audio: &mut impl RuntimeAudio,
    ) -> bool {
        let seconds = if seconds.is_finite() {
            seconds.clamp(0.0, 0.25)
        } else {
            0.0
        };
        let accepts = focused && !focus_lost;
        let leave = accepts
            && (frame.is_pressed(KeyCode::Escape)
                || frame.is_pressed(KeyCode::Tab)
                || frame.click_point().is_some_and(|point| {
                    point_in_button(point, LEAVE_CENTER, LEAVE_WIDTH, LEAVE_HEIGHT)
                }));
        let reset = accepts && frame.is_pressed(KeyCode::R);
        if leave {
            self.request_leave(audio);
        }

        let mut fresh_round = false;
        let mut fresh_frame = false;
        // At most one confirmed view and one closure can be pending. Consume
        // both before submitting, preserving the worker's ordered delivery.
        for _ in 0..2 {
            let Some(event) = self.worker.as_mut().and_then(OnlineWorker::try_event) else {
                break;
            };
            fresh_frame |= matches!(event, Event::Frame(_));
            fresh_round |= self.consume(event, audio);
        }
        if self.leaving {
            return self.worker.as_ref().is_none_or(OnlineWorker::is_finished);
        }
        if self.failure.is_some() || self.phase() == ClientPhase::Closed {
            return false;
        }
        audio.set_volume(self.audio_settings.volume());
        let phase = self.phase();
        let active = matches!(
            phase,
            ClientPhase::ReadyForFrame | ClientPhase::WaitingFrame
        );

        // Preserve local keyboard focus isolation. While a network frame is
        // outstanding, retain at most one shortbow edge; do not generate debt.
        self.input.sample(
            accepts && active && !fresh_round,
            GameMode::VersusAi,
            phase == ClientPhase::WaitingFrame,
            frame,
        );
        if !fresh_frame {
            self.combat.advance(seconds, false);
            self.effects.advance_presentation(seconds);
        }
        self.tactical.advance(seconds, false);

        if reset && phase == ClientPhase::Terminal && !self.combat.lethal_freezing() {
            let result = self.worker.as_mut().expect("live worker").try_reset();
            if result.is_ok() {
                let key = self.confirmed.as_ref().expect("terminal view").key;
                eprintln!(
                    "Dual online reset requested: generation={} frame={}",
                    key.generation, key.frame
                );
            }
            self.check_command(result, audio);
        }
        if active {
            self.clock.advance(seconds);
            if phase == ClientPhase::ReadyForFrame && self.clock.due() {
                let view = self.confirmed.as_ref().expect("ready view");
                let side = match view.assigned_side {
                    dual_protocol::online::Side::One => Side::One,
                    dual_protocol::online::Side::Two => Side::Two,
                };
                let input = if accepts && !fresh_round {
                    self.input.next_online_input(&view.snapshot, side)
                } else {
                    PlayerInput::empty()
                };
                let result = self.worker.as_mut().expect("live worker").try_submit(input);
                self.clock.consume();
                self.check_command(result, audio);
            }
        } else {
            self.clock.reset();
        }
        false
    }

    fn check_command(&mut self, result: Result<(), CommandError>, audio: &mut impl RuntimeAudio) {
        match result {
            Ok(()) | Err(CommandError::Closed) => {
                // A closed command channel races with the worker's one-shot
                // reason. Preserve that reason rather than masking it here.
            }
            Err(error) => self.fail(format!("Local command rejected: {error:?}"), audio),
        }
    }

    pub(super) fn draw(&mut self, viewport: Viewport) {
        let phase = self.phase();
        if self.leaving || self.failure.is_some() || self.confirmed.is_none() {
            let title = if self.leaving {
                "LEAVING ONLINE MATCH"
            } else if self.failure.is_some() {
                "ONLINE MATCH CLOSED"
            } else {
                "CONNECTING TO RELAY"
            };
            let detail = self.failure.as_deref().unwrap_or(if self.leaving {
                "Closing network connection..."
            } else {
                "Waiting for a second player and handshake"
            });
            draw_connection_screen(viewport, title, detail, &self.endpoint);
            return;
        }
        let view = self.confirmed.as_ref().expect("confirmed view");
        self.status = format!(
            "ONLINE P{} | ROUND GENERATION {} | FRAME {} | {}",
            view.assigned_side as u8 + 1,
            view.key.generation,
            view.key.frame,
            match phase {
                ClientPhase::ReadyForFrame => "READY",
                ClientPhase::WaitingFrame => "WAITING FOR PEER",
                ClientPhase::Terminal => "BOTH PLAYERS PRESS R",
                ClientPhase::WaitingReset => "WAITING FOR RESET",
                _ => "CONNECTING",
            }
        );
        renderer::draw_snapshot(
            &view.snapshot,
            &self.effects,
            viewport,
            HudState {
                mode_label: "ONLINE",
                arena: match view.arena {
                    dual_protocol::online::Arena::Open => ArenaKind::Open,
                    dual_protocol::online::Arena::CentralCover => ArenaKind::CentralCover,
                },
                game_mode: GameMode::LocalTwoPlayer,
                paused: false,
                settings_open: false,
                mode_menu: None,
                audio_volume_label: self.audio_settings.label(),
                tactical_feedback: self.tactical.display(view.snapshot.round_result.is_some()),
                round_countdown: None,
                tactical_openings: view.tactical_openings,
                combat_feedback: &self.combat,
                online_status: Some(&self.status),
                online_can_reset: phase == ClientPhase::Terminal,
            },
        );
    }
}

fn close_label(reason: CloseReason) -> String {
    match reason {
        CloseReason::Cancelled => "Connection cancelled".to_owned(),
        CloseReason::Remote(code) => format!("Relay disconnected: {code:?}"),
        CloseReason::Protocol(code) => format!("Protocol rejected: {code:?}"),
        CloseReason::Transport(kind) => format!("Network error: {kind:?}"),
        CloseReason::Timeout => "Network deadline expired".to_owned(),
        CloseReason::UiBackpressure => "Window event queue full".to_owned(),
        CloseReason::WorkerLost => "Network worker stopped unexpectedly".to_owned(),
    }
}

fn draw_connection_screen(viewport: Viewport, title: &str, detail: &str, endpoint: &str) {
    draw_rectangle(
        viewport.left,
        viewport.top,
        viewport.logical_size(ARENA_WIDTH),
        viewport.logical_size(ARENA_HEIGHT),
        Color::from_rgba(8, 12, 18, 255),
    );
    for (label, y, size, color) in [
        (title, 240.0, 36.0, WHITE),
        (detail, 320.0, 22.0, LIGHTGRAY),
        (endpoint, 370.0, 18.0, LIGHTGRAY),
        ("ESC / TAB to return to local game", 440.0, 20.0, GOLD),
    ] {
        let size = viewport.logical_size(size);
        let center = viewport.world_to_screen(WorldVec2::new(640.0, y));
        let measurement = measure_text(label, None, size as u16, 1.0);
        draw_text(
            label,
            center.x - measurement.width * 0.5,
            center.y,
            size,
            color,
        );
    }
    renderer::draw_menu_button(
        viewport,
        LEAVE_CENTER,
        LEAVE_WIDTH,
        LEAVE_HEIGHT,
        "LEAVE / ESC",
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_clock_never_accumulates_more_than_one_frame() {
        let mut clock = SubmitClock::default();
        clock.advance(STEP / 2.0);
        assert!(!clock.due());
        clock.advance(10.0);
        assert!(clock.due());
        for _ in 0..120 {
            clock.advance(0.25);
        }
        clock.consume();
        assert!(clock.due()); // one carried tick, never an unbounded backlog
        clock.consume();
        assert!(!clock.due());
        clock.advance(f32::NAN);
        assert!(!clock.due());
        clock.advance(STEP);
        assert!(clock.due());
    }

    #[test]
    fn fractional_render_time_is_not_lost_on_submit() {
        let mut clock = SubmitClock::default();
        let mut requests = 0;
        for _ in 0..120 {
            clock.advance(STEP * 0.5);
            if clock.due() {
                clock.consume();
                requests += 1;
            }
        }
        assert_eq!(requests, 60);
        let mut clock = SubmitClock::default();
        let mut requests = 0;
        for _ in 0..100 {
            clock.advance(STEP * 0.99);
            if clock.due() {
                clock.consume();
                requests += 1;
            }
        }
        assert!((98..=99).contains(&requests), "{requests}");
    }

    #[derive(Default)]
    struct RecordedAudio {
        clears: usize,
        events: Vec<dual_sim::SimEvent>,
    }

    impl RuntimeAudio for RecordedAudio {
        fn set_volume(&mut self, _: f32) {}
        fn clear(&mut self) {
            self.clears += 1;
        }
        fn play_events(&mut self, events: &[dual_sim::SimEvent]) {
            self.events.extend_from_slice(events);
        }
    }

    fn confirmed(sim: &dual_sim::Simulation, generation: u64) -> ConfirmedView {
        ConfirmedView {
            key: dual_protocol::online::FrameKey {
                session_id: 1,
                generation,
                frame: sim.frame(),
            },
            assigned_side: dual_protocol::online::Side::Two,
            arena: dual_protocol::online::Arena::Open,
            state_digest: sim.state_digest_v1(),
            snapshot: sim.snapshot(),
            tactical_openings: [false; 2],
        }
    }

    #[test]
    fn only_confirmed_events_feed_audio_and_reset_clears_presentation() {
        let mut runtime = OnlineRuntime::connect("invalid".to_owned(), AudioSettings::default());
        runtime.failure = None;
        let mut audio = RecordedAudio::default();
        let mut sim = dual_sim::Simulation::new(dual_sim::SimulationConfig::default(), 1);
        assert!(runtime.consume(Event::Ready(confirmed(&sim, 0)), &mut audio));
        sim.step([
            PlayerInput {
                shortbow: true,
                ..PlayerInput::empty()
            },
            PlayerInput::empty(),
        ]);
        let view = confirmed(&sim, 0);
        assert!(!view.snapshot.events.is_empty());
        assert!(!runtime.consume(Event::Frame(view.clone()), &mut audio));
        let count = audio.events.len();
        assert_eq!(audio.events, view.snapshot.events);
        for _ in 0..10 {
            assert_eq!(runtime.confirmed.as_ref(), Some(&view));
            runtime.advance(STEP, false, false, PhysicalFrame::default(), &mut audio);
        }
        assert_eq!(audio.events.len(), count);
        sim.reset_round();
        assert!(runtime.consume(Event::Reset(confirmed(&sim, 1)), &mut audio));
        assert_eq!(runtime.confirmed.as_ref().unwrap().key.frame, 0);
        assert_eq!(runtime.confirmed.as_ref().unwrap().key.generation, 1);
        assert_eq!(audio.clears, 2);
    }

    #[test]
    fn invalid_endpoint_and_explicit_leave_do_not_start_another_worker() {
        let mut runtime =
            OnlineRuntime::connect("192.0.2.1:4100".to_owned(), AudioSettings::default());
        assert!(runtime.failure.is_some());
        assert!(runtime.worker.is_none());
        let mut audio = RecordedAudio::default();
        assert!(!runtime.advance(
            STEP,
            false,
            false,
            PhysicalFrame::test_input(&[KeyCode::Escape], None),
            &mut audio
        ));
        assert!(runtime.advance(
            STEP,
            true,
            false,
            PhysicalFrame::test_input(&[KeyCode::Escape], None),
            &mut audio
        ));
        assert!(runtime.leaving);
    }
}
