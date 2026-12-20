//! Unit tests for `PreflightChecker` covering every row of SDS §4.6.

#![allow(clippy::unwrap_used, reason = "unit tests")]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use super::{AnalysisContext, PreflightChecker};
use crate::config::{
    Assignment, EffectiveConfig, EnabledOutputs, FieldDecl, FieldType, FieldValue, LocalSettings,
    ModuleDecl, OutputDefinition, OutputKind, Ownership, PlatformTargets, ProfileRule, RawValue,
    SourceSpec, TemplateRef, builtin,
};
use crate::diag::{
    DiagCode, Diagnostics, Located, Origin, Severity, SourceLocation, Subject, codes,
};
use crate::host::{HostContext, Platform};
use crate::layout::{Layout, Reserved};
use crate::name::{FieldName, Tag};
use crate::path::{HomePath, RawPath, SourceRelPath};
use crate::plan::{
    Action, ApplyPlan, Choice, Disposition, ItemOrigin, PlanItem, RetainReason, TargetEntry,
    TargetSet,
};
use crate::ports::{
    EntryKind, EntryState, FileId, FsError, FsErrorKind, LocationKey, Observation, OtherKind,
};
use crate::resolve::{ResolvedValues, ValueResolver};
use crate::state::{LoadedState, StateLoadResult};
use crate::template::{LoadedSource, RenderLimits, TemplateEngine, TemplateMeta, TemplateText};

fn src_loc(file: &str, line: u32) -> SourceLocation {
    SourceLocation::at(Origin::Source(SourceRelPath::parse(file).unwrap()), line, 1)
}

fn home_loc(file: &str, line: u32) -> SourceLocation {
    SourceLocation::at(Origin::Home(HomePath::parse(file).unwrap()), line, 1)
}

fn linux_host() -> HostContext {
    HostContext::new(
        Platform::Linux,
        "workbox".into(),
        PathBuf::from("/home/u"),
        vec![],
    )
}

fn default_layout() -> Layout {
    Layout::new(
        HomePath::parse(".local/share/rosamta").unwrap(),
        HomePath::parse(".config/rosamta").unwrap(),
        HomePath::parse(".local/state/rosamta").unwrap(),
    )
    .unwrap()
}

fn empty_state(layout: &Layout) -> StateLoadResult {
    StateLoadResult::Loaded(LoadedState::empty_for_tests(layout.state_file()))
}

fn state_with_dir_id(layout: &Layout, dev: u64, ino: u64) -> LoadedState {
    LoadedState {
        file: Default::default(),
        observation: Observation::missing_for_tests(
            layout.state_file(),
            vec![FileId::unix(dev, ino)],
        ),
    }
}

fn raw_path(s: &str, file: &str, line: u32) -> Located<RawPath> {
    Located::new(RawPath::parse(s).unwrap(), src_loc(file, line))
}

fn user_output(name: &str, targets: PlatformTargets, line: u32) -> OutputDefinition {
    let at = src_loc("manifest.toml", line);
    OutputDefinition {
        name: name.parse().unwrap(),
        kind: OutputKind::User,
        declared_at: at.clone(),
        source: Located::new(
            SourceSpec::Verbatim(SourceRelPath::parse("files/a").unwrap()),
            at.clone(),
        ),
        targets,
        ownership: Located::new(Ownership::Full, at.clone()),
        permissions: None,
        takeover: Located::new(false, at),
    }
}

fn template_output(name: &str, target: &str, line: u32) -> OutputDefinition {
    let at = src_loc("manifest.toml", line);
    OutputDefinition {
        name: name.parse().unwrap(),
        kind: OutputKind::User,
        declared_at: at.clone(),
        source: Located::new(
            SourceSpec::Template(TemplateRef::User(
                SourceRelPath::parse("templates/app.j2").unwrap(),
            )),
            at.clone(),
        ),
        targets: PlatformTargets::new(
            Some(raw_path(target, "manifest.toml", line + 1)),
            None,
            None,
        ),
        ownership: Located::new(Ownership::Full, at.clone()),
        permissions: None,
        takeover: Located::new(false, at),
    }
}

fn compile_template(text: &str) -> LoadedSource {
    let engine = TemplateEngine::new(RenderLimits::default());
    let mut diags = Diagnostics::new();
    let compiled = engine
        .compile(
            TemplateText {
                origin: Origin::Source(SourceRelPath::parse("templates/app.j2").unwrap()),
                text: text.to_owned(),
                observation: None,
            },
            &mut diags,
        )
        .unwrap();
    assert!(diags.is_empty());
    LoadedSource::Template(compiled)
}

fn verbatim_source() -> LoadedSource {
    LoadedSource::verbatim_for_tests(
        b"hello".to_vec(),
        Observation::missing_for_tests(
            HomePath::parse(".local/share/rosamta/files/a").unwrap(),
            vec![],
        ),
    )
}

fn builtin_config_builder() -> crate::config::EffectiveConfigBuilder {
    let mut b = EffectiveConfig::builder();
    for m in builtin::modules().iter() {
        b = b.module(m.clone());
    }
    b
}

