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
//!
//! Apps in the App Sandbox and web pages cannot open that memory. They connect
//! to `spud` instead:
//!
//! - [`client`]: what they do that with.
//! - [`server`]: who answers them.
//! - [`wire`]: what the two say.
//!
//! These build for every platform, so that an app for more than Apple
//! Silicon Macs can use them; elsewhere there is just never a `spud`.
#![warn(missing_docs)]

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod board;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod check;
pub mod client;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod iokit;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod layout;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod reader;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod segment;
pub mod sensor;
pub mod server;
pub mod wire;
