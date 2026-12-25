//! The feed across restarts, what is made of the motion, and the screen at
//! many sizes.

use std::f64::consts::TAU;
use std::num::NonZeroU32;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ratatui::backend::TestBackend;
use ratatui::Terminal;
use spud::board::Board;
use spud::layout::Sample;
use spud::sensor::{Report, Sensor, LIGHT_REPORT};
use spud_top::feed::{Feed, News, State};
use spud_top::light::Light;
use spud_top::motion::Motion;
use spud_top::view::{draw, Scene};

fn report(sensor: Sensor, n: i32) -> Report {
    let mut bytes = vec![0; 22];
    bytes[6..10].copy_from_slice(&n.to_le_bytes());
    Report {
        sensor,
        time: f64::from(n),
        bytes,
    }
}

fn light_report(lux: f32) -> [u8; LIGHT_REPORT] {
    let mut report = [0; LIGHT_REPORT];
    report[40..44].copy_from_slice(&lux.to_le_bytes());
    report
}

/// Polls until there are samples, posting one more each time.
fn next_news(feed: &mut Feed, board: &mut Board, n: &mut i32) -> News {
    let start = Instant::now();
    loop {
        assert!(start.elapsed() < Duration::from_secs(5), "nothing came in");
        *n += 1;
        board.post(&report(Sensor::Gyroscope, *n));
        board.post(&report(Sensor::Accelerometer, *n));
        let news = feed.poll();
        if !news.accelerometer.is_empty() {
            return news;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_feed_waits_for_spud_and_finds_it_again() {
    let name = format!("spud_{}_feed", std::process::id());
    let board = || Board::publish(&name, NonZeroU32::MIN).unwrap();
    let mut feed = Feed::new(&name);
    assert!(feed.poll().accelerometer.is_empty());
    assert_eq!(*feed.state(), State::Absent);

    let mut n = 0;
    let mut first = board();
    first.post(&Report {
        sensor: Sensor::Lid,
        time: 0.0,
        bytes: vec![1, 113, 0],
    });
    first.post(&Report {
        sensor: Sensor::Light,
        time: 0.0,
        bytes: light_report(6.5).to_vec(),
    });
    // What was there before is known once the memory is found.
    let start = Instant::now();
    let (mut lid, mut light) = (None, Light::default());
    while lid.is_none() || light.lux.is_none() {
        assert!(start.elapsed() < Duration::from_secs(5));
        let news = feed.poll();
        lid = lid.or(news.lid);
        if let Some(report) = &news.light {
            light.take(report);
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!((lid, light.lux), (Some(113.0), Some(6.5)));

    let news = next_news(&mut feed, &mut first, &mut n);
    assert_eq!(*feed.state(), State::Live);
    assert_eq!(news.accelerometer.last().unwrap().axes, [n, 0, 0]);
    assert_eq!(news.gyroscope.last().unwrap().axes, [n, 0, 0]);
    // Each sample once, in order.
    for wanted in n + 1..n + 100 {
        first.post(&report(Sensor::Accelerometer, wanted));
        let times: Vec<f64> = feed.poll().accelerometer.iter().map(|s| s.time).collect();
        assert_eq!(times, [f64::from(wanted)]);
    }

    drop(first);
    thread::sleep(Duration::from_millis(1100));
    feed.poll();
    assert_eq!(*feed.state(), State::Absent);
    assert_eq!(feed.reconnects(), 0);

    let mut second = board();
    next_news(&mut feed, &mut second, &mut n);
    assert_eq!((feed.state(), feed.reconnects()), (&State::Live, 1));
}

/// Feeds acceleration in g, 100 samples a second, beginning at `from`
/// seconds.
fn feel(motion: &mut Motion, from: f64, seconds: f64, felt: impl Fn(f64) -> [f64; 3]) {
    for i in 0..(seconds * 100.0).round() as u32 {
        let time = from + f64::from(i) / 100.0;
        let sample = |axes: [f64; 3]| Sample {
            axes: axes.map(|axis| (axis * 65536.0).round() as i32),
            time,
        };
        motion.turn(&sample([1.5, 0.0, -90.0]));
        let at = UNIX_EPOCH + Duration::from_secs_f64(time);
        motion.accelerate(&sample(felt(time)), at);
    }
}

/// About what the sensor gives on a quiet table: a thousandth of g.
fn noise(time: f64) -> f64 {
    let n = (time * 100.0).round() as i64;
    ((n * 7919) % 81 - 40) as f64 / 40_000.0
}

const FLAT: fn(f64) -> [f64; 3] = |time| [noise(time), -noise(time), -1.0];

#[test]
fn the_lean_is_measured_from_level() {
    let lean = |axes: [f64; 3]| {
        let mut motion = Motion::default();
        feel(&mut motion, 0.0, 0.1, |_| axes);
        let lean = motion.lean().unwrap();
        [lean.x, lean.y, lean.total].map(|angle| angle.round() + 0.0)
    };
    let (sine, cosine) = 30f64.to_radians().sin_cos();
    assert_eq!(lean([0.0, 0.0, -1.0]), [0.0, 0.0, 0.0]);
    assert_eq!(lean([sine, 0.0, -cosine]), [30.0, 0.0, 30.0]);
    assert_eq!(lean([0.0, -sine, -cosine]), [0.0, -30.0, 30.0]);
    // Upside down.
    assert_eq!(lean([0.0, 0.0, 1.0]), [0.0, 0.0, 180.0]);
    assert!(Motion::default().lean().is_none());
}

#[test]
fn a_new_lean_is_gravity_after_a_moment_and_not_movement() {
    let mut motion = Motion::default();
    feel(&mut motion, 0.0, 2.0, |_| [0.0, 0.0, -1.0]);
    feel(&mut motion, 2.0, 5.0, |_| [0.6, 0.0, -0.8]);
    let newest = motion.recent.newest_first().next().unwrap();
    assert!(newest.strength() < 1e-3, "{newest:?}");
    assert!((motion.lean().unwrap().total - 36.87).abs() < 0.1);
}

#[test]
fn a_quiet_table_has_no_bumps_and_knocks_are_counted() {
    let mut motion = Motion::default();
    feel(&mut motion, 0.0, 10.0, FLAT);
    assert!(motion.bumps.is_empty() && motion.bump_now().is_none());

    // Two knocks: the table rings, and it dies away.
    let knocked = |start: f64, strength: f64| {
        move |time: f64| {
            let since = time - start;
            let [x, y, z] = FLAT(time);
            if since < 0.0 {
                return [x, y, z];
            }
            [
                x,
                y,
                z + strength * (TAU * 25.0 * since).cos() * (-since / 0.05).exp(),
            ]
        }
    };
    feel(&mut motion, 10.0, 0.6, knocked(10.1, 0.02));
    feel(&mut motion, 10.6, 3.0, knocked(11.0, 0.5));
    let bumps: Vec<_> = motion.bumps.newest_first().collect();
    assert_eq!(bumps.len(), 2, "{bumps:?}");
    assert!((bumps[0].peak - 0.5).abs() < 0.02, "{bumps:?}");
    assert!((bumps[1].peak - 0.02).abs() < 0.002, "{bumps:?}");
    assert!(bumps.iter().all(|bump| bump.lasted < 0.7), "{bumps:?}");
    let began = bumps[0].at.duration_since(UNIX_EPOCH).unwrap();
    assert!((began.as_secs_f64() - 11.0).abs() < 0.02);
}

#[test]
fn a_swing_shows_at_its_frequency_and_strength() {
    for hertz in [3, 12, 31, 45] {
        let mut motion = Motion::default();
        feel(&mut motion, 0.0, 5.0, |time| {
            let swing = 0.05 * (TAU * f64::from(hertz) * time).sin();
            [swing, 0.0, -1.0]
        });
        let swings = motion.frequencies().unwrap();
        let strongest = (0..swings.len()).max_by(|&a, &b| swings[a].total_cmp(&swings[b]));
        assert_eq!(strongest, Some(hertz as usize - 1));
        let strength = swings[hertz as usize - 1];
        assert!((strength - 0.05).abs() < 0.004, "{hertz}: {strength}");
    }
}

#[test]
fn after_a_break_it_starts_anew() {
    let mut motion = Motion::default();
    feel(&mut motion, 0.0, 5.0, FLAT);
    assert_eq!(motion.recent.len(), 500);
    assert!((motion.rate().unwrap() - 100.0).abs() < 0.1);
    // Turned over while spud was away: no bump.
    feel(&mut motion, 60.0, 2.0, |_| [0.0, 0.0, 1.0]);
    assert_eq!(motion.recent.len(), 200);
    assert!(motion.bumps.is_empty() && motion.bump_now().is_none());
}

fn screen(width: u16, height: u16, scene: &Scene) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| draw(frame, scene)).unwrap();
    let buffer = terminal.backend().buffer();
    let row = |y| (0..width).map(move |x| buffer[(x, y)].symbol()).collect();
    (0..height).map(row).collect::<Vec<String>>().join("\n")
}

fn shaken() -> Motion {
    let mut motion = Motion::default();
    feel(&mut motion, 0.0, 12.0, |time| {
        let [x, y, z] = FLAT(time);
        let since = time % 3.0;
        [
            x,
            y,
            z + 0.05 * (TAU * 20.0 * time).sin() * (-since / 0.2).exp(),
        ]
    });
    motion
}

#[test]
fn everything_shows_when_there_is_room() {
    let motion = shaken();
    let mut light = Light::default();
    light.take(&light_report(6.57));
    light.note();
    let scene = Scene {
        state: &State::Live,
        reconnects: 2,
        motion: &motion,
        light: &light,
        lid: Some(118.0),
    };
    // An ordinary terminal, a large one, and a narrow but high one.
    for (width, height) in [(80, 24), (200, 60), (50, 40)] {
        let screen = screen(width, height, &scene);
        for wanted in [
            "live, 100 samples a second",
            "0.0° off level",
            "open at 118°",
            "6.6 lux",
            "dim",
            "X    +1.5 °/s",
            "Z   -90.0 °/s",
            "Movement, 10 s",
            "50 mg",
            "Swings a second",
            "Bumps",
            " firm ",
        ] {
            assert!(
                screen.contains(wanted),
                "{wanted} is not on {width}x{height}:\n{screen}"
            );
        }
        assert!(!screen.contains("taller"), "{width}x{height}");
    }
    assert!(screen(80, 15, &scene).contains("a taller window shows more"));
}

#[test]
fn any_size_and_any_state_can_be_drawn() {
    let (nothing, shaken, light) = (Motion::default(), shaken(), Light::default());
    let states = [
        State::Live,
        State::Silent,
        State::Absent,
        State::Refused("why".to_owned()),
    ];
    let start = SystemTime::now();
    for width in [0, 1, 2, 3, 5, 9, 30, 75, 76, 80, 250] {
        for height in [0, 1, 2, 3, 4, 9, 10, 24, 70] {
            for state in &states {
                for (motion, lid) in [(&nothing, None), (&shaken, Some(0.0))] {
                    let scene = Scene {
                        state,
                        reconnects: 0,
                        motion,
                        light: &light,
                        lid,
                    };
                    screen(width, height, &scene);
                }
            }
        }
    }
    assert!(start.elapsed().unwrap() < Duration::from_secs(30));
}
