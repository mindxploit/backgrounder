//! Detached background process management: PID file, start/stop/status.

use std::fs::{self, OpenOptions};
use std::io;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::control;
use crate::dsp::{Band, DEFAULT_BAND};

fn app_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    home.join("Library")
        .join("Application Support")
        .join("backgrounder")
}

pub fn pid_path() -> PathBuf {
    app_dir().join("backgrounder.pid")
}

pub fn control_socket_path() -> PathBuf {
    app_dir().join("control.sock")
}

fn log_path() -> PathBuf {
    app_dir().join("backgrounder.log")
}

fn ensure_dir() -> Result<()> {
    fs::create_dir_all(app_dir()).context("could not create the application support directory")
}

fn read_pid() -> Option<u32> {
    let raw = fs::read_to_string(pid_path()).ok()?;
    raw.trim().parse().ok()
}

fn process_alive(pid: u32) -> bool {
    // Signal 0 checks for existence without touching the process.
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

/// Return the live daemon PID, cleaning up a stale PID file if needed.
pub fn running_pid() -> Option<u32> {
    let pid = read_pid()?;
    if process_alive(pid) {
        Some(pid)
    } else {
        let _ = fs::remove_file(pid_path());
        None
    }
}

/// Called by the daemon once audio and the menu bar are ready.
pub fn write_pid_file() -> Result<()> {
    ensure_dir()?;
    let tmp = pid_path().with_extension("pid.tmp");
    fs::write(&tmp, std::process::id().to_string()).context("could not write the PID file")?;
    fs::rename(&tmp, pid_path()).context("could not install the PID file")?;
    Ok(())
}

pub fn remove_pid_file() {
    let _ = fs::remove_file(pid_path());
    let _ = fs::remove_file(control_socket_path());
}

pub fn start(initial_band: Option<Band>) -> Result<()> {
    if running_pid().is_some() {
        if initial_band.is_some() {
            return play(initial_band);
        }
        println!("backgrounder is already running");
        return Ok(());
    }
    launch(initial_band, initial_band.is_some(), false)
}

pub fn play(initial_band: Option<Band>) -> Result<()> {
    if running_pid().is_some() {
        return play_existing(initial_band);
    }
    launch(initial_band, true, false)
}

pub fn pause() -> Result<()> {
    if running_pid().is_none() {
        println!("backgrounder is not running");
        return Ok(());
    }
    control::Client::connect()?.send("pause")?;
    println!("backgrounder paused");
    Ok(())
}

/// Used by the TUI's detach action; no console chatter while the TUI owns the screen.
pub fn start_quiet(initial_band: Option<Band>) -> Result<()> {
    if running_pid().is_some() {
        return Ok(());
    }
    launch(initial_band, false, true)
}

fn play_existing(initial_band: Option<Band>) -> Result<()> {
    let mut client = control::Client::connect()?;
    if let Some(band) = initial_band {
        client.send(&format!("band {}", band.index()))?;
    }
    client.send("play")?;
    let state = client.status()?;
    println!("backgrounder playing (deep brown + {})", state.band.name());
    Ok(())
}

fn launch(initial_band: Option<Band>, playing: bool, quiet: bool) -> Result<()> {
    if let Some(pid) = running_pid() {
        if !quiet {
            if initial_band.is_some() {
                println!(
                    "backgrounder is already running (pid {pid}); stop it first to change the binaural"
                );
            } else {
                println!("backgrounder is already running (pid {pid})");
            }
        }
        return Ok(());
    }
    let _ = fs::remove_file(pid_path());
    ensure_dir()?;

    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path())
        .context("could not open the daemon log")?;
    let log_err = log.try_clone().context("could not clone the log handle")?;

    let exe = std::env::current_exe().context("could not find the current executable")?;
    let mut command = Command::new(exe);
    command.arg("__daemon");
    if playing {
        command.arg("--play");
    }
    if let Some(band) = initial_band {
        command.arg(band.name());
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err));

    // Detach from the terminal so closing the shell does not take the daemon
    // down with it.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let mut child = command.spawn().context("could not spawn the daemon")?;

    for _ in 0..100 {
        if let Some(pid) = read_pid()
            && process_alive(pid)
        {
            if !quiet {
                println!(
                    "backgrounder started in the menu bar (pid {pid}, {}, deep brown + {})",
                    if playing { "playing" } else { "paused" },
                    initial_band.unwrap_or(DEFAULT_BAND).name()
                );
                if playing {
                    println!("click the frequency icon to adjust it");
                } else {
                    println!("click the frequency icon to play and adjust it");
                }
            }
            return Ok(());
        }
        if let Some(status) = child.try_wait().context("could not check the daemon")? {
            bail!(
                "backgrounder exited during startup ({status}); see {}",
                log_path().display()
            );
        }
        thread::sleep(Duration::from_millis(50));
    }

    bail!(
        "backgrounder did not become ready; see {}",
        log_path().display()
    );
}

pub fn stop() -> Result<()> {
    let Some(pid) = running_pid() else {
        remove_pid_file();
        println!("backgrounder is not running");
        return Ok(());
    };

    if unsafe { libc::kill(pid as i32, libc::SIGTERM) } != 0 {
        remove_pid_file();
        println!("backgrounder is not running");
        return Ok(());
    }

    // Give CoreAudio and AppKit a moment to tear down.
    for _ in 0..60 {
        if !process_alive(pid) {
            remove_pid_file();
            println!("backgrounder stopped (pid {pid})");
            return Ok(());
        }
        thread::sleep(Duration::from_millis(50));
    }

    bail!("backgrounder (pid {pid}) did not exit");
}

pub fn status() -> Result<()> {
    match running_pid() {
        Some(pid) => {
            if let Ok(mut client) = control::Client::connect()
                && let Ok(state) = client.status()
            {
                println!(
                    "backgrounder is running (pid {pid}, {}, deep brown + {})",
                    if state.playing { "playing" } else { "paused" },
                    state.band.name()
                );
                return Ok(());
            }
            println!("backgrounder is running (pid {pid})");
        }
        None => println!("backgrounder is not running"),
    }
    Ok(())
}
