//! Test doubles for the `rosamta-core` ports (SDS C9). Used only as a dev-dependency.

mod fault;
mod recording;

pub use fault::FaultFs;
pub use recording::RecordingFs;
