use crate::config::{AppConfig, SignalMode, WaveformKind};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, DeviceType, InterfaceType, SampleFormat, Stream};
use std::collections::HashMap;
use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct DetectedDevice {
    pub name: String,
    pub is_default: bool,
    pub is_bluetooth: bool,
    pub interface_label: String,
    pub device_type_label: String,
    pub is_kept: bool,
    pub is_pulsing: bool,
    pub is_streaming: bool,
    pub last_pulse_secs_ago: Option<u64>,
    pub pulse_count: u64,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AudioSnapshot {
    pub devices: Vec<DetectedDevice>,
    pub offline_kept_devices: Vec<String>,
    pub active_kept_count: usize,
    pub any_pulsing: bool,
}

enum AudioCommand {
    UpdateConfig(AppConfig),
    RefreshNow,
    PulseDevice(String),
    PulseAll,
    Shutdown,
}

#[derive(Default)]
struct DeviceRuntimeStats {
    last_pulse: Option<Instant>,
    pulse_count: u64,
    is_pulsing: bool,
    is_streaming: bool,
    last_error: Option<String>,
}

struct SharedState {
    devices: Vec<RawDeviceInfo>,
    stats: HashMap<String, DeviceRuntimeStats>,
    config: AppConfig,
}

#[derive(Clone)]
struct RawDeviceInfo {
    name: String,
    is_default: bool,
    is_bluetooth: bool,
    interface_label: String,
    device_type_label: String,
}

pub struct AudioEngine {
    tx: Sender<AudioCommand>,
    shared: Arc<Mutex<SharedState>>,
}

impl AudioEngine {
    pub fn start(initial_config: AppConfig) -> Self {
        let (tx, rx) = mpsc::channel::<AudioCommand>();
        let shared = Arc::new(Mutex::new(SharedState {
            devices: Vec::new(),
            stats: HashMap::new(),
            config: initial_config.clone(),
        }));

        let worker_shared = Arc::clone(&shared);
        thread::Builder::new()
            .name("soundportal-audio".into())
            .spawn(move || run_worker(rx, worker_shared, initial_config))
            .expect("failed to spawn audio worker");

        Self { tx, shared }
    }

    pub fn update_config(&self, config: AppConfig) {
        if let Ok(mut guard) = self.shared.lock() {
            guard.config = config.clone();
        }
        let _ = self.tx.send(AudioCommand::UpdateConfig(config));
    }

    pub fn refresh_now(&self) {
        let _ = self.tx.send(AudioCommand::RefreshNow);
    }

    pub fn pulse_device(&self, name: String) {
        let _ = self.tx.send(AudioCommand::PulseDevice(name));
    }

    pub fn pulse_all(&self) {
        let _ = self.tx.send(AudioCommand::PulseAll);
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(AudioCommand::Shutdown);
    }

    pub fn snapshot(&self) -> AudioSnapshot {
        let guard = self.shared.lock().unwrap();
        let now = Instant::now();
        let mut devices: Vec<DetectedDevice> = guard
            .devices
            .iter()
            .map(|raw| {
                let st = guard.stats.get(&raw.name);
                let is_kept = guard.config.is_device_kept(&raw.name);
                DetectedDevice {
                    name: raw.name.clone(),
                    is_default: raw.is_default,
                    is_bluetooth: raw.is_bluetooth,
                    interface_label: raw.interface_label.clone(),
                    device_type_label: raw.device_type_label.clone(),
                    is_kept,
                    is_pulsing: st.map(|s| s.is_pulsing).unwrap_or(false),
                    is_streaming: st.map(|s| s.is_streaming).unwrap_or(false),
                    last_pulse_secs_ago: st
                        .and_then(|s| s.last_pulse)
                        .map(|t| now.saturating_duration_since(t).as_secs()),
                    pulse_count: st.map(|s| s.pulse_count).unwrap_or(0),
                    last_error: st.and_then(|s| s.last_error.clone()),
                }
            })
            .collect();

        // Sort: kept first, then Bluetooth, then default, then alphabetically.
        devices.sort_by(|a, b| {
            b.is_kept
                .cmp(&a.is_kept)
                .then_with(|| b.is_bluetooth.cmp(&a.is_bluetooth))
                .then_with(|| b.is_default.cmp(&a.is_default))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });

        let active_kept_count = devices.iter().filter(|d| d.is_kept).count();
        let any_pulsing = devices.iter().any(|d| d.is_pulsing);

        let offline_kept_devices: Vec<String> = guard
            .config
            .kept_devices
            .iter()
            .filter(|saved| {
                !devices
                    .iter()
                    .any(|d| d.name.eq_ignore_ascii_case(saved.as_str()))
            })
            .cloned()
            .collect();

        AudioSnapshot {
            devices,
            offline_kept_devices,
            active_kept_count,
            any_pulsing,
        }
    }
}

struct ContinuousHolder {
    _stream: Stream,
    waveform: WaveformKind,
    amplitude: f32,
}

fn run_worker(rx: Receiver<AudioCommand>, shared: Arc<Mutex<SharedState>>, mut config: AppConfig) {
    let mut continuous_streams: HashMap<String, ContinuousHolder> = HashMap::new();
    let mut last_scan = Instant::now() - Duration::from_secs(60);

    loop {
        // Drain pending commands with a short wait so periodic checks stay responsive.
        match rx.recv_timeout(Duration::from_millis(400)) {
            Ok(cmd) => {
                if handle_command(cmd, &mut config, &shared, &mut continuous_streams, &mut last_scan)
                {
                    break;
                }
                while let Ok(more) = rx.try_recv() {
                    if handle_command(
                        more,
                        &mut config,
                        &shared,
                        &mut continuous_streams,
                        &mut last_scan,
                    ) {
                        return;
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        // Rescan Windows audio devices every 3 seconds.
        if last_scan.elapsed() >= Duration::from_secs(3) {
            refresh_devices(&shared);
            last_scan = Instant::now();
        }

        // Sync continuous streams or schedule periodic pulses.
        reconcile_keep_alive(&config, &shared, &mut continuous_streams);
    }

    continuous_streams.clear();
}

fn handle_command(
    cmd: AudioCommand,
    config: &mut AppConfig,
    shared: &Arc<Mutex<SharedState>>,
    continuous_streams: &mut HashMap<String, ContinuousHolder>,
    last_scan: &mut Instant,
) -> bool {
    match cmd {
        AudioCommand::UpdateConfig(new_cfg) => {
            *config = new_cfg;
            if let Ok(mut g) = shared.lock() {
                g.config = config.clone();
            }
            // Tear down continuous streams whose params or enabled state changed.
            continuous_streams.retain(|name, holder| {
                config.keep_alive_enabled
                    && config.signal_mode == SignalMode::Continuous
                    && config.is_device_kept(name)
                    && holder.waveform == config.waveform
                    && (holder.amplitude - config.amplitude).abs() < 0.0001
            });
            reconcile_keep_alive(config, shared, continuous_streams);
            false
        }
        AudioCommand::RefreshNow => {
            refresh_devices(shared);
            *last_scan = Instant::now();
            reconcile_keep_alive(config, shared, continuous_streams);
            false
        }
        AudioCommand::PulseDevice(name) => {
            fire_pulse_async(name, config.clone(), Arc::clone(shared));
            false
        }
        AudioCommand::PulseAll => {
            let targets: Vec<String> = {
                let g = shared.lock().unwrap();
                g.devices
                    .iter()
                    .filter(|d| config.is_device_kept(&d.name))
                    .map(|d| d.name.clone())
                    .collect()
            };
            for target in targets {
                fire_pulse_async(target, config.clone(), Arc::clone(shared));
            }
            false
        }
        AudioCommand::Shutdown => true,
    }
}

fn refresh_devices(shared: &Arc<Mutex<SharedState>>) {
    let host = cpal::default_host();
    let default_name = host
        .default_output_device()
        .and_then(|d| d.description().ok())
        .map(|desc| desc.name().to_string());

    let mut found = Vec::new();
    if let Ok(outputs) = host.output_devices() {
        for dev in outputs {
            if let Ok(desc) = dev.description() {
                let name = desc.name().to_string();
                let is_default = default_name
                    .as_deref()
                    .map(|dn| dn.eq_ignore_ascii_case(&name))
                    .unwrap_or(false);
                let iface = desc.interface_type();
                let is_bluetooth = matches!(iface, InterfaceType::Bluetooth)
                    || looks_like_bluetooth_name(&name);
                let interface_label = if is_bluetooth {
                    "Bluetooth".to_string()
                } else {
                    match iface {
                        InterfaceType::Usb => "USB".to_string(),
                        InterfaceType::Hdmi => "HDMI".to_string(),
                        InterfaceType::BuiltIn => "Built-in".to_string(),
                        InterfaceType::Line => "AUX / Line".to_string(),
                        InterfaceType::Spdif => "Optical".to_string(),
                        InterfaceType::Network => "Network".to_string(),
                        _ => "Audio".to_string(),
                    }
                };
                let device_type_label = match desc.device_type() {
                    DeviceType::Speaker => "Speaker",
                    DeviceType::Headphones => "Headphones",
                    DeviceType::Headset => "Headset",
                    DeviceType::Virtual => "Virtual",
                    _ => "Output",
                }
                .to_string();

                found.push(RawDeviceInfo {
                    name,
                    is_default,
                    is_bluetooth,
                    interface_label,
                    device_type_label,
                });
            }
        }
    }

    if let Ok(mut g) = shared.lock() {
        g.devices = found;
    }
}

fn looks_like_bluetooth_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("aavante")
        || lower.contains("boat")
        || lower.contains("bluetooth")
        || lower.contains("hands-free")
        || lower.contains("wh-")
        || lower.contains("wf-")
        || lower.contains("airpods")
        || lower.contains("buds")
        || lower.contains("jbl")
        || lower.contains("bose")
        || lower.contains("soundbar")
        || lower.contains("fuze")
        || lower.contains("echo dot")
}

fn reconcile_keep_alive(
    config: &AppConfig,
    shared: &Arc<Mutex<SharedState>>,
    continuous_streams: &mut HashMap<String, ContinuousHolder>,
) {
    let connected_kept: Vec<String> = {
        let g = shared.lock().unwrap();
        g.devices
            .iter()
            .filter(|d| config.is_device_kept(&d.name))
            .map(|d| d.name.clone())
            .collect()
    };

    if !config.keep_alive_enabled {
        continuous_streams.clear();
        if let Ok(mut g) = shared.lock() {
            for st in g.stats.values_mut() {
                st.is_streaming = false;
            }
        }
        return;
    }

    match config.signal_mode {
        SignalMode::Continuous => {
            // Remove disconnected or untoggled streams.
            continuous_streams.retain(|name, _| {
                connected_kept
                    .iter()
                    .any(|c| c.eq_ignore_ascii_case(name.as_str()))
            });

            // Open streams for any enabled connected device missing one.
            for name in &connected_kept {
                if !continuous_streams.contains_key(name) {
                    match open_continuous_stream(name, config.waveform, config.amplitude) {
                        Ok(stream) => {
                            continuous_streams.insert(
                                name.clone(),
                                ContinuousHolder {
                                    _stream: stream,
                                    waveform: config.waveform,
                                    amplitude: config.amplitude,
                                },
                            );
                            if let Ok(mut g) = shared.lock() {
                                let st = g.stats.entry(name.clone()).or_default();
                                st.is_streaming = true;
                                st.last_error = None;
                            }
                        }
                        Err(err) => {
                            if let Ok(mut g) = shared.lock() {
                                let st = g.stats.entry(name.clone()).or_default();
                                st.is_streaming = false;
                                st.last_error = Some(err);
                            }
                        }
                    }
                }
            }

            if let Ok(mut g) = shared.lock() {
                for (name, st) in g.stats.iter_mut() {
                    st.is_streaming = continuous_streams.contains_key(name);
                }
            }
        }
        SignalMode::Pulse => {
            if !continuous_streams.is_empty() {
                continuous_streams.clear();
                if let Ok(mut g) = shared.lock() {
                    for st in g.stats.values_mut() {
                        st.is_streaming = false;
                    }
                }
            }

            let interval = Duration::from_secs(config.pulse_interval_secs.max(15));
            let due_targets: Vec<String> = {
                let g = shared.lock().unwrap();
                connected_kept
                    .into_iter()
                    .filter(|name| {
                        let st = g.stats.get(name);
                        match st {
                            None => true,
                            Some(s) if s.is_pulsing => false,
                            Some(s) => match s.last_pulse {
                                None => true,
                                Some(last) => last.elapsed() >= interval,
                            },
                        }
                    })
                    .collect()
            };

            for target in due_targets {
                fire_pulse_async(target, config.clone(), Arc::clone(shared));
            }
        }
    }
}

fn find_device_by_name(name: &str) -> Option<Device> {
    let host = cpal::default_host();
    let outputs = host.output_devices().ok()?;
    for dev in outputs {
        if let Ok(desc) = dev.description()
            && desc.name().eq_ignore_ascii_case(name)
        {
            return Some(dev);
        }
    }
    None
}

fn fire_pulse_async(name: String, config: AppConfig, shared: Arc<Mutex<SharedState>>) {
    {
        let mut g = shared.lock().unwrap();
        let st = g.stats.entry(name.clone()).or_default();
        if st.is_pulsing {
            return;
        }
        st.is_pulsing = true;
        st.last_error = None;
    }

    thread::Builder::new()
        .name("soundportal-pulse".into())
        .spawn(move || {
            let result = play_single_pulse(
                &name,
                config.waveform,
                config.amplitude,
                Duration::from_millis(config.pulse_duration_ms.clamp(400, 4000)),
            );

            if let Ok(mut g) = shared.lock() {
                let st = g.stats.entry(name).or_default();
                st.is_pulsing = false;
                match result {
                    Ok(()) => {
                        st.last_pulse = Some(Instant::now());
                        st.pulse_count += 1;
                        st.last_error = None;
                    }
                    Err(e) => {
                        st.last_pulse = Some(Instant::now());
                        st.last_error = Some(e);
                    }
                }
            }
        })
        .ok();
}

fn play_single_pulse(
    device_name: &str,
    waveform: WaveformKind,
    amplitude: f32,
    duration: Duration,
) -> Result<(), String> {
    let device = find_device_by_name(device_name)
        .ok_or_else(|| "Device disconnected".to_string())?;
    let supported = device
        .default_output_config()
        .map_err(|e| format!("Audio config error: {e}"))?;
    let sample_format = supported.sample_format();
    let cfg: cpal::StreamConfig = supported.into();
    let sample_rate = cfg.sample_rate as f32;
    let channels = cfg.channels as usize;
    let total_frames = ((sample_rate * duration.as_secs_f32()) as usize).max(1);

    let done = Arc::new(AtomicBool::new(false));
    let done_cb = Arc::clone(&done);

    let mut frame_idx: usize = 0;
    let mut rng_state: u32 = 0x1234_5678;
    let mut brown_acc: f32 = 0.0;

    let mut next_sample = move || -> f32 {
        if frame_idx >= total_frames {
            done_cb.store(true, Ordering::Relaxed);
            return 0.0;
        }
        let progress = frame_idx as f32 / total_frames as f32;
        // Smooth Hann fade-in & fade-out prevents any audible click or pop.
        let envelope = 0.5 * (1.0 - (2.0 * PI * progress).cos());
        let t = frame_idx as f32 / sample_rate;
        frame_idx += 1;

        let raw = match waveform {
            WaveformKind::Sine20Hz => (2.0 * PI * 20.0 * t).sin(),
            WaveformKind::Sine28Hz => (2.0 * PI * 28.0 * t).sin(),
            WaveformKind::BrownNoise => {
                rng_state = rng_state.wrapping_mul(1664525).wrapping_add(1013904223);
                let white = ((rng_state >> 9) as f32 / ((1u32 << 23) as f32)) * 2.0 - 1.0;
                brown_acc = (brown_acc + white * 0.02).clamp(-1.0, 1.0) * 0.995;
                brown_acc * 3.0
            }
        };

        (raw * amplitude * envelope).clamp(-0.25, 0.25)
    };

    let err_fn = |err| {
        let _ = err;
    };

    let stream = match sample_format {
        SampleFormat::F32 => device.build_output_stream(
            &cfg,
            move |data: &mut [f32], _| {
                for frame in data.chunks_mut(channels) {
                    let s = next_sample();
                    for sample in frame.iter_mut() {
                        *sample = s;
                    }
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_output_stream(
            &cfg,
            move |data: &mut [i16], _| {
                for frame in data.chunks_mut(channels) {
                    let s = (next_sample() * i16::MAX as f32) as i16;
                    for sample in frame.iter_mut() {
                        *sample = s;
                    }
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_output_stream(
            &cfg,
            move |data: &mut [u16], _| {
                for frame in data.chunks_mut(channels) {
                    let s = ((next_sample() * 0.5 + 0.5) * u16::MAX as f32) as u16;
                    for sample in frame.iter_mut() {
                        *sample = s;
                    }
                }
            },
            err_fn,
            None,
        ),
        other => return Err(format!("Unsupported sample format: {other:?}")),
    }
    .map_err(|e| format!("Stream open failed: {e}"))?;

    stream
        .play()
        .map_err(|e| format!("Stream play failed: {e}"))?;

    let deadline = Instant::now() + duration + Duration::from_millis(600);
    while !done.load(Ordering::Relaxed) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(30));
    }
    thread::sleep(Duration::from_millis(60));
    drop(stream);
    Ok(())
}

fn open_continuous_stream(
    device_name: &str,
    waveform: WaveformKind,
    amplitude: f32,
) -> Result<Stream, String> {
    let device = find_device_by_name(device_name)
        .ok_or_else(|| "Device disconnected".to_string())?;
    let supported = device
        .default_output_config()
        .map_err(|e| format!("Audio config error: {e}"))?;
    let sample_format = supported.sample_format();
    let cfg: cpal::StreamConfig = supported.into();
    let sample_rate = cfg.sample_rate as f32;
    let channels = cfg.channels as usize;
    let gain = (amplitude * 0.45).clamp(0.001, 0.05);

    let mut phase: f32 = 0.0;
    let mut rng_state: u32 = 0x9E37_79B9;
    let mut brown_acc: f32 = 0.0;

    let mut next_sample = move || -> f32 {
        let raw = match waveform {
            WaveformKind::Sine20Hz => {
                let s = (2.0 * PI * phase).sin();
                phase = (phase + 20.0 / sample_rate) % 1.0;
                s
            }
            WaveformKind::Sine28Hz => {
                let s = (2.0 * PI * phase).sin();
                phase = (phase + 28.0 / sample_rate) % 1.0;
                s
            }
            WaveformKind::BrownNoise => {
                rng_state = rng_state.wrapping_mul(1664525).wrapping_add(1013904223);
                let white = ((rng_state >> 9) as f32 / ((1u32 << 23) as f32)) * 2.0 - 1.0;
                brown_acc = (brown_acc + white * 0.02).clamp(-1.0, 1.0) * 0.995;
                brown_acc * 2.5
            }
        };
        (raw * gain).clamp(-0.1, 0.1)
    };

    let err_fn = |err| {
        let _ = err;
    };

    let stream = match sample_format {
        SampleFormat::F32 => device.build_output_stream(
            &cfg,
            move |data: &mut [f32], _| {
                for frame in data.chunks_mut(channels) {
                    let s = next_sample();
                    for sample in frame.iter_mut() {
                        *sample = s;
                    }
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_output_stream(
            &cfg,
            move |data: &mut [i16], _| {
                for frame in data.chunks_mut(channels) {
                    let s = (next_sample() * i16::MAX as f32) as i16;
                    for sample in frame.iter_mut() {
                        *sample = s;
                    }
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_output_stream(
            &cfg,
            move |data: &mut [u16], _| {
                for frame in data.chunks_mut(channels) {
                    let s = ((next_sample() * 0.5 + 0.5) * u16::MAX as f32) as u16;
                    for sample in frame.iter_mut() {
                        *sample = s;
                    }
                }
            },
            err_fn,
            None,
        ),
        other => return Err(format!("Unsupported sample format: {other:?}")),
    }
    .map_err(|e| format!("Stream open failed: {e}"))?;

    stream
        .play()
        .map_err(|e| format!("Stream play failed: {e}"))?;
    Ok(stream)
}
