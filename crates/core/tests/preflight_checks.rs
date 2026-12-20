//! Integration tests for `PreflightChecker` with `MemFs` and the real
//! config/resolve/template/state loaders (SDS §4.6, USE-004).

#![allow(clippy::unwrap_used, reason = "integration tests")]

use std::collections::BTreeMap;
use std::path::PathBuf;

use rosamta_core::config::ConfigLoader;
use rosamta_core::diag::{Diagnostics, codes};
use rosamta_core::host::{HostContext, Platform};
use rosamta_core::layout::Layout;
use rosamta_core::path::HomePath;
use rosamta_core::plan::{TargetEntry, TargetSet};
use rosamta_core::ports::{FsObserve, NoSync};
use rosamta_core::preflight::{AnalysisContext, PreflightChecker};
use rosamta_core::resolve::ValueResolver;
use rosamta_core::state::StateStore;
use rosamta_core::template::{RenderLimits, SourceLoader, TemplateEngine};
use rosamta_testkit::MemFs;

const SOURCE: &str = ".local/share/rosamta";

fn linux_host() -> HostContext {
    HostContext::new(
        Platform::Linux,
        "workstation".into(),
        PathBuf::from("/home/u"),
        vec![],
    )
}

fn default_layout() -> Layout {
    Layout::new(
        HomePath::parse(SOURCE).unwrap(),
        HomePath::parse(".config/rosamta").unwrap(),
        HomePath::parse(".local/state/rosamta").unwrap(),
    )
    .unwrap()
}

/// Builds a `TargetSet` directly via `FsObserve::location_key` (without
/// calling `Planner::targets`, which is implemented in parallel).
fn build_targets(
    fs: &dyn FsObserve,
    host: &HostContext,
    layout: &Layout,
    config: &rosamta_core::config::EffectiveConfig,
    enabled: &rosamta_core::config::EnabledOutputs,
) -> TargetSet {
    let mut entries = Vec::new();
    for (name, _) in enabled.iter() {
        let targets = config.manifest.get(name).map(|d| &d.targets).or_else(|| {
            config
                .manifest
                .broken_targets()
                .find(|(n, _)| *n == name)
                .map(|(_, t)| t)
        });
        let Some(targets) = targets else {
            continue;
        };
        let Some(raw) = targets.get(host.platform) else {
            continue;
        };
        let Ok(path) = raw.value.expand(host) else {
            continue;
        };
        let key = fs.location_key(&path);
        entries.push(TargetEntry {
            output: name.clone(),
            path,
            declared_at: raw.at.clone(),
            key,
        });
    }
    let reserved = layout
        .reserved()
        .into_iter()
        .filter_map(|r| fs.location_key(r.path()).ok().map(|k| (r, k)))
        .collect();
    TargetSet { entries, reserved }
}

