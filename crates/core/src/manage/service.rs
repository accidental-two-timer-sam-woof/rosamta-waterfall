//! Output names, copy names, write order, and the three forget steps
//! (SDS §4.8, §5.13).

use super::io::{self, LoadedManifest};
use super::names;
use super::{AddRequest, ManifestService, OperationResult, OutputPropertyPatch, PatchValue};
use crate::config::{OutputKind, Ownership, SourceSpec, TemplateRef};
use crate::diag::{Checked, Diagnostic, Diagnostics, Origin, SourceLocation, Subject, codes};
use crate::docedit::EditValue;
use crate::host::Platform;
use crate::journal::TempJournal;
use crate::name::OutputName;
use crate::path::HomePath;
use crate::ports::{
    BoundFs, ChangeKind, Content, FileChange, FsErrorKind, Relation, StaleWhat, WriteLock,
    is_temp_name,
};
use crate::state::StateLoadResult;

const ALL_PLATFORMS: [Platform; 3] = [Platform::Linux, Platform::Macos, Platform::Windows];

pub(super) fn add(
    service: &ManifestService<'_>,
    lock: &WriteLock,
    req: AddRequest,
    diags: &mut Diagnostics,
) -> Checked<OperationResult> {
    let bound = bind_lock(service, lock, diags)?;
    let mut loaded = io::load_manifest(&bound, service.layout, diags)?;

    // Step 1: validate target path is inside home, not reserved, and is a
    // regular file with no links on the path.
    let target = match HomePath::from_absolute(&req.target, service.host) {
        Ok(path) => path,
        Err(err) => {
            return Err(diags.error(
                Diagnostic::new(
                    codes::MANAGE_NOT_IN_HOME,
                    format!("target {:?} is not a valid path in home: {err}", req.target),
                )
                .with_hint("specify a regular file inside the home directory"),
            ));
        }
    };

    if is_temp_name(target.file_name()) {
        return Err(diags.error(
            Diagnostic::new(
                codes::MANAGE_RESERVED,
                format!("target {target} uses a reserved temporary file name"),
            )
            .with_subject(Subject::Path(target)),
        ));
    }

    let target_key = match bound.observe().location_key(&target) {
        Ok(key) => key,
        Err(err) => {
            return Err(diags.error(
                Diagnostic::new(
                    codes::MANAGE_NOT_REGULAR_FILE,
                    format!("cannot inspect target {target}: {err}"),
                )
                .with_subject(Subject::Path(target)),
            ));
        }
    };

    for reserved in service.layout.reserved() {
        let reserved_path = reserved.path();
        let path_overlaps = target.starts_with(reserved_path) || reserved_path.starts_with(&target);
        let key_overlaps = bound
            .observe()
            .location_key(reserved_path)
            .is_ok_and(|res_key| {
                matches!(
                    target_key.relation(&res_key),
                    Relation::Same | Relation::Descendant | Relation::Ancestor
                )
            });
        if path_overlaps || key_overlaps {
            return Err(diags.error(
                Diagnostic::new(
                    codes::MANAGE_RESERVED,
                    format!("target {target} is inside reserved location {reserved_path}"),
                )
                .with_subject(Subject::Path(target)),
            ));
        }
    }

    let (target_bytes, _target_obs) = match bound.observe().read_file(&target, io::MAX_TARGET_BYTES)
    {
        Ok(res) => res,
        Err(err) => {
            let code = match err.kind {
                FsErrorKind::NotFound
                | FsErrorKind::NotRegular(_)
                | FsErrorKind::LinkInPath { .. } => codes::MANAGE_NOT_REGULAR_FILE,
                _ => codes::MANAGE_WRITE_FAILED,
            };
            return Err(diags.error(
                Diagnostic::new(code, format!("cannot add {target}: {err}"))
                    .with_subject(Subject::Path(target)),
            ));
        }
    };

    // Step 2: reject if any effective output (including built-ins) already
    // targets the same location on the current platform.
    for out in loaded.manifest.outputs() {
        let Some(raw_target) = out.targets.get(service.host.platform) else {
            continue;
        };
        let Ok(other_path) = raw_target.value.expand(service.host) else {
            continue;
        };
        let Ok(other_key) = bound.observe().location_key(&other_path) else {
            continue;
        };
        if other_key.relation(&target_key) == Relation::Same {
            return Err(diags.error(
                Diagnostic::new(
                    codes::MANAGE_ALREADY_MANAGED,
                    format!(
                        "target {target} is already managed by output {:?}",
                        out.name.as_str()
                    ),
                )
                .with_subject(Subject::Output(out.name.clone()))
                .with_subject(Subject::Path(target)),
            ));
        }
    }

    // Step 3: determine output name.
    let output_name = match req.name {
        Some(specified) => {
            if names::is_name_taken(&loaded.manifest, &specified) {
                return Err(diags.error(
                    Diagnostic::new(
                        codes::MANAGE_NAME_TAKEN,
                        format!("output name {:?} is already in use", specified.as_str()),
                    )
                    .with_subject(Subject::Output(specified))
                    .with_hint("choose a different name with --name"),
                ));
            }
            specified
        }
        None => {
            let base = names::derive_output_name(target.file_name());
            match names::allocate_derived_name(&loaded.manifest, &base) {
                Some(name) => name,
                None => {
                    return Err(diags.error(
                        Diagnostic::new(
                            codes::MANAGE_NAME_TAKEN,
                            format!(
                                "could not derive an unused output name from {:?} (tried up to -{})",
                                base.as_str(),
                                names::MAX_NAME_SUFFIX
                            ),
                        )
                        .with_hint("choose a name explicitly with --name"),
                    ));
                }
            }
        }
    };

    // Open TempJournal for the write steps and guarantee `finish` is called.
    let mut journal = open_journal(&bound, service, "add", diags)?;
    let result = add_write(
        service,
        &bound,
        &mut journal,
        &mut loaded,
        &target,
        &target_bytes,
        output_name,
        diags,
    );
    journal.finish(diags);
    result
}