fn field_decl(name: &str, ty: FieldType, required: bool, line: u32) -> (FieldName, FieldDecl) {
    let fname: FieldName = name.parse().unwrap();
    (
        fname.clone(),
        FieldDecl {
            name: fname,
            ty,
            required,
            description: None,
            default: None,
            declared_at: src_loc("modules/custom.toml", line),
        },
    )
}

fn user_module(
    name: &str,
    version: Option<u32>,
    fields: Vec<(FieldName, FieldDecl)>,
) -> ModuleDecl {
    ModuleDecl {
        name: name.parse().unwrap(),
        builtin: false,
        version,
        fields: fields.into_iter().collect(),
        declared_at: src_loc("modules/custom.toml", 1),
    }
}

fn assign(field: &str, value: RawValue, file: &str, line: u32) -> Assignment {
    let at = src_loc(file, line);
    Assignment {
        field: field.parse().unwrap(),
        value: Located::new(value, at.clone()),
        key_at: at,
    }
}

fn local_assign(field: &str, value: RawValue, line: u32) -> Assignment {
    let at = home_loc(".config/rosamta/local.toml", line);
    Assignment {
        field: field.parse().unwrap(),
        value: Located::new(value, at.clone()),
        key_at: at,
    }
}

fn rule(
    index: usize,
    os: Option<Platform>,
    enable: &[&str],
    values: Vec<Assignment>,
) -> ProfileRule {
    ProfileRule {
        id: None,
        index,
        os,
        hostname: None,
        tags: BTreeSet::new(),
        enable: enable
            .iter()
            .enumerate()
            .map(|(i, n)| {
                Located::new(
                    n.parse().unwrap(),
                    src_loc("profile.toml", (index * 10 + i + 2) as u32),
                )
            })
            .collect(),
        values,
        declared_at: src_loc("profile.toml", (index * 10 + 1) as u32),
    }
}

fn key(existing: &[u64], missing: &[&str]) -> LocationKey {
    LocationKey::new(
        existing.iter().map(|&n| FileId::unix(1, n)).collect(),
        missing.iter().map(|s| (*s).to_owned()).collect(),
    )
}

#[test]
fn check_inputs_happy_path_builds_normalized_template_values() {
    let host = linux_host();
    let layout = default_layout();
    let mut tags = BTreeSet::new();
    tags.insert("laptop".parse::<Tag>().unwrap());
    let local = LocalSettings {
        tags,
        values: vec![local_assign(
            "theme.foreground",
            RawValue::String("#FF8000".into()),
            4,
        )],
        ..LocalSettings::default()
    };

    let config = builtin_config_builder()
        .output(template_output("app", "~/.config/app.conf", 1))
        .rule(rule(0, None, &["app"], vec![]))
        .build();

    let mut diags = Diagnostics::new();
    let values = ValueResolver::resolve(&config, &host, &local, &mut diags);
    let enabled = config.profile.enabled(&host, &local);
    let mut sources = BTreeMap::new();
    sources.insert(
        "app".parse().unwrap(),
        compile_template(
            "{#- rosamta\n[requires]\ntheme = 1\n-#}\nfg={{ theme.foreground }} host={{ host.os }}\n",
        ),
    );
    let state = empty_state(&layout);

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

    let tv = PreflightChecker::check_inputs(&ctx, &mut diags).unwrap();
    assert!(diags.is_empty());
    assert_eq!(
        tv.get(&"theme.foreground".parse().unwrap()),
        Some(Some(&FieldValue::Color([0xff, 0x80, 0x00])))
    );
    // Optional field with no value becomes Some(None).
    assert_eq!(tv.get(&"theme.cursor".parse().unwrap()), Some(None));
    assert_eq!(tv.host().os, Platform::Linux);
    assert_eq!(tv.host().hostname, "workbox");
    assert!(tv.host().tags.contains(&"laptop".parse::<Tag>().unwrap()));
}

