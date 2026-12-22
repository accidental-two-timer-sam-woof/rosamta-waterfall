//! Staging, moving in, merging the local settings, and withdrawal
//! (SDS §4.16).

use super::{InitializationRequest, InitializationResult, InitializationService};
use crate::config::{ConfigLoader, LocalSettings, RawValue};
use crate::diag::{
    Checked, Diagnostic, Diagnostics, Origin, Reported, SourceLocation, Subject, codes,
};
use crate::docedit::{EditValue, TomlEditor};
use crate::journal::TempJournal;
use crate::layout::Layout;
use crate::path::{HomePath, PathError};
use crate::ports::{
    BoundFs, ChangeKind, Content, EntryKind, EntryState, FileChange, FsError, FsErrorKind, FsOp,
    GitError, NewMode, Observation, OpKind, OpOutcome, OtherKind, Relation, RepoUrl, RepoUrlError,
    Source, StaleWhat, SyncHook, SyncPoint, TreeListing, WriteLock,
};

/// Maximum attempts when picking a free temporary staging directory name.
const MAX_STAGING_ATTEMPTS: u32 = 1000;

/// Metadata recorded when step 3 clones a remote repository, used by step 5
/// to withdraw the source directory if step 4 fails.
struct RemoteSource {
    /// Observation of the source directory after `MoveDir` placed it at
    /// `layout.source()`.
    moved_obs: Observation,
    /// Tree listing taken in the staging directory right after `clone_into`
    /// and `recheck` succeeded.
    clone_listing: TreeListing,
    /// Ancestor directories of `layout.source()` created in step 3, in
    /// shallowest-first order.
    created_parents: Vec<HomePath>,
}

pub(super) fn initialize(
    service: &InitializationService<'_>,
    lock: &WriteLock,
    req: &InitializationRequest,
    diags: &mut Diagnostics,
) -> Checked<InitializationResult> {
    let bound = lock.bind(service.fs).map_err(|err| {
        diags.error(Diagnostic::new(
            codes::INIT_WRITE_FAILED,
            format!("cannot bind write lock: {err}"),
        ))
    })?;

    // Step 1: read existing local settings and build the layout.
    let config_dir = Layout::config_dir(service.host, diags)?;
    let loader = ConfigLoader::new(bound.observe(), service.host);
    let local = loader.load_local(&config_dir, diags)?;
    let layout = resolve_init_layout(service, req, &local, diags)?;

    // Step 2: check §5.2 on the filesystem (location keys and no links).
    check_layout_paths(&bound, &layout, diags)?;

    let mut journal: Option<TempJournal<'_>> = None;
    let mut changes: Vec<FileChange> = Vec::new();

    // Step 3: prepare the source directory.
    let (source_created, remote_source) = match &req.repo {
        Some(raw_repo) => {
            let remote = prepare_remote_source(service, &bound, &layout, raw_repo, diags)?;
            (true, Some(remote))
        }
        None => {
            let created = prepare_local_source(
                &bound,
                service.sync,
                &layout,
                &mut journal,
                &mut changes,
                diags,
            );
            match created {
                Ok(created) => (created, None),
                Err(reported) => {
                    if let Some(j) = journal {
                        j.finish(diags);
                    }
                    return Err(reported);
                }
            }
        }
    };

    // Step 4: merge and write local.toml.
    let local_res = merge_local_settings(
        &bound,
        service.sync,
        &layout,
        req,
        &local,
        &mut journal,
        diags,
    );

    if let Some(j) = journal {
        j.finish(diags);
    }

    match local_res {
        Ok(Some(change)) => changes.push(change),
        Ok(None) => {}
        Err(reported) => {
            // Step 5: withdraw remote source if step 4 failed.
            if let Some(remote) = remote_source {
                withdraw_remote_source(&bound, service.sync, &layout, &remote, diags);
            }
            return Err(reported);
        }
    }

    // Step 6: first apply when both `repo` and `apply` were given.
    // Failure here does not roll back initialization (03 S6, §9.7): the errors
    // stay in `diags` and the result is still returned with `apply: None`.
    let apply = match (&req.repo, &req.apply) {
        (Some(_), Some(apply_req)) => service
            .apply
            .apply_with_layout(lock, &layout, apply_req, diags)
            .ok(),
        _ => None,
    };

    Ok(InitializationResult {
        source: layout.source().clone(),
        source_created,
        changes,
        apply,
    })
}

