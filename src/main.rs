mod dsp;
mod engine;

#[cfg(target_os = "macos")]
mod control;
#[cfg(target_os = "macos")]
mod daemon;
#[cfg(target_os = "macos")]
mod process;
mod session;
#[cfg(target_os = "macos")]
mod sliders;

use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use tui_realm_stdlib::components::{Gauge, List};
use tuirealm::application::{Application, PollStrategy};
use tuirealm::command::{Cmd, Direction};
use tuirealm::component::{AppComponent, Component};
use tuirealm::event::{Event, Key, KeyEvent, NoUserEvent};
use tuirealm::listener::EventListenerCfg;
use tuirealm::props::{
    AttrValue, Attribute, BorderType, Borders, Color, HorizontalAlignment, PropPayload, PropValue,
    Style, TextModifiers, Title,
};
use tuirealm::ratatui::layout::{Constraint, Layout};
use tuirealm::ratatui::text::{Line, Span};
use tuirealm::ratatui::widgets::Paragraph;
use tuirealm::state::{State, StateValue};
use tuirealm::terminal::{CrosstermTerminalAdapter, TerminalAdapter};

use dsp::{Band, NoiseKind};
use engine::AudioState;
use session::Session;

const ACCENT: Color = Color::Rgb(120, 205, 185);
const BEAT: Color = Color::Rgb(150, 170, 235);
const MASTER: Color = Color::Rgb(224, 190, 138);
const DIM: Color = Color::Rgb(105, 115, 130);
const TEXT: Color = Color::Rgb(200, 205, 212);
const INACTIVE: Color = Color::Rgb(92, 98, 110);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Id {
    Noise,
    Bands,
    NoiseVolume,
    BeatVolume,
    MasterVolume,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Msg {
    Quit,
    Redraw,
    FocusNoise,
    FocusBands,
    TogglePlay,
    VolumeUp,
    VolumeDown,
    MasterUp,
    MasterDown,
    CycleTimer,
    Detach,
}

fn noise_row(name: &str, note: &str) -> Vec<Span<'static>> {
    vec![
        Span::raw(format!("{name:<12}")),
        Span::styled(note.to_string(), Style::new().fg(DIM)),
    ]
}

fn band_row(name: &str, hz: &str, purpose: &str) -> Vec<Span<'static>> {
    vec![
        Span::raw(format!("{name:<6}")),
        Span::styled(format!("{hz:>5} Hz"), Style::new().fg(DIM)),
        Span::styled(format!("   {purpose}"), Style::new().fg(TEXT)),
    ]
}

fn noise_rows() -> Vec<Vec<Span<'static>>> {
    NoiseKind::ALL
        .iter()
        .map(|kind| noise_row(kind.name(), kind.note()))
        .collect()
}

fn band_rows() -> Vec<Vec<Span<'static>>> {
    vec![
        band_row("delta", "2.5", "deep sleep"),
        band_row("theta", "6.0", "meditation"),
        band_row("alpha", "10", "relaxed focus"),
        band_row("beta", "18", "focused work"),
        band_row("gamma", "40", "hyperfocus"),
    ]
}

fn styled_choice_list(
    title: &'static str,
    color: Color,
    selected: usize,
    rows: Vec<Vec<Span<'static>>>,
) -> List {
    List::default()
        .borders(
            Borders::default()
                .modifiers(BorderType::Rounded)
                .color(color),
        )
        .foreground(TEXT)
        .inactive(Style::new().fg(INACTIVE))
        .title(Title::from(title))
        .highlight_style(Style::new().fg(color).add_modifier(TextModifiers::BOLD))
        .highlight_str("▸ ")
        .rewind(true)
        .scroll(true)
        .rows(rows)
        .selected_line(selected)
}

#[derive(Component)]
struct ChoiceList {
    component: List,
    tab_to: Msg,
}

impl ChoiceList {
    fn noise(selected: usize) -> Self {
        Self {
            component: styled_choice_list(" rain ", ACCENT, selected, noise_rows()),
            tab_to: Msg::FocusBands,
        }
    }

    fn binaural(selected: usize) -> Self {
        Self {
            component: styled_choice_list(" binaural ", BEAT, selected, band_rows()),
            tab_to: Msg::FocusNoise,
        }
    }
}

impl AppComponent<Msg, NoUserEvent> for ChoiceList {
    fn on(&mut self, ev: &Event<NoUserEvent>) -> Option<Msg> {
        if let Some(msg) = shared_key(ev) {
            return Some(msg);
        }
        match ev.as_keyboard()? {
            KeyEvent { code: Key::Up, .. } => {
                self.perform(Cmd::Move(Direction::Up));
            }
            KeyEvent {
                code: Key::Down, ..
            } => {
                self.perform(Cmd::Move(Direction::Down));
            }
            KeyEvent { code: Key::Tab, .. } => return Some(self.tab_to),
            _ => {}
        }
        Some(Msg::Redraw)
    }
}

