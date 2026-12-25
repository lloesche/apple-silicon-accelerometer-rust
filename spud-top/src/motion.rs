//! How the Mac leans, moves and is bumped.
//!
//! The accelerometer feels gravity and movement together. What stays the
//! same over about half a second is taken for gravity, and says how the Mac
//! leans; the rest is movement.

use std::f64::consts::TAU;
use std::time::SystemTime;

use spud::layout::Sample;

use crate::history::History;

/// Raw units to 1 g, or to 1 degree a second.
const UNIT: f64 = 65536.0;

/// How long a change takes to count as gravity, in seconds.
const SETTLING: f64 = 0.5;

/// The same for the turning speed, only to keep its numbers readable.
const CALMING: f64 = 0.15;

/// After a longer break than this, in seconds, everything starts anew.
const BREAK: f64 = 1.0;

/// The samples the usual strength is taken from: 3 seconds.
const USUAL: usize = 300;

/// The samples the frequencies are taken from: 1 second.
const WINDOW: usize = 100;

/// A bump is this many times stronger than usual,
const STANDS_OUT: f64 = 5.0;

/// but at least this strong, in g.
const FAINTEST: f64 = 0.005;

/// A bump ends after this long without, in seconds.
const QUIET: f64 = 0.25;

/// Movement at one time, in g on each axis, gravity taken off.
#[derive(Clone, Copy, Debug)]
pub struct Movement {
    /// On the samples' clock.
    pub time: f64,
    /// Along x, y and z.
    pub axes: [f64; 3],
}

impl Movement {
    /// Its strength in g, whatever its direction.
    pub fn strength(&self) -> f64 {
        length(self.axes)
    }
}

/// How the Mac leans, in degrees; all 0 when it lies flat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lean {
    /// Of its x axis from level.
    pub x: f64,
    /// Of its y axis from level.
    pub y: f64,
    /// Altogether.
    pub total: f64,
}

/// Something that shook the Mac.
#[derive(Clone, Copy, Debug)]
pub struct Bump {
    /// When it began.
    pub at: SystemTime,
    /// How strong it got, in g.
    pub peak: f64,
    /// For how long, in seconds.
    pub lasted: f64,
}

/// A bump that may not be over.
#[derive(Clone, Copy, Debug)]
struct Shaking {
    bump: Bump,
    began: f64,
    last_felt: f64,
    /// Stronger than this keeps it going.
    enough: f64,
}

/// All that is known from the motion sensors.
#[derive(Debug, Default)]
pub struct Motion {
    gravity: Option<[f64; 3]>,
    turning: Option<([f64; 3], f64)>,
    /// The movement of the last 10 seconds.
    pub recent: History<Movement, 1000>,
    /// The last bumps that are over.
    pub bumps: History<Bump, 100>,
    shaking: Option<Shaking>,
}

impl Motion {
    /// Takes the next turning speed.
    pub fn turn(&mut self, sample: &Sample) {
        let speed = sample.axes.map(|raw| f64::from(raw) / UNIT);
        let smooth = match self.turning {
            Some((before, time)) if follows(time, sample.time) => {
                approach(before, speed, (sample.time - time) / CALMING)
            }
            _ => speed,
        };
        self.turning = Some((smooth, sample.time));
    }

    /// Takes the next acceleration, measured when the clock on the wall
    /// showed `at`.
    pub fn accelerate(&mut self, sample: &Sample, at: SystemTime) {
        let felt = sample.axes.map(|raw| f64::from(raw) / UNIT);
        let before = self.recent.newest_first().next().map(|m| m.time);
        let gravity = match (self.gravity, before) {
            (Some(gravity), Some(before)) if follows(before, sample.time) => {
                approach(gravity, felt, (sample.time - before) / SETTLING)
            }
            _ => {
                self.recent.clear();
                self.shaking = None;
                felt
            }
        };
        self.gravity = Some(gravity);
        let movement = Movement {
            time: sample.time,
            axes: std::array::from_fn(|i| felt[i] - gravity[i]),
        };
        self.watch(&movement, at);
        self.recent.push(movement);
    }

