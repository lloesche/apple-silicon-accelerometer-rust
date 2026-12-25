//! The parts of `spud-top`, which shows what `spud` shares:
//!
//! - [`feed`]: the samples, from `spud`'s shared memory.
//! - [`motion`]: how the Mac leans, moves and is bumped.
//! - [`light`]: how light it is.
//! - [`view`]: the screen.
#![warn(missing_docs)]

pub mod clock;
pub mod feed;
pub mod history;
pub mod light;
pub mod motion;
pub mod view;
