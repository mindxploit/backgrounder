//! Audio session for the TUI: local playback, or a control client for the daemon.

use anyhow::Result;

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
        #[cfg(target_os = "macos")]
        if let Some(remote) = self.remote.as_mut() {
            let _ = remote.send(if playing { "play" } else { "pause" });
            return;
        }
        if let Some(local) = self.local.as_ref() {
            local.set_playing(playing);
        }
    }

    pub fn set_noise(&mut self, kind: crate::dsp::NoiseKind) {
        #[cfg(target_os = "macos")]
        if let Some(remote) = self.remote.as_mut() {
            let _ = remote.send(&format!("noise {}", kind.index()));
            return;
        }
        if let Some(local) = self.local.as_ref() {
            local.set_noise(kind);
        }
    }

    pub fn set_band(&mut self, band: crate::dsp::Band) {
        #[cfg(target_os = "macos")]
        if let Some(remote) = self.remote.as_mut() {
            let _ = remote.send(&format!("band {}", band.index()));
            return;
        }
        if let Some(local) = self.local.as_ref() {
            local.set_band(band);
        }
    }

    pub fn set_noise_volume(&mut self, percent: u8) {
        #[cfg(target_os = "macos")]
        if let Some(remote) = self.remote.as_mut() {
            let _ = remote.send(&format!("noise_volume {percent}"));
            return;
        }
        if let Some(local) = self.local.as_ref() {
            local.set_noise_volume(percent);
        }
    }

    pub fn set_beat_volume(&mut self, percent: u8) {
        #[cfg(target_os = "macos")]
        if let Some(remote) = self.remote.as_mut() {
            let _ = remote.send(&format!("beat_volume {percent}"));
            return;
        }
        if let Some(local) = self.local.as_ref() {
            local.set_beat_volume(percent);
        }
    }

    pub fn set_master_volume(&mut self, percent: u8) {
        #[cfg(target_os = "macos")]
        if let Some(remote) = self.remote.as_mut() {
            let _ = remote.send(&format!("master_volume {percent}"));
            return;
        }
        if let Some(local) = self.local.as_ref() {
            local.set_master_volume(percent);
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
