//! macOS background mode: a menu-bar item that owns the audio engine.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{TrayIcon, TrayIconBuilder};

use crate::dsp::{Band, NoiseKind};
use crate::engine::{Audio, Controls};
use crate::{control, process, sliders};

enum UserEvent {
    Menu(MenuEvent),
    Refresh,
}

struct MenuHandles {
    status: MenuItem,
    play: MenuItem,
    noise: [CheckMenuItem; 4],
    bands: [CheckMenuItem; 5],
    timer: [CheckMenuItem; 4],
    volume_sliders: sliders::VolumeSliders,
}

pub fn run(initial_band: Option<Band>, playing: bool) -> Result<()> {
    let audio = Audio::start()?;
    let controls = audio.controls();
    if let Some(band) = initial_band {
        controls.set_band(band);
    }
    if playing {
        controls.set_playing(true);
    }

    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    event_loop.set_activation_policy(ActivationPolicy::Accessory);
    event_loop.set_dock_visibility(false);

    let proxy = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(move |event| {
        let _ = proxy.send_event(UserEvent::Menu(event));
    }));

    let control_proxy = event_loop.create_proxy();
    control::serve(
        controls.clone(),
        Arc::new(move || {
            let _ = control_proxy.send_event(UserEvent::Refresh);
        }),
    )?;

    let (menu, handles) = build_menu(controls.clone())?;
    let mut tray: Option<TrayIcon> = None;
    let mut timer_minutes = 0u8;
    let mut timer_deadline: Option<Instant> = None;

    event_loop.run(move |event, _, control_flow| {
        match event {
            Event::NewEvents(StartCause::Init) => {
                let built = TrayIconBuilder::new()
                    .with_menu(Box::new(menu.clone()))
                    .with_icon_templated(tray_icon())
                    .with_tooltip("backgrounder")
                    .build();

                match built {
                    Ok(icon) => {
                        tray = Some(icon);
                        if let Err(err) = process::write_pid_file() {
                            eprintln!("backgrounder: {err:#}");
                            *control_flow = ControlFlow::Exit;
                            return;
                        }
                        refresh(&handles, &controls, timer_minutes);
                    }
                    Err(err) => {
                        eprintln!("backgrounder: could not create the menu bar item: {err:?}");
                        *control_flow = ControlFlow::Exit;
                        return;
                    }
                }

                // Tao does not expose a redraw for a windowless app; this is
                // what makes the status item appear immediately on macOS.
                use objc2_core_foundation::CFRunLoop;
                if let Some(run_loop) = CFRunLoop::main() {
                    CFRunLoop::wake_up(&run_loop);
                }
            }
            Event::UserEvent(UserEvent::Menu(event)) => {
                let quit = handle_menu(
                    event.id.as_ref(),
                    &controls,
                    &mut timer_minutes,
                    &mut timer_deadline,
                );
                if quit {
                    process::remove_pid_file();
                    tray.take();
                    *control_flow = ControlFlow::Exit;
                    return;
                }
                refresh(&handles, &controls, timer_minutes);
            }
            Event::UserEvent(UserEvent::Refresh) => {
                refresh(&handles, &controls, timer_minutes);
            }
            Event::LoopDestroyed => {
                process::remove_pid_file();
            }
            _ => {}
        }

        if timer_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            controls.set_playing(false);
            timer_minutes = 0;
            timer_deadline = None;
            refresh(&handles, &controls, timer_minutes);
        }

        *control_flow = match timer_deadline {
            Some(deadline) => ControlFlow::WaitUntil(deadline),
            None => ControlFlow::Wait,
        };
    });
}

