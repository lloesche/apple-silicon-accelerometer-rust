//! How samples lie in shared memory, byte for byte as macimu has them.
//! Every number is little-endian.
//!
//! The writers here keep their own place and never read it back: a client
//! can write to the memory too, and must not be able to lead `spud`, which
//! may run as root, out of it.

use std::sync::atomic::Ordering;

use crate::segment::Segment;

/// A layout over a segment, with one writer.
pub trait Layout {
    /// The bytes it takes.
    const BYTES: usize;
    /// A word in it that clients do not use
    /// (see [`Segment::has_its_name`]).
    const SPARE: usize;
    /// What is written to it.
    type Value;

    /// Starts writing to a new segment.
    fn over(segment: Segment) -> Self;
    /// The segment written to.
    fn segment(&self) -> &Segment;
    /// Writes a value, then lets clients know of it: one that sees the new
    /// count sees the value.
    fn put(&mut self, value: &Self::Value);
}

/// A motion sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// x, y and z as the sensor gives them (65536 is 1 g, or 1 degree a
    /// second).
    pub axes: [i32; 3],
    /// When it was measured, in seconds.
    pub time: f64,
}

/// The last 8000 motion samples.
///
/// | Bytes | |
/// |---|---|
/// | 0..4 | where the next sample goes, `u32` |
/// | 4..12 | samples written so far, `u64` |
/// | 12..16 | restarts, `u32`, always 0 |
/// | 16.. | the samples, 20 bytes each: x, y, z as `i32`, the time as `f64` |
#[derive(Debug)]
pub struct Ring {
    segment: Segment,
    next: u32,
    total: u64,
}

impl Ring {
    pub(crate) const HEADER: usize = 16;
    pub(crate) const ENTRY: usize = 20;
    pub(crate) const CAPACITY: u32 = 8000;
}

impl Layout for Ring {
    const BYTES: usize = Self::HEADER + Self::CAPACITY as usize * Self::ENTRY;
    const SPARE: usize = 12;
    type Value = Sample;

    fn over(segment: Segment) -> Self {
        Self {
            segment,
            next: 0,
            total: 0,
        }
    }

    fn segment(&self) -> &Segment {
        &self.segment
    }

    fn put(&mut self, sample: &Sample) {
        let at = Self::HEADER + self.next as usize * Self::ENTRY;
        for (i, axis) in sample.axes.iter().enumerate() {
            self.segment.write(at + 4 * i, &axis.to_le_bytes());
        }
        self.segment.write(at + 12, &sample.time.to_le_bytes());

        self.next = (self.next + 1) % Self::CAPACITY;
        self.total += 1;
        self.segment.word(0).store(self.next, Ordering::Release);
        // The total is not aligned to its 8 bytes, so it goes in halves.
        // The high one changes once in 497 days at 100 samples a second;
        // written last, a client in between sees a total from the past,
        // which it takes as nothing new.
        self.segment
            .word(4)
            .store(self.total as u32, Ordering::Release);
        self.segment
            .word(8)
            .store((self.total >> 32) as u32, Ordering::Release);
    }
}

/// The latest `N` bytes only.
///
/// | Bytes | |
/// |---|---|
/// | 0..4 | updates so far, `u32` |
/// | 4..8 | unused |
/// | 8.. | the bytes |
#[derive(Debug)]
pub struct Snapshot<const N: usize> {
    segment: Segment,
    updates: u32,
}

impl<const N: usize> Snapshot<N> {
    pub(crate) const HEADER: usize = 8;
}

impl<const N: usize> Layout for Snapshot<N> {
    const BYTES: usize = Self::HEADER + N;
    const SPARE: usize = 4;
    type Value = [u8; N];

    fn over(segment: Segment) -> Self {
        Self {
            segment,
            updates: 0,
        }
    }

    fn segment(&self) -> &Segment {
        &self.segment
    }

    fn put(&mut self, bytes: &[u8; N]) {
        self.segment.write(Self::HEADER, bytes);
        self.updates = self.updates.wrapping_add(1);
        self.segment.word(0).store(self.updates, Ordering::Release);
    }
}
