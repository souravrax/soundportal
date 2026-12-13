use crate::audio::{AudioSnapshot, BluetoothDeviceView, DetectedDevice};
use crate::config::{AppConfig, BackdropStyle, SignalMode, WaveformKind, set_launch_at_startup};
use crate::PortalRuntime;
use gpui::{Context, MouseButton, Render, SharedString, Window, div, prelude::*, px, rgb, rgba};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Devices,
    BoatBt,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtFilter {
    BoatOnly,
    AudioOnly,
    AllPaired,
}

pub struct PortalView {
    tab: ActiveTab,
    bt_filter: BtFilter,
    snapshot: AudioSnapshot,
    status_notice: Option<String>,
}

impl PortalView {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let snapshot = cx.global::<PortalRuntime>().engine.snapshot();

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
            tab: ActiveTab::Devices,
            bt_filter: BtFilter::AudioOnly,
            snapshot,
            status_notice: None,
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
        let enabled_now = {
            let runtime = cx.global_mut::<PortalRuntime>();
            let bt_ref = matched_bt
                .as_ref()
                .map(|(m, n)| (m.as_str(), n.as_str()));
            let now_on = runtime.config.toggle_device(&output_name, bt_ref);
            let cfg = runtime.config.clone();
            runtime.engine.update_config(cfg.clone());
            if now_on && cfg.keep_alive_enabled && cfg.signal_mode == SignalMode::Pulse {
                runtime.engine.pulse_device(output_name.clone());
            }
            let snap = runtime.engine.snapshot();
            runtime
                .tray
                .update_status(cfg.keep_alive_enabled, snap.active_kept_count);
            self.snapshot = snap;
            now_on
        };
        self.status_notice = Some(if enabled_now {
            format!("Keeping \"{output_name}\" awake")
        } else {
            format!("Stopped keeping \"{output_name}\" awake")
        });
        cx.notify();
    }

    fn toggle_bt_device(
        &mut self,
        mac: String,
        bt_name: String,
        matched_output: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let enabled_now = {
            let runtime = cx.global_mut::<PortalRuntime>();
            let now_on = runtime
                .config
                .toggle_bt_device(&mac, &bt_name, matched_output.as_deref());
            let cfg = runtime.config.clone();
            runtime.engine.update_config(cfg.clone());
            if now_on
                && cfg.keep_alive_enabled
                && cfg.signal_mode == SignalMode::Pulse
                && let Some(out) = matched_output.clone()
            {
                runtime.engine.pulse_device(out);
            }
            let snap = runtime.engine.snapshot();
            runtime
                .tray
                .update_status(cfg.keep_alive_enabled, snap.active_kept_count);
            self.snapshot = snap;
            now_on
        };
        self.status_notice = Some(if enabled_now {
            format!("Armed \"{bt_name}\" ({mac})")
        } else {
            format!("Disarmed \"{bt_name}\" ({mac})")
        });
        cx.notify();
    }

    fn forget_offline_device(&mut self, name: String, cx: &mut Context<Self>) {
        // Extract MAC if formatted as "Name (AA:BB:CC:DD:EE:FF)"
        let key = if let (Some(open), Some(close)) = (name.rfind('('), name.rfind(')')) {
            if close > open {
                name[open + 1..close].to_string()
            } else {
                name.clone()
            }
        } else {
            name.clone()
        };
        self.sync_config(cx, |cfg| cfg.remove_kept_device(&key));
        self.status_notice = Some(format!("Removed \"{name}\""));
        cx.notify();
    }

    fn render_titlebar(&self, cfg: &AppConfig, cx: &mut Context<Self>) -> impl IntoElement {
        let active_count = self.snapshot.active_kept_count;
        let (pill_bg, pill_border, pill_text, pill_label) = if !cfg.keep_alive_enabled {
            (
                rgba(0xf59e0b_22),
                rgba(0xf59e0b_48),
                rgb(0xfcd34d),
                "PAUSED".to_string(),
            )
        } else if active_count > 0 {
            (
                rgba(0x10b981_26),
                rgba(0x34d399_55),
                rgb(0x6ee7b7),
                format!("{active_count} AWAKE"),
            )
        } else {
            (
                rgba(0x94a3b8_1c),
                rgba(0x94a3b8_35),
                rgb(0x94a3b8),
                "IDLE".to_string(),
            )
        };

        let dot_color = if !cfg.keep_alive_enabled {
            rgb(0xfbbf24)
        } else if self.snapshot.any_pulsing || active_count > 0 {
            rgb(0x34d399)
        } else {
            rgb(0x64748b)
        };

        div()
            .id("titlebar")
            .flex()
            .items_center()
            .justify_between()
            .h(px(44.0))
            .px_4()
            .border_b_1()
            .border_color(rgba(0xffffff_12))
            .on_mouse_down(MouseButton::Left, |_, window, _| {
                window.start_window_move();
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .size(px(10.0))
                            .rounded_full()
                            .bg(dot_color)
                            .border_1()
                            .border_color(rgba(0xffffff_55)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(0xf8fafc))
                            .child("SoundPortal"),
                    )
                    .child(
                        div()
                            .px_2()
                            .py(px(2.0))
                            .rounded_full()
                            .bg(pill_bg)
                            .border_1()
                            .border_color(pill_border)
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(pill_text)
                            .child(pill_label),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .id("win-min")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(26.0))
                            .rounded_md()
                            .text_sm()
                            .text_color(rgb(0x94a3b8))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgba(0xffffff_18)).text_color(rgb(0xf8fafc)))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(|_, window, _| window.minimize_window())
                            .child("–"),
                    )
                    .child(
                        div()
                            .id("win-close")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(26.0))
                            .rounded_md()
                            .text_sm()
                            .text_color(rgb(0x94a3b8))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgba(0xef4444_40)).text_color(rgb(0xfecaca)))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|_, _, window, cx| {
                                let tray_on = cx.global::<PortalRuntime>().config.tray_enabled;
                                window.remove_window();
                                if !tray_on {
                                    cx.global::<PortalRuntime>().engine.shutdown();
                                    cx.quit();
                                }
                            }))
                            .child("×"),
                    ),
            )
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let dev_count = self.snapshot.devices.len();
        let bt_count = self.snapshot.bt_devices.len();

        div()
            .px_4()
            .pt_3()
            .pb_2()
            .child(
                div()
                    .flex()
                    .gap_1()
                    .p(px(4.0))
                    .rounded_lg()
                    .bg(rgba(0x000000_38))
                    .border_1()
                    .border_color(rgba(0xffffff_10))
                    .child(self.tab_button(
                        "tab-devices",
                        "Speakers",
                        Some(dev_count),
                        ActiveTab::Devices,
                        cx,
                    ))
                    .child(self.tab_button(
                        "tab-boat-bt",
                        "boAt / BT",
                        Some(bt_count),
                        ActiveTab::BoatBt,
                        cx,
                    ))
                    .child(self.tab_button(
                        "tab-settings",
                        "Settings",
                        None,
                        ActiveTab::Settings,
                        cx,
                    )),
            )
    }

    fn tab_button(
        &self,
        id: &'static str,
        label: &'static str,
        count: Option<usize>,
        target: ActiveTab,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.tab == target;
        div()
            .id(id)
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .gap_1p5()
            .py(px(6.0))
            .rounded_md()
            .cursor_pointer()
            .text_xs()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .when(active, |s| {
                s.bg(rgba(0xffffff_1a))
                    .text_color(rgb(0xf8fafc))
                    .border_1()
                    .border_color(rgba(0xffffff_1e))
            })
            .when(!active, |s| {
                s.text_color(rgb(0x94a3b8))
                    .hover(|h| h.text_color(rgb(0xe2e8f0)))
            })
            .on_click(cx.listener(move |view, _, _, cx| {
                view.tab = target;
                cx.notify();
            }))
            .child(label)
            .when_some(count, |el, c| {
                el.child(
                    div()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded_full()
                        .bg(rgba(0xffffff_14))
                        .text_xs()
                        .text_color(rgb(0xcbd5e1))
                        .child(format!("{c}")),
                )
            })
    }

    fn render_devices_tab(&self, cfg: &AppConfig, cx: &mut Context<Self>) -> impl IntoElement {
        let mode_summary = match cfg.signal_mode {
            SignalMode::Pulse => format!(
                "{} • every {}s",
                cfg.waveform.label(),
                cfg.pulse_interval_secs
            ),
            SignalMode::Continuous => format!("Continuous • {}", cfg.waveform.label()),
        };

        let mut list = div().flex().flex_col().gap_2();

        if self.snapshot.devices.is_empty() {
            list = list.child(
                div()
                    .p_4()
                    .rounded_xl()
                    .bg(rgba(0xffffff_08))
                    .border_1()
                    .border_color(rgba(0xffffff_10))
                    .text_xs()
                    .text_color(rgb(0x94a3b8))
                    .child("No audio output devices detected yet. Connect your Bluetooth speaker and hit Scan."),
            );
        } else {
            for (idx, dev) in self.snapshot.devices.iter().enumerate() {
                list = list.child(self.render_device_card(idx, dev, cfg, cx));
            }
        }

        if !self.snapshot.offline_kept_devices.is_empty() {
            let mut offline_box = div()
                .mt_2()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(0x64748b))
                        .child("SAVED • WAITING TO RECONNECT"),
                );

            for (idx, saved_name) in self.snapshot.offline_kept_devices.iter().enumerate() {
                let forget_name = saved_name.clone();
                offline_box = offline_box.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(rgba(0xffffff_06))
                        .border_1()
                        .border_color(rgba(0xffffff_0e))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .size(px(7.0))
                                        .flex_none()
                                        .rounded_full()
                                        .bg(rgb(0x475569)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(0x94a3b8))
                                        .truncate()
                                        .child(saved_name.clone()),
                                ),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("forget-{idx}")))
                                .px_2()
                                .py(px(2.0))
                                .flex_none()
                                .rounded_md()
                                .bg(rgba(0xffffff_0c))
                                .hover(|h| h.bg(rgba(0xef4444_30)).text_color(rgb(0xfecaca)))
                                .cursor_pointer()
                                .text_xs()
                                .text_color(rgb(0x94a3b8))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.forget_offline_device(forget_name.clone(), cx);
                                }))
                                .child("Forget"),
                        ),
                );
            }
            list = list.child(offline_box);
        }

        div()
            .flex_1()
            .flex()
            .flex_col()
            .overflow_hidden()
            .px_4()
            .pb_3()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_2p5()
                    .rounded_xl()
                    .bg(rgba(0xffffff_09))
                    .border_1()
                    .border_color(rgba(0xffffff_14))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(0xe2e8f0))
                                    .child(if cfg.keep_alive_enabled {
                                        "Auto Keep-Alive Active"
                                    } else {
                                        "Keep-Alive Paused"
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0x94a3b8))
                                    .child(mode_summary),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                small_action_btn(
                                    "btn-pause",
                                    if cfg.keep_alive_enabled {
                                        "Pause"
                                    } else {
                                        "Resume"
                                    },
                                    !cfg.keep_alive_enabled,
                                )
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.sync_config(cx, |c| {
                                        c.keep_alive_enabled = !c.keep_alive_enabled;
                                    });
                                })),
                            )
                            .child(
                                small_action_btn("btn-pulse-all", "Pulse", false).on_click(
                                    cx.listener(|view, _, _, cx| {
                                        cx.global::<PortalRuntime>().engine.pulse_all();
                                        view.status_notice =
                                            Some("Sent keep-alive pulse to active speakers".into());
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                small_action_btn("btn-refresh", "Scan", false).on_click(
                                    cx.listener(|view, _, _, cx| {
                                        cx.global::<PortalRuntime>().engine.refresh_now();
                                        view.status_notice =
                                            Some("Rescanning audio & Bluetooth devices…".into());
                                        cx.notify();
                                    }),
                                ),
                            ),
                    ),
            )
            .child(
                div()
                    .id("devices-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(list),
            )
            .when_some(self.status_notice.clone(), |el, msg| {
                el.child(
                    div()
                        .px_3()
                        .py_1p5()
                        .rounded_lg()
                        .bg(rgba(0x10b981_1a))
                        .border_1()
                        .border_color(rgba(0x34d399_33))
                        .text_xs()
                        .text_color(rgb(0xa7f3d0))
                        .child(msg),
                )
            })
    }

    fn render_boat_bt_tab(&self, cfg: &AppConfig, cx: &mut Context<Self>) -> impl IntoElement {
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

        let boat_count = self.snapshot.boat_count;
        let audio_count = self
            .snapshot
            .bt_devices
            .iter()
            .filter(|d| d.info.is_audio || d.info.is_boat)
            .count();
        let all_count = self.snapshot.bt_devices.len();

        let mut list = div().flex().flex_col().gap_2();

        if filtered.is_empty() {
            list = list.child(
                div()
                    .p_4()
                    .rounded_xl()
                    .bg(rgba(0xffffff_08))
                    .border_1()
                    .border_color(rgba(0xffffff_10))
                    .text_xs()
                    .text_color(rgb(0x94a3b8))
                    .child("No Bluetooth devices match this filter."),
            );
        } else {
            for (idx, bt) in filtered.into_iter().enumerate() {
                list = list.child(self.render_bt_card(idx, bt, cfg, cx));
            }
        }

        div()
            .flex_1()
            .flex()
            .flex_col()
            .overflow_hidden()
            .px_4()
            .pb_3()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                chip_btn_owned(
                                    "flt-boat",
                                    format!("boAt ({boat_count})"),
                                    self.bt_filter == BtFilter::BoatOnly,
                                )
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.bt_filter = BtFilter::BoatOnly;
                                    cx.notify();
                                })),
                            )
                            .child(
                                chip_btn_owned(
                                    "flt-audio",
                                    format!("BT Audio ({audio_count})"),
                                    self.bt_filter == BtFilter::AudioOnly,
                                )
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.bt_filter = BtFilter::AudioOnly;
                                    cx.notify();
                                })),
                            )
                            .child(
                                chip_btn_owned(
                                    "flt-all",
                                    format!("All ({all_count})"),
                                    self.bt_filter == BtFilter::AllPaired,
                                )
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.bt_filter = BtFilter::AllPaired;
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        small_action_btn("btn-bt-scan", "Scan", false).on_click(cx.listener(
                            |view, _, _, cx| {
                                cx.global::<PortalRuntime>().engine.refresh_now();
                                view.status_notice =
                                    Some("Refreshed unique Bluetooth MAC registry".into());
                                cx.notify();
                            },
                        )),
                    ),
            )
            .child(
                div()
                    .id("bt-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(list),
            )
            .when_some(self.status_notice.clone(), |el, msg| {
                el.child(
                    div()
                        .px_3()
                        .py_1p5()
                        .rounded_lg()
                        .bg(rgba(0x10b981_1a))
                        .border_1()
                        .border_color(rgba(0x34d399_33))
                        .text_xs()
                        .text_color(rgb(0xa7f3d0))
                        .child(msg),
                )
            })
    }

    fn render_bt_card(
        &self,
        idx: usize,
        bt: &BluetoothDeviceView,
        cfg: &AppConfig,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_online = bt.matched_output_name.is_some();
        let active_now = bt.is_kept && is_online && cfg.keep_alive_enabled;

        let mac_for_toggle = bt.info.mac.clone();
        let name_for_toggle = bt.info.name.clone();
        let out_for_toggle = bt.matched_output_name.clone();
        let out_for_pulse = bt.matched_output_name.clone();

        let status_line = if active_now {
            if bt.is_streaming {
                "Online • live keep-alive stream".to_string()
            } else if bt.is_pulsing {
                "Online • sending sub-audible pulse…".to_string()
            } else if let Some(secs) = bt.last_pulse_secs_ago {
                format!(
                    "Online • last pulse {} ago ({} sent)",
                    format_age(secs),
                    bt.pulse_count
                )
            } else {
                "Online • armed & ready".to_string()
            }
        } else if bt.is_kept && !is_online {
            "Armed • will auto-wake when connected".to_string()
        } else if is_online {
            "Connected • toggle on to keep awake".to_string()
        } else {
            "Paired (offline) • toggle to auto-arm".to_string()
        };

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3()
            .py_2p5()
            .rounded_xl()
            .bg(if active_now {
                rgba(0x10b981_18)
            } else if bt.info.is_boat {
                rgba(0xf43f5e_12)
            } else {
                rgba(0xffffff_08)
            })
            .border_1()
            .border_color(if active_now {
                rgba(0x34d399_4d)
            } else if bt.info.is_boat {
                rgba(0xfb7185_3a)
            } else {
                rgba(0xffffff_12)
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .size(px(8.0))
                                    .flex_none()
                                    .rounded_full()
                                    .bg(if active_now {
                                        rgb(0x34d399)
                                    } else if is_online {
                                        rgb(0x38bdf8)
                                    } else if bt.is_kept {
                                        rgb(0xfbbf24)
                                    } else {
                                        rgb(0x475569)
                                    }),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(0xf8fafc))
                                    .truncate()
                                    .child(bt.info.name.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .when(bt.info.is_boat, |el| {
                                el.child(badge("boAt", rgba(0xf43f5e_30), rgb(0xfda4af)))
                            })
                            .child(badge(
                                &bt.info.mac,
                                rgba(0xffffff_12),
                                rgb(0xcbd5e1),
                            ))
                            .child(badge(
                                &bt.info.manufacturer_name,
                                if bt.info.is_jieli {
                                    rgba(0xf59e0b_24)
                                } else {
                                    rgba(0x38bdf8_20)
                                },
                                if bt.info.is_jieli {
                                    rgb(0xfcd34d)
                                } else {
                                    rgb(0x7dd3fc)
                                },
                            ))
                            .when_some(bt.info.bt_version.clone(), |el, ver| {
                                el.child(badge(&ver, rgba(0xa78bfa_22), rgb(0xc4b5fd)))
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(if active_now {
                                rgb(0xa7f3d0)
                            } else if is_online {
                                rgb(0x7dd3fc)
                            } else {
                                rgb(0x94a3b8)
                            })
                            .child(status_line),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_none()
                    .when_some(out_for_pulse, |el, out_name| {
                        el.when(bt.is_kept, |el| {
                            el.child(
                                div()
                                    .id(SharedString::from(format!("bt-pulse-{idx}")))
                                    .px_2()
                                    .py(px(4.0))
                                    .rounded_md()
                                    .bg(rgba(0xffffff_10))
                                    .border_1()
                                    .border_color(rgba(0xffffff_18))
                                    .hover(|h| {
                                        h.bg(rgba(0x34d399_2e)).text_color(rgb(0xecfdf5))
                                    })
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(rgb(0xcbd5e1))
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        cx.global::<PortalRuntime>()
                                            .engine
                                            .pulse_device(out_name.clone());
                                        view.status_notice =
                                            Some(format!("Pulsed \"{}\"", out_name));
                                        cx.notify();
                                    }))
                                    .child("Test"),
                            )
                        })
                    })
                    .child(
                        render_toggle(
                            SharedString::from(format!("toggle-bt-{idx}")),
                            bt.is_kept,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.toggle_bt_device(
                                mac_for_toggle.clone(),
                                name_for_toggle.clone(),
                                out_for_toggle.clone(),
                                cx,
                            );
                        })),
                    ),
            )
    }

    fn render_device_card(
        &self,
        idx: usize,
        dev: &DetectedDevice,
        cfg: &AppConfig,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_now = dev.is_kept && cfg.keep_alive_enabled;
        let toggle_name = dev.name.clone();
        let matched_bt = dev
            .mac
            .clone()
            .zip(dev.bt_name.clone());
        let pulse_name = dev.name.clone();

        let status_line = if let Some(err) = &dev.last_error {
            format!("Error: {err}")
        } else if !dev.is_kept {
            "Toggle on to stop auto-standby".to_string()
        } else if !cfg.keep_alive_enabled {
            "Paused globally".to_string()
        } else if dev.is_streaming {
            format!("Live stream active • {}", cfg.waveform.label())
        } else if dev.is_pulsing {
            "Sending sub-audible pulse…".to_string()
        } else if let Some(secs) = dev.last_pulse_secs_ago {
            format!(
                "Last pulse {} ago • {} sent",
                format_age(secs),
                dev.pulse_count
            )
        } else {
            "Armed • first pulse queued".to_string()
        };

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3()
            .py_2p5()
            .rounded_xl()
            .bg(if active_now {
                rgba(0x10b981_18)
            } else {
                rgba(0xffffff_08)
            })
            .border_1()
            .border_color(if active_now {
                rgba(0x34d399_4d)
            } else {
                rgba(0xffffff_12)
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .size(px(8.0))
                                    .flex_none()
                                    .rounded_full()
                                    .bg(if dev.is_pulsing || dev.is_streaming {
                                        rgb(0x34d399)
                                    } else if active_now {
                                        rgb(0x10b981)
                                    } else {
                                        rgb(0x475569)
                                    }),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(0xf8fafc))
                                    .truncate()
                                    .child(dev.name.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .when(dev.is_boat, |el| {
                                el.child(badge("boAt", rgba(0xf43f5e_30), rgb(0xfda4af)))
                            })
                            .child(badge(
                                &dev.interface_label,
                                if dev.is_bluetooth {
                                    rgba(0x38bdf8_26)
                                } else {
                                    rgba(0xffffff_12)
                                },
                                if dev.is_bluetooth {
                                    rgb(0x7dd3fc)
                                } else {
                                    rgb(0x94a3b8)
                                },
                            ))
                            .when_some(dev.mac.clone(), |el, mac| {
                                el.child(badge(&mac, rgba(0xffffff_10), rgb(0xcbd5e1)))
                            })
                            .when(dev.is_default, |el| {
                                el.child(badge("Default", rgba(0xa78bfa_22), rgb(0xc4b5fd)))
                            })
                            .when(dev.is_pulsing, |el| {
                                el.child(badge("Pulsing", rgba(0x34d399_33), rgb(0x6ee7b7)))
                            })
                            .when(dev.is_streaming, |el| {
                                el.child(badge("Live", rgba(0x34d399_33), rgb(0x6ee7b7)))
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(if dev.last_error.is_some() {
                                rgb(0xfca5a5)
                            } else if active_now {
                                rgb(0xa7f3d0)
                            } else {
                                rgb(0x94a3b8)
                            })
                            .child(status_line),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_none()
                    .when(dev.is_kept, |el| {
                        el.child(
                            div()
                                .id(SharedString::from(format!("pulse-dev-{idx}")))
                                .px_2()
                                .py(px(4.0))
                                .rounded_md()
                                .bg(rgba(0xffffff_10))
                                .border_1()
                                .border_color(rgba(0xffffff_18))
                                .hover(|h| h.bg(rgba(0x34d399_2e)).text_color(rgb(0xecfdf5)))
                                .cursor_pointer()
                                .text_xs()
                                .text_color(rgb(0xcbd5e1))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    cx.global::<PortalRuntime>()
                                        .engine
                                        .pulse_device(pulse_name.clone());
                                    view.status_notice =
                                        Some(format!("Pulsed \"{}\"", pulse_name));
                                    cx.notify();
                                }))
                                .child("Test"),
                        )
                    })
                    .child(
                        render_toggle(
                            SharedString::from(format!("toggle-dev-{idx}")),
                            dev.is_kept,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.toggle_device(toggle_name.clone(), matched_bt.clone(), cx);
                        })),
                    ),
            )
    }

    fn render_settings_tab(&self, cfg: &AppConfig, cx: &mut Context<Self>) -> impl IntoElement {
        let config_path_str = AppConfig::config_path().display().to_string();

        let intervals: [(u64, &str); 5] = [
            (30, "30s"),
            (60, "1m"),
            (120, "2m"),
            (180, "3m"),
            (300, "5m"),
        ];
        let gains: [(f32, &str); 4] = [
            (0.005, "0.5%"),
            (0.015, "1.5%"),
            (0.030, "3.0%"),
            (0.050, "5.0%"),
        ];
        let backdrops = [
            BackdropStyle::Blurred,
            BackdropStyle::Mica,
            BackdropStyle::Transparent,
            BackdropStyle::Opaque,
        ];
        let waveforms = [
            WaveformKind::Sine20Hz,
            WaveformKind::Sine28Hz,
            WaveformKind::BrownNoise,
        ];

        div()
            .id("settings-scroll")
            .flex_1()
            .overflow_y_scroll()
            .px_4()
            .pb_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        settings_card("Keep-Alive Mode")
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(self.mode_choice(
                                        "mode-pulse",
                                        SignalMode::Pulse,
                                        cfg.signal_mode == SignalMode::Pulse,
                                        cx,
                                    ))
                                    .child(self.mode_choice(
                                        "mode-cont",
                                        SignalMode::Continuous,
                                        cfg.signal_mode == SignalMode::Continuous,
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0x94a3b8))
                                    .child(cfg.signal_mode.description()),
                            ),
                    )
                    .child(
                        settings_card("Signal Tuning")
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1p5()
                                    .child(section_sublabel("Waveform"))
                                    .child(div().flex().flex_wrap().gap_1p5().children(
                                        waveforms.into_iter().enumerate().map(|(i, wf)| {
                                            let selected = cfg.waveform == wf;
                                            chip_btn(
                                                SharedString::from(format!("wf-{i}")),
                                                wf.label(),
                                                selected,
                                            )
                                            .on_click(
                                                cx.listener(move |view, _, _, cx| {
                                                    view.sync_config(cx, |c| c.waveform = wf);
                                                }),
                                            )
                                        }),
                                    )),
                            )
                            .when(cfg.signal_mode == SignalMode::Pulse, |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1p5()
                                        .child(section_sublabel("Pulse Interval"))
                                        .child(div().flex().flex_wrap().gap_1p5().children(
                                            intervals.into_iter().map(|(secs, label)| {
                                                let selected = cfg.pulse_interval_secs == secs;
                                                chip_btn(
                                                    SharedString::from(format!("int-{secs}")),
                                                    label,
                                                    selected,
                                                )
                                                .on_click(
                                                    cx.listener(move |view, _, _, cx| {
                                                        view.sync_config(cx, |c| {
                                                            c.pulse_interval_secs = secs;
                                                        });
                                                    }),
                                                )
                                            }),
                                        )),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1p5()
                                    .child(section_sublabel("Signal Strength (Inaudible Gain)"))
                                    .child(div().flex().flex_wrap().gap_1p5().children(
                                        gains.into_iter().enumerate().map(|(i, (amp, label))| {
                                            let selected = (cfg.amplitude - amp).abs() < 0.001;
                                            chip_btn(
                                                SharedString::from(format!("amp-{i}")),
                                                label,
                                                selected,
                                            )
                                            .on_click(
                                                cx.listener(move |view, _, _, cx| {
                                                    view.sync_config(cx, |c| c.amplitude = amp);
                                                }),
                                            )
                                        }),
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0x64748b))
                                    .child("Tip: Keep Windows volume above 50% and adjust loudness on the speaker so the bar reliably senses the sub-bass pulse."),
                            ),
                    )
                    .child(
                        settings_card("Window Backdrop").child(
                            div().flex().flex_wrap().gap_1p5().children(
                                backdrops.into_iter().enumerate().map(|(i, style)| {
                                    let selected = cfg.backdrop == style;
                                    chip_btn(
                                        SharedString::from(format!("bg-{i}")),
                                        style.label(),
                                        selected,
                                    )
                                    .on_click(
                                        cx.listener(move |view, _, window, cx| {
                                            view.sync_config(cx, |c| c.backdrop = style);
                                            window.set_background_appearance(style.to_gpui());
                                        }),
                                    )
                                }),
                            ),
                        ),
                    )
                    .child(
                        settings_card("System & Tray")
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(rgb(0xf1f5f9))
                                                    .child("System Tray Mode"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(0x94a3b8))
                                                    .child("Show tray icon & hide to tray on close"),
                                            ),
                                    )
                                    .child(
                                        render_toggle("toggle-tray", cfg.tray_enabled).on_click(
                                            cx.listener(|view, _, _, cx| {
                                                view.sync_config(cx, |c| {
                                                    c.tray_enabled = !c.tray_enabled;
                                                });
                                            }),
                                        ),
                                    ),
                            )
                            .child(div().h(px(1.0)).bg(rgba(0xffffff_0e)))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(rgb(0xf1f5f9))
                                                    .child("Launch at Windows Startup"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(0x94a3b8))
                                                    .child("Auto-start when you sign in"),
                                            ),
                                    )
                                    .child(
                                        render_toggle("toggle-startup", cfg.launch_at_startup)
                                            .on_click(cx.listener(|view, _, _, cx| {
                                                let target = !cx
                                                    .global::<PortalRuntime>()
                                                    .config
                                                    .launch_at_startup;
                                                match set_launch_at_startup(target) {
                                                    Ok(()) => {
                                                        view.sync_config(cx, |c| {
                                                            c.launch_at_startup = target;
                                                        });
                                                    }
                                                    Err(err) => {
                                                        view.status_notice = Some(err);
                                                        cx.notify();
                                                    }
                                                }
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .px_1()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(rgb(0x64748b))
                                    .truncate()
                                    .child(config_path_str),
                            )
                            .child(
                                div()
                                    .id("btn-quit-app")
                                    .px_2p5()
                                    .py(px(5.0))
                                    .rounded_md()
                                    .bg(rgba(0xef4444_24))
                                    .border_1()
                                    .border_color(rgba(0xef4444_44))
                                    .hover(|h| h.bg(rgba(0xef4444_44)))
                                    .cursor_pointer()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(0xfecaca))
                                    .on_click(|_, _, cx| {
                                        cx.global::<PortalRuntime>().engine.shutdown();
                                        cx.quit();
                                    })
                                    .child("Quit App"),
                            ),
                    ),
            )
    }

    fn mode_choice(
        &self,
        id: &'static str,
        mode: SignalMode,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(id)
            .flex_1()
            .px_2p5()
            .py_2()
            .rounded_lg()
            .cursor_pointer()
            .text_xs()
            .font_weight(gpui::FontWeight::MEDIUM)
            .border_1()
            .when(selected, |s| {
                s.bg(rgba(0x10b981_26))
                    .border_color(rgba(0x34d399_66))
                    .text_color(rgb(0xecfdf5))
            })
            .when(!selected, |s| {
                s.bg(rgba(0xffffff_08))
                    .border_color(rgba(0xffffff_12))
                    .text_color(rgb(0x94a3b8))
                    .hover(|h| h.bg(rgba(0xffffff_14)).text_color(rgb(0xe2e8f0)))
            })
            .on_click(cx.listener(move |view, _, _, cx| {
                view.sync_config(cx, |c| c.signal_mode = mode);
            }))
            .child(mode.label())
    }
}

