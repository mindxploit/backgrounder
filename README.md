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

## 📦 Install

```sh
cargo install --git https://github.com/mindxploit/backgrounder.git --locked
```

## ▶️ Run

| Command | What it does |
|---|---|
| `backgrounder start` | start the menu-bar app |
| `backgrounder stop` | stop the background instance |
| `backgrounder tui` | run the terminal interface |

`start` begins paused; closing the terminal does not stop it. Click the
frequency icon in the menu bar to play, choose a sound, drag the noise / beat /
master sliders, or set a sleep timer.

Stop the background instance before running `backgrounder tui`. The TUI starts
paused.

| Key | Action |
|---|---|
| `space` / `enter` | play / pause |
| `tab` | switch the noise or binaural pane |
| `↑` / `↓` | select a sound |
| `+` / `-` | volume for the focused pane |
| `,` / `.` | master volume |
| `t` | sleep timer: off → 30 → 60 → 90 minutes |
| `q` / `esc` | quit |

## 🎚️ Sound

- **Rain** — deep or light, synthesised from filtered noise and sparse droplets.
- **Brown noise** — leaky-integrated white noise with a DC blocker; deep brown
  adds a low-pass and mid/side width.
- **Binaural** — a 200 Hz carrier, one oscillator per ear. The difference
  between the ears is the beat:

| Band | Beat | Useful for |
|---|---|---|
| Delta | 2.5 Hz | deep sleep |
| Theta | 6 Hz | meditation |
| Alpha | 10 Hz | relaxed focus |
| Beta | 18 Hz | focused work |
| Gamma | 40 Hz | hyperfocus |

Source changes crossfade over 250 ms and volume changes ramp, so there are no
clicks. Paused playback is silent and does no work.

## 🪶 Footprint

Release build on macOS:

| Mode | Binary | RSS | CPU |
|---|---|---|---|
| menu bar (paused) | 1.7 MB | ~38 MB | ~0.0–0.1% |
| terminal | 1.7 MB | ~13.5 MB | ~0.2–0.4% |

Built with `cpal`, `tui-realm`, `tray-icon` and Tao. No async runtime. The
generators are deterministic and tested for finite output, level, DC offset,
menu actions and slider mapping.

## 🛠️ Development

```sh
cargo build --release
cargo test
cargo clippy --all-targets -- -D warnings
```

## 📄 License

[MIT](LICENSE)