/// Step 1: resolve `Layout` using `req.source`, then `local.source`, then the
/// default location (§5.1). Maps `layout.overlap` to `init.layout` (§4.16).
fn resolve_init_layout(
    service: &InitializationService<'_>,
    req: &InitializationRequest,
    local: &LocalSettings,
    diags: &mut Diagnostics,
) -> Checked<Layout> {
    let mut temp_diags = Diagnostics::new();
    let result = match &req.source {
        Some(path) => match HomePath::from_absolute(path, service.host) {
            Ok(source) => Layout::with_source(service.host, source, &mut temp_diags),
            Err(err) => {
                let message = match err {
                    PathError::IsHome => "the source directory is the home directory".to_owned(),
                    other => format!("invalid source directory {:?}: {other}", path),
                };
                return Err(diags.error(
                    Diagnostic::new(codes::INIT_LAYOUT, message)
                        .with_primary(SourceLocation::new(Origin::Argument("--source".to_owned())))
                        .with_hint("specify a directory inside the home directory"),
                ));
            }
        },
        None => Layout::resolve(service.host, local.source.as_ref(), &mut temp_diags),
    };

    let mut first_err: Option<Reported> = None;
    for mut diag in temp_diags.iter().cloned() {
        if diag.code == codes::LAYOUT_OVERLAP {
            diag.code = codes::INIT_LAYOUT;
        }
        match diag.severity {
            crate::diag::Severity::Error => {
                let r = diags.error(diag);
                if first_err.is_none() {
                    first_err = Some(r);
                }
            }
            crate::diag::Severity::Warning => diags.warning(diag),
        }
    }

    match result {
        Ok(layout) => Ok(layout),
        Err(reported) => Err(first_err.unwrap_or(reported)),
    }
}

/// Step 2: verify that none of the three directories has a link in its path
/// (or is a link itself) and that no two location keys overlap (§5.2).
fn check_layout_paths(
    bound: &BoundFs<'_>,
    layout: &Layout,
    diags: &mut Diagnostics,
) -> Checked<()> {
    let dirs = [
        ("source", layout.source()),
        ("config", layout.config()),
        ("state", layout.state()),
    ];
    let mut keys = Vec::with_capacity(3);

    for (name, path) in dirs {
        let inspection = bound
            .observe()
            .inspect(path, Content::Discard)
            .map_err(|err| report_layout_fs_error(name, path, &err, diags))?;
        if let Some(kind) = inspection.observation.kind()
            && is_link(kind)
        {
            return Err(diags.error(
                Diagnostic::new(
                    codes::INIT_LAYOUT,
                    format!("the {name} directory {path} is a link"),
                )
                .with_subject(Subject::Path(path.clone()))
                .with_hint("use a real directory inside the home directory without links"),
            ));
        }

        let key = bound
            .observe()
            .location_key(path)
            .map_err(|err| report_layout_fs_error(name, path, &err, diags))?;
        keys.push((name, path, key));
    }

    for i in 0..keys.len() {
        for j in (i + 1)..keys.len() {
            let (name_a, path_a, key_a) = &keys[i];
            let (name_b, path_b, key_b) = &keys[j];
            if matches!(
                key_a.relation(key_b),
                Relation::Same | Relation::Ancestor | Relation::Descendant
            ) {
                return Err(diags.error(
                    Diagnostic::new(
                        codes::INIT_LAYOUT,
                        format!(
                            "the {name_a} directory {path_a} and the {name_b} directory {path_b} overlap"
                        ),
                    )
                    .with_subject(Subject::Path((*path_a).clone()))
                    .with_subject(Subject::Path((*path_b).clone()))
                    .with_hint(
                        "separate them with XDG_DATA_HOME, XDG_CONFIG_HOME, XDG_STATE_HOME, or --source",
                    ),
                ));
            }
        }
    }

    Ok(())
}

fn report_layout_fs_error(
    name: &str,
    path: &HomePath,
    err: &FsError,
    diags: &mut Diagnostics,
) -> Reported {
    match &err.kind {
        FsErrorKind::LinkInPath { component, .. } => diags.error(
            Diagnostic::new(
                codes::INIT_LAYOUT,
                format!("the {name} directory {path} has a link in its path at {component}"),
            )
            .with_subject(Subject::Path(path.clone()))
            .with_hint("use a directory whose path contains no symbolic links"),
        ),
        _ => diags.error(
            Diagnostic::new(
                codes::INIT_WRITE_FAILED,
                format!("cannot inspect the {name} directory {path}: {err}"),
            )
            .with_subject(Subject::Path(path.clone())),
        ),
    }
}