#[derive(Component)]
struct VolumeGauge {
    component: Gauge,
}

impl VolumeGauge {
    fn new(title: &'static str, color: Color, percent: u8) -> Self {
        Self {
            component: Gauge::default()
                .borders(
                    Borders::default()
                        .modifiers(BorderType::Rounded)
                        .color(color),
                )
                .foreground(color)
                .label(format!("{percent}%"))
                .progress(percent as f64 / 100.0)
                .title(Title::from(title).alignment(HorizontalAlignment::Left)),
        }
    }
}

impl AppComponent<Msg, NoUserEvent> for VolumeGauge {
    fn on(&mut self, _: &Event<NoUserEvent>) -> Option<Msg> {
        None
    }
}

fn stepped(value: u8, delta: i16) -> u8 {
    (value as i16 + delta).clamp(0, 100) as u8
}

fn shared_key(ev: &Event<NoUserEvent>) -> Option<Msg> {
    match ev.as_keyboard()? {
        KeyEvent { code: Key::Tab, .. } => None,
        KeyEvent { code: Key::Esc, .. }
        | KeyEvent {
            code: Key::Char('q'),
            ..
        } => Some(Msg::Quit),
        KeyEvent {
            code: Key::Char(' '),
            ..
        }
        | KeyEvent {
            code: Key::Enter, ..
        } => Some(Msg::TogglePlay),
        KeyEvent {
            code: Key::Char('+') | Key::Char('='),
            ..
        } => Some(Msg::VolumeUp),
        KeyEvent {
            code: Key::Char('-') | Key::Char('_'),
            ..
        } => Some(Msg::VolumeDown),
        KeyEvent {
            code: Key::Char(']') | Key::Char('.'),
            ..
        } => Some(Msg::MasterUp),
        KeyEvent {
            code: Key::Char('[') | Key::Char(','),
            ..
        } => Some(Msg::MasterDown),
        KeyEvent {
            code: Key::Char('t'),
            ..
        } => Some(Msg::CycleTimer),
        KeyEvent {
            code: Key::Char('d'),
            ..
        } => Some(Msg::Detach),
        _ => None,
    }
}

struct App {
    app: Application<Id, Msg, NoUserEvent>,
    terminal: CrosstermTerminalAdapter,
    audio: Session,
    noise_volume: u8,
    beat_volume: u8,
    master_volume: u8,
    playing: bool,
    timer_minutes: u8,
    timer_deadline: Option<Instant>,
    last_timer_secs: Option<u64>,
    last_remote_sync: Instant,
    redraw: bool,
    quit: bool,
    detached: bool,
}

impl App {
    fn new() -> Result<Self> {
        // Connect to the daemon when it is running, otherwise start local audio.
        let (audio, state) = Session::start()?;

        let mut terminal = CrosstermTerminalAdapter::new()?;
        terminal.enable_raw_mode()?;
        terminal.enter_alternate_screen()?;

        let mut app: Application<Id, Msg, NoUserEvent> = Application::init(
            EventListenerCfg::default().crossterm_input_listener(Duration::from_millis(10), 10),
        );

        let noise_volume = state.noise_volume;
        let beat_volume = state.beat_volume;
        let master_volume = state.master_volume;
        let noise_selected = state.noise.index();
        let band_selected = state.band.index();

        app.mount(
            Id::Noise,
            Box::new(ChoiceList::noise(noise_selected)),
            vec![],
        )?;
        app.mount(
            Id::Bands,
            Box::new(ChoiceList::binaural(band_selected)),
            vec![],
        )?;
        app.mount(
            Id::NoiseVolume,
            Box::new(VolumeGauge::new(" noise volume ", ACCENT, noise_volume)),
            vec![],
        )?;
        app.mount(
            Id::BeatVolume,
            Box::new(VolumeGauge::new(" beat volume ", BEAT, beat_volume)),
            vec![],
        )?;
        app.mount(
            Id::MasterVolume,
            Box::new(VolumeGauge::new(" master ", MASTER, master_volume)),
            vec![],
        )?;
        app.active(&Id::Noise)?;

        Ok(Self {
            app,
            terminal,
            audio,
            noise_volume,
            beat_volume,
            master_volume,
            playing: state.playing,
            timer_minutes: 0,
            timer_deadline: None,
            last_timer_secs: None,
            last_remote_sync: Instant::now(),
            redraw: true,
            quit: false,
            detached: false,
        })
    }

