//! The clients' side of the memory: what came in since the last look. It
//! reads what `spud` shares, and what a program with macimu's `IMU()` does.

use std::io;
use std::sync::atomic::Ordering;

use crate::layout::{Layout, Ring, Sample, Snapshot};
use crate::segment::Segment;

/// Reads the samples of a [`Ring`].
#[derive(Debug)]
pub struct RingReader {
    segment: Segment,
    seen: u64,
}

impl RingReader {
    /// The most samples read at once. The writer goes round over the oldest
    /// ones; those this far behind it are safe for as long as reading takes.
    const REACH: u64 = Ring::CAPACITY as u64 / 2;

    /// Opens the ring of this name, to read what comes in from now on.
    pub fn attach(name: &str) -> io::Result<Self> {
        let mut reader = Self {
            segment: attach::<Ring>(name)?,
            seen: 0,
        };
        reader.seen = reader.total();
        Ok(reader)
    }

    /// The samples since the last call, the oldest first; after a long
    /// break, only the latest 4000.
    pub fn read(&mut self) -> Vec<Sample> {
        let total = self.total();
        // Fewer than before: the writer is at its count, see `Ring::put`.
        let new = total.saturating_sub(self.seen).min(Self::REACH);
        if new > 0 {
            self.seen = total;
        }
        (total - new..total).map(|n| self.sample(n)).collect()
    }

    fn total(&self) -> u64 {
        let half = |at| u64::from(self.segment.word(at).load(Ordering::Acquire));
        half(8) << 32 | half(4)
    }

    /// Sample number `n`. Its place follows from its number, so that the
    /// writer moving on in between does not matter.
    fn sample(&self, n: u64) -> Sample {
        let at = Ring::HEADER + (n % u64::from(Ring::CAPACITY)) as usize * Ring::ENTRY;
        Sample {
            axes: [0, 4, 8].map(|axis| i32::from_le_bytes(self.segment.read(at + axis))),
            time: f64::from_le_bytes(self.segment.read(at + 12)),
        }
    }
}

/// Reads the bytes of a [`Snapshot`].
#[derive(Debug)]
pub struct SnapshotReader<const N: usize> {
    segment: Segment,
    seen: u32,
}

impl<const N: usize> SnapshotReader<N> {
    /// Opens the snapshot of this name. What is in it already counts as new.
    pub fn attach(name: &str) -> io::Result<Self> {
        Ok(Self {
            segment: attach::<Snapshot<N>>(name)?,
            seen: 0,
        })
    }

    /// The bytes, if they were written since the last call.
    pub fn read(&mut self) -> Option<[u8; N]> {
        let updates = || self.segment.word(0).load(Ordering::Acquire);
        let count = updates();
        if count == self.seen {
            return None;
        }
        self.seen = count;
        Some(self.segment.read(Snapshot::<N>::HEADER))
    }
}

/// Opens a segment that has room for the layout.
fn attach<L: Layout>(name: &str) -> io::Result<Segment> {
    let segment = Segment::attach(name)?;
    if segment.len() < L::BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{name} has another layout"),
        ));
    }
    Ok(segment)
}