/// Step 3 (with `repo`): validate URL, ensure target and staging names are
/// free, clone into a held staging directory, recheck, and move into place.
fn prepare_remote_source(
    service: &InitializationService<'_>,
    bound: &BoundFs<'_>,
    layout: &Layout,
    raw_repo: &str,
    diags: &mut Diagnostics,
) -> Checked<RemoteSource> {
    let repo_url = parse_repo_url(raw_repo, diags)?;
    let source_path = layout.source();

    // Target must not exist, even as an empty directory (FR-INI-009).
    let source_inspection = bound
        .observe()
        .inspect(source_path, Content::Discard)
        .map_err(|err| report_layout_fs_error("source", source_path, &err, diags))?;

    match &source_inspection.observation.entry {
        EntryState::Present { kind, .. } => {
            let is_empty_dir = *kind == EntryKind::Directory
                && bound
                    .observe()
                    .list_dir(source_path)
                    .is_ok_and(|entries| entries.is_empty());
            let hint = if is_empty_dir {
                "remove the empty directory first, or choose another location with --source"
            } else {
                "remove the existing entry first, or choose another location with --source"
            };
            return Err(diags.error(
                Diagnostic::new(
                    codes::INIT_SOURCE_EXISTS,
                    format!("source directory {source_path} already exists"),
                )
                .with_subject(Subject::Path(source_path.clone()))
                .with_hint(hint),
            ));
        }
        EntryState::Missing {
            blocker: Some((blocker_at, kind)),
        } => {
            return Err(diags.error(
                Diagnostic::new(
                    codes::INIT_WRITE_FAILED,
                    format!(
                        "cannot create source directory {source_path}: {blocker_at} is not a directory ({kind:?})"
                    ),
                )
                .with_subject(Subject::Path(blocker_at.clone())),
            ));
        }
        EntryState::Missing { blocker: None } => {}
    }

    // Refuse if any `.<name>.rosamta-tmp.*` sibling already exists.
    check_no_existing_staging(bound, source_path, diags)?;

    // Create missing parent directories of `source_path`.
    let mut created_parents = Vec::new();
    if let Some(parent) = source_path.parent()
        && let Err(err) = ensure_dir_chain(bound, service.sync, &parent, &mut created_parents)
    {
        remove_empty_dirs(bound, service.sync, &created_parents);
        return Err(diags.error(
            Diagnostic::new(
                codes::INIT_WRITE_FAILED,
                format!("cannot create parent directory for {source_path}: {err}"),
            )
            .with_subject(Subject::Path(source_path.clone())),
        ));
    }

    // Create the staging directory next to `source_path` (not registered in TempJournal).
    let staging_path = staging_path_for(source_path, 1).map_err(|reason| {
        remove_empty_dirs(bound, service.sync, &created_parents);
        diags.error(
            Diagnostic::new(
                codes::INIT_WRITE_FAILED,
                format!("cannot build staging directory name for {source_path}: {reason}"),
            )
            .with_subject(Subject::Path(source_path.clone())),
        )
    })?;

    let staging_expect = bound
        .observe()
        .inspect(&staging_path, Content::Discard)
        .map_err(|err| {
            remove_empty_dirs(bound, service.sync, &created_parents);
            diags.error(
                Diagnostic::new(
                    codes::INIT_WRITE_FAILED,
                    format!("cannot inspect staging directory {staging_path}: {err}"),
                )
                .with_subject(Subject::Path(staging_path.clone())),
            )
        })?
        .observation;

    if staging_expect.kind().is_some() {
        remove_empty_dirs(bound, service.sync, &created_parents);
        return Err(diags.error(
            Diagnostic::new(
                codes::INIT_STAGING_EXISTS,
                format!("staging entry already exists at {staging_path}"),
            )
            .with_subject(Subject::Path(staging_path))
            .with_hint("inspect the staging entry, remove it, and retry"),
        ));
    }

    let staging_obs = match run_op(
        bound,
        service.sync,
        FsOp::CreateDir {
            expect: &staging_expect,
            private: false,
        },
        OpKind::CreateDir,
        &staging_path,
    ) {
        Ok(outcome) => outcome.result,
        Err(err) => {
            remove_empty_dirs(bound, service.sync, &created_parents);
            let code = if matches!(
                err.kind,
                FsErrorKind::AlreadyExists | FsErrorKind::Stale(StaleWhat::Occupied)
            ) {
                codes::INIT_STAGING_EXISTS
            } else {
                codes::INIT_WRITE_FAILED
            };
            return Err(diags.error(
                Diagnostic::new(
                    code,
                    format!("cannot create staging directory {staging_path}: {err}"),
                )
                .with_subject(Subject::Path(staging_path)),
            ));
        }
    };

    // Hold the staging directory and invoke git.
    let held = match bound.hold_dir(&staging_obs) {
        Ok(held) => held,
        Err(err) => {
            cleanup_staging(bound, service.sync, &staging_path, &created_parents);
            let code = match err.kind {
                FsErrorKind::Stale(_) | FsErrorKind::LinkInPath { .. } => codes::INIT_STALE,
                _ => codes::INIT_WRITE_FAILED,
            };
            return Err(diags.error(
                Diagnostic::new(
                    code,
                    format!("cannot hold staging directory {staging_path}: {err}"),
                )
                .with_subject(Subject::Path(staging_path)),
            ));
        }
    };

    service.sync.reach(
        SyncPoint::BeforeOperation,
        OpKind::SourceClone,
        Some(&staging_path),
    );
    let clone_res = service.git.clone_into(&repo_url, held.as_ref());
    service.sync.reach(
        SyncPoint::BeforeRecheck,
        OpKind::SourceClone,
        Some(&staging_path),
    );

    // Always recheck before deciding whether to touch the staging directory.
    let recheck_res = held.recheck();
    drop(held);

    if let Err(recheck_err) = recheck_res {
        // Do NOT delete anything: git's writes may now be outside home.
        let mut msg = format!(
            "staging directory {staging_path} no longer leads to the held directory ({recheck_err}); \
             files written by git may be outside home and were not removed"
        );
        if let Err(git_err) = clone_res {
            msg.push_str(&format!("; git also failed: {git_err}"));
        }
        return Err(diags.error(
            Diagnostic::new(codes::INIT_STALE, msg)
                .with_subject(Subject::Path(staging_path))
                .with_hint("inspect the staging directory and remove it manually before retrying"),
        ));
    }

    if let Err(git_err) = clone_res {
        cleanup_staging(bound, service.sync, &staging_path, &created_parents);
        return Err(match git_err {
            GitError::NotFound => diags.error(
                Diagnostic::new(
                    codes::INIT_GIT_MISSING,
                    format!("cannot clone {repo_url}: git executable not found"),
                )
                .with_hint("install git and ensure it is available on PATH"),
            ),
            GitError::Failed { status, stderr } => {
                let status_text = match status {
                    Some(code) => format!("exit status {code}"),
                    None => "terminated by signal".to_owned(),
                };
                let detail = if stderr.is_empty() {
                    format!("git clone of {repo_url} failed ({status_text})")
                } else {
                    format!("git clone of {repo_url} failed ({status_text}): {stderr}")
                };
                diags.error(Diagnostic::new(codes::INIT_CLONE_FAILED, detail))
            }
        });
    }

    // Record the tree listing of the cloned staging directory for step 5.
    let clone_listing = match bound.observe().list_tree(&staging_path) {
        Ok(listing) => listing,
        Err(err) => {
            if matches!(
                err.kind,
                FsErrorKind::Stale(_) | FsErrorKind::LinkInPath { .. }
            ) {
                return Err(diags.error(
                    Diagnostic::new(
                        codes::INIT_STALE,
                        format!(
                            "staging directory {staging_path} changed while listing ({err}); \
                             it was not removed"
                        ),
                    )
                    .with_subject(Subject::Path(staging_path)),
                ));
            }
            cleanup_staging(bound, service.sync, &staging_path, &created_parents);
            return Err(diags.error(
                Diagnostic::new(
                    codes::INIT_WRITE_FAILED,
                    format!("cannot list cloned repository at {staging_path}: {err}"),
                )
                .with_subject(Subject::Path(staging_path)),
            ));
        }
    };

    // Move the staging directory into `layout.source()` without overwriting.
    let dest_obs = match bound.observe().inspect(source_path, Content::Discard) {
        Ok(insp) => insp.observation,
        Err(err) => {
            cleanup_staging(bound, service.sync, &staging_path, &created_parents);
            return Err(diags.error(
                Diagnostic::new(
                    codes::INIT_WRITE_FAILED,
                    format!("cannot inspect destination {source_path}: {err}"),
                )
                .with_subject(Subject::Path(source_path.clone())),
            ));
        }
    };

    if dest_obs.kind().is_some() {
        cleanup_staging(bound, service.sync, &staging_path, &created_parents);
        return Err(diags.error(
            Diagnostic::new(
                codes::INIT_STALE,
                format!("source directory {source_path} became occupied before move-in"),
            )
            .with_subject(Subject::Path(source_path.clone()))
            .with_hint("remove the entry at the source location and retry"),
        ));
    }

    let moved_obs = match run_op(
        bound,
        service.sync,
        FsOp::MoveDir {
            expect: &clone_listing.root,
            to: &dest_obs,
        },
        OpKind::SourceMoveIn,
        source_path,
    ) {
        Ok(outcome) => outcome.result,
        Err(err) => {
            let is_path_moved = matches!(
                err.kind,
                FsErrorKind::Stale(StaleWhat::PathMoved) | FsErrorKind::LinkInPath { .. }
            );
            if !is_path_moved {
                cleanup_staging(bound, service.sync, &staging_path, &created_parents);
            }
            let code = if matches!(
                err.kind,
                FsErrorKind::AlreadyExists | FsErrorKind::Stale(_) | FsErrorKind::LinkInPath { .. }
            ) {
                codes::INIT_STALE
            } else {
                codes::INIT_WRITE_FAILED
            };
            return Err(diags.error(
                Diagnostic::new(
                    code,
                    format!("cannot move cloned repository into {source_path}: {err}"),
                )
                .with_subject(Subject::Path(source_path.clone())),
            ));
        }
    };

    Ok(RemoteSource {
        moved_obs,
        clone_listing,
        created_parents,
    })
}

