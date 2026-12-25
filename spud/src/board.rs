//! The board the sensors' reports are pinned to, for every client to read.

use std::collections::VecDeque;
use std::io;
use std::num::NonZeroU32;

use crate::layout::{Layout, Ring, Sample, Snapshot};
use crate::segment::Segment;
use crate::sensor::{self, Report, Sensor, LIGHT_REPORT};

/// The name macimu's clients look for; the other sensors' names start with
/// it.
pub const NAME: &str = "vib_detect_shm";

/// The name of a sensor's segment on the board called `board`.
pub fn segment_name(board: &str, sensor: Sensor) -> String {
    let suffix = match sensor {
        Sensor::Accelerometer => "",
        Sensor::Gyroscope => "_gyro",
        Sensor::Light => "_als",
        Sensor::Lid => "_lid",
    };
    format!("{board}{suffix}")
}

/// Of how many motion reports one is kept, unless told otherwise: about
/// 100 samples a second.
pub const DECIMATION: NonZeroU32 = NonZeroU32::new(8).unwrap();

/// Segments kept up to date after their name was taken away, for the
/// clients still reading them.
const KEPT: usize = 8;

/// The shared memory of all four sensors. Dropped, it takes its names with
/// it.
#[derive(Debug)]
pub struct Board {
    accelerometer: Publication<Ring>,
    gyroscope: Publication<Ring>,
    light: Publication<Snapshot<LIGHT_REPORT>>,
    lid: Publication<Snapshot<4>>,
    accelerometer_pace: Decimator,
    gyroscope_pace: Decimator,
}

impl Board {
    /// Puts up the four segments under `name` ([`NAME`] for macimu's
    /// clients), in place of any that are there. One motion report in
    /// `decimation` is kept.
    pub fn publish(name: &str, decimation: NonZeroU32) -> io::Result<Self> {
        Ok(Self {
            accelerometer: Publication::new(segment_name(name, Sensor::Accelerometer))?,
            gyroscope: Publication::new(segment_name(name, Sensor::Gyroscope))?,
            light: Publication::new(segment_name(name, Sensor::Light))?,
            lid: Publication::new(segment_name(name, Sensor::Lid))?,
            accelerometer_pace: Decimator::new(decimation),
            gyroscope_pace: Decimator::new(decimation),
        })
    }

    /// Shares a report. Those that are not a measurement are left out.
    pub fn post(&mut self, report: &Report) {
        let (bytes, time) = (report.bytes.as_slice(), report.time);
        match report.sensor {
            Sensor::Accelerometer => {
                if let Some(axes) =
                    sensor::motion(bytes).filter(|_| self.accelerometer_pace.keeps())
                {
                    self.accelerometer.put(&Sample { axes, time });
                }
            }
            Sensor::Gyroscope => {
                if let Some(axes) = sensor::motion(bytes).filter(|_| self.gyroscope_pace.keeps()) {
                    self.gyroscope.put(&Sample { axes, time });
                }
            }
            Sensor::Light => {
                if let Ok(whole) = bytes.try_into() {
                    self.light.put(whole);
                }
            }
            Sensor::Lid => {
                if let Some(angle) = sensor::lid_angle(bytes) {
                    self.lid.put(&angle.to_le_bytes());
                }
            }
        }
    }

    /// Puts segments whose name is gone up again; to be called about once
    /// a second. A Python client takes the names it used away as it exits.
    /// A name that another program has made its own is left to it. Returns
    /// the names put up.
    pub fn mend(&mut self) -> io::Result<Vec<&str>> {
        let mended = [
            self.accelerometer.mend()?,
            self.gyroscope.mend()?,
            self.light.mend()?,
            self.lid.mend()?,
        ];
        Ok(mended.into_iter().flatten().collect())
    }
}

/// Keeps one report in every so many.
#[derive(Debug)]
struct Decimator {
    every: NonZeroU32,
    seen: u32,
}

impl Decimator {
    fn new(every: NonZeroU32) -> Self {
        Self { every, seen: 0 }
    }

    fn keeps(&mut self) -> bool {
        self.seen = (self.seen + 1) % self.every;
        self.seen == 0
    }
}

/// A layout under a name.
#[derive(Debug)]
struct Publication<L: Layout> {
    name: String,
    /// The one put up last, then those before it whose name was taken away.
    copies: VecDeque<L>,
    /// The name was gone at the last look.
    missing: bool,
}

impl<L: Layout> Publication<L> {
    fn new(name: String) -> io::Result<Self> {
        Segment::unlink(&name)?;
        let first = L::over(Segment::create(&name, L::BYTES)?);
        Ok(Self {
            name,
            copies: VecDeque::from([first]),
            missing: false,
        })
    }

    fn put(&mut self, value: &L::Value) {
        for copy in &mut self.copies {
            copy.put(value);
        }
    }

    /// Puts a new copy up when the name was gone twice in a row: gone once,
    /// it may be another program about to make its own.
    fn mend(&mut self) -> io::Result<Option<&str>> {
        let missing = !Segment::exists(&self.name)?;
        let was_missing = std::mem::replace(&mut self.missing, missing);
        if !(missing && was_missing) {
            return Ok(None);
        }
        let segment = match Segment::create(&self.name, L::BYTES) {
            // Another program was quicker.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(None),
            made => made?,
        };
        self.copies.push_front(L::over(segment));
        self.copies.truncate(KEPT);
        self.missing = false;
        Ok(Some(&self.name))
    }
}

impl<L: Layout> Drop for Publication<L> {
    fn drop(&mut self) {
        let ours = self
            .copies
            .front()
            .is_some_and(|c| c.segment().has_its_name(L::SPARE));
        if ours {
            // Nothing to be done about a failure on the way out.
            let _ = Segment::unlink(&self.name);
        }
    }
}