impl Render for PortalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cfg = cx.global::<PortalRuntime>().config.clone();

        let root_bg = match cfg.backdrop {
            BackdropStyle::Blurred => rgba(0x0b101b_b2),
            BackdropStyle::Mica => rgba(0x0d121d_c8),
            BackdropStyle::Transparent => rgba(0x0a0f1a_7c),
            BackdropStyle::Opaque => rgba(0x0d111a_ff),
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(root_bg)
            .border_1()
            .border_color(rgba(0xffffff_1a))
            .text_color(rgb(0xf8fafc))
            .child(self.render_titlebar(&cfg, cx))
            .child(self.render_tabs(cx))
            .child(match self.tab {
                ActiveTab::Devices => self.render_devices_tab(&cfg, cx).into_any_element(),
                ActiveTab::BoatBt => self.render_boat_bt_tab(&cfg, cx).into_any_element(),
                ActiveTab::Settings => self.render_settings_tab(&cfg, cx).into_any_element(),
            })
    }
}

fn render_toggle(id: impl Into<gpui::ElementId>, on: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .w(px(38.0))
        .h(px(22.0))
        .p(px(2.0))
        .rounded_full()
        .flex()
        .items_center()
        .when(on, |s| s.justify_end().bg(rgb(0x10b981)))
        .when(!on, |s| s.justify_start().bg(rgba(0xffffff_22)))
        .border_1()
        .border_color(if on {
            rgba(0x6ee7b7_66)
        } else {
            rgba(0xffffff_18)
        })
        .cursor_pointer()
        .child(
            div()
                .size(px(16.0))
                .rounded_full()
                .bg(rgb(0xffffff))
                .shadow_sm(),
        )
}