fn parse_repo_url(raw: &str, diags: &mut Diagnostics) -> Checked<RepoUrl> {
    RepoUrl::parse(raw).map_err(|err| match err {
        RepoUrlError::CredentialsInUrl => diags.error(
            Diagnostic::new(
                codes::INIT_URL_CREDENTIALS,
                "repository URL must not contain credentials or tokens",
            )
            .with_primary(SourceLocation::new(Origin::Argument("repo".to_owned())))
            .with_hint("remove credentials from the URL and use a credential helper or SSH agent"),
        ),
        other => diags.error(
            Diagnostic::new(
                codes::INIT_URL_INVALID,
                format!("invalid repository URL: {}", repo_url_error_reason(other)),
            )
            .with_primary(SourceLocation::new(Origin::Argument("repo".to_owned())))
            .with_hint("use an https://, ssh://, or SCP-style (user@host:path) repository URL"),
        ),
    })
}

fn repo_url_error_reason(err: RepoUrlError) -> &'static str {
    match err {
        RepoUrlError::Empty => "URL is empty",
        RepoUrlError::ControlOrWhitespace => "URL contains control characters or whitespace",
        RepoUrlError::UnsupportedScheme => {
            "only https://, ssh://, and SCP-style URLs are supported"
        }
        RepoUrlError::CredentialsInUrl => "URL contains credentials",
        RepoUrlError::InvalidHost => "invalid host",
        RepoUrlError::InvalidPort => "port must be an integer between 1 and 65535",
        RepoUrlError::InvalidPath => "invalid or missing repository path",
    }
}

