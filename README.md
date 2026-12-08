<p align="center">
  <img src="assets/logo.svg" width="112" height="112" alt="backgrounder logo">
</p>

<h1 align="center">backgrounder</h1>

<p align="center">
  Lightweight background audio for focus, meditation and sleep.
</p>

<p align="center">
  Procedural rain, brown noise and binaural beats, directly accessible from the
  macOS menu bar or a terminal UI. One small Rust binary; no audio files, no
  runtime.
</p>

<p align="center">
  Built with <a href="https://www.rust-lang.org/">Rust</a>,
  <a href="https://github.com/RustAudio/cpal">cpal</a>,
  <a href="https://github.com/veeso/tui-realm">tui-realm</a>,
  <a href="https://github.com/tauri-apps/tray-icon">tray-icon</a> and
  <a href="https://github.com/tauri-apps/tao">Tao</a>. No async runtime.
</p>

## 📦 Install

```sh
cargo install --git https://github.com/mindxploit/backgrounder.git --locked
```

## ▶️ Run

| Command | What it does |
|---|---|
| `backgrounder start [binaural]` | start the menu-bar app; binaural starts playing |
| `backgrounder play [binaural]` | start or resume, playing |
| `backgrounder pause` | pause the background instance |
| `backgrounder stop` | stop the background instance |
| `backgrounder tui` | run or attach the terminal interface |

`start beta` starts deep brown + beta immediately; `start` alone starts paused.
`play` starts or resumes. `backgrounder tui` attaches to a running daemon without
restarting it; inside the TUI, `d` detaches and leaves it running, while `q`
quits the app.

The menu bar exposes play/pause, noise and binaural selection, three volume
sliders and a sleep timer.

## 🎧 Sound

- **Rain** — deep or light, synthesised from filtered noise and sparse droplets.
- **Brown noise** — leaky-integrated white noise with a DC blocker; deep brown
  adds a low-pass and mid/side width.
- **Binaural** — a 200 Hz carrier, one oscillator per ear. The difference
  between the ears is the beat:

| Binaural | Beat | Useful for |
|---|---|---|
| Delta | 2.5 Hz | 🌙 deep sleep |
| Theta | 6 Hz | 🧘 meditation |
| Alpha | 10 Hz | 🌿 relaxed focus |
| Beta | 18 Hz | 🎯 focused work |
| Gamma | 40 Hz | ⚡ hyperfocus |

Source changes crossfade over 250 ms and volume changes ramp, so there are no
clicks. Paused playback is silent and does no work.

## 🛠️ Development

```sh
cargo build --release
cargo test
cargo clippy --all-targets -- -D warnings
```

## Footprint

Release build on macOS:

| Mode | Binary | RSS | CPU |
|---|---|---|---|
| menu bar (paused) | 1.7 MB | ~38 MB | ~0.0–0.1% |
| terminal | 1.7 MB | ~13.5 MB | ~0.2–0.4% |

## 📄 License

[MIT](LICENSE)