    /// Notices bumps.
    fn watch(&mut self, movement: &Movement, at: SystemTime) {
        let (time, strength) = (movement.time, movement.strength());
        if let Some(shaking) = &mut self.shaking {
            if strength > shaking.enough {
                shaking.last_felt = time;
                shaking.bump.peak = shaking.bump.peak.max(strength);
                shaking.bump.lasted = time - shaking.began;
            } else if time - shaking.last_felt > QUIET {
                self.bumps.push(shaking.bump);
                self.shaking = None;
            }
            return;
        }
        let Some(usual) = self.usual() else {
            return;
        };
        let threshold = (usual * STANDS_OUT).max(FAINTEST);
        if strength > threshold {
            self.shaking = Some(Shaking {
                bump: Bump {
                    at,
                    peak: strength,
                    lasted: 0.0,
                },
                began: time,
                last_felt: time,
                enough: threshold / 2.0,
            });
        }
    }

    /// The strength that half of the last seconds' movement stays under. A
    /// short bump does not change it. Nothing in the first second.
    fn usual(&self) -> Option<f64> {
        let mut strengths: Vec<f64> = self
            .recent
            .newest_first()
            .take(USUAL)
            .map(Movement::strength)
            .collect();
        if strengths.len() < WINDOW {
            return None;
        }
        let middle = strengths.len() / 2;
        Some(*strengths.select_nth_unstable_by(middle, f64::total_cmp).1)
    }

    /// The bump that is going on.
    pub fn bump_now(&self) -> Option<Bump> {
        self.shaking.map(|shaking| shaking.bump)
    }

    /// How the Mac leans.
    pub fn lean(&self) -> Option<Lean> {
        let gravity = self.gravity?;
        let whole = length(gravity);
        if whole == 0.0 {
            return None;
        }
        let [x, y, z] = gravity.map(|axis| (axis / whole).clamp(-1.0, 1.0));
        Some(Lean {
            x: x.asin().to_degrees(),
            y: y.asin().to_degrees(),
            // Flat on the table, gravity is all on z, and negative.
            total: (-z).acos().to_degrees(),
        })
    }

    /// The turning speed about each axis, in degrees a second.
    pub fn turning(&self) -> Option<[f64; 3]> {
        self.turning.map(|(speed, _)| speed)
    }

    /// Samples a second, over the last second or so.
    pub fn rate(&self) -> Option<f64> {
        let times = || self.recent.newest_first().take(WINDOW).map(|m| m.time);
        let (newest, oldest) = (times().next()?, times().last()?);
        let steps = times().count() - 1;
        (steps > 0 && newest > oldest).then(|| steps as f64 / (newest - oldest))
    }

    /// How much of the last second's movement is at 1, 2, 3... swings a
    /// second, in g, up to the most that the rate can tell. Nothing before
    /// there is a second's worth.
    pub fn frequencies(&self) -> Option<Vec<f64>> {
        let rate = self.rate()?;
        if self.recent.len() < WINDOW {
            return None;
        }
        let window: Vec<[f64; 3]> = self
            .recent
            .newest_first()
            .take(WINDOW)
            .enumerate()
            .map(|(i, movement)| {
                // Fades in and out, or the cut edges would look like
                // movement (a Hann window; its values add up to half).
                let share = 0.5 - 0.5 * (TAU * (i as f64 + 0.5) / WINDOW as f64).cos();
                movement.axes.map(|axis| axis * share * 4.0 / WINDOW as f64)
            })
            .collect();
        let strength = |hertz: usize| {
            let (mut cosines, mut sines) = ([0.0; 3], [0.0; 3]);
            for (i, axes) in window.iter().enumerate() {
                let (sine, cosine) = (TAU * hertz as f64 * i as f64 / rate).sin_cos();
                for axis in 0..3 {
                    cosines[axis] += axes[axis] * cosine;
                    sines[axis] += axes[axis] * sine;
                }
            }
            length(cosines).hypot(length(sines))
        };
        Some((1..(rate / 2.0) as usize).map(strength).collect())
    }
}

/// Whether a sample comes right after another.
fn follows(before: f64, time: f64) -> bool {
    (0.0..BREAK).contains(&(time - before))
}

/// Goes from one value towards another, by how much time has passed.
fn approach(from: [f64; 3], to: [f64; 3], passed: f64) -> [f64; 3] {
    let share = 1.0 - (-passed).exp();
    std::array::from_fn(|i| from[i] + (to[i] - from[i]) * share)
}

fn length([x, y, z]: [f64; 3]) -> f64 {
    x.hypot(y).hypot(z)
}
