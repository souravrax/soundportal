use crate::PortalRuntime;
use crate::audio::{AudioSnapshot, BluetoothDeviceView, DetectedDevice};
use crate::config::{AppConfig, BackdropStyle, SignalMode, WaveformKind, set_launch_at_startup};
use gpui::{
    Context, MouseButton, Render, Rgba, SharedString, Window, WindowAppearance,
    WindowBackgroundAppearance, WindowControlArea, div, prelude::*, px, rgb, rgba,
    transparent_black,
};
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

/// Neutral light/dark adaptive palette designed to sit directly over untinted native Mica / Vibrancy blur.
#[derive(Clone, Copy)]
struct Theme {
    opaque_bg: Rgba,
    text_primary: Rgba,
    text_secondary: Rgba,
    text_muted: Rgba,
    surface: Rgba,
    surface_subtle: Rgba,
    surface_hover: Rgba,
    surface_active_tab: Rgba,
    tab_track: Rgba,
    border: Rgba,
    border_subtle: Rgba,
    toggle_off: Rgba,
    accent_bg: Rgba,
    accent_border: Rgba,
    accent_text: Rgba,
    boat_bg: Rgba,
    boat_border: Rgba,
    boat_text: Rgba,
    bt_bg: Rgba,
    bt_text: Rgba,
    chip_bg: Rgba,
    chip_text: Rgba,
}

impl Theme {
    fn from_appearance(appearance: WindowAppearance) -> Self {
        let is_light = matches!(
            appearance,
            WindowAppearance::Light | WindowAppearance::VibrantLight
        );
        if is_light {
            Self {
                opaque_bg: rgb(0xf3f4f6),
                text_primary: rgb(0x111827),
                text_secondary: rgb(0x4b5563),
                text_muted: rgb(0x6b7280),
                surface: rgba(0xffffff_70),
                surface_subtle: rgba(0xffffff_48),
                surface_hover: rgba(0x000000_0c),
                surface_active_tab: rgba(0xffffff_cc),
                tab_track: rgba(0x000000_0d),
                border: rgba(0x000000_18),
                border_subtle: rgba(0x000000_0f),
                toggle_off: rgba(0x000000_26),
                accent_bg: rgba(0x10b981_22),
                accent_border: rgba(0x059669_66),
                accent_text: rgb(0x047857),
                boat_bg: rgba(0xe11d48_1a),
                boat_border: rgba(0xe11d48_44),
                boat_text: rgb(0xbe123c),
                bt_bg: rgba(0x0284c7_1c),
                bt_text: rgb(0x0369a1),
                chip_bg: rgba(0x000000_0a),
                chip_text: rgb(0x374151),
            }
        } else {
            Self {
                opaque_bg: rgb(0x18181b),
                text_primary: rgb(0xfafafa),
                text_secondary: rgb(0xa1a1aa),
                text_muted: rgb(0x71717a),
                surface: rgba(0xffffff_0c),
                surface_subtle: rgba(0xffffff_07),
                surface_hover: rgba(0xffffff_16),
                surface_active_tab: rgba(0xffffff_1c),
                tab_track: rgba(0x000000_28),
                border: rgba(0xffffff_18),
                border_subtle: rgba(0xffffff_10),
                toggle_off: rgba(0xffffff_24),
                accent_bg: rgba(0x10b981_22),
                accent_border: rgba(0x34d399_55),
                accent_text: rgb(0x6ee7b7),
                boat_bg: rgba(0xf43f5e_1c),
                boat_border: rgba(0xfb7185_44),
                boat_text: rgb(0xfda4af),
                bt_bg: rgba(0x38bdf8_20),
                bt_text: rgb(0x7dd3fc),
                chip_bg: rgba(0xffffff_10),
                chip_text: rgb(0xd4d4d8),
            }
        }
    }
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
            let bt_ref = matched_bt.as_ref().map(|(m, n)| (m.as_str(), n.as_str()));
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

