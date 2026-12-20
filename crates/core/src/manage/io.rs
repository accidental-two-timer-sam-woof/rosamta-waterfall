//! Filesystem and manifest I/O helpers for `ManifestService` (SDS §4.8, §6.3).

use crate::config::{Manifest, parse_manifest};
use crate::diag::{
    Checked, Diagnostic, Diagnostics, Origin, Reported, SourceLocation, Subject, codes,
};
use crate::docedit::TomlEditor;
use crate::journal::TempJournal;
use crate::layout::Layout;
use crate::path::{HomePath, SourceRelPath};
use crate::ports::{
    BoundFs, Content, EntryKind, EntryState, FsError, FsErrorKind, FsOp, NewMode, Observation,
    OpKind, Source, StaleWhat, SyncHook, SyncPoint,
};

/// Maximum size of `manifest.toml` (4 MiB, SDS §4.10).
const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;

/// Maximum size of a target file read by `add` (64 MiB).
pub(super) const MAX_TARGET_BYTES: u64 = 64 << 20;

/// The loaded manifest, its `TomlEditor`, raw text, and bound observation.
pub(super) struct LoadedManifest {
    pub(super) path: HomePath,
    pub(super) origin: Origin,
    pub(super) text: String,
    pub(super) observation: Observation,
    pub(super) manifest: Manifest,
    pub(super) editor: TomlEditor,
}

/// `Origin::Source("manifest.toml")`.
pub(super) fn manifest_origin() -> Origin {
    match SourceRelPath::parse("manifest.toml") {
        Ok(rel) => Origin::Source(rel),
        Err(_) => unreachable!("manifest.toml is a valid source relative path"),
    }
}

/// Loads `manifest.toml`, requiring it to parse cleanly with both
/// `parse_manifest` and `TomlEditor::parse` (§4.8 common precondition).
///
/// Errors in other config files (`modules/`, `profile.toml`) do not affect
/// management commands, so only `manifest.toml` is read.
pub(super) fn load_manifest(
    bound: &BoundFs<'_>,
    layout: &Layout,
    diags: &mut Diagnostics,
) -> Checked<LoadedManifest> {
    let path = layout.manifest();
    let origin = manifest_origin();

    let (bytes, observation) = match bound.observe().read_file(&path, MAX_MANIFEST_BYTES) {
        Ok(res) => res,
        Err(err) => {
            return Err(diags.error(
                Diagnostic::new(
                    codes::MANAGE_MANIFEST_INVALID,
                    format!("cannot read manifest.toml: {err}"),
                )
                .with_primary(SourceLocation::new(origin))
                .with_subject(Subject::Path(path)),
            ));
        }
    };

    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(_) => {
            return Err(diags.error(
                Diagnostic::new(
                    codes::MANAGE_MANIFEST_INVALID,
                    "manifest.toml is not valid UTF-8",
                )
                .with_primary(SourceLocation::new(origin))
                .with_subject(Subject::Path(path))
                .with_hint("save manifest.toml encoded as UTF-8"),
            ));
        }
    };

    let manifest = match parse_manifest(&text, &origin, diags) {
        Ok(manifest) => manifest,
        Err(_) => {
            return Err(diags.error(
                Diagnostic::new(
                    codes::MANAGE_MANIFEST_INVALID,
                    "manifest.toml has errors and cannot be modified",
                )
                .with_primary(SourceLocation::new(origin))
                .with_subject(Subject::Path(path))
                .with_hint("fix the errors in manifest.toml before running management commands"),
            ));
        }
    };

    // TomlEditor::parse rejects mixed line endings with `config.mixed-line-endings`
    // (§4.7, §4.8 error table).
    let editor = TomlEditor::parse(&text, &origin, diags)?;

    Ok(LoadedManifest {
        path,
        origin,
        text,
        observation,
        manifest,
        editor,
    })
}

/// Validates edited manifest text with `parse_manifest` before writing (§4.8).
pub(super) fn verify_manifest_text(
    text: &str,
    origin: &Origin,
    diags: &mut Diagnostics,
) -> Checked<Manifest> {
    let mut check_diags = Diagnostics::new();
    match parse_manifest(text, origin, &mut check_diags) {
        Ok(manifest) => Ok(manifest),
        Err(_) => {
            for diag in check_diags.iter() {
                diags.error(diag.clone());
            }
            Err(diags.error(
                Diagnostic::new(
                    codes::MANAGE_MANIFEST_INVALID,
                    "edited manifest.toml failed validation; nothing was written",
                )
                .with_primary(SourceLocation::new(origin.clone())),
            ))
        }
    }
}

