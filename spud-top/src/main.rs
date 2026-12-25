//! `spud-top`: shows what `spud` shares, until it is told to stop.

use std::io;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{self, Event, KeyCode, KeyModifiers};
use ratatui::DefaultTerminal;
use spud::board::NAME;
use spud_top::clock;
use spud_top::feed::{Feed, News};
use spud_top::light::Light;
use spud_top::motion::Motion;
use spud_top::view::{self, Scene};

const HELP: &str = "\
Shows in the terminal what this Mac's sensors feel: how it leans, moves and
is bumped, the lid and the light. spud has to run.

Usage: spud-top

  --help      this
  --version   the version

q or Ctrl-C quits. If spud runs with sudo, this has to as well.";

/// From one picture to the next.
const FRAME: Duration = Duration::from_millis(100);

/// From one look for samples to the next.
const LOOK: Duration = Duration::from_millis(20);

static STOP: AtomicBool = AtomicBool::new(false);

fn main() -> ExitCode {
    if let Some(arg) = std::env::args().nth(1) {
        match arg.as_str() {
            "--help" | "-h" => println!("{HELP}"),
            "--version" => println!("spud-top {}", env!("CARGO_PKG_VERSION")),
            other => {
                eprintln!("spud-top: unknown option {other} (see spud-top --help)");
                return ExitCode::FAILURE;
            }
        }
        return ExitCode::SUCCESS;
    }
    stop_on_signals();
    let ran = ratatui::try_init().and_then(|terminal| Top::default().run(terminal));
    ratatui::restore();
    if let Err(error) = ran {
        eprintln!("spud-top: the terminal: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[derive(Default)]
struct Top {
    motion: Motion,
    light: Light,
    lid: Option<f32>,
}

impl Top {
    fn run(&mut self, mut terminal: DefaultTerminal) -> io::Result<()> {
        let mut feed = Feed::new(NAME);
        let mut drawn: Option<Instant> = None;
        while !STOP.load(Ordering::Relaxed) {
            self.take(&feed.poll());
            if drawn.is_none_or(|drawn| drawn.elapsed() >= FRAME) {
                drawn = Some(Instant::now());
                let scene = Scene {
                    state: feed.state(),
                    reconnects: feed.reconnects(),
                    motion: &self.motion,
                    light: &self.light,
                    lid: self.lid,
                };
                terminal.draw(|frame| view::draw(frame, &scene))?;
            }
            if event::poll(LOOK)? {
                match event::read()? {
                    // In raw mode Ctrl-C is a key like any other.
                    Event::Key(key)
                        if matches!(key.code, KeyCode::Char('q') | KeyCode::Esc)
                            || key.code == KeyCode::Char('c')
                                && key.modifiers.contains(KeyModifiers::CONTROL) =>
                    {
                        break;
                    }
                    // A new window size is shown at once.
                    Event::Resize(..) => drawn = None,
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn take(&mut self, news: &News) {
        for sample in &news.gyroscope {
            self.motion.turn(sample);
        }
        for sample in &news.accelerometer {
            self.motion.accelerate(sample, clock::wall(sample.time));
        }
        if let Some(report) = &news.light {
            self.light.take(report);
        }
        self.light.note();
        self.lid = news.lid.or(self.lid);
    }
}

fn stop_on_signals() {
    extern "C" fn stop(_signal: libc::c_int) {
        STOP.store(true, Ordering::Relaxed);
    }
    let stop: extern "C" fn(libc::c_int) = stop;
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: the handler only stores to an atomic.
        unsafe { libc::signal(signal, stop as libc::sighandler_t) };
    }
}
