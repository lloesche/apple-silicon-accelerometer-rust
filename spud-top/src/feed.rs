//! The samples, from `spud`'s shared memory, across its restarts.

use std::io::{self, ErrorKind};
use std::time::{Duration, Instant};

use spud::board::segment_name;
use spud::layout::Sample;
use spud::reader::{RingReader, SnapshotReader};
use spud::sensor::{Sensor, LIGHT_REPORT};

/// So long without a sample, and the memory is looked for again; then as
/// often.
const PATIENCE: Duration = Duration::from_secs(1);

/// What came in since the last look.
#[derive(Debug, Default)]
pub struct News {
    /// Acceleration.
    pub accelerometer: Vec<Sample>,
    /// Turning speed.
    pub gyroscope: Vec<Sample>,
    /// The light sensor's latest report, if there is a new one.
    pub light: Option<[u8; LIGHT_REPORT]>,
    /// The lid's angle in degrees, if there is a new one.
    pub lid: Option<f32>,
}

/// How it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// Samples come in.
    Live,
    /// The memory is there, but nothing comes in.
    Silent,
    /// There is no memory: `spud` does not run.
    Absent,
    /// The memory cannot be read, for this reason.
    Refused(String),
}

/// Reads the segments of one board, and finds them again when they were
/// replaced.
#[derive(Debug)]
pub struct Feed {
    board: String,
    link: Option<Link>,
    state: State,
    heard: Option<Instant>,
    looked: Option<Instant>,
    /// Samples came in once, and then no more.
    lost: bool,
    reconnects: u32,
}

impl Feed {
    /// Of the board of this name; it need not be there yet.
    pub fn new(board: &str) -> Self {
        Self {
            board: board.to_owned(),
            link: None,
            state: State::Absent,
            heard: None,
            looked: None,
            lost: false,
            reconnects: 0,
        }
    }

    /// How it goes, as of the last [`Self::poll`].
    pub fn state(&self) -> &State {
        &self.state
    }

    /// How many times samples came in again after they had stopped.
    pub fn reconnects(&self) -> u32 {
        self.reconnects
    }

    /// What came in since the last call. Never waits.
    pub fn poll(&mut self) -> News {
        let passed = |since: Option<Instant>| since.is_none_or(|then| then.elapsed() >= PATIENCE);
        let look = passed(self.looked);
        if look {
            self.looked = Some(Instant::now());
        }
        if look && passed(self.heard) {
            self.lost = self.heard.is_some();
            self.state = match Link::attach(&self.board) {
                Ok(link) => {
                    self.link = Some(link);
                    State::Silent
                }
                Err(error) => match error.kind() {
                    ErrorKind::NotFound => State::Absent,
                    ErrorKind::PermissionDenied => {
                        State::Refused("spud runs as another user; try sudo".to_owned())
                    }
                    _ => State::Refused(error.to_string()),
                },
            };
        }
        let Some(link) = &mut self.link else {
            return News::default();
        };
        if look {
            link.complete(&self.board);
        }
        let news = link.read();
        if !news.accelerometer.is_empty() {
            self.heard = Some(Instant::now());
            self.state = State::Live;
            self.reconnects += u32::from(std::mem::take(&mut self.lost));
        }
        news
    }
}

/// The open segments. Only the accelerometer's has to be there: macimu's
/// `IMU()` leaves out what it is not asked for.
#[derive(Debug)]
struct Link {
    accelerometer: RingReader,
    gyroscope: Option<RingReader>,
    light: Option<SnapshotReader<LIGHT_REPORT>>,
    lid: Option<SnapshotReader<4>>,
}

impl Link {
    fn attach(board: &str) -> io::Result<Self> {
        Ok(Self {
            accelerometer: RingReader::attach(&segment_name(board, Sensor::Accelerometer))?,
            gyroscope: None,
            light: None,
            lid: None,
        })
    }

    /// Opens what was not there before.
    fn complete(&mut self, board: &str) {
        let name = |sensor| segment_name(board, sensor);
        if self.gyroscope.is_none() {
            self.gyroscope = RingReader::attach(&name(Sensor::Gyroscope)).ok();
        }
        if self.light.is_none() {
            self.light = SnapshotReader::attach(&name(Sensor::Light)).ok();
        }
        if self.lid.is_none() {
            self.lid = SnapshotReader::attach(&name(Sensor::Lid)).ok();
        }
    }

    fn read(&mut self) -> News {
        News {
            accelerometer: self.accelerometer.read(),
            gyroscope: self
                .gyroscope
                .as_mut()
                .map_or_else(Vec::new, RingReader::read),
            light: self.light.as_mut().and_then(SnapshotReader::read),
            lid: self
                .lid
                .as_mut()
                .and_then(SnapshotReader::read)
                .map(f32::from_le_bytes),
        }
    }
}
