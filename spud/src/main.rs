//! `spud`: reads the sensors and shares them until it is told to stop.

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
compile_error!("spud reads sensors that only Apple Silicon Macs have");

use std::io::ErrorKind;
use std::num::NonZeroU32;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use spud::board::{Board, DECIMATION, NAME};
use spud::check::{check, Verdict, SILENCE};
use spud::iokit::Sensors;
use spud::sensor::Sensor;
use spud::server::Server;
use spud::wire::PORT;

const HELP: &str = "\
Shares this Mac's motion, light and lid sensors with other programs.

Usage: spud [--decimation N]
       spud --check

  --decimation N   keep one motion report in N (8 unless given, about 100
                   samples a second)
  --check          only say whether the sensors can be read: works,
                   needs root, or no sensors
  --help           this
  --version        the version

It runs until Ctrl-C. Programs of the same user, and root's, can read from
its memory. Every program on this Mac can connect to it, but not if it runs
as root. If macOS refuses the sensors, try sudo.";

static STOP: AtomicBool = AtomicBool::new(false);

enum Command {
    Run { decimation: NonZeroU32 },
    Check,
    Say(&'static str),
}

fn main() -> ExitCode {
    let ran = parse(std::env::args().skip(1)).and_then(|command| match command {
        Command::Run { decimation } => run(decimation),
        Command::Check => {
            let verdict = check(is_root(), |line| eprintln!("{line}"));
            println!("{verdict}");
            match verdict {
                Verdict::Works => Ok(()),
                _ => Err("the sensors cannot be read like this".to_owned()),
            }
        }
        Command::Say(text) => {
            println!("{text}");
            Ok(())
        }
    });
    match ran {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("spud: {error}");
            ExitCode::FAILURE
        }
    }
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    let mut decimation = DECIMATION;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--decimation" => {
                decimation = args
                    .next()
                    .and_then(|n| n.parse().ok())
                    .ok_or("--decimation takes a whole number from 1")?;
            }
            "--check" => return Ok(Command::Check),
            "--help" | "-h" => return Ok(Command::Say(HELP)),
            "--version" => return Ok(Command::Say(concat!("spud ", env!("CARGO_PKG_VERSION")))),
            other => return Err(format!("unknown option {other} (see spud --help)")),
        }
    }
    Ok(Command::Run { decimation })
}

fn run(decimation: NonZeroU32) -> Result<(), String> {
    stop_on_signals();

    // The sensors first: without any, the memory of a `spud` or Python
    // program that is running stays as it is.
    let (sensors, outcomes) = Sensors::open();
    for sensor in Sensor::ALL {
        match outcomes.iter().find(|(listed, _)| *listed == sensor) {
            Some((_, Ok(()))) => {}
            Some((_, Err(refusal))) => eprintln!("spud: no {sensor}: {refusal}"),
            None => eprintln!("spud: no {sensor}: this Mac does not list one"),
        }
    }
    if sensors.is_empty() {
        return Err("no sensor to read".to_owned());
    }

    let mut board = Board::publish(NAME, decimation).map_err(|e| match e.kind() {
        ErrorKind::PermissionDenied => {
            format!("no shared memory: {e}; another user's program (sudo?) has the names")
        }
        _ => format!("no shared memory: {e}"),
    })?;
    eprintln!("spud: sharing the sensors (Ctrl-C stops)");

    // As root it may read what macOS keeps from everybody else, so that is
    // not for every program to have.
    let mut server: Option<Server> = None;
    let mut wanted = !is_root();
    let mut told = false;

    let mut silent: Vec<Sensor> = outcomes
        .iter()
        .filter(|(sensor, opened)| opened.is_ok() && sensor.is_motion())
        .map(|(sensor, _)| *sensor)
        .collect();
    let started = Instant::now();
    let mut mended = started;
    while !STOP.load(Ordering::Relaxed) {
        if let Some(report) = sensors.next(Duration::from_millis(500)) {
            silent.retain(|sensor| *sensor != report.sensor);
            if board.post(&report) {
                if let Some(server) = &mut server {
                    server.post(&report);
                }
            }
        }
        if wanted {
            wanted = false;
            match Server::open(PORT) {
                Ok(opened) => server = Some(opened),
                Err(error) if !told => {
                    told = true;
                    eprintln!("spud: programs cannot connect to port {PORT} yet: {error}");
                }
                Err(_) => {}
            }
        }
        if let Some(server) = &mut server {
            server.tend();
        }
        if mended.elapsed() >= Duration::from_secs(1) {
            mended = Instant::now();
            wanted = server.is_none() && !is_root();
            match board.mend() {
                Ok(names) => names
                    .iter()
                    .for_each(|name| eprintln!("spud: {name} was removed, put up again")),
                Err(error) => eprintln!("spud: shared memory: {error}"),
            }
        }
        if !silent.is_empty() && started.elapsed() >= SILENCE {
            for sensor in silent.drain(..) {
                eprintln!(
                    "spud: the {sensor} opened but sends nothing; macOS may be holding it back"
                );
            }
        }
    }
    eprintln!("spud: stopped");
    Ok(())
}

fn is_root() -> bool {
    // SAFETY: only returns a number.
    unsafe { libc::geteuid() == 0 }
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