#[test]
fn use_004_reports_manifest_error_bad_value_and_target_collision_together() {
    let fs = MemFs::new();
    let host = linux_host();
    let layout = default_layout();

    // Manifest has:
    // 1. `bad_perm`: invalid permissions ("0200", missing owner read bit) -> config.invalid-value,
    //    but its target "~/.config/shared.conf" is still kept in `broken_targets` (USE-004).
    // 2. `good_out`: valid output with the SAME target "~/.config/shared.conf".
    fs.write_file(
        &format!("{SOURCE}/manifest.toml"),
        br#"
[outputs.bad_perm]
copy = "files/a"
target = "~/.config/shared.conf"
permissions = "0200"

[outputs.good_out]
copy = "files/a"
target = "~/.config/shared.conf"
"#,
    );
    fs.write_file(&format!("{SOURCE}/files/a"), b"content\n");
    fs.write_file(
        &format!("{SOURCE}/profile.toml"),
        br#"
[[rules]]
enable = ["bad_perm", "good_out"]
"#,
    );
    fs.write_file(
        &format!("{SOURCE}/modules/colors.toml"),
        br#"
[values.theme]
foreground = "not-a-color"
"#,
    );

    let mut diags = Diagnostics::new();
    let loader = ConfigLoader::new(&fs, &host);
    let local = loader.load_local(layout.config(), &mut diags).unwrap();
    let config = loader.load(&layout, &mut diags);
    assert!(!config.is_complete());

    let state = StateStore::new(&fs, &layout, &NoSync).load();
    let values = ValueResolver::resolve(&config, &host, &local, &mut diags);
    let enabled = config.profile.enabled(&host, &local);

    let engine = TemplateEngine::new(RenderLimits::default());
    let src_loader = SourceLoader::new(&fs, &layout, &engine);
    let mut sources = BTreeMap::new();
    for (name, _) in enabled.iter() {
        if let Some(def) = config.manifest.get(name)
            && let Ok(loaded) = src_loader.load(def, None, &mut diags)
        {
            sources.insert(name.clone(), loaded);
        }
    }

    let targets = build_targets(&fs, &host, &layout, &config, &enabled);
    let ctx = AnalysisContext {
        host: &host,
        layout: &layout,
        local: &local,
        config: &config,
        values: &values,
        enabled: &enabled,
        sources: &sources,
        state: &state,
    };

    let r1 = PreflightChecker::check_inputs(&ctx, &mut diags);
    let r2 = PreflightChecker::check_targets(&ctx, &targets, &mut diags);

    assert!(r1.is_err());
    assert!(r2.is_err());
    // All three USE-004 error classes reported in one run:
    assert!(diags.contains(codes::CONFIG_INVALID_VALUE));
    assert!(diags.contains(codes::PREFLIGHT_INVALID_VALUE));
    assert!(diags.contains(codes::PREFLIGHT_COLLISION));
    // `bad_perm` is in `declared_with_errors`, so no spurious unknown-output warning:
    assert!(!diags.contains(codes::PREFLIGHT_UNKNOWN_OUTPUT));
}

#[test]
fn memfs_detects_linked_parent_and_reserved_target_via_location_key() {
    let fs = MemFs::new();
    let host = linux_host();
    let layout = default_layout();

    fs.symlink(".linked", "/tmp/somewhere");
    fs.write_file(
        &format!("{SOURCE}/manifest.toml"),
        br#"
[outputs.via_link]
copy = "files/a"
target = "~/.linked/app.conf"

[outputs.in_source]
copy = "files/a"
target = "~/.local/share/rosamta/evil.conf"
"#,
    );
    fs.write_file(&format!("{SOURCE}/files/a"), b"ok\n");
    fs.write_file(
        &format!("{SOURCE}/profile.toml"),
        br#"
[[rules]]
enable = ["via_link", "in_source"]
"#,
    );

    let mut diags = Diagnostics::new();
    let loader = ConfigLoader::new(&fs, &host);
    let local = loader.load_local(layout.config(), &mut diags).unwrap();
    let config = loader.load(&layout, &mut diags);
    let state = StateStore::new(&fs, &layout, &NoSync).load();
    let values = ValueResolver::resolve(&config, &host, &local, &mut diags);
    let enabled = config.profile.enabled(&host, &local);

    let engine = TemplateEngine::new(RenderLimits::default());
    let src_loader = SourceLoader::new(&fs, &layout, &engine);
    let mut sources = BTreeMap::new();
    for (name, _) in enabled.iter() {
        if let Some(def) = config.manifest.get(name)
            && let Ok(loaded) = src_loader.load(def, None, &mut diags)
        {
            sources.insert(name.clone(), loaded);
        }
    }

    let targets = build_targets(&fs, &host, &layout, &config, &enabled);
    let ctx = AnalysisContext {
        host: &host,
        layout: &layout,
        local: &local,
        config: &config,
        values: &values,
        enabled: &enabled,
        sources: &sources,
        state: &state,
    };

    assert!(PreflightChecker::check_inputs(&ctx, &mut diags).is_ok());
    assert!(PreflightChecker::check_targets(&ctx, &targets, &mut diags).is_err());
    assert!(diags.contains(codes::PREFLIGHT_LINKED_PARENT));
    assert!(diags.contains(codes::PREFLIGHT_RESERVED));
}