fn badge(text: &str, bg: gpui::Rgba, fg: gpui::Rgba) -> impl IntoElement {
    div()
        .px(px(6.0))
        .py(px(1.0))
        .rounded_full()
        .bg(bg)
        .text_xs()
        .text_color(fg)
        .child(text.to_string())
}

fn small_action_btn(
    id: &'static str,
    label: &'static str,
    highlight: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px_2()
        .py(px(4.0))
        .rounded_md()
        .cursor_pointer()
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .border_1()
        .when(highlight, |s| {
            s.bg(rgba(0x10b981_2e))
                .border_color(rgba(0x34d399_66))
                .text_color(rgb(0xecfdf5))
        })
        .when(!highlight, |s| {
            s.bg(rgba(0xffffff_10))
                .border_color(rgba(0xffffff_16))
                .text_color(rgb(0xcbd5e1))
                .hover(|h| h.bg(rgba(0xffffff_1e)).text_color(rgb(0xffffff)))
        })
        .child(label)
}

fn chip_btn(id: SharedString, label: &'static str, selected: bool) -> gpui::Stateful<gpui::Div> {
    chip_btn_owned(id, label.to_string(), selected)
}

fn chip_btn_owned(
    id: impl Into<gpui::ElementId>,
    label: String,
    selected: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px_2p5()
        .py(px(5.0))
        .rounded_md()
        .cursor_pointer()
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .border_1()
        .when(selected, |s| {
            s.bg(rgba(0x10b981_26))
                .border_color(rgba(0x34d399_66))
                .text_color(rgb(0xecfdf5))
        })
        .when(!selected, |s| {
            s.bg(rgba(0xffffff_08))
                .border_color(rgba(0xffffff_12))
                .text_color(rgb(0x94a3b8))
                .hover(|h| h.bg(rgba(0xffffff_16)).text_color(rgb(0xf1f5f9)))
        })
        .child(label)
}

fn settings_card(title: &'static str) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_2p5()
        .p_3()
        .rounded_xl()
        .bg(rgba(0xffffff_08))
        .border_1()
        .border_color(rgba(0xffffff_12))
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(0xe2e8f0))
                .child(title),
        )
}

fn section_sublabel(text: &'static str) -> impl IntoElement {
    div()
        .text_xs()
        .text_color(rgb(0x94a3b8))
        .child(text)
}

fn format_age(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else {
        format!("{}m {}s", secs / 60, secs % 60)
    }
}