#[test]
fn check_inputs_state_table_distinguishes_corrupt_newer_and_unreadable() {
    let host = linux_host();
    let layout = default_layout();
    let local = LocalSettings::default();
    let config = builtin_config_builder().build();
    let values = ValueResolver::resolve(&config, &host, &local, &mut Diagnostics::new());
    let enabled = EnabledOutputs::default();
    let sources = BTreeMap::new();

    let cases: Vec<(&str, StateLoadResult, &str, Option<u32>)> = vec![
        (
            "corrupt",
            StateLoadResult::Corrupt {
                reason: "invalid json".into(),
                line: Some(4),
            },
            "corrupt",
            Some(4),
        ),
        ("newer", StateLoadResult::Newer { format: 2 }, "newer", None),
        (
            "unreadable",
            StateLoadResult::Unreadable(FsError::new(
                FsErrorKind::PermissionDenied,
                layout.state_file(),
            )),
            "cannot read",
            None,
        ),
        (
            "unreadable_link",
            StateLoadResult::Unreadable(FsError::new(
                FsErrorKind::LinkInPath {
                    component: layout.state().clone(),
                    points_to: Some("/tmp/x".into()),
                },
                layout.state_file(),
            )),
            "cannot read",
            None,
        ),
    ];

    let mut messages = BTreeMap::new();
    for (label, state, expected_substr, expected_line) in cases {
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
        let mut diags = Diagnostics::new();
        assert!(
            PreflightChecker::check_inputs(&ctx, &mut diags).is_err(),
            "{label}"
        );
        let d = diags.iter().next().unwrap();
        assert_eq!(d.code, codes::PREFLIGHT_STATE, "{label}");
        assert!(
            d.message.contains(expected_substr),
            "{label}: {:?}",
            d.message
        );
        assert_eq!(
            d.primary.as_ref().and_then(|p| p.line),
            expected_line,
            "{label}"
        );
        assert_eq!(
            d.subjects,
            vec![Subject::Path(layout.state_file())],
            "{label}"
        );
        messages.insert(label, d.message.clone());
    }
    assert_ne!(messages["corrupt"], messages["newer"]);
}

#[test]
fn check_inputs_rejects_user_modules_named_like_builtins_or_globals() {
    let host = linux_host();
    let layout = default_layout();
    let local = LocalSettings::default();
    let state = empty_state(&layout);
    let enabled = EnabledOutputs::default();
    let sources = BTreeMap::new();

    let mut bad_names: Vec<&str> = vec!["theme", "font", "shellrc", "terminal"];
    bad_names.extend_from_slice(TemplateEngine::global_names());
    for bad_name in bad_names {
        let config = builtin_config_builder()
            .module(user_module(bad_name, Some(1), vec![]))
            .build();
        let values = ValueResolver::resolve(&config, &host, &local, &mut Diagnostics::new());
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
        let mut diags = Diagnostics::new();
        assert!(
            PreflightChecker::check_inputs(&ctx, &mut diags).is_err(),
            "{bad_name}"
        );
        let d = diags
            .iter()
            .find(|d| d.code == codes::PREFLIGHT_MODULE_NAME)
            .unwrap();
        assert!(d.primary.is_some());
        assert_eq!(
            d.subjects,
            vec![Subject::Module(bad_name.parse().unwrap())],
            "{bad_name}"
        );
    }
}

#[test]
fn check_inputs_unknown_field_reports_similar_name_hints() {
    let host = linux_host();
    let layout = default_layout();
    let state = empty_state(&layout);
    let enabled = EnabledOutputs::default();
    let sources = BTreeMap::new();

    let cases = [
        ("thme.foreground", "theme"),
        ("theme.forground", "foreground"),
        ("font.siz", "size"),
    ];
    for (bad_field, expected_suggestion) in cases {
        let config = builtin_config_builder()
            .assignment(assign(
                bad_field,
                RawValue::String("#112233".into()),
                "modules/vals.toml",
                5,
            ))
            .build();
        let local = LocalSettings::default();
        let values = ValueResolver::resolve(&config, &host, &local, &mut Diagnostics::new());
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
        let mut diags = Diagnostics::new();
        assert!(PreflightChecker::check_inputs(&ctx, &mut diags).is_err());
        let d = diags
            .iter()
            .find(|d| d.code == codes::PREFLIGHT_UNKNOWN_FIELD)
            .unwrap();
        assert!(
            d.hint
                .as_deref()
                .unwrap_or("")
                .contains(expected_suggestion),
            "{bad_field}: hint={:?}",
            d.hint
        );
        assert_eq!(d.subjects, vec![Subject::Field(bad_field.parse().unwrap())]);
    }
}

#[test]
fn check_inputs_type_checks_all_layers_including_overridden_and_non_matching_rules() {
    let host = linux_host();
    let layout = default_layout();
    let state = empty_state(&layout);
    let enabled = EnabledOutputs::default();
    let sources = BTreeMap::new();

    // Layer 2 has an invalid color, overridden by a valid color in Layer 4.
    // Layer 3 has a non-matching Windows rule with an out-of-range font size.
    let config = builtin_config_builder()
        .assignment(assign(
            "theme.foreground",
            RawValue::String("not-a-color".into()),
            "modules/a.toml",
            3,
        ))
        .rule(rule(
            0,
            Some(Platform::Windows),
            &[],
            vec![assign(
                "font.size",
                RawValue::Float(999.0),
                "profile.toml",
                9,
            )],
        ))
        .build();
    let local = LocalSettings {
        values: vec![local_assign(
            "theme.foreground",
            RawValue::String("#ffffff".into()),
            2,
        )],
        ..LocalSettings::default()
    };

    let mut diags = Diagnostics::new();
    let values = ValueResolver::resolve(&config, &host, &local, &mut diags);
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

    assert!(PreflightChecker::check_inputs(&ctx, &mut diags).is_err());
    let invalid: Vec<_> = diags
        .iter()
        .filter(|d| d.code == codes::PREFLIGHT_INVALID_VALUE)
        .collect();
    assert_eq!(invalid.len(), 2, "{invalid:?}");
}

