use macroquad::prelude::*;

mod aim_feedback;
mod audio_feedback;
mod combat_feedback;
mod effects;
mod frame_clock;
mod hud;
mod local_input;
mod match_flow;
mod mode_menu;
mod online_runtime;
mod renderer;
mod runtime;
mod settings;
mod settings_store;
mod viewport;
mod window_ui;

use audio_feedback::AudioFeedback;
use local_input::WindowInputEvents;
use mode_menu::MenuAction;
use online_runtime::OnlineRuntime;
use runtime::{ClientRuntime, Command, RuntimeFrame};
use settings_store::SettingsStore;
use viewport::Viewport;

fn window_conf() -> Conf {
    Conf {
        window_title: "Dual".to_owned(),
        window_width: 1920,
        window_height: 1080,
        window_resizable: true,
        high_dpi: true,
        ..Default::default()
    }
}

/// Window adapter only: sample, advance runtime, render immutable view, present.
#[macroquad::main(window_conf)]
async fn main() {
    let mut settings = SettingsStore::open();
    let audio = AudioFeedback::start();
    let mut runtime = ClientRuntime::with_audio_settings(settings.settings());
    let mut online: Option<OnlineRuntime> = None;
    let mut window_input = WindowInputEvents::default();
    let subscriber = macroquad::input::utils::register_input_subscriber();

    loop {
        let seconds = get_frame_time();
        let viewport = Viewport::from_window();
        window_input.begin_frame();
        macroquad::input::utils::repeat_all_miniquad_input(&mut window_input, subscriber);
        let focus_lost = window_input.take_lost_focus();
        let focused = window_input.focused();
        let input = window_input.frame(viewport);
        let mut audio_port = audio.as_ref();
        if let Some(active) = &mut online {
            if active.advance(seconds, focused, focus_lost, input, &mut audio_port) {
                online = None;
            }
        } else {
            let command = if focused && !focus_lost {
                window_ui::command(runtime.ui_state(), &input)
            } else {
                None
            };
            if matches!(
                command,
                Some(Command::ConnectOnline | Command::Mode(MenuAction::ConnectOnline))
            ) {
                let settings = runtime.suspend_for_online(&mut audio_port);
                let endpoint = std::env::var("DUAL_RELAY_ADDR")
                    .unwrap_or_else(|_| "127.0.0.1:4100".to_owned());
                online = Some(OnlineRuntime::connect(endpoint, settings));
            } else {
                runtime.advance(
                    RuntimeFrame {
                        seconds,
                        focused,
                        focus_lost,
                        command,
                        input,
                    },
                    &mut audio_port,
                );
            }
        }
        if let Err(error) = settings.save_if_changed(runtime.audio_settings()) {
            eprintln!("Dual settings save failed; using in-memory preference: {error}");
        }
        clear_background(Color::from_rgba(24, 28, 36, 255));
        if let Some(active) = &mut online {
            active.draw(viewport);
        } else {
            let view = runtime.view();
            renderer::draw_snapshot(&view.snapshot, view.effects, viewport, view.hud);
        }
        next_frame().await;
    }
}
