//! Test doubles for the `rosamta-core` ports (SDS C9). Used only as a dev-dependency.

pub mod conformance;
mod fault;
mod mem;
mod recording;
mod sync;

pub use fault::FaultFs;
pub use mem::MemFs;
pub use recording::RecordingFs;
pub use sync::{Reached, SyncScript};