/// Checks that no `.<name>.rosamta-tmp.*` sibling exists next to `source_path`.
fn check_no_existing_staging(
    bound: &BoundFs<'_>,
    source_path: &HomePath,
    diags: &mut Diagnostics,
) -> Checked<()> {
    let Some(parent) = source_path.parent() else {
        return Ok(());
    };
    let entries = match bound.observe().list_dir(&parent) {
        Ok(entries) => entries,
        Err(err) if err.kind == FsErrorKind::NotFound => return Ok(()),
        Err(err) => {
            return Err(report_layout_fs_error(
                "source parent",
                &parent,
                &err,
                diags,
            ));
        }
    };

    let prefix = format!(".{}.rosamta-tmp.", source_path.file_name());
    let mut found: Vec<HomePath> = entries
        .into_iter()
        .filter(|entry| entry.name.starts_with(&prefix))
        .filter_map(|entry| parent.join(&entry.name).ok())
        .collect();
    found.sort();

    if !found.is_empty() {
        let list = found
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let mut diag = Diagnostic::new(
            codes::INIT_STAGING_EXISTS,
            format!("existing staging entries found next to {source_path}: {list}"),
        )
        .with_hint("inspect these staging entries, remove them manually, and retry");
        for path in found {
            diag = diag.with_subject(Subject::Path(path));
        }
        return Err(diags.error(diag));
    }

    Ok(())
}

/// Step 3 (without `repo`): create the source directory if missing and create
/// an empty `manifest.toml` if missing; leave existing files untouched.
fn prepare_local_source<'a>(
    bound: &'a BoundFs<'a>,
    sync: &dyn SyncHook,
    layout: &Layout,
    journal: &mut Option<TempJournal<'a>>,
    changes: &mut Vec<FileChange>,
    diags: &mut Diagnostics,
) -> Checked<bool> {
    let source_path = layout.source();
    let inspection = bound
        .observe()
        .inspect(source_path, Content::Discard)
        .map_err(|err| report_layout_fs_error("source", source_path, &err, diags))?;

    let source_created = match &inspection.observation.entry {
        EntryState::Present {
            kind: EntryKind::Directory,
            ..
        } => false,
        EntryState::Present { kind, .. } => {
            return Err(diags.error(
                Diagnostic::new(
                    codes::INIT_WRITE_FAILED,
                    format!(
                        "cannot initialize source directory {source_path}: existing entry is {kind:?}"
                    ),
                )
                .with_subject(Subject::Path(source_path.clone())),
            ));
        }
        EntryState::Missing {
            blocker: Some((blocker_at, kind)),
        } => {
            return Err(diags.error(
                Diagnostic::new(
                    codes::INIT_WRITE_FAILED,
                    format!(
                        "cannot create source directory {source_path}: {blocker_at} is not a directory ({kind:?})"
                    ),
                )
                .with_subject(Subject::Path(blocker_at.clone())),
            ));
        }
        EntryState::Missing { blocker: None } => {
            let mut created = Vec::new();
            if let Err(err) = ensure_dir_chain(bound, sync, source_path, &mut created) {
                return Err(diags.error(
                    Diagnostic::new(
                        codes::INIT_WRITE_FAILED,
                        format!("cannot create source directory {source_path}: {err}"),
                    )
                    .with_subject(Subject::Path(source_path.clone())),
                ));
            }
            true
        }
    };

    let manifest_path = layout.manifest();
    let manifest_obs = bound
        .observe()
        .inspect(&manifest_path, Content::Discard)
        .map_err(|err| {
            diags.error(
                Diagnostic::new(
                    codes::INIT_WRITE_FAILED,
                    format!("cannot inspect {manifest_path}: {err}"),
                )
                .with_subject(Subject::Path(manifest_path.clone())),
            )
        })?
        .observation;

    if manifest_obs.kind().is_none() {
        let j = ensure_journal(bound, layout, journal, diags)?;
        let temp = j.stage(&manifest_path).map_err(|err| {
            diags.error(
                Diagnostic::new(
                    codes::INIT_WRITE_FAILED,
                    format!("cannot stage temporary file for {manifest_path}: {err}"),
                )
                .with_subject(Subject::Path(manifest_path.clone())),
            )
        })?;
        run_op(
            bound,
            sync,
            FsOp::CreateFile {
                expect: &manifest_obs,
                content: Source::Bytes(b""),
                mode: NewMode::Default,
                temp: &temp,
            },
            OpKind::ManifestWrite,
            &manifest_path,
        )
        .map_err(|err| {
            diags.error(
                Diagnostic::new(
                    codes::INIT_WRITE_FAILED,
                    format!("cannot create {manifest_path}: {err}"),
                )
                .with_subject(Subject::Path(manifest_path.clone())),
            )
        })?;
        changes.push(FileChange {
            at: manifest_path,
            kind: ChangeKind::Created,
        });
    }

    Ok(source_created)
}