#[test]
fn check_inputs_missing_required_and_conflicted_does_not_double_report() {
    let host = linux_host();
    let layout = default_layout();
    let local = LocalSettings::default();
    let state = empty_state(&layout);
    let enabled = EnabledOutputs::default();
    let sources = BTreeMap::new();

    // Case 1: required field missing -> preflight.missing-value pointing to declaration.
    let custom = user_module(
        "prompt",
        Some(1),
        vec![field_decl(
            "width",
            FieldType::Integer {
                min: Some(1),
                max: Some(72),
            },
            true,
            12,
        )],
    );
    let config = builtin_config_builder().module(custom.clone()).build();
    let mut diags = Diagnostics::new();
    let values = ValueResolver::resolve(&config, &host, &local, &mut diags);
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
    assert!(PreflightChecker::check_inputs(&ctx, &mut diags).is_err());
    let d = diags.iter().next().unwrap();
    assert_eq!(d.code, codes::PREFLIGHT_MISSING_VALUE);
    assert_eq!(d.primary, Some(src_loc("modules/custom.toml", 12)));
    assert_eq!(
        d.subjects,
        vec![Subject::Field("prompt.width".parse().unwrap())]
    );

    // Case 2: required field conflicted in same layer -> values.duplicate ONLY,
    // NOT preflight.missing-value.
    let config = builtin_config_builder()
        .module(custom)
        .assignment(assign(
            "prompt.width",
            RawValue::Integer(10),
            "modules/a.toml",
            2,
        ))
        .assignment(assign(
            "prompt.width",
            RawValue::Integer(20),
            "modules/b.toml",
            3,
        ))
        .build();
    let mut diags = Diagnostics::new();
    let values = ValueResolver::resolve(&config, &host, &local, &mut diags);
    assert!(values.is_conflicted(&"prompt.width".parse().unwrap()));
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
    assert!(PreflightChecker::check_inputs(&ctx, &mut diags).is_err());
    assert!(diags.contains(codes::VALUES_DUPLICATE));
    assert!(!diags.contains(codes::PREFLIGHT_MISSING_VALUE));
    assert_eq!(diags.len(), 1);
}

#[test]
fn check_inputs_unknown_output_is_warning_and_respects_is_declared() {
    let host = linux_host();
    let layout = default_layout();
    let local = LocalSettings::default();
    let state = empty_state(&layout);

    let config = builtin_config_builder()
        .output(user_output(
            "gitconfig",
            PlatformTargets::new(
                Some(raw_path("~/.gitconfig", "manifest.toml", 2)),
                None,
                None,
            ),
            1,
        ))
        .declared_with_errors(
            "broken_out".parse().unwrap(),
            Origin::Source(SourceRelPath::parse("manifest.toml").unwrap()),
        )
        .removed_builtin("alacritty".parse().unwrap(), src_loc("manifest.toml", 20))
        .rule(rule(
            0,
            None,
            &["gitconfig", "gitconfg", "broken_out", "alacritty"],
            vec![],
        ))
        .build();

    let mut diags = Diagnostics::new();
    let values = ValueResolver::resolve(&config, &host, &local, &mut diags);
    let enabled = config.profile.enabled(&host, &local);
    let mut sources = BTreeMap::new();
    sources.insert("gitconfig".parse().unwrap(), verbatim_source());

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

    // Unknown output is a warning only, so check_inputs succeeds.
    assert!(PreflightChecker::check_inputs(&ctx, &mut diags).is_ok());
    assert!(!diags.has_errors());
    let warnings: Vec<_> = diags.iter().collect();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].severity, Severity::Warning);
    assert_eq!(warnings[0].code, codes::PREFLIGHT_UNKNOWN_OUTPUT);
    assert_eq!(
        warnings[0].subjects,
        vec![Subject::Output("gitconfg".parse().unwrap())]
    );
    assert!(
        warnings[0]
            .hint
            .as_deref()
            .unwrap_or("")
            .contains("gitconfig")
    );
}

