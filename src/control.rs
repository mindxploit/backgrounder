//! Local Unix-socket control channel for the background daemon.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};

use crate::dsp::{Band, DEFAULT_BAND, DEFAULT_NOISE, NoiseKind};
use crate::engine::{AudioState, Controls};
use crate::process;

pub fn serve(controls: Arc<Controls>, notify: Arc<dyn Fn() + Send + Sync>) -> Result<()> {
    let path = process::control_socket_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context("could not create the control directory")?;
    }
    let _ = fs::remove_file(&path);

    let listener = UnixListener::bind(&path).context("could not bind the control socket")?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
        .context("could not secure the control socket")?;

    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                continue;
            };
            let controls = controls.clone();
            let notify = notify.clone();
            thread::spawn(move || handle_client(stream, controls, notify));
        }
    });

    Ok(())
}

pub struct Client {
    writer: UnixStream,
    reader: BufReader<UnixStream>,
}

impl Client {
    pub fn connect() -> Result<Self> {
        let stream = UnixStream::connect(process::control_socket_path())
            .context("backgrounder is not running, or its control socket is unavailable")?;
        stream
            .set_read_timeout(Some(Duration::from_secs(1)))
            .context("could not configure the control socket")?;
        let reader = BufReader::new(
            stream
                .try_clone()
                .context("could not clone the control socket")?,
        );
        Ok(Self {
            writer: stream,
            reader,
        })
    }

    pub fn status(&mut self) -> Result<AudioState> {
        let response = self.request("status")?;
        parse_state(&response).ok_or_else(|| anyhow!("invalid status response: {response}"))
    }

    pub fn send(&mut self, command: &str) -> Result<()> {
        let response = self.request(command)?;
        if response == "ok" {
            Ok(())
        } else if let Some(error) = response.strip_prefix("error ") {
            bail!("{error}")
        } else {
            bail!("unexpected control response: {response}")
        }
    }

    pub fn apply_state(&mut self, state: AudioState) -> Result<()> {
        self.send(&format!("noise {}", state.noise.index()))?;
        self.send(&format!("band {}", state.band.index()))?;
        self.send(&format!("noise_volume {}", state.noise_volume))?;
        self.send(&format!("beat_volume {}", state.beat_volume))?;
        self.send(&format!("master_volume {}", state.master_volume))?;
        if state.playing {
            self.send("play")?;
        }
        Ok(())
    }

    fn request(&mut self, command: &str) -> Result<String> {
        writeln!(self.writer, "{command}").context("could not write to the control socket")?;
        self.writer
            .flush()
            .context("could not flush the control socket")?;

        let mut response = String::new();
        if self
            .reader
            .read_line(&mut response)
            .context("could not read from the control socket")?
            == 0
        {
            bail!("the control socket closed");
        }
        Ok(response.trim().to_string())
    }
}

fn handle_client(stream: UnixStream, controls: Arc<Controls>, notify: Arc<dyn Fn() + Send + Sync>) {
    let Ok(read_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(read_stream);
    let mut writer = stream;
    let mut line = String::new();

    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }

        let command = line.trim();
        match apply(command, &controls) {
            Ok(response) => {
                let _ = writeln!(writer, "{response}");
                let _ = writer.flush();
                if command != "status" {
                    notify();
                }
            }
            Err(error) => {
                let _ = writeln!(writer, "error {error}");
                let _ = writer.flush();
            }
        }
    }
}

fn apply(command: &str, controls: &Controls) -> Result<String> {
    let mut parts = command.split_whitespace();
    let verb = parts.next().unwrap_or("");
    let argument = parts.next();

    match verb {
        "status" => Ok(state_wire(AudioState::from_controls(controls))),
        "play" => {
            controls.set_playing(true);
            ok()
        }
        "pause" => {
            controls.set_playing(false);
            ok()
        }
        "noise" => {
            let index = parse_argument::<usize>(argument)?;
            let kind = NoiseKind::ALL
                .get(index)
                .copied()
                .ok_or_else(|| anyhow!("unknown noise index {index}"))?;
            controls.set_noise(kind);
            ok()
        }
        "band" => {
            let index = parse_argument::<usize>(argument)?;
            let band = Band::ALL
                .get(index)
                .copied()
                .ok_or_else(|| anyhow!("unknown binaural index {index}"))?;
            controls.set_band(band);
            ok()
        }
        "noise_volume" => set_volume(argument, |value| controls.set_noise_volume(value)),
        "beat_volume" => set_volume(argument, |value| controls.set_beat_volume(value)),
        "master_volume" => set_volume(argument, |value| controls.set_master_volume(value)),
        "" => bail!("empty command"),
        other => bail!("unknown command: {other}"),
    }
}

fn ok() -> Result<String> {
    Ok("ok".into())
}

fn set_volume(argument: Option<&str>, set: impl FnOnce(u8)) -> Result<String> {
    set(parse_argument(argument)?);
    ok()
}

fn parse_argument<T>(argument: Option<&str>) -> Result<T>
where
    T: std::str::FromStr,
    T::Err: std::fmt::Display,
{
    let raw = argument.ok_or_else(|| anyhow!("missing argument"))?;
    raw.parse()
        .map_err(|error| anyhow!("invalid argument '{raw}': {error}"))
}

fn state_wire(state: AudioState) -> String {
    format!(
        "playing={} noise={} band={} noise_volume={} beat_volume={} master_volume={}",
        state.playing as u8,
        state.noise.index(),
        state.band.index(),
        state.noise_volume,
        state.beat_volume,
        state.master_volume
    )
}

fn parse_state(line: &str) -> Option<AudioState> {
    let mut state = AudioState {
        playing: false,
        noise: DEFAULT_NOISE,
        band: DEFAULT_BAND,
        noise_volume: 0,
        beat_volume: 0,
        master_volume: 0,
    };

    for field in line.split_whitespace() {
        let (key, value) = field.split_once('=')?;
        match key {
            "playing" => state.playing = value.parse::<u8>().ok()? != 0,
            "noise" => {
                state.noise = NoiseKind::ALL.get(value.parse::<usize>().ok()?).copied()?;
            }
            "band" => {
                state.band = Band::ALL.get(value.parse::<usize>().ok()?).copied()?;
            }
            "noise_volume" => state.noise_volume = value.parse().ok()?,
            "beat_volume" => state.beat_volume = value.parse().ok()?,
            "master_volume" => state.master_volume = value.parse().ok()?,
            _ => return None,
        }
    }

    Some(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_wire_round_trips() {
        let state = AudioState {
            playing: true,
            noise: NoiseKind::DeepBrown,
            band: Band::Beta,
            noise_volume: 65,
            beat_volume: 30,
            master_volume: 100,
        };
        assert_eq!(parse_state(&state_wire(state)), Some(state));
    }

    #[test]
    fn commands_update_controls() {
        let controls = Controls::default();
        apply("noise 1", &controls).unwrap();
        apply("band 4", &controls).unwrap();
        apply("noise_volume 42", &controls).unwrap();
        apply("play", &controls).unwrap();
        assert_eq!(controls.noise(), NoiseKind::LightRain);
        assert_eq!(controls.band(), Band::Gamma);
        assert_eq!(controls.noise_volume(), 42);
        assert!(controls.playing());
        assert!(apply("band 99", &controls).is_err());
    }
}