/// Step 4: merge `req.source`, `req.tags`, and `req.values` into `local.toml`
/// with `TomlEditor`. Skips writing when the text is unchanged.
fn merge_local_settings<'a>(
    bound: &'a BoundFs<'a>,
    sync: &dyn SyncHook,
    layout: &Layout,
    req: &InitializationRequest,
    local: &LocalSettings,
    journal: &mut Option<TempJournal<'a>>,
    diags: &mut Diagnostics,
) -> Checked<Option<FileChange>> {
    let local_path = layout.local_settings();
    let local_origin = Origin::Home(local_path.clone());
    let original_text = local.file.as_ref().map_or("", |f| f.text.as_str());

    let mut editor = TomlEditor::parse(original_text, &local_origin, diags)?;

    if req.source.is_some() {
        editor.set(&["source"], EditValue::String(layout.source().to_string()));
    }

    if !req.tags.is_empty() {
        let mut tags: Vec<String> = match editor.get(&["tags"]) {
            Some(EditValue::Array(items)) => items
                .into_iter()
                .filter_map(|item| match item {
                    EditValue::String(s) => Some(s),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        let mut added = false;
        for tag in &req.tags {
            let text = tag.as_str();
            if !tags.iter().any(|existing| existing == text) {
                tags.push(text.to_owned());
                added = true;
            }
        }
        if added {
            editor.set(
                &["tags"],
                EditValue::Array(tags.into_iter().map(EditValue::String).collect()),
            );
        }
    }

    for (field_ref, raw_value) in &req.values {
        editor.set(
            &[
                "values",
                field_ref.module.as_str(),
                field_ref.field.as_str(),
            ],
            raw_to_edit(raw_value),
        );
    }

    let new_text = editor.to_text();
    if new_text == original_text {
        return Ok(None);
    }

    let j = ensure_journal(bound, layout, journal, diags)?;

    if let Some(loaded) = &local.file {
        let temp = j.stage(&local_path).map_err(|err| {
            diags.error(
                Diagnostic::new(
                    codes::INIT_WRITE_FAILED,
                    format!("cannot stage temporary file for {local_path}: {err}"),
                )
                .with_subject(Subject::Path(local_path.clone())),
            )
        })?;
        run_op(
            bound,
            sync,
            FsOp::ReplaceFile {
                expect: &loaded.observation,
                content: Source::Bytes(new_text.as_bytes()),
                mode: NewMode::KeepExisting,
                temp: &temp,
            },
            OpKind::LocalWrite,
            &local_path,
        )
        .map_err(|err| report_local_write_error(&local_path, &err, diags))?;
        Ok(Some(FileChange {
            at: local_path,
            kind: ChangeKind::Modified,
        }))
    } else {
        bound.ensure_private_dir(layout.config()).map_err(|err| {
            let code = match err.kind {
                FsErrorKind::LinkInPath { .. } => codes::INIT_LAYOUT,
                _ => codes::INIT_WRITE_FAILED,
            };
            diags.error(
                Diagnostic::new(
                    code,
                    format!("cannot create config directory {}: {err}", layout.config()),
                )
                .with_subject(Subject::Path(layout.config().clone())),
            )
        })?;

        let expect = bound
            .observe()
            .inspect(&local_path, Content::Discard)
            .map_err(|err| report_local_write_error(&local_path, &err, diags))?
            .observation;

        if expect.kind().is_some() {
            return Err(diags.error(
                Diagnostic::new(
                    codes::INIT_CONCURRENT_EDIT,
                    format!("{local_path} was created by another process during initialization"),
                )
                .with_subject(Subject::Path(local_path)),
            ));
        }

        let temp = j.stage(&local_path).map_err(|err| {
            diags.error(
                Diagnostic::new(
                    codes::INIT_WRITE_FAILED,
                    format!("cannot stage temporary file for {local_path}: {err}"),
                )
                .with_subject(Subject::Path(local_path.clone())),
            )
        })?;

        run_op(
            bound,
            sync,
            FsOp::CreateFile {
                expect: &expect,
                content: Source::Bytes(new_text.as_bytes()),
                mode: NewMode::Default,
                temp: &temp,
            },
            OpKind::LocalWrite,
            &local_path,
        )
        .map_err(|err| report_local_write_error(&local_path, &err, diags))?;
        Ok(Some(FileChange {
            at: local_path,
            kind: ChangeKind::Created,
        }))
    }
}

fn report_local_write_error(path: &HomePath, err: &FsError, diags: &mut Diagnostics) -> Reported {
    match err.kind {
        FsErrorKind::Stale(_) | FsErrorKind::AlreadyExists => diags.error(
            Diagnostic::new(
                codes::INIT_CONCURRENT_EDIT,
                format!("{path} was modified during initialization: {err}"),
            )
            .with_subject(Subject::Path(path.clone())),
        ),
        _ => diags.error(
            Diagnostic::new(
                codes::INIT_WRITE_FAILED,
                format!("cannot write {path}: {err}"),
            )
            .with_subject(Subject::Path(path.clone())),
        ),
    }
}

/// Step 5: withdraw the cloned source directory after step 4 failed.
fn withdraw_remote_source(
    bound: &BoundFs<'_>,
    sync: &dyn SyncHook,
    layout: &Layout,
    remote: &RemoteSource,
    diags: &mut Diagnostics,
) {
    let source_path = layout.source();

    // 5.1: move source aside to a fresh staging name without overwriting.
    let Some((withdraw_path, withdraw_dest_obs)) = pick_free_staging(bound, source_path) else {
        diags.error(
            Diagnostic::new(
                codes::INIT_ROLLBACK_KEPT,
                format!(
                    "cannot pick a temporary name to withdraw {source_path}; \
                     the source directory was kept"
                ),
            )
            .with_subject(Subject::Path(source_path.clone()))
            .with_hint("inspect the source directory, remove it manually, and retry"),
        );
        return;
    };

    let withdrawn_obs = match run_op(
        bound,
        sync,
        FsOp::MoveDir {
            expect: &remote.moved_obs,
            to: &withdraw_dest_obs,
        },
        OpKind::SourceWithdraw,
        source_path,
    ) {
        Ok(outcome) => outcome.result,
        Err(err) => {
            diags.error(
                Diagnostic::new(
                    codes::INIT_ROLLBACK_KEPT,
                    format!("cannot withdraw {source_path}: {err}; the source directory was kept"),
                )
                .with_subject(Subject::Path(source_path.clone()))
                .with_hint("inspect the source directory, remove it manually, and retry"),
            );
            return;
        }
    };

    // 5.2: walk the withdrawn tree and compare with the step 3 listing.
    let current_listing = match bound.observe().list_tree(&withdraw_path) {
        Ok(listing) => listing,
        Err(err) => {
            let kept_at = try_move_back(bound, &withdrawn_obs, source_path)
                .unwrap_or_else(|| withdraw_path.clone());
            diags.error(
                Diagnostic::new(
                    codes::INIT_ROLLBACK_KEPT,
                    format!(
                        "cannot verify withdrawn source tree ({err}); \
                         kept intact at {kept_at}"
                    ),
                )
                .with_subject(Subject::Path(kept_at))
                .with_hint("inspect the kept directory, remove it manually, and retry"),
            );
            return;
        }
    };

    let diffs = remote.clone_listing.differences(&current_listing);
    if !diffs.is_empty() {
        // 5.4: entries were added, removed, or modified — do not delete anything.
        let kept_at = try_move_back(bound, &current_listing.root, source_path)
            .unwrap_or_else(|| withdraw_path.clone());
        let diff_list = diffs.join(", ");
        diags.error(
            Diagnostic::new(
                codes::INIT_ROLLBACK_KEPT,
                format!(
                    "source directory was modified after clone and was kept at {kept_at}; \
                     differing entries: {diff_list}"
                ),
            )
            .with_subject(Subject::Path(kept_at))
            .with_hint("inspect the differing entries, remove the directory manually, and retry"),
        );
        return;
    }

    // 5.3: listings match — delete using the step 3 listing.
    match run_op(
        bound,
        sync,
        FsOp::RemoveTree {
            expect: &current_listing.root,
            listing: &remote.clone_listing,
        },
        OpKind::SourceRemove,
        &withdraw_path,
    ) {
        Ok(outcome) => {
            if !outcome.kept.is_empty() {
                let kept_list = outcome.kept.join(", ");
                diags.error(
                    Diagnostic::new(
                        codes::INIT_ROLLBACK_KEPT,
                        format!(
                            "some entries in {withdraw_path} changed during withdrawal and were kept: \
                             {kept_list}"
                        ),
                    )
                    .with_subject(Subject::Path(withdraw_path))
                    .with_hint("inspect the kept entries, remove the directory manually, and retry"),
                );
            } else {
                remove_empty_dirs(bound, sync, &remote.created_parents);
            }
        }
        Err(err) => {
            diags.error(
                Diagnostic::new(
                    codes::INIT_ROLLBACK_KEPT,
                    format!("cannot remove withdrawn source directory at {withdraw_path}: {err}"),
                )
                .with_subject(Subject::Path(withdraw_path))
                .with_hint("inspect the directory, remove it manually, and retry"),
            );
        }
    }
}

/// Attempts to move `withdrawn_obs` back to `source_path` without overwriting.
/// Returns `Some(source_path)` on success, or `None` if the location is now
/// occupied or the move fails.
fn try_move_back(
    bound: &BoundFs<'_>,
    withdrawn_obs: &Observation,
    source_path: &HomePath,
) -> Option<HomePath> {
    let dest = bound
        .observe()
        .inspect(source_path, Content::Discard)
        .ok()?
        .observation;
    if dest.kind().is_some() {
        return None;
    }
    bound
        .prepare(FsOp::MoveDir {
            expect: withdrawn_obs,
            to: &dest,
        })
        .and_then(|p| p.execute())
        .and_then(|e| e.confirm())
        .ok()
        .map(|_| source_path.clone())
}

fn pick_free_staging(
    bound: &BoundFs<'_>,
    source_path: &HomePath,
) -> Option<(HomePath, Observation)> {
    for attempt in 1..=MAX_STAGING_ATTEMPTS {
        let candidate = staging_path_for(source_path, attempt).ok()?;
        let Ok(insp) = bound.observe().inspect(&candidate, Content::Discard) else {
            continue;
        };
        if insp.observation.kind().is_none()
            && matches!(
                insp.observation.entry,
                EntryState::Missing { blocker: None }
            )
        {
            return Some((candidate, insp.observation));
        }
    }
    None
}

fn staging_path_for(source: &HomePath, attempt: u32) -> Result<HomePath, &'static str> {
    let name = format!(".{}.rosamta-tmp.{attempt}", source.file_name());
    match source.parent() {
        Some(parent) => parent.join(&name),
        None => HomePath::parse(&name),
    }
}

/// Ensures every directory in `dir.ancestors_and_self()` exists, recording
/// newly created directories in `created`.
fn ensure_dir_chain(
    bound: &BoundFs<'_>,
    sync: &dyn SyncHook,
    dir: &HomePath,
    created: &mut Vec<HomePath>,
) -> Result<(), FsError> {
    for ancestor in dir.ancestors_and_self() {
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
                run_op(
                    bound,
                    sync,
                    FsOp::CreateDir {
                        expect: &inspection.observation,
                        private: false,
                    },
                    OpKind::CreateDir,
                    &ancestor,
                )?;
                created.push(ancestor);
            }
        }
    }
    Ok(())
}

