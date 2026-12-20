//! `ConfigLoader` and `parse_manifest` (SDS §4.3).

use std::collections::{BTreeMap, BTreeSet};

use super::builtin;
use super::local::parse_local;
use super::manifest::parse_manifest_full;
use super::module::parse_module_file;
use super::parse::{MAX_CONFIG_BYTES, decode_utf8, report_read_failed};
use super::profile_loader::parse_profile;
use super::{
    Assignment, ConfigLoader, EffectiveConfig, LoadedFile, LocalSettings, Manifest, ModuleDecl,
    ModuleSet, Profile,
};
use crate::diag::{Checked, Diagnostic, Diagnostics, Origin, SourceLocation, Subject, codes};
use crate::layout::Layout;
use crate::name::ModuleName;
use crate::path::{HomePath, SourceRelPath};
use crate::ports::{EntryKind, FsErrorKind, FsObserve};

pub(super) fn load_local(
    loader: &ConfigLoader<'_>,
    config_dir: &HomePath,
    diags: &mut Diagnostics,
) -> Checked<LocalSettings> {
    let path = config_dir.join_known("local.toml");
    let origin = Origin::Home(path.clone());
    let (bytes, observation) = match loader.fs.read_file(&path, MAX_CONFIG_BYTES) {
        Ok(res) => res,
        Err(err) if err.kind == FsErrorKind::NotFound => return Ok(LocalSettings::default()),
        Err(err) => return Err(report_read_failed(&err, &origin, diags)),
    };
    let text = decode_utf8(&bytes, &origin, diags)?;
    let mut settings = parse_local(&text, &origin, diags)?;
    settings.file = Some(LoadedFile {
        origin,
        text,
        observation,
    });
    Ok(settings)
}

pub(super) fn load_layout(
    loader: &ConfigLoader<'_>,
    diags: &mut Diagnostics,
) -> Checked<(LocalSettings, Layout)> {
    let config_dir = Layout::config_dir(loader.host, diags)?;
    let local = load_local(loader, &config_dir, diags)?;
    let layout = Layout::resolve(loader.host, local.source.as_ref(), diags)?;
    Ok((local, layout))
}

pub(super) fn load(
    loader: &ConfigLoader<'_>,
    layout: &Layout,
    diags: &mut Diagnostics,
) -> EffectiveConfig {
    let mut broken: BTreeSet<Origin> = BTreeSet::new();

    // 1. manifest.toml
    let manifest_origin = source_origin("manifest.toml");
    let mut manifest = Manifest::default();
    let mut manifest_file: Option<LoadedFile> = None;
    let mut declared_with_errors = BTreeSet::new();

    match loader.fs.read_file(&layout.manifest(), MAX_CONFIG_BYTES) {
        Ok((bytes, observation)) => match decode_utf8(&bytes, &manifest_origin, diags) {
            Ok(text) => {
                let parsed = parse_manifest_full(&text, &manifest_origin, diags);
                if parsed.had_error {
                    broken.insert(manifest_origin.clone());
                }
                manifest = parsed.manifest;
                declared_with_errors = parsed.declared_with_errors;
                manifest_file = Some(LoadedFile {
                    origin: manifest_origin,
                    text,
                    observation,
                });
            }
            Err(_) => {
                broken.insert(manifest_origin);
            }
        },
        Err(err) if err.kind == FsErrorKind::NotFound => {
            diags.error(
                Diagnostic::new(
                    codes::CONFIG_MISSING_MANIFEST,
                    format!(
                        "manifest.toml not found in source directory {}",
                        layout.source()
                    ),
                )
                .with_primary(SourceLocation::new(manifest_origin.clone()))
                .with_subject(Subject::Path(layout.source().clone())),
            );
            broken.insert(manifest_origin);
        }
        Err(err) => {
            report_read_failed(&err, &manifest_origin, diags);
            broken.insert(manifest_origin);
        }
    }

    // 2. modules/**/*.toml (merged with built-in modules)
    let mut modules_map: BTreeMap<ModuleName, ModuleDecl> = builtin::modules()
        .iter()
        .map(|m| (m.name.clone(), m.clone()))
        .collect();
    let mut assignments: Vec<Assignment> = Vec::new();
    let mut user_decls: BTreeMap<ModuleName, Vec<ModuleDecl>> = BTreeMap::new();

    let module_files = collect_module_files(loader.fs, &layout.modules(), &mut broken, diags);
    for (rel, path) in module_files {
        let origin = Origin::Source(rel);
        match loader.fs.read_file(&path, MAX_CONFIG_BYTES) {
            Ok((bytes, _obs)) => match decode_utf8(&bytes, &origin, diags) {
                Ok(text) => {
                    let parsed = parse_module_file(&text, &origin, false, diags);
                    if parsed.had_error {
                        broken.insert(origin);
                    }
                    assignments.extend(parsed.assignments);
                    for decl in parsed.modules {
                        user_decls.entry(decl.name.clone()).or_default().push(decl);
                    }
                }
                Err(_) => {
                    broken.insert(origin);
                }
            },
            Err(err) => {
                report_read_failed(&err, &origin, diags);
                broken.insert(origin);
            }
        }
    }

    for (name, decls) in user_decls {
        if decls.len() > 1 {
            let mut diag = Diagnostic::new(
                codes::CONFIG_DUPLICATE_MODULE,
                format!("module {name:?} is declared in multiple files"),
            )
            .with_primary(decls[0].declared_at.clone())
            .with_subject(Subject::Module(name));
            broken.insert(decls[0].declared_at.origin.clone());
            for extra in &decls[1..] {
                diag = diag.with_related(extra.declared_at.clone(), "also declared here");
                broken.insert(extra.declared_at.origin.clone());
            }
            diags.error(diag);
        } else if let Some(decl) = decls.into_iter().next() {
            modules_map.insert(name, decl);
        }
    }

    // 3. profile.toml
    let profile_origin = source_origin("profile.toml");
    let mut profile = Profile::default();
    match loader.fs.read_file(&layout.profile(), MAX_CONFIG_BYTES) {
        Ok((bytes, _obs)) => match decode_utf8(&bytes, &profile_origin, diags) {
            Ok(text) => {
                let (p, p_err) = parse_profile(&text, &profile_origin, diags);
                if p_err {
                    broken.insert(profile_origin);
                }
                profile = p;
            }
            Err(_) => {
                broken.insert(profile_origin);
            }
        },
        Err(err) if err.kind == FsErrorKind::NotFound => {}
        Err(err) => {
            report_read_failed(&err, &profile_origin, diags);
            broken.insert(profile_origin);
        }
    }

    EffectiveConfig {
        manifest,
        modules: ModuleSet::new(modules_map.into_values()),
        profile,
        assignments,
        manifest_file,
        broken,
        declared_with_errors,
    }
}

