# SoundPortal

A tiny, GPU-accelerated **Rust + GPUI** frosted-glass desktop portal that prevents boAt soundbars (like the **Aavante Bar 610**) and other Bluetooth speakers from randomly powering off after inactivity.

## Features
- **Live Audio & Bluetooth Device Discovery** — Detects active Windows WASAPI speakers and paired Bluetooth / boAt devices uniquely by **MAC address** (including Bluetooth chipset vendor & version metadata).
- **Click-Free Keep-Alive Engine** — Per-speaker toggle supporting:
  - **Sub-Audible Pulse mode:** Smoothly Hann-windowed 20 Hz / 28 Hz sub-bass or soft brown-noise pulses (inaudible on soundbar drivers, zero clicks/pops, resets the speaker's DSP inactivity timer).
  - **Continuous Stream mode:** Keeps the audio pipeline continuously awake to prevent micro-sleep audio clipping.
- **Frosted Glass GPUI Interface** — Compact translucent window with live-switchable Windows backdrops (**Blurred**, **Mica**, **Glass**, **Opaque**) and tabbed **Speakers / Bluetooth / Settings** views.
- **System Tray & Auto-Start** — Optional Windows system tray icon (left-click to reopen, right-click for quick Pulse All / Pause / Quit), hide-to-tray on close, and Windows Startup integration.

## Build & Run
```powershell
cargo run --release
```
