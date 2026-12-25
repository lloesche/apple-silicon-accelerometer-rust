//! The memory, checked with macimu's own Python functions.

use std::ffi::CString;
use std::io::{BufRead, BufReader};
use std::num::NonZeroU32;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use spud::board::Board;
use spud::layout::{Layout, Ring};
use spud::reader::RingReader;
use spud::segment::Segment;
use spud::sensor::{Report, Sensor, LIGHT_REPORT};

/// A name no other test uses, and not macimu's.
fn name(test: &str) -> String {
    format!("spud_{}_{test}", std::process::id())
}

fn every(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).unwrap()
}

fn client(args: &[&str]) -> Command {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python/client.py");
    let mut command = Command::new("python3");
    command.arg(script).args(args);
    command
}

fn passes(mut command: Command) {
    let status = command.status().expect("these tests need python3");
    assert!(status.success(), "the Python client failed, see above");
}

fn motion(sensor: Sensor, axes: [i32; 3], time: f64) -> Report {
    let mut bytes = vec![0xEE; 22];
    for (i, axis) in axes.iter().enumerate() {
        bytes[6 + 4 * i..10 + 4 * i].copy_from_slice(&axis.to_le_bytes());
    }
    Report {
        sensor,
        time,
        bytes,
    }
}

/// A sample with its number everywhere, as `follow` in client.py wants it.
fn numbered(n: i32) -> Report {
    motion(Sensor::Accelerometer, [n; 3], f64::from(n))
}

fn total(segment: &Segment) -> u64 {
    u64::from_le_bytes(segment.read(4))
}

/// Posts what `same` in client.py expects: enough to go round the ring.
fn the_same_bytes(test: &str, decimation: u32) {
    let name = name(test);
    let mut board = Board::publish(&name, every(decimation)).unwrap();
    for i in 0..9000 * decimation {
        let axis = |k: u32| i.wrapping_mul(2_654_435_761).wrapping_add(k * 40503) as i32;
        let time = 1000.1 + f64::from(i) * 0.00125;
        for sensor in [Sensor::Accelerometer, Sensor::Gyroscope] {
            board.post(&motion(sensor, [axis(0), axis(1), axis(2)], time));
            // Not a measurement: neither kept nor counted.
            board.post(&Report {
                sensor,
                time,
                bytes: vec![1; 21],
            });
        }
    }
    for n in 0..3 {
        let bytes = (0..LIGHT_REPORT).map(|b| (n + b) as u8).collect();
        board.post(&Report {
            sensor: Sensor::Light,
            time: 0.0,
            bytes,
        });
    }
    for bytes in [vec![1, 113, 0xFE], vec![2, 50, 0], vec![1, 7]] {
        board.post(&Report {
            sensor: Sensor::Lid,
            time: 0.0,
            bytes,
        });
    }
    passes(client(&["same", &name, &decimation.to_string()]));
}

#[test]
fn macimu_writes_the_same_bytes() {
    the_same_bytes("s8", 8);
}

#[test]
fn macimu_writes_the_same_bytes_at_the_full_rate() {
    the_same_bytes("s1", 1);
}

#[test]
fn a_client_reading_during_the_writing_sees_whole_samples() {
    const SAMPLES: i32 = 20_000;
    let name = name("f");
    let mut board = Board::publish(&name, every(1)).unwrap();
    let mut follower = client(&["follow", &name, &SAMPLES.to_string()])
        .stdout(Stdio::piped())
        .spawn()
        .expect("these tests need python3");
    let mut ready = String::new();
    BufReader::new(follower.stdout.take().unwrap())
        .read_line(&mut ready)
        .unwrap();
    assert_eq!(ready, "ready\n");
    for n in 1..=SAMPLES {
        board.post(&numbered(n));
        if n % 4 == 0 {
            thread::sleep(Duration::from_micros(100));
        }
    }
    assert!(
        follower.wait().unwrap().success(),
        "the Python client failed, see above"
    );
}

