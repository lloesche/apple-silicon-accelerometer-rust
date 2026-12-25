//! The last so many of something.

use std::collections::VecDeque;

/// Keeps the last `CAPACITY` values pushed.
#[derive(Clone, Debug)]
pub struct History<T, const CAPACITY: usize>(VecDeque<T>);

impl<T, const CAPACITY: usize> Default for History<T, CAPACITY> {
    fn default() -> Self {
        Self(VecDeque::with_capacity(CAPACITY))
    }
}

impl<T, const CAPACITY: usize> History<T, CAPACITY> {
    /// Adds a value; the oldest goes if there is no room.
    pub fn push(&mut self, value: T) {
        if self.0.len() == CAPACITY {
            self.0.pop_front();
        }
        self.0.push_back(value);
    }

    /// Forgets everything.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// How many values are in it.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether nothing is in it.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The values, the newest first.
    pub fn newest_first(&self) -> impl Iterator<Item = &T> {
        self.0.iter().rev()
    }
}