    fn selected(&self, id: Id) -> usize {
        match self.app.state(&id) {
            Ok(State::Single(StateValue::Usize(index))) => index,
            _ => 0,
        }
    }

    fn sync_selection(&mut self) {
        self.audio
            .set_noise(NoiseKind::from_index(self.selected(Id::Noise)));
        self.audio
            .set_band(Band::from_index(self.selected(Id::Bands)));
    }

    fn set_gauge(&mut self, id: Id, percent: u8) {
        let _ = self.app.attr(
            &id,
            Attribute::Value,
            AttrValue::Payload(PropPayload::Single(PropValue::F64(percent as f64 / 100.0))),
        );
        let _ = self.app.attr(
            &id,
            Attribute::Text,
            AttrValue::String(format!("{percent}%")),
        );
    }

    fn refresh_gauges(&mut self) {
        self.set_gauge(Id::NoiseVolume, self.noise_volume);
        self.set_gauge(Id::BeatVolume, self.beat_volume);
        self.set_gauge(Id::MasterVolume, self.master_volume);
    }

    fn update(&mut self, msg: Msg) {
        match msg {
            Msg::Quit => self.quit = true,
            Msg::Redraw => {}
            Msg::FocusBands => {
                let _ = self.app.active(&Id::Bands);
            }
            Msg::FocusNoise => {
                let _ = self.app.active(&Id::Noise);
            }
            Msg::TogglePlay => {
                self.playing = !self.playing;
                self.audio.set_playing(self.playing);
            }
            Msg::VolumeUp => self.adjust_volume(5),
            Msg::VolumeDown => self.adjust_volume(-5),
            Msg::MasterUp => self.adjust_master(5),
            Msg::MasterDown => self.adjust_master(-5),
            Msg::CycleTimer => self.cycle_timer(),
            Msg::Detach => {
                let _ = self.detach();
            }
        }

        self.sync_selection();
        self.refresh_gauges();
        self.redraw = true;
    }

    fn adjust_volume(&mut self, delta: i16) {
        if self.app.focus() == Some(&Id::Bands) {
            self.beat_volume = stepped(self.beat_volume, delta);
            self.audio.set_beat_volume(self.beat_volume);
        } else {
            self.noise_volume = stepped(self.noise_volume, delta);
            self.audio.set_noise_volume(self.noise_volume);
        }
    }

    fn adjust_master(&mut self, delta: i16) {
        self.master_volume = stepped(self.master_volume, delta);
        self.audio.set_master_volume(self.master_volume);
    }

    fn detach(&mut self) -> Result<()> {
        if self.audio.is_remote() {
            self.detached = true;
            self.quit = true;
            return Ok(());
        }

        #[cfg(target_os = "macos")]
        {
            process::start_quiet(None)?;
            let mut client = control::Client::connect()?;
            client.send(&format!("noise {}", self.selected(Id::Noise)))?;
            client.send(&format!("band {}", self.selected(Id::Bands)))?;
            client.send(&format!("noise_volume {}", self.noise_volume))?;
            client.send(&format!("beat_volume {}", self.beat_volume))?;
            client.send(&format!("master_volume {}", self.master_volume))?;
            if self.playing {
                client.send("play")?;
            }
        }

        #[cfg(not(target_os = "macos"))]
        bail!("detach is only available on macOS");

        self.detached = true;
        self.quit = true;
        Ok(())
    }

    fn poll_remote(&mut self) {
        if self.last_remote_sync.elapsed() < Duration::from_millis(500) {
            return;
        }
        self.last_remote_sync = Instant::now();
        if let Some(state) = self.audio.poll() {
            self.apply_state(state);
        }
    }

    fn apply_state(&mut self, state: AudioState) {
        let mut changed = false;

        if self.playing != state.playing {
            self.playing = state.playing;
            changed = true;
        }
        if self.noise_volume != state.noise_volume {
            self.noise_volume = state.noise_volume;
            changed = true;
        }
        if self.beat_volume != state.beat_volume {
            self.beat_volume = state.beat_volume;
            changed = true;
        }
        if self.master_volume != state.master_volume {
            self.master_volume = state.master_volume;
            changed = true;
        }

        let noise_index = state.noise.index();
        if self.selected(Id::Noise) != noise_index {
            let _ = self.app.attr(
                &Id::Noise,
                Attribute::Value,
                AttrValue::Payload(PropPayload::Single(PropValue::Usize(noise_index))),
            );
            changed = true;
        }

        let band_index = state.band.index();
        if self.selected(Id::Bands) != band_index {
            let _ = self.app.attr(
                &Id::Bands,
                Attribute::Value,
                AttrValue::Payload(PropPayload::Single(PropValue::Usize(band_index))),
            );
            changed = true;
        }

        if changed {
            self.refresh_gauges();
            self.redraw = true;
        }
    }