#[test]
fn check_inputs_target_missing_or_unexpandable_including_broken_targets() {
    let host = linux_host();
    let layout = default_layout();
    let local = LocalSettings::default();
    let state = empty_state(&layout);

    let config = builtin_config_builder()
        // Enabled on Linux, but only has a Windows target -> preflight.no-target.
        .output(user_output(
            "win_only",
            PlatformTargets::new(None, None, Some(raw_path("~/win.conf", "manifest.toml", 2))),
            1,
        ))
        // Target outside home -> preflight.target-path.
        .output(user_output(
            "outside",
            PlatformTargets::new(
                Some(raw_path("/etc/app.conf", "manifest.toml", 6)),
                None,
                None,
            ),
            5,
        ))
        // Target with undefined env var -> preflight.target-path.
        .output(user_output(
            "undef_var",
            PlatformTargets::new(
                Some(raw_path("${NO_SUCH_VAR}/app.conf", "manifest.toml", 10)),
                None,
                None,
            ),
            9,
        ))
        // Broken target with invalid expansion -> preflight.target-path.
        .broken_target(
            "broken_bad".parse().unwrap(),
            PlatformTargets::new(Some(raw_path("~", "manifest.toml", 14)), None, None),
            Origin::Source(SourceRelPath::parse("manifest.toml").unwrap()),
        )
        // Broken target with no target for Linux -> do NOT report preflight.no-target.
        .broken_target(
            "broken_none".parse().unwrap(),
            PlatformTargets::default(),
            Origin::Source(SourceRelPath::parse("manifest.toml").unwrap()),
        )
        .rule(rule(
            0,
            None,
            &[
                "win_only",
                "outside",
                "undef_var",
                "broken_bad",
                "broken_none",
            ],
            vec![],
        ))
        .build();

    let mut diags = Diagnostics::new();
    let values = ValueResolver::resolve(&config, &host, &local, &mut diags);
    let enabled = config.profile.enabled(&host, &local);
    let mut sources = BTreeMap::new();
    for name in ["win_only", "outside", "undef_var"] {
        sources.insert(name.parse().unwrap(), verbatim_source());
    }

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

    assert!(PreflightChecker::check_inputs(&ctx, &mut diags).is_err());
    let codes_found: Vec<(DiagCode, Vec<Subject>)> =
        diags.iter().map(|d| (d.code, d.subjects.clone())).collect();
    assert_eq!(
        codes_found,
        vec![
            (
                codes::PREFLIGHT_TARGET_PATH,
                vec![Subject::Output("broken_bad".parse().unwrap())]
            ),
            (
                codes::PREFLIGHT_TARGET_PATH,
                vec![Subject::Output("outside".parse().unwrap())]
            ),
            (
                codes::PREFLIGHT_TARGET_PATH,
                vec![Subject::Output("undef_var".parse().unwrap())]
            ),
            (
                codes::PREFLIGHT_NO_TARGET,
                vec![Subject::Output("win_only".parse().unwrap())]
            ),
        ]
    );
}

#[test]
fn check_inputs_missing_source_fails_without_duplicating_template_error() {
    let host = linux_host();
    let layout = default_layout();
    let local = LocalSettings::default();
    let state = empty_state(&layout);

    let config = builtin_config_builder()
        .output(template_output("app", "~/.config/app.conf", 1))
        .rule(rule(0, None, &["app"], vec![]))
        .build();

    let mut diags = Diagnostics::new();
    let values = ValueResolver::resolve(&config, &host, &local, &mut diags);
    let enabled = config.profile.enabled(&host, &local);
    // Simulate SourceLoader::load failing earlier.
    diags.error(crate::diag::Diagnostic::new(
        codes::TEMPLATE_READ_FAILED,
        "missing file",
    ));
    let sources = BTreeMap::new();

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

    assert!(PreflightChecker::check_inputs(&ctx, &mut diags).is_err());
    assert_eq!(diags.len(), 1);
    assert!(diags.contains(codes::TEMPLATE_READ_FAILED));
}

#[test]
fn check_inputs_template_requires_and_unknown_references() {
    let host = linux_host();
    let layout = default_layout();
    let local = LocalSettings::default();
    let state = empty_state(&layout);

    let unversioned = user_module("unver", None, vec![]);
    let config = builtin_config_builder()
        .module(unversioned)
        .output(template_output("app", "~/.config/app.conf", 1))
        .rule(rule(0, None, &["app"], vec![]))
        .build();

    let mut diags = Diagnostics::new();
    let values = ValueResolver::resolve(&config, &host, &local, &mut diags);
    let enabled = config.profile.enabled(&host, &local);

    let tpl = "{#- rosamta\n[requires]\ntheme = 2\nunver = 1\nghost = [1, 2]\n-#}\n{% if false %}{{ theme.forground }} {{ host.arch }}{% endif %}\n";
    let mut sources = BTreeMap::new();
    sources.insert("app".parse().unwrap(), compile_template(tpl));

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

    assert!(PreflightChecker::check_inputs(&ctx, &mut diags).is_err());
    let incompat: Vec<_> = diags
        .iter()
        .filter(|d| d.code == codes::PREFLIGHT_INCOMPATIBLE_TEMPLATE)
        .collect();
    assert_eq!(incompat.len(), 3, "{incompat:?}");

    let unk: Vec<_> = diags
        .iter()
        .filter(|d| d.code == codes::TEMPLATE_UNKNOWN_REFERENCE)
        .collect();
    assert_eq!(unk.len(), 2, "{unk:?}");
    assert!(
        unk.iter()
            .any(|d| d.hint.as_deref().unwrap_or("").contains("foreground"))
    );
    assert!(
        unk.iter()
            .any(|d| d.hint.as_deref().unwrap_or("").contains("host attributes"))
    );
}

