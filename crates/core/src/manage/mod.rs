//! Adding, modifying, and forgetting outputs (SDS §4.8, §5.13). Never
//! touches a target file.

mod io;
mod names;
mod service;

use std::path::PathBuf;

use crate::config::{Ownership, SourceSpec};
use crate::diag::{Checked, Diagnostics};
use crate::host::{HostContext, Platform};
use crate::layout::Layout;
use crate::name::{OutputName, Permissions};
use crate::path::RawPath;
use crate::ports::{FileChange, FsMutate, SyncHook, WriteLock};
use crate::state::StateStore;

pub struct ManifestService<'a> {
    fs: &'a dyn FsMutate,
    host: &'a HostContext,
    layout: &'a Layout,
    state: &'a StateStore<'a>,
    sync: &'a dyn SyncHook,
}

impl<'a> ManifestService<'a> {
    pub fn new(
        fs: &'a dyn FsMutate,
        host: &'a HostContext,
        layout: &'a Layout,
        state: &'a StateStore<'a>,
        sync: &'a dyn SyncHook,
    ) -> Self {
        Self {
            fs,
            host,
            layout,
            state,
            sync,
        }
    }

    /// FR-MAN-023
    pub fn add(
        &self,
        lock: &WriteLock,
        req: AddRequest,
        diags: &mut Diagnostics,
    ) -> Checked<OperationResult> {
        service::add(self, lock, req, diags)
    }

    /// FR-MAN-024
    pub fn update(
        &self,
        lock: &WriteLock,
        name: &OutputName,
        patch: OutputPropertyPatch,
        diags: &mut Diagnostics,
    ) -> Checked<OperationResult> {
        service::update(self, lock, name, patch, diags)
    }

    /// FR-MAN-025
    pub fn forget(
        &self,
        lock: &WriteLock,
        name: &OutputName,
        diags: &mut Diagnostics,
    ) -> Checked<OperationResult> {
        service::forget(self, lock, name, diags)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddRequest {
    /// Absolute; the executable resolves relative paths.
    pub target: PathBuf,
    /// Derived from the file name when `None`.
    pub name: Option<OutputName>,
}

/// `Reset` removes the key from a user output and returns a built-in output
/// to its built-in value.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PatchValue<T> {
    #[default]
    Keep,
    Set(T),
    Reset,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct OutputPropertyPatch {
    pub source: PatchValue<SourceSpec>,
    /// `None` means all three platforms.
    pub target: Vec<(Option<Platform>, PatchValue<RawPath>)>,
    pub ownership: PatchValue<Ownership>,
    pub permissions: PatchValue<Permissions>,
    pub takeover: PatchValue<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationResult {
    pub output: OutputName,
    /// Files created or modified, such as the source copy, the manifest,
    /// and the state file.
    pub changes: Vec<FileChange>,
    /// The given values matched and nothing was written.
    pub unchanged: bool,
}
