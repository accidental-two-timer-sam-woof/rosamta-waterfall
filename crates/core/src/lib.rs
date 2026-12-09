//! Platform-independent domain logic and the Layer 0 ports (SDS §2.1).
//!
//! # Compile-time guarantees
//!
//! Each example below must fail to compile with the given error code.
//!
//! A read-only service holding `&dyn FsObserve` cannot create directories:
//!
//! ```compile_fail,E0599
//! use rosamta_core::path::HomePath;
//! use rosamta_core::ports::FsObserve;
//! use rosamta_testkit::RecordingFs;
//! let fs = RecordingFs::new();
//! let obs: &dyn FsObserve = &fs;
//! let dir = HomePath::parse(".local/state/rosamta").unwrap();
//! let _ = obs.ensure_private_dir(&dir);
//! ```
//!
//! `TempJournal::report_stale` holds only `&dyn FsLockProbe`, which cannot
//! take the exclusive lock:
//!
//! ```compile_fail,E0599
//! use rosamta_core::path::HomePath;
//! use rosamta_core::ports::FsLockProbe;
//! use rosamta_testkit::RecordingFs;
//! let fs = RecordingFs::new();
//! let probe: &dyn FsLockProbe = &fs;
//! let state = HomePath::parse(".local/state/rosamta").unwrap();
//! let _ = probe.lock_exclusive(&state);
//! ```
//!
//! Holding an `FsMutate` adapter is not enough to write without a
//! `&BindProof`:
//!
//! ```compile_fail,E0061
//! use rosamta_core::path::HomePath;
//! use rosamta_core::ports::FsMutate;
//! use rosamta_testkit::RecordingFs;
//! let fs = RecordingFs::new();
//! let target = HomePath::parse(".config/app.conf").unwrap();
//! let _ = fs.append_line(&target, "bypass");
//! ```
//!
//! Other crates cannot forge a `BindProof` with a struct literal:
//!
//! ```compile_fail,E0451
//! use std::marker::PhantomData;
//! use rosamta_core::ports::BindProof;
//! let _forged = BindProof { _bound: PhantomData };
//! ```
//!
//! Other crates cannot forge a `WriteLock` with a struct literal:
//!
//! ```compile_fail,E0451
//! use std::marker::PhantomData;
//! use std::num::NonZeroU64;
//! use rosamta_core::ports::{LockGuard, WriteLock};
//! struct FakeGuard;
//! impl LockGuard for FakeGuard {}
//! let _forged = WriteLock {
//!     instance_id: NonZeroU64::new(1).unwrap(),
//!     state_dir: rosamta_core::path::HomePath::parse(".local/state/rosamta").unwrap(),
//!     _guard: Box::new(FakeGuard),
//!     _local: PhantomData,
//! };
//! ```
//!
//! Other crates cannot skip the checks in `Layout::new` with a struct
//! literal:
//!
//! ```compile_fail,E0451
//! use rosamta_core::layout::Layout;
//! use rosamta_core::path::HomePath;
//! let same = HomePath::parse(".local/state/rosamta").unwrap();
//! let _bad = Layout { source: same.clone(), config: same.clone(), state: same };
//! ```
//!
//! A `WriteLock` cannot be cloned:
//!
//! ```compile_fail,E0599
//! use rosamta_core::diag::Diagnostics;
//! use rosamta_core::path::HomePath;
//! use rosamta_core::ports::WriteLock;
//! use rosamta_testkit::RecordingFs;
//! let fs = RecordingFs::new();
//! let state_dir = HomePath::parse(".local/state/rosamta").unwrap();
//! let lock = WriteLock::acquire(&fs, &state_dir, &mut Diagnostics::new()).unwrap();
//! let _cloned = lock.clone();
//! ```
//!
//! An executed operation borrows the `WriteLock` until it is confirmed:
//! `confirm` may still undo the operation, so it cannot run after the lock
//! is dropped:
//!
//! ```compile_fail,E0505
//! use rosamta_core::diag::Diagnostics;
//! use rosamta_core::path::HomePath;
//! use rosamta_core::ports::{Content, FsObserve, FsOp, WriteLock};
//! use rosamta_testkit::MemFs;
//! let fs = MemFs::new();
//! fs.write_file(".config/app.conf", b"x");
//! let target = HomePath::parse(".config/app.conf").unwrap();
//! let seen = fs.inspect(&target, Content::Discard).unwrap().observation;
//! let state_dir = HomePath::parse(".local/state/rosamta").unwrap();
//! let lock = WriteLock::acquire(&fs, &state_dir, &mut Diagnostics::new()).unwrap();
//! let bound = lock.bind(&fs).unwrap();
//! let op = FsOp::SetMode { expect: &seen, mode: 0o600 };
//! let executed = bound.prepare(op).unwrap().execute().unwrap();
//! drop(lock);
//! let _ = executed.confirm();
//! ```
#![deny(clippy::expect_used, clippy::unwrap_used)]

// Layer 0
pub mod diag;
pub mod host;
pub mod layout;
pub mod name;
pub mod path;
pub mod ports;

// Layer 1
pub mod config;
pub mod docedit;
pub mod resolve;
pub mod state;
pub mod template;

// Layer 2
pub mod exec;
pub mod journal;
pub mod plan;
pub mod preflight;
pub mod recovery;

// Layer 3
pub mod apply;
pub mod init;
pub mod manage;
pub mod query;