#[test]
fn check_targets_covers_collisions_reserved_linked_parent_and_walk_error() {
    let host = linux_host();
    let layout = default_layout();
    let local = LocalSettings::default();
    let config = builtin_config_builder().build();
    let values = ResolvedValues::default();
    let enabled = EnabledOutputs::default();
    let sources = BTreeMap::new();
    let state = empty_state(&layout);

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

    let targets = TargetSet {
        entries: vec![
            // Same-location collision: a and b.
            TargetEntry {
                output: "a".parse().unwrap(),
                path: HomePath::parse(".config/app.conf").unwrap(),
                declared_at: src_loc("manifest.toml", 2),
                key: Ok(key(&[10, 20], &[])),
            },
            TargetEntry {
                output: "b".parse().unwrap(),
                path: HomePath::parse(".Config/app.conf").unwrap(),
                declared_at: src_loc("manifest.toml", 5),
                key: Ok(key(&[10, 20], &[])),
            },
            // Ancestor/descendant collision: c is ancestor of d.
            TargetEntry {
                output: "c".parse().unwrap(),
                path: HomePath::parse(".config/dir").unwrap(),
                declared_at: src_loc("manifest.toml", 8),
                key: Ok(key(&[10], &["dir"])),
            },
            TargetEntry {
                output: "d".parse().unwrap(),
                path: HomePath::parse(".config/dir/file").unwrap(),
                declared_at: src_loc("manifest.toml", 11),
                key: Ok(key(&[10], &["dir", "file"])),
            },
            // Inside reserved config dir.
            TargetEntry {
                output: "res_in".parse().unwrap(),
                path: HomePath::parse(".config/rosamta/local.toml").unwrap(),
                declared_at: src_loc("manifest.toml", 14),
                key: Ok(key(&[10, 30], &["local.toml"])),
            },
            // Ancestor of reserved state dir.
            TargetEntry {
                output: "res_anc".parse().unwrap(),
                path: HomePath::parse(".local").unwrap(),
                declared_at: src_loc("manifest.toml", 17),
                key: Ok(key(&[40], &[])),
            },
            // Temp file name pattern.
            TargetEntry {
                output: "tmp_name".parse().unwrap(),
                path: HomePath::parse(".foo.rosamta-tmp.123").unwrap(),
                declared_at: src_loc("manifest.toml", 20),
                key: Ok(key(&[], &[".foo.rosamta-tmp.123"])),
            },
            // Linked parent.
            TargetEntry {
                output: "linked".parse().unwrap(),
                path: HomePath::parse(".linked/app").unwrap(),
                declared_at: src_loc("manifest.toml", 23),
                key: Err(FsError::new(
                    FsErrorKind::LinkInPath {
                        component: HomePath::parse(".linked").unwrap(),
                        points_to: Some("/tmp/real".into()),
                    },
                    HomePath::parse(".linked/app").unwrap(),
                )),
            },
            // Walk permission error.
            TargetEntry {
                output: "denied".parse().unwrap(),
                path: HomePath::parse(".secret/app").unwrap(),
                declared_at: src_loc("manifest.toml", 26),
                key: Err(FsError::new(
                    FsErrorKind::PermissionDenied,
                    HomePath::parse(".secret/app").unwrap(),
                )),
            },
        ],
        reserved: vec![
            (
                Reserved::ConfigDir(layout.config().clone()),
                key(&[10, 30], &[]),
            ),
            (
                Reserved::StateDir(layout.state().clone()),
                key(&[40, 41, 42], &[]),
            ),
        ],
    };

    let mut diags = Diagnostics::new();
    assert!(PreflightChecker::check_targets(&ctx, &targets, &mut diags).is_err());

    assert_eq!(
        diags
            .iter()
            .filter(|d| d.code == codes::PREFLIGHT_COLLISION)
            .count(),
        2
    );
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.code == codes::PREFLIGHT_RESERVED)
            .count(),
        3
    );
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.code == codes::PREFLIGHT_LINKED_PARENT)
            .count(),
        1
    );
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.code == codes::PREFLIGHT_TARGET_PATH)
            .count(),
        1
    );
}