#[test]
fn a_name_a_client_took_away_comes_back_and_older_clients_read_on() {
    let name = name("m");
    let mut board = Board::publish(&name, every(1)).unwrap();
    let older = Segment::attach(&name).unwrap();
    board.post(&numbered(1));
    assert!(board.mend().unwrap().is_empty());

    // Python removes the name a moment after its client is gone.
    passes(client(&["touch", &name]));
    for _ in 0..100 {
        if !Segment::exists(&name).unwrap() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(!Segment::exists(&name).unwrap(), "Python left the name");

    assert!(
        board.mend().unwrap().is_empty(),
        "too soon: another program may be starting"
    );
    assert_eq!(board.mend().unwrap(), [name.as_str()]);
    board.post(&numbered(2));
    let newer = Segment::attach(&name).unwrap();
    assert_eq!((total(&older), total(&newer)), (2, 1));

    drop(board);
    assert!(!Segment::exists(&name).unwrap());
}

#[test]
fn a_name_another_program_took_over_is_left_to_it() {
    let name = name("t");
    let lid = format!("{name}_lid");
    let mut board = Board::publish(&name, every(1)).unwrap();
    // As macimu's IMU() starts: the old names go, its own segments come.
    // Nothing is written yet, so theirs hold just what the board's do.
    for (name, bytes) in [(&name, Ring::BYTES), (&lid, 12)] {
        Segment::unlink(name).unwrap();
        Segment::create(name, bytes).unwrap();
    }
    for _ in 0..3 {
        assert!(board.mend().unwrap().is_empty());
    }
    let theirs = Segment::attach(&name).unwrap();
    board.post(&numbered(1));
    assert_eq!(total(&theirs), 0);

    drop(board);
    for taken in [&name, &lid] {
        assert!(
            Segment::exists(taken).unwrap(),
            "{taken} was not the board's to remove"
        );
        Segment::unlink(taken).unwrap();
    }
    assert!(!Segment::exists(&format!("{name}_gyro")).unwrap());
}

#[test]
fn a_name_that_may_not_be_opened_is_taken() {
    let name = name("p");
    let mut board = Board::publish(&name, every(1)).unwrap();
    // As when a program run with sudo takes the name over.
    Segment::unlink(&name).unwrap();
    let path = CString::new(format!("/{name}")).unwrap();
    // SAFETY: `path` ends in a zero byte, and the descriptor is ours.
    unsafe {
        let flags = libc::O_CREAT | libc::O_EXCL | libc::O_RDWR;
        let fd = libc::shm_open(path.as_ptr(), flags, 0 as libc::c_uint);
        assert!(fd >= 0);
        libc::close(fd);
    }
    assert!(Segment::attach(&name).is_err());
    for _ in 0..3 {
        assert!(board.mend().unwrap().is_empty());
    }
    drop(board);
    assert!(Segment::exists(&name).unwrap());
    Segment::unlink(&name).unwrap();
}

#[test]
fn a_client_cannot_lead_the_writer_astray() {
    let name = name("a");
    let mut board = Board::publish(&name, every(1)).unwrap();
    let client = Segment::attach(&name).unwrap();
    client.write(0, &[0xFF; 16]);
    board.post(&numbered(1));
    assert_eq!(total(&client), 1);
    assert_eq!(client.read::<4>(0), 1u32.to_le_bytes());
}

#[test]
fn a_segment_is_new_private_and_all_zeros() {
    let name = name("z");
    let segment = Segment::create(&name, 12).unwrap();
    assert_eq!(segment.read::<16>(0), [0; 16]);
    assert!(Segment::create(&name, 12).is_err(), "the name is taken");
    assert!(segment.has_its_name(4));
    Segment::unlink(&name).unwrap();
    assert!(!segment.has_its_name(4));
    Segment::unlink(&name).unwrap();
}

#[test]
fn a_reader_gets_each_sample_once_and_after_a_long_break_the_latest() {
    let name = name("reader");
    let mut board = Board::publish(&name, every(1)).unwrap();
    board.post(&numbered(1));
    let mut reader = RingReader::attach(&name).unwrap();
    let mut read = || -> Vec<i32> { reader.read().iter().map(|s| s.axes[2]).collect() };
    assert!(read().is_empty(), "what came before is not for it");

    // Round the ring twice, in steps that do not divide it.
    let mut next = 2;
    while next < 17_000 {
        (next..next + 900).for_each(|n| {
            board.post(&numbered(n));
        });
        assert_eq!(read(), (next..next + 900).collect::<Vec<_>>());
        next += 900;
    }
    (next..next + 9000).for_each(|n| {
        board.post(&numbered(n));
    });
    assert_eq!(read(), (next + 5000..next + 9000).collect::<Vec<_>>());
    assert!(read().is_empty());
}