pub(super) fn parse_manifest(
    text: &str,
    origin: &Origin,
    diags: &mut Diagnostics,
) -> Checked<Manifest> {
    super::manifest::parse_manifest(text, origin, diags)
}

fn source_origin(rel: &str) -> Origin {
    match SourceRelPath::parse(rel) {
        Ok(p) => Origin::Source(p),
        Err(_) => unreachable!("fixed source file names are valid relative paths"),
    }
}

/// Recursively collects all `*.toml` files under `modules/`, sorted by their
/// relative path. Missing `modules/` is not an error (§4.3).
fn collect_module_files(
    fs: &dyn FsObserve,
    modules_dir: &HomePath,
    broken: &mut BTreeSet<Origin>,
    diags: &mut Diagnostics,
) -> Vec<(SourceRelPath, HomePath)> {
    let mut out = Vec::new();
    walk_modules_dir(fs, modules_dir, "modules", true, &mut out, broken, diags);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn walk_modules_dir(
    fs: &dyn FsObserve,
    dir: &HomePath,
    rel_prefix: &str,
    allow_missing: bool,
    out: &mut Vec<(SourceRelPath, HomePath)>,
    broken: &mut BTreeSet<Origin>,
    diags: &mut Diagnostics,
) {
    let mut entries = match fs.list_dir(dir) {
        Ok(entries) => entries,
        Err(err) if allow_missing && err.kind == FsErrorKind::NotFound => return,
        Err(err) => {
            let origin = source_origin(rel_prefix);
            report_read_failed(&err, &origin, diags);
            broken.insert(origin);
            return;
        }
    };
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    for entry in entries {
        let child_rel = format!("{rel_prefix}/{}", entry.name);
        let Ok(child_path) = dir.join(&entry.name) else {
            continue;
        };
        match entry.kind {
            EntryKind::Directory => {
                walk_modules_dir(fs, &child_path, &child_rel, false, out, broken, diags);
            }
            EntryKind::Regular => {
                if entry.name.ends_with(".toml")
                    && let Ok(src_rel) = SourceRelPath::parse(&child_rel)
                {
                    out.push((src_rel, child_path));
                }
            }
            EntryKind::Symlink | EntryKind::Other(_) => {
                // Report unreadable `.toml` links/specials when read_file runs.
                if entry.name.ends_with(".toml")
                    && let Ok(src_rel) = SourceRelPath::parse(&child_rel)
                {
                    out.push((src_rel, child_path));
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::config::schema::{self, FileKind};

    /// SDS §9.9: every schema example must parse with zero diagnostics.
    #[test]
    fn schema_examples_parse_with_zero_diagnostics() {
        let mut diags = Diagnostics::new();
        let manifest_origin = source_origin("manifest.toml");
        let parsed_manifest = parse_manifest(
            schema::example(FileKind::Manifest),
            &manifest_origin,
            &mut diags,
        );
        assert!(
            parsed_manifest.is_ok() && diags.is_empty(),
            "manifest example diagnostics: {:?}",
            diags.iter().collect::<Vec<_>>()
        );

        let mod_origin = source_origin("modules/colors.toml");
        let parsed_mod = parse_module_file(
            schema::example(FileKind::Module),
            &mod_origin,
            false,
            &mut diags,
        );
        assert!(
            !parsed_mod.had_error && diags.is_empty(),
            "module example diagnostics: {:?}",
            diags.iter().collect::<Vec<_>>()
        );

        let profile_origin = source_origin("profile.toml");
        let (profile, profile_err) = parse_profile(
            schema::example(FileKind::Profile),
            &profile_origin,
            &mut diags,
        );
        assert!(
            !profile_err && diags.is_empty() && profile.rules.len() == 3,
            "profile example diagnostics: {:?}",
            diags.iter().collect::<Vec<_>>()
        );

        let local_origin = Origin::Home(HomePath::parse(".config/rosamta/local.toml").unwrap());
        let local = parse_local(schema::example(FileKind::Local), &local_origin, &mut diags);
        assert!(
            local.is_ok() && diags.is_empty(),
            "local example diagnostics: {:?}",
            diags.iter().collect::<Vec<_>>()
        );
    }
}
