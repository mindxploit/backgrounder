<p align="center">
  <img src="assets/logo.svg" width="112" height="112" alt="backgrounder logo">
</p>

<h1 align="center">backgrounder</h1>

<p align="center">
  Procedural rain, brown noise and binaural beats in one small Rust binary.
</p>

<p align="center">
  A macOS menu-bar app with native volume sliders, or a terminal UI. No audio
  files, no runtime.
</p>

## Install and run

From the checkout, install the binary once:

```sh
cargo install --path . --locked
```

Then start it from any directory:

```sh
backgrounder start
```

`cargo install` places `backgrounder` in `~/.cargo/bin`, which is normally
already on `PATH`. If it is not:

```sh
export PATH="$HOME/.cargo/bin:$PATH"
```

The checkout is not needed after this point: the menu-bar icon is generated at
runtime and state lives in `~/Library/Application Support/backgrounder`.

On another machine with access to the private repo:

```sh
cargo install --git ssh://git@github.com/mindxploit/backgrounder.git --locked
```

Upgrade with `cargo install --path . --locked --force`, and remove with
`cargo uninstall backgrounder`. After an upgrade, restart the daemon with
`backgrounder stop && backgrounder start` to load the new binary.

## Menu bar

```sh
backgrounder start
backgrounder status
backgrounder stop
```

`start` detaches and begins paused; closing the terminal does not stop it.
Click the frequency icon in the menu bar to play, choose a sound, drag the
noise / beat / master sliders, or start a 30, 60 or 90 minute sleep timer.

## Terminal

```sh
backgrounder tui
```

Stop the background instance first. The TUI starts paused.

| Key | Action |
|---|---|
| `space` / `enter` | play / pause |
| `tab` | switch the noise or binaural pane |
| `↑` / `↓` | select a sound |
| `+` / `-` | volume for the focused pane |
| `,` / `.` | master volume |
| `t` | sleep timer: off → 30 → 60 → 90 minutes |
| `q` / `esc` | quit |

## Sound

- **Rain** — deep or light, synthesised from filtered noise and sparse droplets.
- **Brown noise** — leaky-integrated white noise with a DC blocker; deep brown
  adds a low-pass and mid/side width.
- **Binaural** — a 200 Hz carrier, one oscillator per ear. The difference
  between the ears is the beat:

| Band | Beat | |
|---|---|---|
| Delta | 2.5 Hz | deep sleep |
| Theta | 6 Hz | meditation |
| Alpha | 10 Hz | relaxed focus |
| Beta | 18 Hz | focused work |
| Gamma | 40 Hz | hyperfocus |

Source changes crossfade over 250 ms and volume changes ramp, so there are no
clicks. Paused playback is silent and does no work.

## Footprint

Release build on macOS:

| Mode | Binary | RSS | CPU |
|---|---|---|---|
| menu bar (paused) | 1.7 MB | ~38 MB | ~0.0–0.1% |
| terminal | 1.7 MB | ~13.5 MB | ~0.2–0.4% |

Built with `cpal`, `tui-realm`, `tray-icon` and Tao. No async runtime. The
generators are deterministic and tested for finite output, level, DC offset,
menu actions and slider mapping.

## Development

```sh
cargo build --release
cargo test
cargo clippy --all-targets -- -D warnings
```

## License

[MIT](LICENSE)