#[allow(clippy::too_many_arguments)]
fn add_write(
    service: &ManifestService<'_>,
    bound: &BoundFs<'_>,
    journal: &mut TempJournal<'_>,
    loaded: &mut LoadedManifest,
    target: &HomePath,
    target_bytes: &[u8],
    output_name: OutputName,
    diags: &mut Diagnostics,
) -> Checked<OperationResult> {
    // Step 4: create copy under `files/` without overwriting, retrying up to
    // `MAX_NAME_SUFFIX`.
    let mut created_copy = None;
    for attempt in 1..=names::MAX_NAME_SUFFIX {
        let rel = match names::copy_rel_path(target, attempt) {
            Ok(rel) => rel,
            Err(err) => {
                return Err(diags.error(
                    Diagnostic::new(
                        codes::MANAGE_COPY_LOCATION,
                        format!("cannot build source copy path for {target}: {err}"),
                    )
                    .with_subject(Subject::Path(target.clone())),
                ));
            }
        };
        let copy_path = names::source_to_home(service.layout.source(), &rel);
        if let Some(parent) = copy_path.parent()
            && let Err(err) =
                io::ensure_dirs_under_source(bound, service.sync, service.layout.source(), &parent)
        {
            return Err(io::report_write_error(&err, "source copy directory", diags));
        }
        let inspection = match bound.observe().inspect(&copy_path, Content::Discard) {
            Ok(insp) => insp,
            Err(err) => {
                return Err(io::report_write_error(&err, "source copy location", diags));
            }
        };
        if inspection.observation.kind().is_some() {
            continue;
        }
        match io::create_source_copy(
            bound,
            service.sync,
            journal,
            &inspection.observation,
            target_bytes,
        ) {
            Ok(obs) => {
                created_copy = Some((rel, copy_path, obs));
                break;
            }
            Err(err)
                if matches!(
                    err.kind,
                    FsErrorKind::AlreadyExists | FsErrorKind::Stale(StaleWhat::Occupied)
                ) =>
            {
                continue;
            }
            Err(err) => {
                return Err(io::report_write_error(&err, "source copy", diags));
            }
        }
    }

    let Some((copy_rel, copy_path, copy_obs)) = created_copy else {
        return Err(diags.error(
            Diagnostic::new(
                codes::MANAGE_COPY_LOCATION,
                format!(
                    "all copy locations for {target} are occupied (tried up to -{})",
                    names::MAX_NAME_SUFFIX
                ),
            )
            .with_subject(Subject::Path(target.clone())),
        ));
    };

    // Step 5: append `[outputs.<name>]` to manifest via TomlEditor and verify.
    let name_str = output_name.as_str();
    loaded.editor.set(
        &["outputs", name_str, "copy"],
        EditValue::String(copy_rel.as_str().to_owned()),
    );
    loaded.editor.set(
        &["outputs", name_str, "target"],
        EditValue::InlineTable(vec![(
            service.host.platform.as_str().to_owned(),
            EditValue::String(target.to_string()),
        )]),
    );
    let new_text = loaded.editor.to_text();

    if io::verify_manifest_text(&new_text, &loaded.origin, diags).is_err() {
        let _ = io::delete_created_copy(bound, journal, &copy_obs);
        return Err(diags.error(Diagnostic::new(
            codes::MANAGE_WRITE_FAILED,
            "edited manifest was invalid; created source copy was removed",
        )));
    }

    // Step 6: replace manifest; delete the created copy on failure.
    if let Err(err) = io::replace_manifest(bound, service.sync, journal, loaded, &new_text) {
        let cleanup_note = match io::delete_created_copy(bound, journal, &copy_obs) {
            Ok(()) => format!("created source copy {copy_path} was removed"),
            Err(del_err) => {
                format!("failed to remove created source copy {copy_path}: {del_err}")
            }
        };
        let code = if matches!(err.kind, FsErrorKind::Stale(_)) {
            codes::MANAGE_CONCURRENT_EDIT
        } else {
            codes::MANAGE_WRITE_FAILED
        };
        return Err(diags.error(
            Diagnostic::new(
                code,
                format!("failed to update manifest.toml: {err}; {cleanup_note}"),
            )
            .with_subject(Subject::Path(loaded.path.clone())),
        ));
    }

    Ok(OperationResult {
        output: output_name,
        changes: vec![
            FileChange {
                at: copy_path,
                kind: ChangeKind::Created,
            },
            FileChange {
                at: loaded.path.clone(),
                kind: ChangeKind::Modified,
            },
        ],
        unchanged: false,
    })
}