    fn cycle_timer(&mut self) {
        self.timer_minutes = match self.timer_minutes {
            0 => 30,
            30 => 60,
            60 => 90,
            _ => 0,
        };
        self.timer_deadline = (self.timer_minutes > 0)
            .then(|| Instant::now() + Duration::from_secs(self.timer_minutes as u64 * 60));
        self.last_timer_secs = None;
    }

    fn tick_timer(&mut self) {
        let Some(deadline) = self.timer_deadline else {
            self.last_timer_secs = None;
            return;
        };

        let now = Instant::now();
        if now >= deadline {
            self.timer_deadline = None;
            self.timer_minutes = 0;
            self.last_timer_secs = None;
            if self.playing {
                self.playing = false;
                self.audio.set_playing(false);
            }
            self.redraw = true;
            return;
        }

        let secs = (deadline - now).as_secs();
        if self.last_timer_secs != Some(secs) {
            self.last_timer_secs = Some(secs);
            self.redraw = true;
        }
    }

    fn timer_label(&self) -> Option<String> {
        let secs = self
            .timer_deadline?
            .saturating_duration_since(Instant::now())
            .as_secs();
        Some(if secs >= 60 {
            format!("{}m", secs.div_ceil(60))
        } else {
            format!("{secs}s")
        })
    }

    fn status_line(&self) -> Line<'static> {
        let mut spans = Vec::with_capacity(8);
        if self.playing {
            spans.push(Span::styled(
                "playing",
                Style::new().fg(ACCENT).add_modifier(TextModifiers::BOLD),
            ));
        } else {
            spans.push(Span::styled("paused", Style::new().fg(DIM)));
        }
        spans.push(Span::styled("  ·  ", Style::new().fg(DIM)));
        spans.push(Span::raw(
            NoiseKind::from_index(self.selected(Id::Noise)).name(),
        ));
        spans.push(Span::styled(" + ", Style::new().fg(DIM)));
        spans.push(Span::raw(Band::from_index(self.selected(Id::Bands)).name()));
        if let Some(timer) = self.timer_label() {
            spans.push(Span::styled("  ·  ", Style::new().fg(DIM)));
            spans.push(Span::styled(
                format!("timer {timer}"),
                Style::new().fg(BEAT),
            ));
        }
        Line::from(spans)
    }

    fn draw(&mut self) {
        let header = Line::from(vec![
            Span::styled("▂▄▆█▆▄▂", Style::new().fg(ACCENT)),
            Span::raw("  "),
            Span::styled(
                "backgrounder",
                Style::new().fg(TEXT).add_modifier(TextModifiers::BOLD),
            ),
            Span::styled("   rain + binaural", Style::new().fg(DIM)),
        ]);
        let status = self.status_line();
        let help = Line::from(Span::styled(
            "space play  tab  ↑↓ select  +− vol  ,. master  t timer  d detach  q quit",
            Style::new().fg(DIM),
        ));

        let app = &mut self.app;
        let terminal = &mut self.terminal;
        let _ = terminal.draw(|f| {
            let chunks = Layout::vertical([
                Constraint::Length(1), // header
                Constraint::Length(1), // gap
                Constraint::Length(7), // selection panes
                Constraint::Length(1), // gap
                Constraint::Length(3), // volume bars
                Constraint::Length(1), // status
                Constraint::Length(1), // help
            ])
            .margin(1)
            .split(f.area());

            f.render_widget(Paragraph::new(header), chunks[0]);

            let panes =
                Layout::horizontal([Constraint::Percentage(38), Constraint::Percentage(62)])
                    .split(chunks[2]);
            app.view(&Id::Noise, f, panes[0]);
            app.view(&Id::Bands, f, panes[1]);

            let volumes = Layout::horizontal([
                Constraint::Percentage(34),
                Constraint::Percentage(33),
                Constraint::Percentage(33),
            ])
            .split(chunks[4]);
            app.view(&Id::NoiseVolume, f, volumes[0]);
            app.view(&Id::BeatVolume, f, volumes[1]);
            app.view(&Id::MasterVolume, f, volumes[2]);

            f.render_widget(Paragraph::new(status), chunks[5]);
            f.render_widget(Paragraph::new(help), chunks[6]);
        });
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str).unwrap_or("") {
        "" | "help" | "-h" | "--help" => {
            print_help();
            Ok(())
        }
        "start" => {
            if args.len() > 3 {
                bail!("usage: backgrounder start [delta|theta|alpha|beta|gamma]");
            }
            start_background(parse_band_arg(&args, 2)?)
        }
        "play" => {
            if args.len() > 3 {
                bail!("usage: backgrounder play [delta|theta|alpha|beta|gamma]");
            }
            play_background(parse_band_arg(&args, 2)?)
        }
        "stop" => stop_background(),
        "pause" => pause_background(),
        "status" => status_background(),
        "tui" => run_tui(),
        "__daemon" => {
            let (band, playing) = parse_daemon_args(&args)?;
            run_daemon(band, playing)
        }
        other => {
            eprintln!("unknown command: {other}\n");
            print_help();
            std::process::exit(2);
        }
    }
}