    /// Draggable header bar (works alongside the OS native titlebar & minimize/close controls).
    fn render_header(&self, cfg: &AppConfig, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let active_count = self.snapshot.active_kept_count;
        let (pill_bg, pill_border, pill_text, pill_label) = if !cfg.keep_alive_enabled {
            (
                rgba(0xf59e0b_22),
                rgba(0xf59e0b_55),
                rgb(0xd97706),
                "PAUSED".to_string(),
            )
        } else if active_count > 0 {
            (
                theme.accent_bg,
                theme.accent_border,
                theme.accent_text,
                format!("{active_count} AWAKE"),
            )
        } else {
            (
                theme.chip_bg,
                theme.border,
                theme.text_secondary,
                "IDLE".to_string(),
            )
        };

        let dot_color = if !cfg.keep_alive_enabled {
            rgb(0xf59e0b)
        } else if self.snapshot.any_pulsing || active_count > 0 {
            rgb(0x10b981)
        } else {
            theme.text_muted
        };

        div()
            .id("drag-header")
            .window_control_area(WindowControlArea::Drag)
            .flex()
            .items_center()
            .justify_between()
            .px_4()
            .pt_3()
            .pb_1()
            .on_mouse_down(MouseButton::Left, |_, window, _| {
                window.start_window_move();
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().size(px(9.0)).rounded_full().bg(dot_color))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child("SoundPortal"),
                    )
                    .child(
                        div()
                            .px_2()
                            .py(px(1.5))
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
                    .gap_1p5()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        small_action_btn(
                            "hdr-pause",
                            if cfg.keep_alive_enabled {
                                "Pause"
                            } else {
                                "Resume"
                            },
                            !cfg.keep_alive_enabled,
                            theme,
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.sync_config(cx, |c| {
                                c.keep_alive_enabled = !c.keep_alive_enabled;
                            });
                        })),
                    )
                    .child(
                        small_action_btn("hdr-scan", "Scan", false, theme).on_click(cx.listener(
                            |view, _, _, cx| {
                                cx.global::<PortalRuntime>().engine.refresh_now();
                                view.status_notice =
                                    Some("Rescanned audio & Bluetooth devices".into());
                                cx.notify();
                            },
                        )),
                    ),
            )
    }

    fn render_tabs(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let dev_count = self.snapshot.devices.len();
        let bt_count = self.snapshot.bt_devices.len();

        div()
            .px_4()
            .pt_2()
            .pb_2()
            .child(
                div()
                    .flex()
                    .gap_1()
                    .p(px(3.0))
                    .rounded_lg()
                    .bg(theme.tab_track)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .child(self.tab_button(
                        "tab-devices",
                        "Speakers",
                        Some(dev_count),
                        ActiveTab::Devices,
                        theme,
                        cx,
                    ))
                    .child(self.tab_button(
                        "tab-boat-bt",
                        "boAt / BT",
                        Some(bt_count),
                        ActiveTab::BoatBt,
                        theme,
                        cx,
                    ))
                    .child(self.tab_button(
                        "tab-settings",
                        "Settings",
                        None,
                        ActiveTab::Settings,
                        theme,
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
        theme: Theme,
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
            .py(px(5.0))
            .rounded_md()
            .cursor_pointer()
            .text_xs()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .when(active, |s| {
                s.bg(theme.surface_active_tab)
                    .text_color(theme.text_primary)
                    .border_1()
                    .border_color(theme.border)
            })
            .when(!active, |s| {
                s.text_color(theme.text_secondary)
                    .hover(|h| h.text_color(theme.text_primary))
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
                        .py(px(0.5))
                        .rounded_full()
                        .bg(theme.chip_bg)
                        .text_xs()
                        .text_color(theme.chip_text)
                        .child(format!("{c}")),
                )
            })
    }

    fn render_devices_tab(
        &self,
        cfg: &AppConfig,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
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
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .child("No audio output devices detected yet. Connect a speaker and click Scan."),
            );
        } else {
            for (idx, dev) in self.snapshot.devices.iter().enumerate() {
                list = list.child(self.render_device_card(idx, dev, cfg, theme, cx));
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
                        .text_color(theme.text_muted)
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
                        .bg(theme.surface_subtle)
                        .border_1()
                        .border_color(theme.border_subtle)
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
                                        .bg(theme.text_muted),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.text_secondary)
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
                                .bg(theme.chip_bg)
                                .hover(|h| h.bg(rgba(0xef4444_30)).text_color(rgb(0xef4444)))
                                .cursor_pointer()
                                .text_xs()
                                .text_color(theme.text_secondary)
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
            .gap_2p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .rounded_xl()
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .child(mode_summary),
                    )
                    .child(
                        small_action_btn("btn-pulse-all", "Pulse All", false, theme).on_click(
                            cx.listener(|view, _, _, cx| {
                                cx.global::<PortalRuntime>().engine.pulse_all();
                                view.status_notice =
                                    Some("Sent keep-alive pulse to active speakers".into());
                                cx.notify();
                            }),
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
                        .bg(theme.accent_bg)
                        .border_1()
                        .border_color(theme.accent_border)
                        .text_xs()
                        .text_color(theme.accent_text)
                        .child(msg),
                )
            })
    }

    fn render_boat_bt_tab(
        &self,
        cfg: &AppConfig,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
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
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .child("No Bluetooth devices match this filter."),
            );
        } else {
            for (idx, bt) in filtered.into_iter().enumerate() {
                list = list.child(self.render_bt_card(idx, bt, cfg, theme, cx));
            }
        }

        div()
            .flex_1()
            .flex()
            .flex_col()
            .overflow_hidden()
            .px_4()
            .pb_3()
            .gap_2p5()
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
                            theme,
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
                            theme,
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
                            theme,
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.bt_filter = BtFilter::AllPaired;
                            cx.notify();
                        })),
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
                        .bg(theme.accent_bg)
                        .border_1()
                        .border_color(theme.accent_border)
                        .text_xs()
                        .text_color(theme.accent_text)
                        .child(msg),
                )
            })
    }

    fn render_bt_card(
        &self,
        idx: usize,
        bt: &BluetoothDeviceView,
        cfg: &AppConfig,
        theme: Theme,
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
                theme.accent_bg
            } else if bt.info.is_boat {
                theme.boat_bg
            } else {
                theme.surface
            })
            .border_1()
            .border_color(if active_now {
                theme.accent_border
            } else if bt.info.is_boat {
                theme.boat_border
            } else {
                theme.border_subtle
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
                                        rgb(0x10b981)
                                    } else if is_online {
                                        rgb(0x0ea5e9)
                                    } else if bt.is_kept {
                                        rgb(0xf59e0b)
                                    } else {
                                        theme.text_muted
                                    }),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme.text_primary)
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
                                el.child(badge("boAt", theme.boat_bg, theme.boat_text))
                            })
                            .child(badge(&bt.info.mac, theme.chip_bg, theme.chip_text))
                            .child(badge(
                                &bt.info.manufacturer_name,
                                if bt.info.is_jieli {
                                    rgba(0xf59e0b_22)
                                } else {
                                    theme.bt_bg
                                },
                                if bt.info.is_jieli {
                                    rgb(0xd97706)
                                } else {
                                    theme.bt_text
                                },
                            ))
                            .when_some(bt.info.bt_version.clone(), |el, ver| {
                                el.child(badge(&ver, theme.chip_bg, theme.chip_text))
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(if active_now {
                                theme.accent_text
                            } else if is_online {
                                theme.bt_text
                            } else {
                                theme.text_secondary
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
                                    .bg(theme.chip_bg)
                                    .border_1()
                                    .border_color(theme.border)
                                    .hover(|h| h.bg(theme.accent_bg).text_color(theme.accent_text))
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(theme.chip_text)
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
                            theme,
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
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_now = dev.is_kept && cfg.keep_alive_enabled;
        let toggle_name = dev.name.clone();
        let matched_bt = dev.mac.clone().zip(dev.bt_name.clone());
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
                theme.accent_bg
            } else {
                theme.surface
            })
            .border_1()
            .border_color(if active_now {
                theme.accent_border
            } else {
                theme.border_subtle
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
                                        rgb(0x10b981)
                                    } else if active_now {
                                        rgb(0x059669)
                                    } else {
                                        theme.text_muted
                                    }),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme.text_primary)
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
                                el.child(badge("boAt", theme.boat_bg, theme.boat_text))
                            })
                            .child(badge(
                                &dev.interface_label,
                                if dev.is_bluetooth {
                                    theme.bt_bg
                                } else {
                                    theme.chip_bg
                                },
                                if dev.is_bluetooth {
                                    theme.bt_text
                                } else {
                                    theme.chip_text
                                },
                            ))
                            .when_some(dev.mac.clone(), |el, mac| {
                                el.child(badge(&mac, theme.chip_bg, theme.chip_text))
                            })
                            .when(dev.is_default, |el| {
                                el.child(badge("Default", theme.chip_bg, theme.chip_text))
                            })
                            .when(dev.is_pulsing, |el| {
                                el.child(badge("Pulsing", theme.accent_bg, theme.accent_text))
                            })
                            .when(dev.is_streaming, |el| {
                                el.child(badge("Live", theme.accent_bg, theme.accent_text))
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(if dev.last_error.is_some() {
                                rgb(0xef4444)
                            } else if active_now {
                                theme.accent_text
                            } else {
                                theme.text_secondary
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
                                .bg(theme.chip_bg)
                                .border_1()
                                .border_color(theme.border)
                                .hover(|h| h.bg(theme.accent_bg).text_color(theme.accent_text))
                                .cursor_pointer()
                                .text_xs()
                                .text_color(theme.chip_text)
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
                            theme,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.toggle_device(toggle_name.clone(), matched_bt.clone(), cx);
                        })),
                    ),
            )
    }

    fn render_settings_tab(
        &self,
        cfg: &AppConfig,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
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
            BackdropStyle::Native,
            BackdropStyle::MicaAlt,
            BackdropStyle::Blur,
            BackdropStyle::Clear,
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
                        settings_card("Keep-Alive Mode", theme)
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(self.mode_choice(
                                        "mode-pulse",
                                        SignalMode::Pulse,
                                        cfg.signal_mode == SignalMode::Pulse,
                                        theme,
                                        cx,
                                    ))
                                    .child(self.mode_choice(
                                        "mode-cont",
                                        SignalMode::Continuous,
                                        cfg.signal_mode == SignalMode::Continuous,
                                        theme,
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_secondary)
                                    .child(cfg.signal_mode.description()),
                            ),
                    )
                    .child(
                        settings_card("Signal Tuning", theme)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1p5()
                                    .child(section_sublabel("Waveform", theme))
                                    .child(div().flex().flex_wrap().gap_1p5().children(
                                        waveforms.into_iter().enumerate().map(|(i, wf)| {
                                            let selected = cfg.waveform == wf;
                                            chip_btn(
                                                SharedString::from(format!("wf-{i}")),
                                                wf.label(),
                                                selected,
                                                theme,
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
                                        .child(section_sublabel("Pulse Interval", theme))
                                        .child(div().flex().flex_wrap().gap_1p5().children(
                                            intervals.into_iter().map(|(secs, label)| {
                                                let selected = cfg.pulse_interval_secs == secs;
                                                chip_btn(
                                                    SharedString::from(format!("int-{secs}")),
                                                    label,
                                                    selected,
                                                    theme,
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
                                    .child(section_sublabel(
                                        "Signal Strength (Inaudible Gain)",
                                        theme,
                                    ))
                                    .child(div().flex().flex_wrap().gap_1p5().children(
                                        gains.into_iter().enumerate().map(|(i, (amp, label))| {
                                            let selected = (cfg.amplitude - amp).abs() < 0.001;
                                            chip_btn(
                                                SharedString::from(format!("amp-{i}")),
                                                label,
                                                selected,
                                                theme,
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
                                    .text_color(theme.text_muted)
                                    .child("Tip: Keep Windows volume above 50% and adjust loudness on the speaker so the bar reliably senses the sub-bass pulse."),
                            ),
                    )
                    .child(
                        settings_card("Native Window Backdrop (Zero Tint)", theme).child(
                            div().flex().flex_wrap().gap_1p5().children(
                                backdrops.into_iter().enumerate().map(|(i, style)| {
                                    let selected = cfg.backdrop == style;
                                    chip_btn(
                                        SharedString::from(format!("bg-{i}")),
                                        style.label(),
                                        selected,
                                        theme,
                                    )
                                    .on_click(
                                        cx.listener(move |view, _, window, cx| {
                                            view.sync_config(cx, |c| c.backdrop = style);
                                            // Reset previous Windows composition attribute cleanly before applying new native material.
                                            window.set_background_appearance(
                                                WindowBackgroundAppearance::Opaque,
                                            );
                                            window.set_background_appearance(style.to_gpui());
                                        }),
                                    )
                                }),
                            ),
                        ),
                    )
                    .child(
                        settings_card("System & Tray", theme)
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
                                                    .text_color(theme.text_primary)
                                                    .child("System Tray Mode"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme.text_secondary)
                                                    .child("Show tray icon & hide to tray on close"),
                                            ),
                                    )
                                    .child(
                                        render_toggle("toggle-tray", cfg.tray_enabled, theme)
                                            .on_click(cx.listener(|view, _, _, cx| {
                                                view.sync_config(cx, |c| {
                                                    c.tray_enabled = !c.tray_enabled;
                                                });
                                            })),
                                    ),
                            )
                            .child(div().h(px(1.0)).bg(theme.border_subtle))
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
                                                    .text_color(theme.text_primary)
                                                    .child("Launch at Windows Startup"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme.text_secondary)
                                                    .child("Auto-start when you sign in"),
                                            ),
                                    )
                                    .child(
                                        render_toggle(
                                            "toggle-startup",
                                            cfg.launch_at_startup,
                                            theme,
                                        )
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
                                    .text_color(theme.text_muted)
                                    .truncate()
                                    .child(config_path_str),
                            )
                            .child(
                                div()
                                    .id("btn-quit-app")
                                    .px_2p5()
                                    .py(px(5.0))
                                    .rounded_md()
                                    .bg(rgba(0xef4444_20))
                                    .border_1()
                                    .border_color(rgba(0xef4444_44))
                                    .hover(|h| h.bg(rgba(0xef4444_36)))
                                    .cursor_pointer()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(0xef4444))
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
        theme: Theme,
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
                s.bg(theme.accent_bg)
                    .border_color(theme.accent_border)
                    .text_color(theme.accent_text)
            })
            .when(!selected, |s| {
                s.bg(theme.surface_subtle)
                    .border_color(theme.border_subtle)
                    .text_color(theme.text_secondary)
                    .hover(|h| h.bg(theme.surface_hover).text_color(theme.text_primary))
            })
            .on_click(cx.listener(move |view, _, _, cx| {
                view.sync_config(cx, |c| c.signal_mode = mode);
            }))
            .child(mode.label())
    }
}

impl Render for PortalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cfg = cx.global::<PortalRuntime>().config.clone();
        let theme = Theme::from_appearance(window.appearance());

        // Zero tint on the root canvas so native Windows Mica / Acrylic, macOS Blur, or Linux Blur shows cleanly.
        let root_bg = match cfg.backdrop {
            BackdropStyle::Opaque => theme.opaque_bg.into(),
            _ => transparent_black(),
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(root_bg)
            .text_color(theme.text_primary)
            .child(self.render_header(&cfg, theme, cx))
            .child(self.render_tabs(theme, cx))
            .child(match self.tab {
                ActiveTab::Devices => self.render_devices_tab(&cfg, theme, cx).into_any_element(),
                ActiveTab::BoatBt => self.render_boat_bt_tab(&cfg, theme, cx).into_any_element(),
                ActiveTab::Settings => self.render_settings_tab(&cfg, theme, cx).into_any_element(),
            })
    }
}

fn render_toggle(
    id: impl Into<gpui::ElementId>,
    on: bool,
    theme: Theme,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .w(px(38.0))
        .h(px(22.0))
        .p(px(2.0))
        .rounded_full()
        .flex()
        .items_center()
        .when(on, |s| s.justify_end().bg(rgb(0x10b981)))
        .when(!on, |s| s.justify_start().bg(theme.toggle_off))
        .border_1()
        .border_color(if on {
            rgba(0x34d399_66)
        } else {
            theme.border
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

fn badge(text: &str, bg: Rgba, fg: Rgba) -> impl IntoElement {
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
    theme: Theme,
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
            s.bg(theme.accent_bg)
                .border_color(theme.accent_border)
                .text_color(theme.accent_text)
        })
        .when(!highlight, |s| {
            s.bg(theme.chip_bg)
                .border_color(theme.border)
                .text_color(theme.chip_text)
                .hover(|h| h.bg(theme.surface_hover).text_color(theme.text_primary))
        })
        .child(label)
}

fn chip_btn(
    id: SharedString,
    label: &'static str,
    selected: bool,
    theme: Theme,
) -> gpui::Stateful<gpui::Div> {
    chip_btn_owned(id, label.to_string(), selected, theme)
}

fn chip_btn_owned(
    id: impl Into<gpui::ElementId>,
    label: String,
    selected: bool,
    theme: Theme,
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
            s.bg(theme.accent_bg)
                .border_color(theme.accent_border)
                .text_color(theme.accent_text)
        })
        .when(!selected, |s| {
            s.bg(theme.surface_subtle)
                .border_color(theme.border_subtle)
                .text_color(theme.text_secondary)
                .hover(|h| h.bg(theme.surface_hover).text_color(theme.text_primary))
        })
        .child(label)
}

fn settings_card(title: &'static str, theme: Theme) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_2p5()
        .p_3()
        .rounded_xl()
        .bg(theme.surface)
        .border_1()
        .border_color(theme.border_subtle)
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(title),
        )
}

fn section_sublabel(text: &'static str, theme: Theme) -> impl IntoElement {
    div()
        .text_xs()
        .text_color(theme.text_secondary)
        .child(text)
}

fn format_age(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else {
        format!("{}m {}s", secs / 60, secs % 60)
    }
}