fn build_menu(controls: Arc<Controls>) -> Result<(Menu, MenuHandles)> {
    let menu = Menu::new();

    let status = MenuItem::new("Paused", false, None);
    let play = MenuItem::with_id("play", "Play", true, None);
    menu.append(&status)?;
    menu.append(&play)?;
    menu.append(&PredefinedMenuItem::separator())?;

    let current_noise = controls.noise();
    let noise: [CheckMenuItem; 4] = std::array::from_fn(|i| {
        let kind = NoiseKind::ALL[i];
        CheckMenuItem::with_id(
            format!("noise-{i}"),
            kind.label(),
            true,
            kind == current_noise,
            None,
        )
    });
    let noise_menu = Submenu::new("Noise", true);
    for item in &noise {
        noise_menu.append(item)?;
    }
    menu.append(&noise_menu)?;

    let current_band = controls.band();
    let bands: [CheckMenuItem; 5] = std::array::from_fn(|i| {
        let band = Band::ALL[i];
        CheckMenuItem::with_id(
            format!("band-{i}"),
            format!(
                "{} · {:.1} Hz — {}",
                band.label(),
                band.beat_hz(),
                band.purpose()
            ),
            true,
            band == current_band,
            None,
        )
    });
    let band_menu = Submenu::new("Binaural", true);
    for item in &bands {
        band_menu.append(item)?;
    }
    menu.append(&band_menu)?;

    let volumes = MenuItem::new("Volumes", false, None);
    menu.append(&volumes)?;
    let volume_sliders = sliders::install(&menu, controls)?;
    menu.append(&PredefinedMenuItem::separator())?;

    let labels = ["Off", "30 minutes", "60 minutes", "90 minutes"];
    let minutes = [0u8, 30, 60, 90];
    let timer: [CheckMenuItem; 4] = std::array::from_fn(|i| {
        CheckMenuItem::with_id(
            format!("timer-{}", minutes[i]),
            labels[i],
            true,
            i == 0,
            None,
        )
    });
    let timer_menu = Submenu::new("Sleep timer", true);
    for item in &timer {
        timer_menu.append(item)?;
    }
    menu.append(&timer_menu)?;

    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&MenuItem::with_id("quit", "Quit backgrounder", true, None))?;

    Ok((
        menu,
        MenuHandles {
            status,
            play,
            noise,
            bands,
            timer,
            volume_sliders,
        },
    ))
}

fn refresh(handles: &MenuHandles, controls: &Controls, timer_minutes: u8) {
    let playing = controls.playing();
    handles
        .play
        .set_text(if playing { "Pause" } else { "Play" });
    handles.volume_sliders.sync(controls);
    handles.status.set_text(format!(
        "{} · {} + {}",
        if playing { "Playing" } else { "Paused" },
        controls.noise().label(),
        controls.band().label()
    ));

    let noise_index = NoiseKind::ALL
        .iter()
        .position(|kind| *kind == controls.noise())
        .unwrap_or(0);
    for (index, item) in handles.noise.iter().enumerate() {
        item.set_checked(index == noise_index);
    }

    let band_index = Band::ALL
        .iter()
        .position(|band| *band == controls.band())
        .unwrap_or(2);
    for (index, item) in handles.bands.iter().enumerate() {
        item.set_checked(index == band_index);
    }

    let minutes = [0u8, 30, 60, 90];
    for (index, item) in handles.timer.iter().enumerate() {
        item.set_checked(timer_minutes == minutes[index]);
    }
}

fn handle_menu(
    id: &str,
    controls: &Controls,
    timer_minutes: &mut u8,
    timer_deadline: &mut Option<Instant>,
) -> bool {
    match id {
        "play" => controls.set_playing(!controls.playing()),
        "quit" => return true,
        _ => {
            if let Some(rest) = id.strip_prefix("noise-") {
                if let Some(kind) = rest
                    .parse::<usize>()
                    .ok()
                    .and_then(|index| NoiseKind::ALL.get(index))
                {
                    controls.set_noise(*kind);
                }
            } else if let Some(rest) = id.strip_prefix("band-") {
                if let Some(band) = rest
                    .parse::<usize>()
                    .ok()
                    .and_then(|index| Band::ALL.get(index))
                {
                    controls.set_band(*band);
                }
            } else if let Some(rest) = id.strip_prefix("timer-")
                && let Ok(minutes) = rest.parse::<u8>()
            {
                set_timer(minutes, timer_minutes, timer_deadline);
            }
        }
    }
    false
}