/// Removes the staging directory (via `list_tree` + `RemoveTree`) and any
/// empty parent directories created during this run.
fn cleanup_staging(
    bound: &BoundFs<'_>,
    sync: &dyn SyncHook,
    staging_path: &HomePath,
    created_parents: &[HomePath],
) {
    if let Ok(listing) = bound.observe().list_tree(staging_path) {
        let _ = run_op(
            bound,
            sync,
            FsOp::RemoveTree {
                expect: &listing.root,
                listing: &listing,
            },
            OpKind::SourceRemove,
            staging_path,
        );
    }
    remove_empty_dirs(bound, sync, created_parents);
}

/// Best-effort removal of empty directories in reverse creation order.
fn remove_empty_dirs(bound: &BoundFs<'_>, sync: &dyn SyncHook, dirs: &[HomePath]) {
    for dir in dirs.iter().rev() {
        let Ok(insp) = bound.observe().inspect(dir, Content::Discard) else {
            continue;
        };
        if insp.observation.kind() != Some(EntryKind::Directory) {
            continue;
        }
        let _ = run_op(
            bound,
            sync,
            FsOp::RemoveDir {
                expect: &insp.observation,
            },
            OpKind::RevertRemoveDir,
            dir,
        );
    }
}

fn ensure_journal<'a, 'j>(
    bound: &'a BoundFs<'a>,
    layout: &Layout,
    slot: &'j mut Option<TempJournal<'a>>,
    diags: &mut Diagnostics,
) -> Checked<&'j mut TempJournal<'a>> {
    if slot.is_none() {
        let opened = TempJournal::open(bound, layout.state(), "init").map_err(|err| {
            diags.error(
                Diagnostic::new(
                    codes::INIT_WRITE_FAILED,
                    format!("cannot open temporary journal: {err}"),
                )
                .with_subject(Subject::Path(layout.state().clone())),
            )
        })?;
        *slot = Some(opened);
    }
    match slot.as_mut() {
        Some(j) => Ok(j),
        None => unreachable!("journal was just initialized"),
    }
}