#[test]
fn check_plan_covers_unsupported_type_ancestor_blocker_and_backup_device() {
    let host = linux_host();
    let layout = default_layout();
    let local = LocalSettings::default();
    let config = builtin_config_builder().build();
    let values = ResolvedValues::default();
    let enabled = EnabledOutputs::default();
    let sources = BTreeMap::new();
    let loaded_state = state_with_dir_id(&layout, 1, 100);
    let state = StateLoadResult::Loaded(loaded_state.clone());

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

    let enabled_origin = |line: u32, takeover: bool| ItemOrigin::Enabled {
        declared_at: src_loc("manifest.toml", line),
        ownership: Ownership::Full,
        takeover,
    };

    let items = vec![
        // Cleanup deleting `.old_file`, which unblocks `unblocked_child`.
        PlanItem::builder(
            "old_out".parse().unwrap(),
            Observation::regular_for_tests(
                HomePath::parse(".old_file").unwrap(),
                vec![],
                FileId::unix(1, 50),
                b"old",
                None,
            ),
        )
        .origin(ItemOrigin::Cleanup)
        .action(Action::Delete)
        .disposition(Disposition::Proceed)
        .build(),
        // Retained cleanup item `.kept_file` does NOT unblock `blocked_child`.
        PlanItem::builder(
            "kept_out".parse().unwrap(),
            Observation::regular_for_tests(
                HomePath::parse(".kept_file").unwrap(),
                vec![],
                FileId::unix(1, 51),
                b"mod",
                None,
            ),
        )
        .origin(ItemOrigin::Cleanup)
        .action(Action::Delete)
        .disposition(Disposition::Retain(RetainReason::Modified))
        .build(),
        // 1. Takeover-authorized directory -> preflight.unsupported-type.
        PlanItem::builder(
            "dir_takeover".parse().unwrap(),
            Observation::present_for_tests(
                HomePath::parse(".my_dir").unwrap(),
                vec![],
                FileId::unix(1, 60),
                EntryKind::Directory,
            ),
        )
        .origin(enabled_origin(1, true))
        .action(Action::Update)
        .disposition(Disposition::Takeover)
        .build(),
        // 2. Takeover-authorized FIFO -> preflight.unsupported-type.
        PlanItem::builder(
            "fifo_takeover".parse().unwrap(),
            Observation::present_for_tests(
                HomePath::parse(".my_fifo").unwrap(),
                vec![],
                FileId::unix(1, 61),
                EntryKind::Other(OtherKind::Fifo),
            ),
        )
        .origin(enabled_origin(2, true))
        .action(Action::Update)
        .disposition(Disposition::Takeover)
        .build(),
        // 3. Retained unmanaged directory (no takeover) -> OK.
        PlanItem::builder(
            "dir_retained".parse().unwrap(),
            Observation::present_for_tests(
                HomePath::parse(".unmanaged_dir").unwrap(),
                vec![],
                FileId::unix(1, 62),
                EntryKind::Directory,
            ),
        )
        .origin(enabled_origin(3, false))
        .action(Action::Update)
        .disposition(Disposition::Retain(RetainReason::Unmanaged(
            EntryKind::Directory,
        )))
        .build(),
        // 4. Missing with blocker deleted in batch -> OK.
        PlanItem::builder(
            "unblocked_child".parse().unwrap(),
            Observation {
                at: HomePath::parse(".old_file/child").unwrap(),
                parents: vec![],
                entry: EntryState::Missing {
                    blocker: Some((HomePath::parse(".old_file").unwrap(), EntryKind::Regular)),
                },
            },
        )
        .origin(enabled_origin(4, false))
        .action(Action::Create)
        .disposition(Disposition::Proceed)
        .build(),
        // 5. Missing with blocker NOT deleted in batch (retained cleanup) -> target.ancestor-not-dir.
        PlanItem::builder(
            "blocked_child".parse().unwrap(),
            Observation {
                at: HomePath::parse(".kept_file/child").unwrap(),
                parents: vec![],
                entry: EntryState::Missing {
                    blocker: Some((HomePath::parse(".kept_file").unwrap(), EntryKind::Regular)),
                },
            },
        )
        .origin(enabled_origin(5, false))
        .action(Action::Create)
        .disposition(Disposition::Proceed)
        .build(),
        // 6. Symlink takeover on DIFFERENT device (dev 2 vs state dev 1) -> preflight.backup-device.
        PlanItem::builder(
            "link_other_dev".parse().unwrap(),
            Observation::present_for_tests(
                HomePath::parse(".other_dev_link").unwrap(),
                vec![],
                FileId::unix(2, 70),
                EntryKind::Symlink,
            ),
        )
        .origin(enabled_origin(6, true))
        .action(Action::Update)
        .disposition(Disposition::Takeover)
        .build(),
        // 7. Symlink takeover on SAME device (dev 1 vs state dev 1) -> OK.
        PlanItem::builder(
            "link_same_dev".parse().unwrap(),
            Observation::present_for_tests(
                HomePath::parse(".same_dev_link").unwrap(),
                vec![],
                FileId::unix(1, 71),
                EntryKind::Symlink,
            ),
        )
        .origin(enabled_origin(7, true))
        .action(Action::Update)
        .disposition(Disposition::Takeover)
        .build(),
        // 8. Regular file takeover on DIFFERENT device -> OK (falls back to copy).
        PlanItem::builder(
            "reg_other_dev".parse().unwrap(),
            Observation::regular_for_tests(
                HomePath::parse(".other_dev_reg").unwrap(),
                vec![],
                FileId::unix(2, 72),
                b"hi",
                None,
            ),
        )
        .origin(enabled_origin(8, true))
        .action(Action::Update)
        .disposition(Disposition::Takeover)
        .build(),
        // 9. Resolve(Delete) also unblocks a child -> OK.
        PlanItem::builder(
            "force_deleted".parse().unwrap(),
            Observation::regular_for_tests(
                HomePath::parse(".force_del").unwrap(),
                vec![],
                FileId::unix(1, 80),
                b"x",
                None,
            ),
        )
        .origin(ItemOrigin::Cleanup)
        .action(Action::Delete)
        .disposition(Disposition::Resolve(Choice::Delete))
        .build(),
        PlanItem::builder(
            "unblocked_by_choice".parse().unwrap(),
            Observation {
                at: HomePath::parse(".force_del/sub").unwrap(),
                parents: vec![],
                entry: EntryState::Missing {
                    blocker: Some((HomePath::parse(".force_del").unwrap(), EntryKind::Regular)),
                },
            },
        )
        .origin(enabled_origin(9, false))
        .action(Action::Create)
        .disposition(Disposition::Proceed)
        .build(),
    ];

    let plan = ApplyPlan::for_tests(items, loaded_state, false);
    let mut diags = Diagnostics::new();
    assert!(PreflightChecker::check_plan(&ctx, &plan, &mut diags).is_err());

    let unsupported: Vec<_> = diags
        .iter()
        .filter(|d| d.code == codes::PREFLIGHT_UNSUPPORTED_TYPE)
        .collect();
    assert_eq!(unsupported.len(), 2, "{unsupported:?}");

    let blockers: Vec<_> = diags
        .iter()
        .filter(|d| d.code == codes::TARGET_ANCESTOR_NOT_DIR)
        .collect();
    assert_eq!(blockers.len(), 1, "{blockers:?}");
    assert!(blockers[0].message.contains(".kept_file"));

    let devices: Vec<_> = diags
        .iter()
        .filter(|d| d.code == codes::PREFLIGHT_BACKUP_DEVICE)
        .collect();
    assert_eq!(devices.len(), 1, "{devices:?}");
    assert!(devices[0].message.contains(".other_dev_link"));
}

