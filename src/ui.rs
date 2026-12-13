use crate::audio::{AudioSnapshot, BluetoothDeviceView, DetectedDevice};
use crate::config::{AppConfig, BackdropStyle, SignalMode, WaveformKind, set_launch_at_startup};
use crate::{PortalRuntime, apply_backdrop};
use gpui_kit::component::button::{Button, ButtonGroup, ButtonVariants as _};
use gpui_kit::component::label::Label;
use gpui_kit::component::separator::Separator;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    Context, MouseButton, Render, SharedString, Window, WindowControlArea, div, prelude::*, px,
};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MainTab {
    Devices = 0,
    Settings = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeviceViewFilter {
    Active,
    Boat,
    AllBluetooth,
}

pub struct PortalView {
    tab: MainTab,
    filter: DeviceViewFilter,
    snapshot: AudioSnapshot,
}

impl PortalView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let snapshot = cx.global::<PortalRuntime>().engine.snapshot();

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
            tab: MainTab::Devices,
            filter: DeviceViewFilter::Active,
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
                TabBar::new("main-tabs")
                    .segmented()
                    .xsmall()
                    .selected_index(self.tab as usize)
                    .on_click(cx.listener(|view, ix: &usize, _, cx| {
                        view.tab = if *ix == 0 {
                            MainTab::Devices
                        } else {
                            MainTab::Settings
                        };
                        cx.notify();
                    }))
                    .child(Tab::new().label("Devices"))
                    .child(Tab::new().label("Settings")),
            )
            .child(
                h_flex()
                    .items_center()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(status_tag),
            )
    }

    fn render_devices_tab(&self, cfg: &AppConfig, cx: &mut Context<Self>) -> impl IntoElement {
        let filter_bar = h_flex()
            .justify_between()
            .items_center()
            .px_3()
            .py_1p5()
            .child(
                ButtonGroup::new("dev-filter")
                    .outline()
                    .xsmall()
                    .child(
                        Button::new("flt-active")
                            .label("Active")
                            .selected(self.filter == DeviceViewFilter::Active),
                    )
                    .child(
                        Button::new("flt-boat")
                            .label(format!("boAt ({})", self.snapshot.boat_count))
                            .selected(self.filter == DeviceViewFilter::Boat),
                    )
                    .child(
                        Button::new("flt-bt")
                            .label("All BT")
                            .selected(self.filter == DeviceViewFilter::AllBluetooth),
                    )
                    .on_click(cx.listener(|view, clicks: &Vec<usize>, _, cx| {
                        if clicks.contains(&0) {
                            view.filter = DeviceViewFilter::Active;
                        } else if clicks.contains(&1) {
                            view.filter = DeviceViewFilter::Boat;
                        } else if clicks.contains(&2) {
                            view.filter = DeviceViewFilter::AllBluetooth;
                        }
                        cx.notify();
                    })),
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
            );

        let mut rows = v_flex().w_full();
        match self.filter {
            DeviceViewFilter::Active => {
                if self.snapshot.devices.is_empty() {
                    rows = rows.child(empty_row("No active output devices found.", cx));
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
            }
            DeviceViewFilter::Boat | DeviceViewFilter::AllBluetooth => {
                let filtered: Vec<&BluetoothDeviceView> = self
                    .snapshot
                    .bt_devices
                    .iter()
                    .filter(|d| match self.filter {
                        DeviceViewFilter::Boat => d.info.is_boat,
                        DeviceViewFilter::AllBluetooth => d.info.is_audio || d.info.is_boat,
                        DeviceViewFilter::Active => false,
                    })
                    .collect();

                if filtered.is_empty() {
                    rows = rows.child(empty_row("No paired Bluetooth devices found.", cx));
                } else {
                    for (idx, bt) in filtered.into_iter().enumerate() {
                        if idx > 0 {
                            rows = rows.child(Separator::horizontal());
                        }
                        rows = rows.child(self.render_bt_row(idx, bt, cx));
                    }
                }
            }
        }

        v_flex()
            .flex_1()
            .overflow_hidden()
            .child(filter_bar)
            .child(Separator::horizontal())
            .child(
                div()
                    .id("devices-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(rows),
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
                        ButtonGroup::new("set-mode")
                            .outline()
                            .xsmall()
                            .child(
                                Button::new("m-pulse")
                                    .label("Pulse")
                                    .selected(cfg.signal_mode == SignalMode::Pulse),
                            )
                            .child(
                                Button::new("m-cont")
                                    .label("Continuous")
                                    .selected(cfg.signal_mode == SignalMode::Continuous),
                            )
                            .on_click(cx.listener(|view, clicks: &Vec<usize>, _, cx| {
                                let mode = if clicks.contains(&0) {
                                    SignalMode::Pulse
                                } else {
                                    SignalMode::Continuous
                                };
                                view.sync_config(cx, |c| c.signal_mode = mode);
                            })),
                    ))
                    .child(setting_row(
                        "Signal",
                        ButtonGroup::new("set-wf")
                            .outline()
                            .xsmall()
                            .child(
                                Button::new("wf-20")
                                    .label("20Hz")
                                    .selected(cfg.waveform == WaveformKind::Sine20Hz),
                            )
                            .child(
                                Button::new("wf-28")
                                    .label("28Hz")
                                    .selected(cfg.waveform == WaveformKind::Sine28Hz),
                            )
                            .child(
                                Button::new("wf-br")
                                    .label("Brown")
                                    .selected(cfg.waveform == WaveformKind::BrownNoise),
                            )
                            .on_click(cx.listener(|view, clicks: &Vec<usize>, _, cx| {
                                let wf = if clicks.contains(&0) {
                                    WaveformKind::Sine20Hz
                                } else if clicks.contains(&1) {
                                    WaveformKind::Sine28Hz
                                } else {
                                    WaveformKind::BrownNoise
                                };
                                view.sync_config(cx, |c| c.waveform = wf);
                            })),
                    ))
                    .when(cfg.signal_mode == SignalMode::Pulse, |el| {
                        el.child(setting_row(
                            "Interval",
                            ButtonGroup::new("set-int")
                                .outline()
                                .xsmall()
                                .child(
                                    Button::new("i-30")
                                        .label("30s")
                                        .selected(cfg.pulse_interval_secs <= 45),
                                )
                                .child(
                                    Button::new("i-60").label("1m").selected(
                                        cfg.pulse_interval_secs > 45
                                            && cfg.pulse_interval_secs <= 90,
                                    ),
                                )
                                .child(
                                    Button::new("i-120").label("2m").selected(
                                        cfg.pulse_interval_secs > 90
                                            && cfg.pulse_interval_secs <= 150,
                                    ),
                                )
                                .child(
                                    Button::new("i-300")
                                        .label("5m")
                                        .selected(cfg.pulse_interval_secs > 150),
                                )
                                .on_click(cx.listener(|view, clicks: &Vec<usize>, _, cx| {
                                    let secs = if clicks.contains(&0) {
                                        30
                                    } else if clicks.contains(&1) {
                                        60
                                    } else if clicks.contains(&2) {
                                        120
                                    } else {
                                        300
                                    };
                                    view.sync_config(cx, |c| c.pulse_interval_secs = secs);
                                })),
                        ))
                    })
                    .child(setting_row(
                        "Gain",
                        ButtonGroup::new("set-gain")
                            .outline()
                            .xsmall()
                            .child(
                                Button::new("g-05")
                                    .label("0.5%")
                                    .selected(cfg.amplitude <= 0.008),
                            )
                            .child(
                                Button::new("g-15")
                                    .label("1.5%")
                                    .selected(cfg.amplitude > 0.008 && cfg.amplitude <= 0.022),
                            )
                            .child(
                                Button::new("g-30")
                                    .label("3%")
                                    .selected(cfg.amplitude > 0.022),
                            )
                            .on_click(cx.listener(|view, clicks: &Vec<usize>, _, cx| {
                                let amp = if clicks.contains(&0) {
                                    0.005
                                } else if clicks.contains(&1) {
                                    0.015
                                } else {
                                    0.030
                                };
                                view.sync_config(cx, |c| c.amplitude = amp);
                            })),
                    ))
                    .child(Separator::horizontal())
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(Label::new("Backdrop").text_xs())
                            .child(
                                ButtonGroup::new("set-backdrop")
                                    .outline()
                                    .xsmall()
                                    .child(
                                        Button::new("bg-mica")
                                            .label("Mica")
                                            .selected(cfg.backdrop == BackdropStyle::Native),
                                    )
                                    .child(
                                        Button::new("bg-alt")
                                            .label("Alt")
                                            .selected(cfg.backdrop == BackdropStyle::MicaAlt),
                                    )
                                    .child(
                                        Button::new("bg-blur")
                                            .label("Blur")
                                            .selected(cfg.backdrop == BackdropStyle::Blur),
                                    )
                                    .child(
                                        Button::new("bg-clear")
                                            .label("Clear")
                                            .selected(cfg.backdrop == BackdropStyle::Clear),
                                    )
                                    .child(
                                        Button::new("bg-solid")
                                            .label("Solid")
                                            .selected(cfg.backdrop == BackdropStyle::Opaque),
                                    )
                                    .on_click(cx.listener(
                                        |view, clicks: &Vec<usize>, window, cx| {
                                            let style = if clicks.contains(&0) {
                                                BackdropStyle::Native
                                            } else if clicks.contains(&1) {
                                                BackdropStyle::MicaAlt
                                            } else if clicks.contains(&2) {
                                                BackdropStyle::Blur
                                            } else if clicks.contains(&3) {
                                                BackdropStyle::Clear
                                            } else {
                                                BackdropStyle::Opaque
                                            };
                                            view.sync_config(cx, |c| c.backdrop = style);
                                            apply_backdrop(style, window, cx);
                                        },
                                    )),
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
                        h_flex().justify_end().child(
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
                MainTab::Devices => self.render_devices_tab(&cfg, cx).into_any_element(),
                MainTab::Settings => self.render_settings_tab(&cfg, cx).into_any_element(),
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

fn empty_row(msg: &'static str, cx: &gpui_kit::App) -> impl IntoElement {
    div()
        .px_3()
        .py_4()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(msg)
}

fn format_age(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else {
        format!("{}m", secs / 60)
    }
}