fn run_op(
    bound: &BoundFs<'_>,
    sync: &dyn SyncHook,
    op: FsOp<'_>,
    kind: OpKind,
    at: &HomePath,
) -> Result<OpOutcome, FsError> {
    let prepared = bound.prepare(op)?;
    sync.reach(SyncPoint::BeforeOperation, kind, Some(at));
    let executed = prepared.execute()?;
    sync.reach(SyncPoint::AfterOperation, kind, Some(at));
    executed.confirm()
}

fn is_link(kind: EntryKind) -> bool {
    matches!(
        kind,
        EntryKind::Symlink | EntryKind::Other(OtherKind::ReparsePoint)
    )
}

fn raw_to_edit(raw: &RawValue) -> EditValue {
    match raw {
        RawValue::String(s) | RawValue::Datetime(s) => EditValue::String(s.clone()),
        RawValue::Integer(i) => EditValue::Integer(*i),
        RawValue::Float(f) => EditValue::Float(*f),
        RawValue::Boolean(b) => EditValue::Bool(*b),
        RawValue::Array(items) => {
            EditValue::Array(items.iter().map(|item| raw_to_edit(&item.value)).collect())
        }
        RawValue::Table(map) => EditValue::InlineTable(
            map.iter()
                .map(|(k, v)| (k.clone(), raw_to_edit(&v.value)))
                .collect(),
        ),
    }
}
