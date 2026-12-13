use gpui::WindowBackgroundAppearance;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SignalMode {
    Pulse,
    Continuous,
}

impl SignalMode {
    pub fn label(self) -> &'static str {
        match self {
            SignalMode::Pulse => "Sub-Audible Pulse",
            SignalMode::Continuous => "Continuous Stream",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            SignalMode::Pulse => "Fires a smooth 1.5s sub-bass pulse periodically (saves battery)",
            SignalMode::Continuous => "Holds the audio stream open continuously (stops clipped audio)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaveformKind {
    Sine20Hz,
    Sine28Hz,
    BrownNoise,
}

impl WaveformKind {
    pub fn label(self) -> &'static str {
        match self {
            WaveformKind::Sine20Hz => "20 Hz Sub-Bass",
            WaveformKind::Sine28Hz => "28 Hz Low Sine",
            WaveformKind::BrownNoise => "Soft Brown Noise",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackdropStyle {
    Blurred,
    Mica,
    Transparent,
    Opaque,
}

impl BackdropStyle {
    pub fn label(self) -> &'static str {
        match self {
            BackdropStyle::Blurred => "Blurred",
            BackdropStyle::Mica => "Mica",
            BackdropStyle::Transparent => "Glass",
            BackdropStyle::Opaque => "Opaque",
        }
    }

    pub fn to_gpui(self) -> WindowBackgroundAppearance {
        match self {
            BackdropStyle::Blurred => WindowBackgroundAppearance::Blurred,
            BackdropStyle::Mica => WindowBackgroundAppearance::MicaBackdrop,
            BackdropStyle::Transparent => WindowBackgroundAppearance::Transparent,
            BackdropStyle::Opaque => WindowBackgroundAppearance::Opaque,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub kept_devices: Vec<String>,
    pub keep_alive_enabled: bool,
    pub signal_mode: SignalMode,
    pub waveform: WaveformKind,
    pub pulse_interval_secs: u64,
    pub pulse_duration_ms: u64,
    pub amplitude: f32,
    pub backdrop: BackdropStyle,
    pub tray_enabled: bool,
    pub launch_at_startup: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            kept_devices: Vec::new(),
            keep_alive_enabled: true,
            signal_mode: SignalMode::Pulse,
            waveform: WaveformKind::Sine20Hz,
            pulse_interval_secs: 120,
            pulse_duration_ms: 1500,
            amplitude: 0.015,
            backdrop: BackdropStyle::Blurred,
            tray_enabled: true,
            launch_at_startup: false,
        }
    }
}

impl AppConfig {
    pub fn config_path() -> PathBuf {
        let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        base.join("SoundPortal").join("config.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(mut cfg) = serde_json::from_str::<Self>(&raw)
        {
            cfg.launch_at_startup = is_launch_at_startup_enabled();
            return cfg;
        }
        let mut cfg = Self::default();
        cfg.launch_at_startup = is_launch_at_startup_enabled();
        cfg
    }

    pub fn save(&self) {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }

    pub fn is_device_kept(&self, name: &str) -> bool {
        self.kept_devices.iter().any(|d| d.eq_ignore_ascii_case(name))
    }

    pub fn toggle_device(&mut self, name: &str) -> bool {
        if let Some(idx) = self
            .kept_devices
            .iter()
            .position(|d| d.eq_ignore_ascii_case(name))
        {
            self.kept_devices.remove(idx);
            self.save();
            false
        } else {
            self.kept_devices.push(name.to_string());
            self.save();
            true
        }
    }

    pub fn remove_kept_device(&mut self, name: &str) {
        self.kept_devices.retain(|d| !d.eq_ignore_ascii_case(name));
        self.save();
    }
}

#[cfg(target_os = "windows")]
pub fn is_launch_at_startup_enabled() -> bool {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::core::PCWSTR;

    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0"
        .encode_utf16()
        .collect();
    let value_name: Vec<u16> = "SoundPortal\0".encode_utf16().collect();

    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let exists = RegQueryValueExW(
            hkey,
            PCWSTR(value_name.as_ptr()),
            None,
            None,
            None,
            None,
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        exists
    }
}

#[cfg(target_os = "windows")]
pub fn set_launch_at_startup(enabled: bool) -> Result<(), String> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
        RegOpenKeyExW, RegSetValueExW,
    };
    use windows::core::PCWSTR;

    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0"
        .encode_utf16()
        .collect();
    let value_name: Vec<u16> = "SoundPortal\0".encode_utf16().collect();

    unsafe {
        let mut hkey = HKEY::default();
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_SET_VALUE,
            &mut hkey,
        )
        .map_err(|e| format!("Registry open failed: {e}"))?;

        let result = if enabled {
            let exe = std::env::current_exe()
                .map_err(|e| format!("Could not resolve exe path: {e}"))?;
            let cmd = format!("\"{}\"\0", exe.display());
            let wide: Vec<u16> = cmd.encode_utf16().collect();
            let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            RegSetValueExW(hkey, PCWSTR(value_name.as_ptr()), Some(0), REG_SZ, Some(bytes))
                .map_err(|e| format!("Registry write failed: {e}"))
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(value_name.as_ptr()));
            Ok(())
        };

        let _ = RegCloseKey(hkey);
        result
    }
}

#[cfg(not(target_os = "windows"))]
pub fn is_launch_at_startup_enabled() -> bool {
    false
}

#[cfg(not(target_os = "windows"))]
pub fn set_launch_at_startup(_enabled: bool) -> Result<(), String> {
    Ok(())
}