fn run_tui() -> Result<()> {
    let mut app = App::new()?;
    app.draw();

    while !app.quit {
        match app.app.tick(PollStrategy::Once(Duration::from_millis(10))) {
            Ok(messages) => {
                for msg in messages {
                    app.update(msg);
                }
            }
            Err(err) => return Err(err.into()),
        }

        app.tick_timer();
        app.poll_remote();

        if app.redraw {
            app.draw();
            app.redraw = false;
        }
    }

    let remote = app.audio.is_remote();
    let detached = app.detached;
    drop(app);

    #[cfg(target_os = "macos")]
    if remote && !detached {
        process::stop()?;
    }

    Ok(())
}

fn parse_band_arg(args: &[String], index: usize) -> Result<Option<Band>> {
    let Some(raw) = args.get(index) else {
        return Ok(None);
    };
    match Band::from_name(raw) {
        Some(band) => Ok(Some(band)),
        None => bail!("unknown binaural '{raw}'; use delta, theta, alpha, beta or gamma"),
    }
}

fn parse_daemon_args(args: &[String]) -> Result<(Option<Band>, bool)> {
    let mut band = None;
    let mut playing = false;

    for raw in &args[2..] {
        if raw == "--play" {
            playing = true;
        } else if let Some(parsed) = Band::from_name(raw) {
            band = Some(parsed);
        } else {
            bail!("unknown daemon argument '{raw}'");
        }
    }

    Ok((band, playing))
}

#[cfg(target_os = "macos")]
fn start_background(initial_band: Option<Band>) -> Result<()> {
    process::start(initial_band)
}

#[cfg(not(target_os = "macos"))]
fn start_background(_initial_band: Option<Band>) -> Result<()> {
    bail!("background mode is only available on macOS")
}

#[cfg(target_os = "macos")]
fn play_background(initial_band: Option<Band>) -> Result<()> {
    process::play(initial_band)
}

#[cfg(not(target_os = "macos"))]
fn play_background(_initial_band: Option<Band>) -> Result<()> {
    bail!("background mode is only available on macOS")
}

#[cfg(target_os = "macos")]
fn stop_background() -> Result<()> {
    process::stop()
}

#[cfg(not(target_os = "macos"))]
fn stop_background() -> Result<()> {
    bail!("background mode is only available on macOS")
}

#[cfg(target_os = "macos")]
fn pause_background() -> Result<()> {
    process::pause()
}

#[cfg(not(target_os = "macos"))]
fn pause_background() -> Result<()> {
    bail!("background mode is only available on macOS")
}

#[cfg(target_os = "macos")]
fn status_background() -> Result<()> {
    process::status()
}

#[cfg(not(target_os = "macos"))]
fn status_background() -> Result<()> {
    bail!("background mode is only available on macOS")
}

#[cfg(target_os = "macos")]
fn run_daemon(initial_band: Option<Band>, playing: bool) -> Result<()> {
    daemon::run(initial_band, playing)
}

#[cfg(not(target_os = "macos"))]
fn run_daemon(_initial_band: Option<Band>, _playing: bool) -> Result<()> {
    bail!("background mode is only available on macOS")
}

fn print_help() {
    println!(
        "\
backgrounder — lightweight background audio for focus, meditation and sleep

USAGE:
  backgrounder start [binaural]  run in the menu bar (paused unless binaural)
  backgrounder play [binaural]   run in the menu bar, playing
  backgrounder pause             pause the background instance
  backgrounder stop              stop the background instance
  backgrounder status            check whether it is running
  backgrounder tui               run or attach the terminal interface

start with a binaural begins playing; start alone stays paused.
binaural: delta, theta, alpha, beta or gamma (default alpha)

The background instance shows a frequency icon in the menu bar.
Click it to play/pause, pick sounds, adjust volumes and set a sleep timer."
    );
}
