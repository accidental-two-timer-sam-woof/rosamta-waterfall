//! Initialization (SDS §4.16, C6 S6). The first apply runs only through
//! `ApplyUseCase`, never the concrete `ApplyService`.

mod service;

use std::path::PathBuf;

use crate::apply::{ApplyReport, ApplyRequest, ApplyUseCase};
use crate::config::RawValue;
use crate::diag::{Checked, Diagnostics};
use crate::host::HostContext;
use crate::name::{FieldRef, Tag};
use crate::path::HomePath;
use crate::ports::{FileChange, FsMutate, GitClient, SyncHook, WriteLock};

pub struct InitializationService<'a> {
    fs: &'a dyn FsMutate,
    host: &'a HostContext,
    sync: &'a dyn SyncHook,
    git: &'a dyn GitClient,
    apply: &'a dyn ApplyUseCase,
}

impl<'a> InitializationService<'a> {
    pub fn new(
        fs: &'a dyn FsMutate,
        host: &'a HostContext,
        sync: &'a dyn SyncHook,
        git: &'a dyn GitClient,
        apply: &'a dyn ApplyUseCase,
    ) -> Self {
        Self {
            fs,
            host,
            sync,
            git,
            apply,
        }
    }

    pub fn initialize(
        &self,
        lock: &WriteLock,
        req: &InitializationRequest,
        diags: &mut Diagnostics,
    ) -> Checked<InitializationResult> {
        service::initialize(self, lock, req, diags)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct InitializationRequest {
    /// The remote repository, checked with `RepoUrl::parse` in step 3
    /// (IF-012).
    pub repo: Option<String>,
    /// Absolute (FR-INI-005); the executable resolves relative paths.
    pub source: Option<PathBuf>,
    /// FR-INI-006
    pub tags: Vec<Tag>,
    /// FR-INI-006; §9.2 turns the text into `RawValue`.
    pub values: Vec<(FieldRef, RawValue)>,
    /// `None` means initialize only (FR-INI-003).
    pub apply: Option<ApplyRequest>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InitializationResult {
    pub source: HomePath,
    /// The source directory was created or fetched by this run.
    pub source_created: bool,
    /// Files created or modified: the manifest and the local settings.
    pub changes: Vec<FileChange>,
    /// `None` when no first apply was requested, or when it returned `Err`
    /// (the errors are in `Diagnostics`; §9.7).
    pub apply: Option<ApplyReport>,
}
