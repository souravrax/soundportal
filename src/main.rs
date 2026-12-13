#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod audio;
mod bluetooth;
mod config;
mod tray;
mod ui;

use crate::audio::AudioEngine;
use crate::config::{AppConfig, BackdropStyle};
use crate::tray::{TrayAction, TrayManager};
use crate::ui::PortalView;
use gpui_kit::component::theme::Theme;
use gpui_kit::{
    AnyWindowHandle, App, Bounds, Global, TitlebarOptions, Window, WindowBackgroundAppearance,
    WindowBounds, WindowDecorations, WindowOptions, prelude::*, px, size, transparent_black,
};
use std::time::Duration;

pub struct PortalRuntime {
    pub config: AppConfig,
    pub engine: AudioEngine,
    pub tray: TrayManager,
    pub window: Option<AnyWindowHandle>,
}

impl Global for PortalRuntime {}

pub fn apply_backdrop(backdrop: BackdropStyle, window: &mut Window, cx: &mut App) {
    Theme::sync_system_appearance(Some(window), cx);
    if backdrop != BackdropStyle::Opaque {
        Theme::update(cx, |theme| {
            theme.colors.background = transparent_black();
        });
    }
    window.set_background_appearance(WindowBackgroundAppearance::Opaque);
    window.set_background_appearance(backdrop.to_gpui());
}

fn open_or_focus_portal(cx: &mut App) {
    if let Some(handle) = cx.global::<PortalRuntime>().window {
        let activated = handle.update(cx, |_, window, cx| {
            window.activate_window();
            cx.activate(true);
        });
        if activated.is_ok() {
            return;
        }
    }

    let backdrop = cx.global::<PortalRuntime>().config.backdrop;
    let bounds = Bounds::centered(None, size(px(340.0), px(420.0)), cx);

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(310.0), px(340.0))),
        titlebar: Some(TitlebarOptions {
            title: Some("SoundPortal".into()),
            appears_transparent: false,
            ..Default::default()
        }),
        window_decorations: Some(WindowDecorations::Server),
        window_background: backdrop.to_gpui(),
        is_movable: true,
        is_resizable: true,
        is_minimizable: true,
        focus: true,
        show: true,
        ..Default::default()
    };

    gpui_kit::open_window(options, cx, move |window, cx| {
        apply_backdrop(backdrop, window, cx);
        cx.new(|cx| PortalView::new(window, cx))
    })
    .detach_and_log_err(cx);

    cx.activate(true);
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);

            let config = AppConfig::load();
            let engine = AudioEngine::start(config.clone());
            let tray = TrayManager::new(config.tray_enabled);
            let snap = engine.snapshot();
            tray.update_status(config.keep_alive_enabled, snap.active_kept_count);

            cx.set_global(PortalRuntime {
                config,
                engine,
                tray,
                window: None,
            });

            cx.on_window_closed(|cx, _window_id| {
                let no_windows = cx.windows().is_empty();
                let should_quit = {
                    let runtime = cx.global_mut::<PortalRuntime>();
                    if no_windows {
                        runtime.window = None;
                    }
                    no_windows && !runtime.config.tray_enabled
                };
                if should_quit {
                    cx.global::<PortalRuntime>().engine.shutdown();
                    cx.quit();
                }
            })
            .detach();

            open_or_focus_portal(cx);

            // Poll system tray clicks & context menu events cleanly on GPUI's loop.
            cx.spawn(async move |cx| {
                let mut tick: u32 = 0;
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(120))
                        .await;
                    tick = tick.wrapping_add(1);

                    let _ = cx.update(|cx| {
                        if cx.global::<PortalRuntime>().window.is_none()
                            && let Some(any_win) = cx.windows().into_iter().next()
                        {
                            cx.global_mut::<PortalRuntime>().window = Some(any_win);
                        }

                        let actions = cx.global::<PortalRuntime>().tray.poll_actions();
                        for action in actions {
                            match action {
                                TrayAction::ShowWindow => open_or_focus_portal(cx),
                                TrayAction::PulseAll => {
                                    cx.global::<PortalRuntime>().engine.pulse_all();
                                }
                                TrayAction::TogglePause => {
                                    let runtime = cx.global_mut::<PortalRuntime>();
                                    runtime.config.keep_alive_enabled =
                                        !runtime.config.keep_alive_enabled;
                                    runtime.config.save();
                                    let cfg = runtime.config.clone();
                                    runtime.engine.update_config(cfg.clone());
                                    let snap = runtime.engine.snapshot();
                                    runtime.tray.update_status(
                                        cfg.keep_alive_enabled,
                                        snap.active_kept_count,
                                    );
                                }
                                TrayAction::Quit => {
                                    cx.global::<PortalRuntime>().engine.shutdown();
                                    cx.quit();
                                    return;
                                }
                            }
                        }

                        if tick % 25 == 0 {
                            let runtime = cx.global::<PortalRuntime>();
                            let snap = runtime.engine.snapshot();
                            runtime.tray.update_status(
                                runtime.config.keep_alive_enabled,
                                snap.active_kept_count,
                            );
                        }
                    });
                }
            })
            .detach();
        });
}
