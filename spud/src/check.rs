//! Whether the sensors can be read, and whether that takes root. The
//! installer asks this before it installs anything.

use std::fmt;
use std::time::{Duration, Instant};

use crate::iokit::Sensors;
use crate::sensor::Sensor;

/// How long the motion sensors may stay silent before it is worth a word.
/// They are never still; the others may have nothing new.
pub const SILENCE: Duration = Duration::from_secs(5);

/// What a check found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The sensors can be read.
    Works,
    /// This user does not get everything; root may.
    NeedsRoot,
    /// There is nothing to read, not even for root.
    NoSensors,
}

impl fmt::Display for Verdict {
    /// The installer's scripts compare these words.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Works => "works",
            Self::NeedsRoot => "needs root",
            Self::NoSensors => "no sensors",
        })
    }
}

/// Opens the sensors and waits until the motion sensors have sent something.
/// `tell` gets a line on each sensor.
pub fn check(root: bool, mut tell: impl FnMut(String)) -> Verdict {
    let (sensors, outcomes) = Sensors::open();
    let mut silent: Vec<Sensor> = outcomes
        .iter()
        .filter(|(sensor, opened)| opened.is_ok() && sensor.is_motion())
        .map(|(sensor, _)| *sensor)
        .collect();
    let started = Instant::now();
    while !silent.is_empty() && started.elapsed() < SILENCE {
        if let Some(report) = sensors.next(Duration::from_millis(100)) {
            silent.retain(|sensor| *sensor != report.sensor);
        }
    }
    let readable: Vec<bool> = outcomes
        .iter()
        .map(|(sensor, opened)| {
            let silent = silent.contains(sensor);
            tell(match opened {
                Err(refusal) => format!("{sensor}: {refusal}"),
                Ok(()) if silent => format!("{sensor}: opened, but sends nothing"),
                Ok(()) => format!("{sensor}: ok"),
            });
            opened.is_ok() && !silent
        })
        .collect();
    judge(&readable, root)
}

/// `readable` says of each sensor there is whether it can be read.
fn judge(readable: &[bool], root: bool) -> Verdict {
    if readable.is_empty() {
        return Verdict::NoSensors;
    }
    // Nobody gets more than root does, so root makes do with what there is.
    match (root, readable.contains(&true), readable.contains(&false)) {
        (true, true, _) | (false, _, false) => Verdict::Works,
        (true, false, _) => Verdict::NoSensors,
        (false, _, true) => Verdict::NeedsRoot,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_is_asked_for_only_when_it_may_help() {
        assert_eq!(judge(&[], false), Verdict::NoSensors);
        assert_eq!(judge(&[], true), Verdict::NoSensors);
        assert_eq!(judge(&[true, true], false), Verdict::Works);
        assert_eq!(judge(&[true, false], false), Verdict::NeedsRoot);
        assert_eq!(judge(&[false, false], false), Verdict::NeedsRoot);
        assert_eq!(judge(&[true, false], true), Verdict::Works);
        assert_eq!(judge(&[false, false], true), Verdict::NoSensors);
    }
}
