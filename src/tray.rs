use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub enum TrayAction {
    ShowWindow,
    PulseAll,
    TogglePause,
    Quit,
}

pub struct TrayManager {
    tray: Option<TrayIcon>,
    id_open: String,
    id_pulse: String,
    id_pause: String,
    id_quit: String,
    pause_item: Option<MenuItem>,
}

impl TrayManager {
    pub fn new(enabled: bool) -> Self {
        let mut mgr = Self {
            tray: None,
            id_open: String::new(),
            id_pulse: String::new(),
            id_pause: String::new(),
            id_quit: String::new(),
            pause_item: None,
        };
        if enabled {
            mgr.enable();
        }
        mgr
    }

    pub fn is_enabled(&self) -> bool {
        self.tray.is_some()
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if enabled && self.tray.is_none() {
            self.enable();
        } else if !enabled && self.tray.is_some() {
            self.tray = None;
            self.pause_item = None;
        }
    }

    fn enable(&mut self) {
        let menu = Menu::new();
        let open_item = MenuItem::new("Open SoundPortal", true, None);
        let pulse_item = MenuItem::new("Pulse All Now", true, None);
        let pause_item = MenuItem::new("Pause Keep-Alive", true, None);
        let sep = PredefinedMenuItem::separator();
        let quit_item = MenuItem::new("Quit SoundPortal", true, None);

        self.id_open = open_item.id().0.clone();
        self.id_pulse = pulse_item.id().0.clone();
        self.id_pause = pause_item.id().0.clone();
        self.id_quit = quit_item.id().0.clone();

        let _ = menu.append(&open_item);
        let _ = menu.append(&pulse_item);
        let _ = menu.append(&pause_item);
        let _ = menu.append(&sep);
        let _ = menu.append(&quit_item);

        let icon = build_portal_icon();
        if let Ok(tray) = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("SoundPortal — Audio Keep-Alive")
            .with_icon(icon)
            .build()
        {
            self.tray = Some(tray);
            self.pause_item = Some(pause_item);
        }
    }

    pub fn update_status(&self, enabled: bool, active_kept: usize) {
        if let Some(tray) = &self.tray {
            let tip = if !enabled {
                "SoundPortal — Paused".to_string()
            } else if active_kept == 0 {
                "SoundPortal — Idle (no active speakers toggled)".to_string()
            } else if active_kept == 1 {
                "SoundPortal — Keeping 1 speaker awake".to_string()
            } else {
                format!("SoundPortal — Keeping {active_kept} speakers awake")
            };
            let _ = tray.set_tooltip(Some(tip));
        }
        if let Some(item) = &self.pause_item {
            item.set_text(if enabled {
                "Pause Keep-Alive"
            } else {
                "Resume Keep-Alive"
            });
        }
    }

    pub fn poll_actions(&self) -> Vec<TrayAction> {
        let mut actions = Vec::new();
        if self.tray.is_none() {
            return actions;
        }

        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            match event {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
                | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => {
                    actions.push(TrayAction::ShowWindow);
                }
                _ => {}
            }
        }

        while let Ok(event) = MenuEvent::receiver().try_recv() {
            let id = event.id.0.as_str();
            if id == self.id_open {
                actions.push(TrayAction::ShowWindow);
            } else if id == self.id_pulse {
                actions.push(TrayAction::PulseAll);
            } else if id == self.id_pause {
                actions.push(TrayAction::TogglePause);
            } else if id == self.id_quit {
                actions.push(TrayAction::Quit);
            }
        }

        actions
    }
}

/// Renders a crisp 32x32 RGBA acoustic portal emblem in memory (no external .ico needed).
fn build_portal_icon() -> Icon {
    let size = 32usize;
    let mut rgba = vec![0u8; size * size * 4];
    let center = (size as f32 - 1.0) * 0.5;

    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();
            let idx = (y * size + x) * 4;

            if dist <= 14.5 {
                // Dark glass medallion base
                let mut r = 13.0f32;
                let mut g = 20.0f32;
                let mut b = 30.0f32;
                let edge_aa = (14.5 - dist).clamp(0.0, 1.0);

                // Subtle outer emerald ring
                let outer_ring = (1.0 - (dist - 12.6).abs() / 1.35).clamp(0.0, 1.0);
                // Inner acoustic wave ring
                let mid_ring = (1.0 - (dist - 8.2).abs() / 1.15).clamp(0.0, 1.0);
                // Glowing core dot
                let core = (1.0 - (dist / 4.2)).clamp(0.0, 1.0);

                let glow = (outer_ring * 0.9 + mid_ring * 0.65 + core * 1.15).clamp(0.0, 1.0);
                // Blend toward bright emerald/cyan (#34d399 -> #6ee7b7)
                r = r + (52.0 - r) * glow + core * 40.0;
                g = g + (211.0 - g) * glow + core * 30.0;
                b = b + (153.0 - b) * glow + core * 45.0;

                rgba[idx] = r.clamp(0.0, 255.0) as u8;
                rgba[idx + 1] = g.clamp(0.0, 255.0) as u8;
                rgba[idx + 2] = b.clamp(0.0, 255.0) as u8;
                rgba[idx + 3] = (255.0 * edge_aa) as u8;
            }
        }
    }

    Icon::from_rgba(rgba, size as u32, size as u32).expect("failed to build tray icon")
}