pub(super) fn update(
    service: &ManifestService<'_>,
    lock: &WriteLock,
    name: &OutputName,
    patch: OutputPropertyPatch,
    diags: &mut Diagnostics,
) -> Checked<OperationResult> {
    let bound = bind_lock(service, lock, diags)?;
    let mut loaded = io::load_manifest(&bound, service.layout, diags)?;

    // Step 1: locate output.
    let Some(def) = loaded.manifest.get(name) else {
        if loaded
            .manifest
            .removed_builtins()
            .any(|(removed, _)| removed == name)
        {
            return Err(diags.error(
                Diagnostic::new(
                    codes::MANAGE_BUILTIN_REMOVED,
                    format!("built-in output {:?} is marked removed", name.as_str()),
                )
                .with_subject(Subject::Output(name.clone()))
                .with_hint(format!(
                    "remove [builtin.{}] from manifest.toml before updating it",
                    name.as_str()
                )),
            ));
        }
        return Err(report_unknown_output(&loaded.manifest, name, diags));
    };

    let is_builtin = def.kind != OutputKind::User;
    let section = if is_builtin { "builtin" } else { "outputs" };
    let name_str = name.as_str();

    // Step 2: validate patch values (§5.4).
    if let PatchValue::Set(perms) = patch.permissions
        && perms.bits() & 0o400 == 0
    {
        return Err(diags.error(
            Diagnostic::new(
                codes::MANAGE_INVALID_PATCH,
                format!(
                    "permissions {perms} for output {name_str:?} must include owner read bit 0400"
                ),
            )
            .with_subject(Subject::Output(name.clone()))
            .with_hint("use a mode between 0400 and 0777"),
        ));
    }

    if !is_builtin && matches!(patch.source, PatchValue::Reset) {
        return Err(diags.error(
            Diagnostic::new(
                codes::MANAGE_INVALID_PATCH,
                format!(
                    "cannot reset required source (`template`/`copy`) on user output {name_str:?}"
                ),
            )
            .with_subject(Subject::Output(name.clone())),
        ));
    }

    if !is_builtin
        && patch
            .target
            .iter()
            .any(|(plat, val)| plat.is_none() && matches!(val, PatchValue::Reset))
    {
        return Err(diags.error(
            Diagnostic::new(
                codes::MANAGE_INVALID_PATCH,
                format!("cannot reset required `target` on user output {name_str:?}"),
            )
            .with_subject(Subject::Output(name.clone())),
        ));
    }

    // Step 3: apply `source`.
    match &patch.source {
        PatchValue::Keep => {}
        PatchValue::Set(SourceSpec::Template(tref)) => {
            let val = match tref {
                TemplateRef::Builtin(b) => format!("builtin:{}", b.name()),
                TemplateRef::User(p) => p.as_str().to_owned(),
            };
            loaded.editor.remove(&[section, name_str, "copy"]);
            loaded
                .editor
                .set(&[section, name_str, "template"], EditValue::String(val));
        }
        PatchValue::Set(SourceSpec::Verbatim(rel)) => {
            loaded.editor.remove(&[section, name_str, "template"]);
            loaded.editor.set(
                &[section, name_str, "copy"],
                EditValue::String(rel.as_str().to_owned()),
            );
        }
        PatchValue::Reset => {
            loaded.editor.remove(&[section, name_str, "template"]);
            loaded.editor.remove(&[section, name_str, "copy"]);
        }
    }

    // Step 4: apply `target`.
    for (plat_opt, val) in &patch.target {
        match (plat_opt, val) {
            (_, PatchValue::Keep) => {}
            (None, PatchValue::Set(raw)) => {
                if loaded.editor.has_table(&[section, name_str, "target"]) {
                    loaded.editor.remove(&[section, name_str, "target"]);
                }
                loaded.editor.set(
                    &[section, name_str, "target"],
                    EditValue::String(raw.as_str().to_owned()),
                );
            }
            (None, PatchValue::Reset) => {
                loaded.editor.remove(&[section, name_str, "target"]);
            }
            (Some(plat), PatchValue::Set(raw)) => {
                match loaded.editor.get(&[section, name_str, "target"]) {
                    Some(EditValue::String(old_str)) => {
                        if old_str != raw.as_str() {
                            let entries = ALL_PLATFORMS
                                .into_iter()
                                .map(|p| {
                                    let v = if p == *plat {
                                        raw.as_str()
                                    } else {
                                        old_str.as_str()
                                    };
                                    (p.as_str().to_owned(), EditValue::String(v.to_owned()))
                                })
                                .collect();
                            loaded.editor.set(
                                &[section, name_str, "target"],
                                EditValue::InlineTable(entries),
                            );
                        }
                    }
                    _ if loaded.editor.has_table(&[section, name_str, "target"]) => {
                        loaded.editor.set(
                            &[section, name_str, "target", plat.as_str()],
                            EditValue::String(raw.as_str().to_owned()),
                        );
                    }
                    _ => {
                        loaded.editor.set(
                            &[section, name_str, "target"],
                            EditValue::InlineTable(vec![(
                                plat.as_str().to_owned(),
                                EditValue::String(raw.as_str().to_owned()),
                            )]),
                        );
                    }
                }
            }
            (Some(plat), PatchValue::Reset) => {
                match loaded.editor.get(&[section, name_str, "target"]) {
                    Some(EditValue::String(old_str)) => {
                        let entries = ALL_PLATFORMS
                            .into_iter()
                            .filter(|p| *p != *plat)
                            .map(|p| (p.as_str().to_owned(), EditValue::String(old_str.clone())))
                            .collect();
                        loaded.editor.set(
                            &[section, name_str, "target"],
                            EditValue::InlineTable(entries),
                        );
                    }
                    _ if loaded.editor.has_table(&[section, name_str, "target"]) => {
                        loaded
                            .editor
                            .remove(&[section, name_str, "target", plat.as_str()]);
                        let target_empty = match loaded.editor.get(&[section, name_str, "target"]) {
                            None => true,
                            Some(EditValue::InlineTable(entries)) => entries.is_empty(),
                            Some(_) => false,
                        };
                        if target_empty {
                            if !is_builtin {
                                return Err(diags.error(
                                    Diagnostic::new(
                                        codes::MANAGE_INVALID_PATCH,
                                        format!(
                                            "cannot remove the only target platform on user output {name_str:?}"
                                        ),
                                    )
                                    .with_subject(Subject::Output(name.clone())),
                                ));
                            }
                            loaded.editor.remove(&[section, name_str, "target"]);
                        }
                    }
                    _ => {
                        if !is_builtin {
                            return Err(diags.error(
                                Diagnostic::new(
                                    codes::MANAGE_INVALID_PATCH,
                                    format!(
                                        "cannot reset required `target` on user output {name_str:?}"
                                    ),
                                )
                                .with_subject(Subject::Output(name.clone())),
                            ));
                        }
                    }
                }
            }
        }
    }

    // Step 5: apply `ownership`, `permissions`, `takeover`.
    match patch.ownership {
        PatchValue::Keep => {}
        PatchValue::Set(ownership) => {
            let val = match ownership {
                Ownership::Full => "full",
                Ownership::CreateOnly => "create-only",
            };
            loaded.editor.set(
                &[section, name_str, "ownership"],
                EditValue::String(val.to_owned()),
            );
        }
        PatchValue::Reset => {
            loaded.editor.remove(&[section, name_str, "ownership"]);
        }
    }

    match patch.permissions {
        PatchValue::Keep => {}
        PatchValue::Set(perms) => {
            loaded.editor.set(
                &[section, name_str, "permissions"],
                EditValue::String(perms.to_string()),
            );
        }
        PatchValue::Reset => {
            loaded.editor.remove(&[section, name_str, "permissions"]);
        }
    }

    match patch.takeover {
        PatchValue::Keep => {}
        PatchValue::Set(flag) => {
            loaded
                .editor
                .set(&[section, name_str, "takeover"], EditValue::Bool(flag));
        }
        PatchValue::Reset => {
            loaded.editor.remove(&[section, name_str, "takeover"]);
        }
    }

    // Remove an empty `[builtin.<name>]` table (§4.8 `update` step 5).
    if is_builtin && loaded.editor.has_table(&["builtin", name_str]) {
        let table_empty = matches!(
            loaded.editor.get(&["builtin", name_str]),
            Some(EditValue::InlineTable(entries)) if entries.is_empty()
        );
        if table_empty {
            loaded.editor.remove_table(&["builtin", name_str]);
        }
    }

    // Step 6: if nothing changed, do not write.
    let new_text = loaded.editor.to_text();
    if new_text == loaded.text {
        return Ok(OperationResult {
            output: name.clone(),
            changes: Vec::new(),
            unchanged: true,
        });
    }

    // Verify before writing.
    io::verify_manifest_text(&new_text, &loaded.origin, diags)?;

    let mut journal = open_journal(&bound, service, "update", diags)?;
    let write_res = io::replace_manifest(&bound, service.sync, &mut journal, &loaded, &new_text);
    journal.finish(diags);

    if let Err(err) = write_res {
        return Err(io::report_write_error(&err, "manifest.toml", diags));
    }

    Ok(OperationResult {
        output: name.clone(),
        changes: vec![FileChange {
            at: loaded.path,
            kind: ChangeKind::Modified,
        }],
        unchanged: false,
    })
}

