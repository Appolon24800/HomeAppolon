//! What the engine, the interface and the Android host agree on. No I/O, no GPUI, no JNI.
//!
//! The interface talks to a [`Client`], which wraps a [`Backend`]. `engine::Engine` is the real
//! backend. The interface has its own in-memory one for the desktop preview and for tests.

mod backend;
mod dashboard;
mod error;
mod event;
mod platform;
mod request;
mod server;

pub use backend::{Backend, BoxFuture, Client, Policy, RawLoaded};
pub use dashboard::*;
pub use error::{Error, Result};
pub use event::Event;
pub use platform::*;
pub use request::{Get, Loaded, Method, Outcome, QueuedWrite, RawGet, RawWrite, Upload, Write};
pub use server::*;
