//! Audio session for the TUI: local playback, or a control client for the daemon.

use anyhow::Result;

use crate::dsp::{Band, NoiseKind};
use crate::engine::{Audio, AudioState};

#[cfg(target_os = "macos")]
use crate::{control, process};

pub struct Session {
    #[cfg(target_os = "macos")]
    remote: Option<control::Client>,
    local: Option<Audio>,
}

impl Session {
    pub fn start() -> Result<(Self, AudioState)> {
        #[cfg(target_os = "macos")]
        if process::running_pid().is_some() {
            let mut client = control::Client::connect()?;
            let state = client.status()?;
            return Ok((
                Self {
                    remote: Some(client),
                    local: None,
                },
                state,
            ));
        }

        let audio = Audio::start()?;
        let state = AudioState::from_controls(&audio.controls());

        #[cfg(target_os = "macos")]
        let session = Self {
            remote: None,
            local: Some(audio),
        };
        #[cfg(not(target_os = "macos"))]
        let session = Self { local: Some(audio) };

        Ok((session, state))
    }

    pub fn is_remote(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.remote.is_some()
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    pub fn set_playing(&mut self, playing: bool) {
        let command = if playing { "play" } else { "pause" }.to_string();
        self.dispatch(command, |audio| audio.set_playing(playing));
    }

    pub fn set_noise(&mut self, kind: NoiseKind) {
        self.dispatch(format!("noise {}", kind.index()), |audio| {
            audio.set_noise(kind);
        });
    }

    pub fn set_band(&mut self, band: Band) {
        self.dispatch(format!("band {}", band.index()), |audio| {
            audio.set_band(band);
        });
    }

    pub fn set_noise_volume(&mut self, percent: u8) {
        self.dispatch(format!("noise_volume {percent}"), |audio| {
            audio.set_noise_volume(percent);
        });
    }

    pub fn set_beat_volume(&mut self, percent: u8) {
        self.dispatch(format!("beat_volume {percent}"), |audio| {
            audio.set_beat_volume(percent);
        });
    }

    pub fn set_master_volume(&mut self, percent: u8) {
        self.dispatch(format!("master_volume {percent}"), |audio| {
            audio.set_master_volume(percent);
        });
    }

    fn dispatch(&mut self, command: String, local: impl FnOnce(&Audio)) {
        #[cfg(target_os = "macos")]
        if let Some(remote) = self.remote.as_mut() {
            let _ = remote.send(&command);
            return;
        }
        #[cfg(not(target_os = "macos"))]
        let _ = command;

        if let Some(audio) = self.local.as_ref() {
            local(audio);
        }
    }

    /// Poll the daemon when attached. Local sessions never return state here.
    pub fn poll(&mut self) -> Option<AudioState> {
        #[cfg(target_os = "macos")]
        if let Some(remote) = self.remote.as_mut() {
            return remote.status().ok();
        }
        None
    }
}