fn set_timer(minutes: u8, timer_minutes: &mut u8, timer_deadline: &mut Option<Instant>) {
    *timer_minutes = minutes;
    *timer_deadline =
        (minutes > 0).then(|| Instant::now() + Duration::from_secs(minutes as u64 * 60));
}

/// A 22px template waveform: five rounded bars, tallest in the middle.
/// Template images are recoloured by macOS, so only the alpha channel matters.
fn tray_icon() -> tray_icon::Icon {
    const SIZE: usize = 22;
    tray_icon::Icon::from_rgba(waveform_rgba(), SIZE as u32, SIZE as u32)
        .expect("the generated tray icon is well formed")
}

fn waveform_rgba() -> Vec<u8> {
    const SIZE: usize = 22;
    // (centre x, height) for each bar, left to right.
    const BARS: [(f32, f32); 5] = [
        (2.5, 6.0),
        (6.75, 12.0),
        (11.0, 19.0),
        (15.25, 11.0),
        (19.5, 5.0),
    ];
    const HALF_WIDTH: f32 = 1.0;
    const CENTER_Y: f32 = 11.0;

    let mut rgba = vec![0u8; SIZE * SIZE * 4];

    for y in 0..SIZE {
        for x in 0..SIZE {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let mut alpha = 0.0f32;

            for &(cx, height) in &BARS {
                let half = height / 2.0;
                // Distance to the bar's centre line, clamped at the caps,
                // yields a rounded capsule with a soft one-pixel edge.
                let dy = (py
                    - py.clamp(CENTER_Y - half + HALF_WIDTH, CENTER_Y + half - HALF_WIDTH))
                .abs();
                let dx = (px - cx).abs();
                let distance = (dx * dx + dy * dy).sqrt();
                alpha = alpha.max((HALF_WIDTH + 0.5 - distance).clamp(0.0, 1.0));
            }

            let index = (y * SIZE + x) * 4;
            rgba[index + 3] = (alpha * 255.0).round() as u8;
        }
    }

    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_actions_update_controls() {
        let controls = Controls::default();
        let mut minutes = 0;
        let mut deadline = None;

        assert!(!controls.playing());
        assert!(!handle_menu("play", &controls, &mut minutes, &mut deadline));
        assert!(controls.playing());

        handle_menu("noise-3", &controls, &mut minutes, &mut deadline);
        assert_eq!(controls.noise(), NoiseKind::DeepBrown);

        handle_menu("band-4", &controls, &mut minutes, &mut deadline);
        assert_eq!(controls.band(), Band::Gamma);
    }

    #[test]
    fn tray_waveform_has_visible_bars() {
        let rgba = waveform_rgba();
        assert_eq!(rgba.len(), 22 * 22 * 4);

        let opaque = rgba.chunks_exact(4).filter(|pixel| pixel[3] > 0).count();
        assert!(opaque > 60, "waveform should have visible bars");

        // The centre bar is the tallest, so the middle column is filled
        // from near the top to near the bottom.
        let centre = (0..22).filter(|y| rgba[(y * 22 + 11) * 4 + 3] > 0).count();
        let edge = (0..22).filter(|y| rgba[(y * 22 + 1) * 4 + 3] > 0).count();
        assert!(centre > edge);
    }

    #[test]
    fn timer_menu_sets_and_clears_deadline() {
        let controls = Controls::default();
        let mut minutes = 0;
        let mut deadline = None;

        handle_menu("timer-30", &controls, &mut minutes, &mut deadline);
        assert_eq!(minutes, 30);
        assert!(deadline.is_some());

        handle_menu("timer-0", &controls, &mut minutes, &mut deadline);
        assert_eq!(minutes, 0);
        assert!(deadline.is_none());

        assert!(handle_menu("quit", &controls, &mut minutes, &mut deadline));
    }
}