#[test]
fn use_004_reports_bad_field_value_and_target_collision_in_one_run() {
    let host = linux_host();
    let layout = default_layout();
    let local = LocalSettings::default();
    let state = empty_state(&layout);

    let config = builtin_config_builder()
        .assignment(assign(
            "theme.foreground",
            RawValue::String("not-a-hex-color".into()),
            "modules/colors.toml",
            4,
        ))
        .output(user_output(
            "out_a",
            PlatformTargets::new(
                Some(raw_path("~/.config/same", "manifest.toml", 2)),
                None,
                None,
            ),
            1,
        ))
        .output(user_output(
            "out_b",
            PlatformTargets::new(
                Some(raw_path("~/.config/same", "manifest.toml", 6)),
                None,
                None,
            ),
            5,
        ))
        .rule(rule(0, None, &["out_a", "out_b"], vec![]))
        .build();

    let mut diags = Diagnostics::new();
    let values = ValueResolver::resolve(&config, &host, &local, &mut diags);
    let enabled = config.profile.enabled(&host, &local);
    let mut sources = BTreeMap::new();
    sources.insert("out_a".parse().unwrap(), verbatim_source());
    sources.insert("out_b".parse().unwrap(), verbatim_source());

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

    let targets = TargetSet {
        entries: vec![
            TargetEntry {
                output: "out_a".parse().unwrap(),
                path: HomePath::parse(".config/same").unwrap(),
                declared_at: src_loc("manifest.toml", 2),
                key: Ok(key(&[1], &["same"])),
            },
            TargetEntry {
                output: "out_b".parse().unwrap(),
                path: HomePath::parse(".config/same").unwrap(),
                declared_at: src_loc("manifest.toml", 6),
                key: Ok(key(&[1], &["same"])),
            },
        ],
        reserved: vec![],
    };

    // Both stages run even though stage 1 fails (USE-004).
    let r1 = PreflightChecker::check_inputs(&ctx, &mut diags);
    let r2 = PreflightChecker::check_targets(&ctx, &targets, &mut diags);
    assert!(r1.is_err());
    assert!(r2.is_err());
    assert!(diags.contains(codes::PREFLIGHT_INVALID_VALUE));
    assert!(diags.contains(codes::PREFLIGHT_COLLISION));
}

#[test]
fn check_inputs_requires_compatible_version_passes() {
    let host = linux_host();
    let layout = default_layout();
    let local = LocalSettings::default();
    let state = empty_state(&layout);

    let config = builtin_config_builder()
        .output(template_output("app", "~/.config/app.conf", 1))
        .rule(rule(0, None, &["app"], vec![]))
        .build();

    let mut diags = Diagnostics::new();
    let values = ValueResolver::resolve(&config, &host, &local, &mut diags);
    let enabled = config.profile.enabled(&host, &local);
    let mut meta = TemplateMeta::default();
    meta.requires.insert(
        "theme".parse().unwrap(),
        Located::new(vec![1, 2], src_loc("templates/app.j2", 3)),
    );
    let mut sources = BTreeMap::new();
    sources.insert(
        "app".parse().unwrap(),
        LoadedSource::template_for_tests(meta, Default::default()),
    );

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
    assert!(diags.is_empty());
}