/// Replaces `manifest.toml`, checking that the replaced file is still the
/// version loaded at the start of the command (§4.8, §6.3).
pub(super) fn replace_manifest(
    bound: &BoundFs<'_>,
    sync: &dyn SyncHook,
    journal: &mut TempJournal<'_>,
    loaded: &LoadedManifest,
    new_text: &str,
) -> Result<Observation, FsError> {
    let temp = journal.stage(&loaded.path)?;
    let prepared = bound.prepare(FsOp::ReplaceFile {
        expect: &loaded.observation,
        content: Source::Bytes(new_text.as_bytes()),
        mode: NewMode::KeepExisting,
        temp: &temp,
    })?;
    sync.reach(
        SyncPoint::BeforeOperation,
        OpKind::ManifestWrite,
        Some(&loaded.path),
    );
    let executed = prepared.execute()?;
    sync.reach(
        SyncPoint::AfterOperation,
        OpKind::ManifestWrite,
        Some(&loaded.path),
    );
    let outcome = executed.confirm()?;
    Ok(outcome.result)
}

/// Ensures every directory from `source_dir` down to `dir` exists, creating
/// missing directories with bound `CreateDir` operations (§6.3).
pub(super) fn ensure_dirs_under_source(
    bound: &BoundFs<'_>,
    sync: &dyn SyncHook,
    source_dir: &HomePath,
    dir: &HomePath,
) -> Result<(), FsError> {
    let source_depth = source_dir.depth();
    for ancestor in dir.ancestors_and_self() {
        if ancestor.depth() <= source_depth {
            continue;
        }
        let inspection = bound.observe().inspect(&ancestor, Content::Discard)?;
        match &inspection.observation.entry {
            EntryState::Present {
                kind: EntryKind::Directory,
                ..
            } => continue,
            EntryState::Present { kind, .. } => {
                return Err(FsError::new(FsErrorKind::NotRegular(*kind), ancestor));
            }
            EntryState::Missing {
                blocker: Some((blocker_at, kind)),
            } => {
                return Err(FsError::new(
                    FsErrorKind::NotRegular(*kind),
                    blocker_at.clone(),
                ));
            }
            EntryState::Missing { blocker: None } => {
                let prepared = bound.prepare(FsOp::CreateDir {
                    expect: &inspection.observation,
                    private: false,
                })?;
                sync.reach(
                    SyncPoint::BeforeOperation,
                    OpKind::CreateDir,
                    Some(&ancestor),
                );
                let executed = prepared.execute()?;
                sync.reach(
                    SyncPoint::AfterOperation,
                    OpKind::CreateDir,
                    Some(&ancestor),
                );
                match executed.confirm() {
                    Ok(_) => {}
                    Err(err)
                        if matches!(
                            err.kind,
                            FsErrorKind::AlreadyExists | FsErrorKind::Stale(StaleWhat::Occupied)
                        ) =>
                    {
                        let recheck = bound.observe().inspect(&ancestor, Content::Discard)?;
                        if recheck.observation.kind() != Some(EntryKind::Directory) {
                            return Err(err);
                        }
                    }
                    Err(err) => return Err(err),
                }
            }
        }
    }
    Ok(())
}

/// Creates a new source copy file without overwriting (§4.8 `add` step 4, §6.3).
pub(super) fn create_source_copy(
    bound: &BoundFs<'_>,
    sync: &dyn SyncHook,
    journal: &mut TempJournal<'_>,
    expect: &Observation,
    bytes: &[u8],
) -> Result<Observation, FsError> {
    let temp = journal.stage(&expect.at)?;
    let prepared = bound.prepare(FsOp::CreateFile {
        expect,
        content: Source::Bytes(bytes),
        mode: NewMode::Default,
        temp: &temp,
    })?;
    sync.reach(
        SyncPoint::BeforeOperation,
        OpKind::SourceCopy,
        Some(&expect.at),
    );
    let executed = prepared.execute()?;
    sync.reach(
        SyncPoint::AfterOperation,
        OpKind::SourceCopy,
        Some(&expect.at),
    );
    let outcome = executed.confirm()?;
    Ok(outcome.result)
}

/// Deletes a source copy created earlier in `add` when replacing the manifest
/// failed (§4.8 `add` step 6, §6.3).
pub(super) fn delete_created_copy(
    bound: &BoundFs<'_>,
    journal: &mut TempJournal<'_>,
    copy_obs: &Observation,
) -> Result<(), FsError> {
    let temp = journal.stage(&copy_obs.at)?;
    let prepared = bound.prepare(FsOp::DeleteFile {
        expect: copy_obs,
        temp: &temp,
    })?;
    let executed = prepared.execute()?;
    executed.confirm()?;
    Ok(())
}

/// Maps a manifest or state write failure into `manage.concurrent-edit` or
/// `manage.write-failed` (§4.8).
pub(super) fn report_write_error(err: &FsError, what: &str, diags: &mut Diagnostics) -> Reported {
    if matches!(err.kind, FsErrorKind::Stale(_)) {
        diags.error(
            Diagnostic::new(
                codes::MANAGE_CONCURRENT_EDIT,
                format!("{what} was modified during the command: {err}"),
            )
            .with_subject(Subject::Path(err.at.clone()))
            .with_hint("re-run the command after inspecting the changes"),
        )
    } else {
        diags.error(
            Diagnostic::new(
                codes::MANAGE_WRITE_FAILED,
                format!("failed to write {what}: {err}"),
            )
            .with_subject(Subject::Path(err.at.clone())),
        )
    }
}