pub(super) fn forget(
    service: &ManifestService<'_>,
    lock: &WriteLock,
    name: &OutputName,
    diags: &mut Diagnostics,
) -> Checked<OperationResult> {
    let bound = bind_lock(service, lock, diags)?;
    let mut loaded = io::load_manifest(&bound, service.layout, diags)?;

    // Step 1: load state file; fail without modifying anything when corrupt
    // or unreadable (REL-004).
    let state_path = service.state.path();
    let loaded_state = match service.state.load() {
        StateLoadResult::Loaded(state) => state,
        StateLoadResult::Corrupt { reason, line } => {
            let origin = Origin::Home(state_path.clone());
            let loc = match line {
                Some(line) => SourceLocation::at(origin, line, 1),
                None => SourceLocation::new(origin),
            };
            return Err(diags.error(
                Diagnostic::new(
                    codes::PREFLIGHT_STATE,
                    format!("state file {state_path} is corrupt: {reason}"),
                )
                .with_primary(loc)
                .with_subject(Subject::Path(state_path)),
            ));
        }
        StateLoadResult::Newer { format } => {
            return Err(diags.error(
                Diagnostic::new(
                    codes::PREFLIGHT_STATE,
                    format!("state file {state_path} uses unsupported newer format {format}"),
                )
                .with_primary(SourceLocation::new(Origin::Home(state_path.clone())))
                .with_subject(Subject::Path(state_path)),
            ));
        }
        StateLoadResult::Unreadable(err) => {
            return Err(diags.error(
                Diagnostic::new(
                    codes::PREFLIGHT_STATE,
                    format!("cannot read state file {state_path}: {err}"),
                )
                .with_primary(SourceLocation::new(Origin::Home(state_path.clone())))
                .with_subject(Subject::Path(state_path)),
            ));
        }
    };

    let output_def = loaded.manifest.get(name).cloned();

    // Collect all state records belonging to this output:
    // 1. Records with the same output name.
    // 2. When the output is still in the manifest and has a target on the
    //    current platform, records whose target location key matches and whose
    //    name does not belong to another output in the manifest.
    let mut matched_targets: Vec<HomePath> = loaded_state
        .file
        .by_output(name)
        .into_iter()
        .map(|rec| rec.target.clone())
        .collect();

    if let Some(def) = &output_def
        && let Some(raw_target) = def.targets.get(service.host.platform)
    {
        let expanded = match raw_target.value.expand(service.host) {
            Ok(path) => path,
            Err(err) => {
                return Err(diags.error(
                    Diagnostic::new(
                        codes::MANAGE_TARGET_UNAVAILABLE,
                        format!(
                            "cannot expand target {:?} for output {:?}: {err}",
                            raw_target.value.as_str(),
                            name.as_str()
                        ),
                    )
                    .with_primary(raw_target.at.clone())
                    .with_subject(Subject::Output(name.clone())),
                ));
            }
        };
        let target_key = match bound.observe().location_key(&expanded) {
            Ok(key) => key,
            Err(err) => {
                return Err(diags.error(
                    Diagnostic::new(
                        codes::MANAGE_TARGET_UNAVAILABLE,
                        format!(
                            "cannot inspect target {expanded} for output {:?}: {err}",
                            name.as_str()
                        ),
                    )
                    .with_subject(Subject::Output(name.clone()))
                    .with_subject(Subject::Path(expanded)),
                ));
            }
        };

        for rec in loaded_state.file.records() {
            if matched_targets.contains(&rec.target) {
                continue;
            }
            if loaded.manifest.get(&rec.output).is_some() {
                continue;
            }
            let rec_key = match bound.observe().location_key(&rec.target) {
                Ok(key) => key,
                Err(err) => {
                    return Err(diags.error(
                        Diagnostic::new(
                            codes::MANAGE_TARGET_UNAVAILABLE,
                            format!(
                                "cannot inspect recorded target {} for output {:?}: {err}",
                                rec.target,
                                name.as_str()
                            ),
                        )
                        .with_subject(Subject::Output(name.clone()))
                        .with_subject(Subject::Path(rec.target.clone())),
                    ));
                }
            };
            if rec_key.relation(&target_key) == Relation::Same {
                matched_targets.push(rec.target.clone());
            }
        }
    }

    // If the output is not in the manifest, we only resume when there are
    // `forget_pending` records left over from an interrupted step 3/4.
    if output_def.is_none() {
        let has_pending = matched_targets.iter().any(|t| {
            loaded_state
                .file
                .get(t)
                .is_some_and(|rec| rec.forget_pending)
        });
        if !has_pending {
            return Err(report_unknown_output(&loaded.manifest, name, diags));
        }
    }

    let mut journal = open_journal(&bound, service, "forget", diags)?;
    let result = forget_write(
        service,
        &bound,
        &mut journal,
        &mut loaded,
        loaded_state,
        output_def.as_ref().map(|d| d.kind),
        &matched_targets,
        name,
        diags,
    );
    journal.finish(diags);
    result
}

