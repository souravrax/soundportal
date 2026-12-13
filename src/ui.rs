use crate::audio::{AudioSnapshot, BluetoothDeviceView, DetectedDevice};
use crate::config::{AppConfig, BackdropStyle, SignalMode, WaveformKind, set_launch_at_startup};
use crate::{PortalRuntime, apply_backdrop};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::label::Label;
use gpui_kit::component::separator::Separator;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    Context, MouseButton, Render, SharedString, Window, WindowControlArea, div, prelude::*, px,
};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Speakers = 0,
    BoatBt = 1,
    Settings = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BtFilter {
    BoatOnly = 0,
    AudioOnly = 1,
    AllPaired = 2,
}

pub struct PortalView {
    tab: ActiveTab,
    bt_filter: BtFilter,
    snapshot: AudioSnapshot,
}

impl PortalView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let snapshot = cx.global::<PortalRuntime>().engine.snapshot();

        // Keep OS Dark/Light appearance synced without adding any window tint.
        cx.observe_window_appearance(window, |_this, window, cx| {
            let backdrop = cx.global::<PortalRuntime>().config.backdrop;
            apply_backdrop(backdrop, window, cx);
        })
        .detach();

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(800))
                    .await;
                let keep_going = this.update(cx, |view, cx| {
                    view.snapshot = cx.global::<PortalRuntime>().engine.snapshot();
                    cx.notify();
                });
                if keep_going.is_err() {
                    break;
                }
            }
        })
        .detach();

        Self {
            tab: ActiveTab::Speakers,
            bt_filter: BtFilter::AudioOnly,
            snapshot,
        }
    }

    fn sync_config(&mut self, cx: &mut Context<Self>, mutate: impl FnOnce(&mut AppConfig)) {
        let runtime = cx.global_mut::<PortalRuntime>();
        mutate(&mut runtime.config);
        runtime.config.save();
        let cfg = runtime.config.clone();
        runtime.engine.update_config(cfg.clone());
        runtime.tray.set_enabled(cfg.tray_enabled);
        let snap = runtime.engine.snapshot();
        runtime
            .tray
            .update_status(cfg.keep_alive_enabled, snap.active_kept_count);
        self.snapshot = snap;
        cx.notify();
    }

    fn toggle_device(
        &mut self,
        output_name: String,
        matched_bt: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        let runtime = cx.global_mut::<PortalRuntime>();
        let bt_ref = matched_bt.as_ref().map(|(m, n)| (m.as_str(), n.as_str()));
        let now_on = runtime.config.toggle_device(&output_name, bt_ref);
        let cfg = runtime.config.clone();
        runtime.engine.update_config(cfg.clone());
        if now_on && cfg.keep_alive_enabled && cfg.signal_mode == SignalMode::Pulse {
            runtime.engine.pulse_device(output_name);
        }
        let snap = runtime.engine.snapshot();
        runtime
            .tray
            .update_status(cfg.keep_alive_enabled, snap.active_kept_count);
        self.snapshot = snap;
        cx.notify();
    }

    fn toggle_bt_device(
        &mut self,
        mac: String,
        bt_name: String,
        matched_output: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let runtime = cx.global_mut::<PortalRuntime>();
        let now_on = runtime
            .config
            .toggle_bt_device(&mac, &bt_name, matched_output.as_deref());
        let cfg = runtime.config.clone();
        runtime.engine.update_config(cfg.clone());
        if now_on
            && cfg.keep_alive_enabled
            && cfg.signal_mode == SignalMode::Pulse
            && let Some(out) = matched_output
        {
            runtime.engine.pulse_device(out);
        }
        let snap = runtime.engine.snapshot();
        runtime
            .tray
            .update_status(cfg.keep_alive_enabled, snap.active_kept_count);
        self.snapshot = snap;
        cx.notify();
    }

    fn forget_offline(&mut self, label: String, cx: &mut Context<Self>) {
        let key = if let (Some(open), Some(close)) = (label.rfind('('), label.rfind(')')) {
            if close > open {
                label[open + 1..close].to_string()
            } else {
                label
            }
        } else {
            label
        };
        self.sync_config(cx, |cfg| cfg.remove_kept_device(&key));
    }

    fn render_top_bar(&self, cfg: &AppConfig, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.snapshot.active_kept_count;
        let status_tag = if !cfg.keep_alive_enabled {
            Tag::warning().small().child("Paused")
        } else if active > 0 {
            Tag::success().small().child(format!("{active} Awake"))
        } else {
            Tag::secondary().small().child("Idle")
        };

        h_flex()
            .id("top-drag-bar")
            .window_control_area(WindowControlArea::Drag)
            .justify_between()
            .items_center()
            .gap_2()
            .px_3()
            .pt_2()
            .pb_1p5()
            .on_mouse_down(MouseButton::Left, |_, window, _| {
                window.start_window_move();
            })
            .child(
                TabBar::new("portal-tabs")
                    .segmented()
                    .xsmall()
                    .selected_index(self.tab as usize)
                    .on_click(cx.listener(|view, ix: &usize, _, cx| {
                        view.tab = match ix {
                            0 => ActiveTab::Speakers,
                            1 => ActiveTab::BoatBt,
                            _ => ActiveTab::Settings,
                        };
                        cx.notify();
                    }))
                    .child(Tab::new().label("Speakers"))
                    .child(Tab::new().label("boAt / BT"))
                    .child(Tab::new().label("Settings")),
            )
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(status_tag),
            )
    }

    fn render_speakers_tab(&self, cfg: &AppConfig, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows = v_flex().w_full();

        if self.snapshot.devices.is_empty() {
            rows = rows.child(
                div()
                    .px_3()
                    .py_4()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("No output devices found."),
            );
        } else {
            for (idx, dev) in self.snapshot.devices.iter().enumerate() {
                if idx > 0 {
                    rows = rows.child(Separator::horizontal());
                }
                rows = rows.child(self.render_speaker_row(idx, dev, cfg, cx));
            }
        }

        if !self.snapshot.offline_kept_devices.is_empty() {
            rows = rows.child(Separator::horizontal()).child(
                div()
                    .px_3()
                    .pt_2()
                    .pb_1()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Waiting to reconnect"),
            );
            for (idx, saved) in self.snapshot.offline_kept_devices.iter().enumerate() {
                let forget_label = saved.clone();
                rows = rows.child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_1p5()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .truncate()
                                .child(saved.clone()),
                        )
                        .child(
                            Button::new(SharedString::from(format!("forget-{idx}")))
                                .ghost()
                                .xsmall()
                                .label("Remove")
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.forget_offline(forget_label.clone(), cx);
                                })),
                        ),
                );
            }
        }

        v_flex()
            .flex_1()
            .overflow_hidden()
            .child(
                div()
                    .id("speakers-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(rows),
            )
            .child(Separator::horizontal())
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .px_3()
                    .py_1p5()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(match cfg.signal_mode {
                                SignalMode::Pulse => format!(
                                    "{} • {}s",
                                    cfg.waveform.label(),
                                    cfg.pulse_interval_secs
                                ),
                                SignalMode::Continuous => {
                                    format!("Continuous • {}", cfg.waveform.label())
                                }
                            }),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new("btn-pulse-all")
                                    .ghost()
                                    .xsmall()
                                    .label("Pulse")
                                    .on_click(|_, _, cx| {
                                        cx.global::<PortalRuntime>().engine.pulse_all();
                                    }),
                            )
                            .child(
                                Button::new("btn-scan")
                                    .ghost()
                                    .xsmall()
                                    .label("Scan")
                                    .on_click(|_, _, cx| {
                                        cx.global::<PortalRuntime>().engine.refresh_now();
                                    }),
                            ),
                    ),
            )
    }

    fn render_speaker_row(
        &self,
        idx: usize,
        dev: &DetectedDevice,
        cfg: &AppConfig,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let toggle_name = dev.name.clone();
        let matched_bt = dev.mac.clone().zip(dev.bt_name.clone());
        let pulse_name = dev.name.clone();

        let mut meta_parts: Vec<String> = vec![dev.interface_label.clone()];
        if let Some(mac) = &dev.mac {
            meta_parts.push(mac.clone());
        }
        if dev.is_kept {
            if !cfg.keep_alive_enabled {
                meta_parts.push("Paused".into());
            } else if dev.is_streaming {
                meta_parts.push("Live".into());
            } else if dev.is_pulsing {
                meta_parts.push("Pulsing…".into());
            } else if let Some(secs) = dev.last_pulse_secs_ago {
                meta_parts.push(format!("{} ago", format_age(secs)));
            }
        }

        h_flex()
            .justify_between()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_sm()
                                    .truncate()
                                    .child(dev.name.clone()),
                            )
                            .when(dev.is_boat, |el| {
                                el.child(Tag::danger().small().child("boAt"))
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .truncate()
                            .child(meta_parts.join(" • ")),
                    ),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .flex_none()
                    .when(dev.is_kept, |el| {
                        el.child(
                            Button::new(SharedString::from(format!("test-spk-{idx}")))
                                .ghost()
                                .xsmall()
                                .label("Test")
                                .on_click(move |_, _, cx| {
                                    cx.global::<PortalRuntime>()
                                        .engine
                                        .pulse_device(pulse_name.clone());
                                }),
                        )
                    })
                    .child(
                        Switch::new(SharedString::from(format!("sw-spk-{idx}")))
                            .small()
                            .checked(dev.is_kept)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.toggle_device(toggle_name.clone(), matched_bt.clone(), cx);
                            })),
                    ),
            )
    }

    fn render_boat_bt_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let filtered: Vec<&BluetoothDeviceView> = self
            .snapshot
            .bt_devices
            .iter()
            .filter(|d| match self.bt_filter {
                BtFilter::BoatOnly => d.info.is_boat,
                BtFilter::AudioOnly => d.info.is_audio || d.info.is_boat,
                BtFilter::AllPaired => true,
            })
            .collect();

        let mut rows = v_flex().w_full();
        if filtered.is_empty() {
            rows = rows.child(
                div()
                    .px_3()
                    .py_4()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("No paired Bluetooth devices in this filter."),
            );
        } else {
            for (idx, bt) in filtered.into_iter().enumerate() {
                if idx > 0 {
                    rows = rows.child(Separator::horizontal());
                }
                rows = rows.child(self.render_bt_row(idx, bt, cx));
            }
        }

        v_flex()
            .flex_1()
            .overflow_hidden()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .px_3()
                    .py_1p5()
                    .child(
                        TabBar::new("bt-filter-tabs")
                            .pill()
                            .xsmall()
                            .selected_index(self.bt_filter as usize)
                            .on_click(cx.listener(|view, ix: &usize, _, cx| {
                                view.bt_filter = match ix {
                                    0 => BtFilter::BoatOnly,
                                    1 => BtFilter::AudioOnly,
                                    _ => BtFilter::AllPaired,
                                };
                                cx.notify();
                            }))
                            .child(Tab::new().label(format!("boAt ({})", self.snapshot.boat_count)))
                            .child(Tab::new().label("Audio"))
                            .child(Tab::new().label("All")),
                    )
                    .child(
                        Button::new("btn-bt-scan")
                            .ghost()
                            .xsmall()
                            .label("Scan")
                            .on_click(|_, _, cx| {
                                cx.global::<PortalRuntime>().engine.refresh_now();
                            }),
                    ),
            )
            .child(Separator::horizontal())
            .child(
                div()
                    .id("bt-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(rows),
            )
    }

    fn render_bt_row(
        &self,
        idx: usize,
        bt: &BluetoothDeviceView,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mac = bt.info.mac.clone();
        let name = bt.info.name.clone();
        let matched = bt.matched_output_name.clone();
        let is_online = matched.is_some();

        let mut meta = vec![bt.info.mac.clone(), bt.info.manufacturer_name.clone()];
        if let Some(ver) = &bt.info.bt_version {
            meta.push(ver.clone());
        }
        meta.push(if is_online { "Online" } else { "Offline" }.to_string());

        h_flex()
            .justify_between()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_sm()
                                    .truncate()
                                    .child(bt.info.name.clone()),
                            )
                            .when(bt.info.is_boat, |el| {
                                el.child(Tag::danger().small().child("boAt"))
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .truncate()
                            .child(meta.join(" • ")),
                    ),
            )
            .child(
                Switch::new(SharedString::from(format!("sw-bt-{idx}")))
                    .small()
                    .checked(bt.is_kept)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.toggle_bt_device(mac.clone(), name.clone(), matched.clone(), cx);
                    })),
            )
    }

    fn render_settings_tab(&self, cfg: &AppConfig, cx: &mut Context<Self>) -> impl IntoElement {
        let mode_idx = match cfg.signal_mode {
            SignalMode::Pulse => 0,
            SignalMode::Continuous => 1,
        };
        let wf_idx = match cfg.waveform {
            WaveformKind::Sine20Hz => 0,
            WaveformKind::Sine28Hz => 1,
            WaveformKind::BrownNoise => 2,
        };
        let interval_idx = match cfg.pulse_interval_secs {
            0..=45 => 0,
            46..=90 => 1,
            91..=150 => 2,
            _ => 3,
        };
        let gain_idx = if cfg.amplitude <= 0.008 {
            0
        } else if cfg.amplitude <= 0.022 {
            1
        } else {
            2
        };
        let backdrop_idx = match cfg.backdrop {
            BackdropStyle::Native => 0,
            BackdropStyle::MicaAlt => 1,
            BackdropStyle::Blur => 2,
            BackdropStyle::Clear => 3,
            BackdropStyle::Opaque => 4,
        };

        div()
            .id("settings-scroll")
            .flex_1()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .px_3()
                    .py_2()
                    .gap_2p5()
                    .child(setting_row(
                        "Keep-Alive",
                        Switch::new("set-master")
                            .small()
                            .checked(cfg.keep_alive_enabled)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.sync_config(cx, |c| {
                                    c.keep_alive_enabled = !c.keep_alive_enabled;
                                });
                            })),
                    ))
                    .child(Separator::horizontal())
                    .child(setting_row(
                        "Mode",
                        TabBar::new("set-mode")
                            .segmented()
                            .xsmall()
                            .selected_index(mode_idx)
                            .on_click(cx.listener(|view, ix: &usize, _, cx| {
                                let mode = if *ix == 0 {
                                    SignalMode::Pulse
                                } else {
                                    SignalMode::Continuous
                                };
                                view.sync_config(cx, |c| c.signal_mode = mode);
                            }))
                            .child(Tab::new().label("Pulse"))
                            .child(Tab::new().label("Continuous")),
                    ))
                    .child(setting_row(
                        "Signal",
                        TabBar::new("set-wf")
                            .segmented()
                            .xsmall()
                            .selected_index(wf_idx)
                            .on_click(cx.listener(|view, ix: &usize, _, cx| {
                                let wf = match ix {
                                    0 => WaveformKind::Sine20Hz,
                                    1 => WaveformKind::Sine28Hz,
                                    _ => WaveformKind::BrownNoise,
                                };
                                view.sync_config(cx, |c| c.waveform = wf);
                            }))
                            .child(Tab::new().label("20Hz"))
                            .child(Tab::new().label("28Hz"))
                            .child(Tab::new().label("Brown")),
                    ))
                    .when(cfg.signal_mode == SignalMode::Pulse, |el| {
                        el.child(setting_row(
                            "Interval",
                            TabBar::new("set-int")
                                .segmented()
                                .xsmall()
                                .selected_index(interval_idx)
                                .on_click(cx.listener(|view, ix: &usize, _, cx| {
                                    let secs = match ix {
                                        0 => 30,
                                        1 => 60,
                                        2 => 120,
                                        _ => 300,
                                    };
                                    view.sync_config(cx, |c| c.pulse_interval_secs = secs);
                                }))
                                .child(Tab::new().label("30s"))
                                .child(Tab::new().label("1m"))
                                .child(Tab::new().label("2m"))
                                .child(Tab::new().label("5m")),
                        ))
                    })
                    .child(setting_row(
                        "Gain",
                        TabBar::new("set-gain")
                            .segmented()
                            .xsmall()
                            .selected_index(gain_idx)
                            .on_click(cx.listener(|view, ix: &usize, _, cx| {
                                let amp = match ix {
                                    0 => 0.005,
                                    1 => 0.015,
                                    _ => 0.030,
                                };
                                view.sync_config(cx, |c| c.amplitude = amp);
                            }))
                            .child(Tab::new().label("0.5%"))
                            .child(Tab::new().label("1.5%"))
                            .child(Tab::new().label("3%")),
                    ))
                    .child(Separator::horizontal())
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(Label::new("Backdrop").text_xs())
                            .child(
                                TabBar::new("set-backdrop")
                                    .segmented()
                                    .xsmall()
                                    .selected_index(backdrop_idx)
                                    .on_click(cx.listener(|view, ix: &usize, window, cx| {
                                        let style = match ix {
                                            0 => BackdropStyle::Native,
                                            1 => BackdropStyle::MicaAlt,
                                            2 => BackdropStyle::Blur,
                                            3 => BackdropStyle::Clear,
                                            _ => BackdropStyle::Opaque,
                                        };
                                        view.sync_config(cx, |c| c.backdrop = style);
                                        apply_backdrop(style, window, cx);
                                    }))
                                    .child(Tab::new().label("Mica"))
                                    .child(Tab::new().label("Alt"))
                                    .child(Tab::new().label("Blur"))
                                    .child(Tab::new().label("Clear"))
                                    .child(Tab::new().label("Solid")),
                            ),
                    )
                    .child(Separator::horizontal())
                    .child(setting_row(
                        "System Tray",
                        Switch::new("set-tray")
                            .small()
                            .checked(cfg.tray_enabled)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.sync_config(cx, |c| c.tray_enabled = !c.tray_enabled);
                            })),
                    ))
                    .child(setting_row(
                        "Start with OS",
                        Switch::new("set-startup")
                            .small()
                            .checked(cfg.launch_at_startup)
                            .on_click(cx.listener(|view, _, _, cx| {
                                let target = !cx
                                    .global::<PortalRuntime>()
                                    .config
                                    .launch_at_startup;
                                if set_launch_at_startup(target).is_ok() {
                                    view.sync_config(cx, |c| c.launch_at_startup = target);
                                }
                            })),
                    ))
                    .child(Separator::horizontal())
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_1p5()
                            .child(
                                Button::new("set-quit")
                                    .danger()
                                    .xsmall()
                                    .label("Quit")
                                    .on_click(|_, _, cx| {
                                        cx.global::<PortalRuntime>().engine.shutdown();
                                        cx.quit();
                                    }),
                            ),
                    ),
            )
    }
}

impl Render for PortalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cfg = cx.global::<PortalRuntime>().config.clone();

        v_flex()
            .size_full()
            .child(self.render_top_bar(&cfg, cx))
            .child(Separator::horizontal())
            .child(match self.tab {
                ActiveTab::Speakers => self.render_speakers_tab(&cfg, cx).into_any_element(),
                ActiveTab::BoatBt => self.render_boat_bt_tab(cx).into_any_element(),
                ActiveTab::Settings => self.render_settings_tab(&cfg, cx).into_any_element(),
            })
    }
}

fn setting_row(label: &'static str, control: impl IntoElement) -> impl IntoElement {
    h_flex()
        .justify_between()
        .items_center()
        .gap_2()
        .child(Label::new(label).text_xs())
        .child(control)
}

fn format_age(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else {
        format!("{}m", secs / 60)
    }
}
