//! The motion, light and lid sensors of an Apple Silicon Mac, shared with
//! other programs through memory.
//!
//! The memory is laid out as macimu, a Python package, lays it out, so
//! its reading functions work on it unchanged:
//!
//! - [`sensor`]: the sensors, and what their reports say.
//! - [`iokit`]: the reports themselves, from macOS.
//! - [`segment`]: named shared memory.
//! - [`layout`]: how samples lie in it.
//! - [`reader`]: what clients read it with.
//! - [`board`]: all of it together, where reports go in and clients read.
#![warn(missing_docs)]

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
compile_error!("spud reads sensors that only Apple Silicon Macs have");

pub mod board;
pub mod check;
pub mod iokit;
pub mod layout;
pub mod reader;
pub mod segment;
pub mod sensor;