#[allow(clippy::too_many_arguments)]
fn forget_write(
    service: &ManifestService<'_>,
    bound: &BoundFs<'_>,
    journal: &mut TempJournal<'_>,
    loaded: &mut LoadedManifest,
    mut current_state: crate::state::LoadedState,
    output_kind: Option<OutputKind>,
    matched_targets: &[HomePath],
    name: &OutputName,
    diags: &mut Diagnostics,
) -> Checked<OperationResult> {
    let state_path = service.state.path();
    let mut state_modified = false;
    let mut manifest_modified = false;

    // Step 2: mark records `forget_pending = true` and normalize their name
    // before touching the manifest (§4.8, §5.13).
    let needs_pending_commit = matched_targets.iter().any(|t| {
        current_state
            .file
            .get(t)
            .is_some_and(|rec| !rec.forget_pending || rec.output != *name)
    });
    if needs_pending_commit {
        let mut pending_state = current_state.file.clone();
        for target in matched_targets {
            if let Some(mut rec) = pending_state.get(target).cloned() {
                rec.forget_pending = true;
                rec.output = name.clone();
                pending_state.put(rec);
            }
        }
        let temp = match journal.stage(&state_path) {
            Ok(temp) => temp,
            Err(err) => return Err(io::report_write_error(&err, "state file temp", diags)),
        };
        current_state = match service
            .state
            .commit(bound, &current_state, &pending_state, temp)
        {
            Ok(next) => next,
            Err(err) => return Err(io::report_write_error(&err, "state file", diags)),
        };
        state_modified = true;
    }

    // Step 3: update and replace manifest if the output is still declared.
    if let Some(kind) = output_kind {
        let name_str = name.as_str();
        if kind == OutputKind::User {
            loaded.editor.remove_table(&["outputs", name_str]);
        } else {
            if let Some(EditValue::InlineTable(entries)) = loaded.editor.get(&["builtin", name_str])
            {
                for (key, _) in entries {
                    if key != "removed" {
                        loaded.editor.remove(&["builtin", name_str, &key]);
                    }
                }
            }
            loaded
                .editor
                .set(&["builtin", name_str, "removed"], EditValue::Bool(true));
        }

        let new_text = loaded.editor.to_text();
        io::verify_manifest_text(&new_text, &loaded.origin, diags)?;

        if let Err(err) = io::replace_manifest(bound, service.sync, journal, loaded, &new_text) {
            return Err(io::report_write_error(&err, "manifest.toml", diags));
        }
        manifest_modified = true;
    }

    // Step 4: delete matched records and commit the state file.
    if !matched_targets.is_empty() {
        let mut final_state = current_state.file.clone();
        for target in matched_targets {
            final_state.remove(target);
        }
        let temp = match journal.stage(&state_path) {
            Ok(temp) => temp,
            Err(err) => return Err(io::report_write_error(&err, "state file temp", diags)),
        };
        if let Err(err) = service
            .state
            .commit(bound, &current_state, &final_state, temp)
        {
            return Err(io::report_write_error(&err, "state file", diags));
        }
        state_modified = true;
    }

    let mut changes = Vec::new();
    if manifest_modified {
        changes.push(FileChange {
            at: loaded.path.clone(),
            kind: ChangeKind::Modified,
        });
    }
    if state_modified {
        changes.push(FileChange {
            at: state_path,
            kind: ChangeKind::Modified,
        });
    }

    Ok(OperationResult {
        output: name.clone(),
        changes,
        unchanged: false,
    })
}

fn bind_lock<'a>(
    service: &ManifestService<'a>,
    lock: &'a WriteLock,
    diags: &mut Diagnostics,
) -> Checked<BoundFs<'a>> {
    lock.bind(service.fs)
        .map_err(|err| io::report_write_error(&err, "write lock", diags))
}

fn open_journal<'a>(
    bound: &'a BoundFs<'a>,
    service: &ManifestService<'_>,
    op_id: &str,
    diags: &mut Diagnostics,
) -> Checked<TempJournal<'a>> {
    TempJournal::open(bound, service.layout.state(), op_id)
        .map_err(|err| io::report_write_error(&err, "temp journal", diags))
}

fn report_unknown_output(
    manifest: &crate::config::Manifest,
    name: &OutputName,
    diags: &mut Diagnostics,
) -> crate::diag::Reported {
    let similar = names::similar_names(
        name.as_str(),
        manifest.outputs().map(|out| out.name.as_str()),
    );
    let mut diag = Diagnostic::new(
        codes::MANAGE_UNKNOWN_OUTPUT,
        format!("unknown output {:?}", name.as_str()),
    )
    .with_subject(Subject::Output(name.clone()));
    if !similar.is_empty() {
        diag = diag.with_hint(format!("did you mean {}?", similar.join(", ")));
    }
    diags.error(diag)
}
