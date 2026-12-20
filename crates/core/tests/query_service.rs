//! `QueryService` integration tests against `MemFs` (SDS §4.9).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test helpers"
)]

use std::collections::BTreeSet;
use std::path::PathBuf;

use rosamta_core::config::{
    Assignment, EffectiveConfig, FieldDecl, FieldType, FieldValue, LocalSettings, ModuleDecl,
    OutputDefinition, OutputKind, Ownership, PlatformTargets, ProfileRule, RawValue, SourceSpec,
    TemplateRef,
};
use rosamta_core::diag::{Diagnostics, Located, Origin, SourceLocation, Subject, codes};
use rosamta_core::host::{HostContext, Platform};
use rosamta_core::layout::Layout;
use rosamta_core::name::{FieldRef, ModuleName, OutputName, Permissions, Tag};
use rosamta_core::path::{HomePath, RawPath, SourceRelPath};
use rosamta_core::ports::{
    Content, DirEntry, FileId, FileInspection, FsError, FsObserve, LocationKey, Prepared,
    TreeListing,
};
use rosamta_core::query::{ListingKind, OutputKey, QueryService, RefQuery, TargetDisplay};
use rosamta_core::resolve::{Layer, ResolvedValues, ValueResolver, ValueSource};
use rosamta_core::template::{RenderLimits, SourceLoader, TemplateEngine};
use rosamta_testkit::MemFs;

const SOURCE: &str = ".local/share/rosamta";

fn layout() -> Layout {
    Layout::new(
        HomePath::parse(SOURCE).unwrap(),
        HomePath::parse(".config/rosamta").unwrap(),
        HomePath::parse(".local/state/rosamta").unwrap(),
    )
    .unwrap()
}

fn linux_host() -> HostContext {
    HostContext::new(
        Platform::Linux,
        "workstation".into(),
        PathBuf::from("/home/u"),
        Vec::new(),
    )
}

fn windows_host() -> HostContext {
    HostContext::new(
        Platform::Windows,
        "winbox".into(),
        PathBuf::from("C:\\Users\\u"),
        Vec::new(),
    )
}

fn src_loc(rel: &str, line: u32) -> SourceLocation {
    SourceLocation::at(Origin::Source(SourceRelPath::parse(rel).unwrap()), line, 1)
}

fn hp(path: &str) -> HomePath {
    HomePath::parse(path).unwrap()
}

fn raw_path(text: &str) -> Located<RawPath> {
    Located::new(RawPath::parse(text).unwrap(), src_loc("manifest.toml", 5))
}

fn output_def(
    name: &str,
    kind: OutputKind,
    source: SourceSpec,
    targets: PlatformTargets,
) -> OutputDefinition {
    let at = src_loc("manifest.toml", 3);
    OutputDefinition {
        name: name.parse().unwrap(),
        kind,
        declared_at: at.clone(),
        source: Located::new(source, at.clone()),
        targets,
        ownership: Located::new(Ownership::Full, at.clone()),
        permissions: Some(Located::new(Permissions::new(0o644).unwrap(), at.clone())),
        takeover: Located::new(false, at),
    }
}

fn template_spec(rel: &str) -> SourceSpec {
    SourceSpec::Template(TemplateRef::User(SourceRelPath::parse(rel).unwrap()))
}

fn verbatim_spec(rel: &str) -> SourceSpec {
    SourceSpec::Verbatim(SourceRelPath::parse(rel).unwrap())
}

fn linux_target(path: &str) -> PlatformTargets {
    PlatformTargets::new(Some(raw_path(path)), None, None)
}

fn write_src(fs: &MemFs, rel: &str, text: &str) {
    fs.write_file(&format!("{SOURCE}/{rel}"), text.as_bytes());
}

fn theme_module() -> ModuleDecl {
    let at = SourceLocation::new(Origin::Builtin("builtin:modules"));
    let fg = FieldDecl {
        name: "foreground".parse().unwrap(),
        ty: FieldType::String,
        required: true,
        description: None,
        default: Some(FieldValue::String("#ffffff".into())),
        declared_at: at.clone(),
    };
    let bg = FieldDecl {
        name: "background".parse().unwrap(),
        ty: FieldType::String,
        required: false,
        description: None,
        default: None,
        declared_at: at.clone(),
    };
    ModuleDecl {
        name: "theme".parse().unwrap(),
        builtin: true,
        version: Some(1),
        fields: [(fg.name.clone(), fg), (bg.name.clone(), bg)].into(),
        declared_at: at,
    }
}

fn font_module() -> ModuleDecl {
    let at = src_loc("modules/font.toml", 1);
    let size = FieldDecl {
        name: "size".parse().unwrap(),
        ty: FieldType::Integer {
            min: Some(6),
            max: Some(72),
        },
        required: false,
        description: None,
        default: None,
        declared_at: src_loc("modules/font.toml", 4),
    };
    ModuleDecl {
        name: "font".parse().unwrap(),
        builtin: false,
        version: None,
        fields: [(size.name.clone(), size)].into(),
        declared_at: at,
    }
}

fn rule(
    index: usize,
    id: Option<&str>,
    os: Option<Platform>,
    tags: &[&str],
    enable: &[&str],
    values: Vec<Assignment>,
) -> ProfileRule {
    let at = src_loc("profile.toml", index as u32 * 10 + 1);
    ProfileRule {
        id: id.map(str::to_owned),
        index,
        os,
        hostname: None,
        tags: tags.iter().map(|t| t.parse::<Tag>().unwrap()).collect(),
        enable: enable
            .iter()
            .map(|n| Located::new(n.parse::<OutputName>().unwrap(), at.clone()))
            .collect(),
        values,
        declared_at: at,
    }
}

/// Wraps `MemFs` to simulate a case-insensitive home directory (§6.2):
/// existing components are looked up case-insensitively by matching their
/// lowercased path against `MemFs`, and missing components are lowercased.
struct CaseInsensitiveFs {
    inner: MemFs,
}

impl CaseInsensitiveFs {
    fn new(inner: MemFs) -> Self {
        Self { inner }
    }

    fn resolve_lower(path: &HomePath) -> HomePath {
        HomePath::parse(&path.as_str().to_lowercase()).unwrap()
    }
}

impl FsObserve for CaseInsensitiveFs {
    fn inspect(&self, at: &HomePath, content: Content) -> Result<FileInspection, FsError> {
        self.inner.inspect(&Self::resolve_lower(at), content)
    }

    fn list_dir(&self, at: &HomePath) -> Result<Vec<DirEntry>, FsError> {
        self.inner.list_dir(&Self::resolve_lower(at))
    }

    fn location_key(&self, at: &HomePath) -> Result<LocationKey, FsError> {
        // MemFs stores lowercase paths in our test; normalizing `at` to
        // lowercase matches existing directories by FileId and lowercases
        // every missing component, matching §6.2 for a case-insensitive home.
        self.inner.location_key(&Self::resolve_lower(at))
    }

    fn case_sensitive(&self, _dir: &HomePath) -> Result<bool, FsError> {
        Ok(false)
    }

    fn home_id(&self) -> Result<FileId, FsError> {
        FsObserve::home_id(&self.inner)
    }

    fn list_tree(&self, at: &HomePath) -> Result<TreeListing, FsError> {
        self.inner.list_tree(&Self::resolve_lower(at))
    }

    fn prepare_read<'a>(
        &'a self,
        at: &HomePath,
        max_bytes: u64,
    ) -> Result<Box<dyn Prepared<'a> + 'a>, FsError> {
        self.inner.prepare_read(&Self::resolve_lower(at), max_bytes)
    }
}

#[test]
fn list_outputs_includes_enabled_disabled_unavailable_and_removed_sorted() {
    let fs = MemFs::new();
    let host = linux_host();
    let layout = layout();
    let local = LocalSettings::default();

    let config = EffectiveConfig::builder()
        .output(output_def(
            "nvim",
            OutputKind::User,
            verbatim_spec("files/init.lua"),
            linux_target("~/.config/nvim/init.lua"),
        ))
        .output(output_def(
            "ghostty",
            OutputKind::BuiltinOverridden,
            template_spec("templates/ghostty.j2"),
            PlatformTargets::new(Some(raw_path("${UNSET_DIR}/ghostty")), None, None),
        ))
        .output(output_def(
            "powershell",
            OutputKind::Builtin,
            template_spec("templates/ps.j2"),
            PlatformTargets::new(None, None, Some(raw_path("~/ps.ps1"))),
        ))
        .removed_builtin("alacritty".parse().unwrap(), src_loc("manifest.toml", 20))
        .rule(rule(
            0,
            Some("base"),
            Some(Platform::Linux),
            &[],
            &["nvim"],
            vec![],
        ))
        .rule(rule(
            1,
            Some("mac-only"),
            Some(Platform::Macos),
            &[],
            &["ghostty"],
            vec![],
        ))
        .build();

    let values = ResolvedValues::default();
    let engine = TemplateEngine::new(RenderLimits::default());
    let sources = SourceLoader::new(&fs, &layout, &engine);
    let service = QueryService::new(&fs, &host, &layout, &config, &local, &values, &sources);

    let mut diags = Diagnostics::new();
    let listings = service.list_outputs(&mut diags);
    assert!(diags.is_empty());

    let names: Vec<&str> = listings.iter().map(|l| l.summary.name.as_str()).collect();
    assert_eq!(names, ["alacritty", "ghostty", "nvim", "powershell"]);

    // Removed built-in
    assert_eq!(listings[0].kind, ListingKind::BuiltinRemoved);
    assert!(!listings[0].summary.enabled);
    assert!(matches!(
        listings[0].summary.target,
        TargetDisplay::Unavailable(_)
    ));
    assert!(listings[0].source.is_none());
    assert!(listings[0].ownership.is_none());
    assert!(listings[0].permissions.is_none());
    assert!(listings[0].takeover.is_none());
    assert!(listings[0].enabled_by.is_empty());

    // Overridden built-in with unexpandable target, not enabled on Linux
    assert_eq!(listings[1].kind, ListingKind::BuiltinOverridden);
    assert!(!listings[1].summary.enabled);
    assert!(matches!(
        &listings[1].summary.target,
        TargetDisplay::Unavailable(reason) if reason.contains("UNSET_DIR")
    ));
    assert!(listings[1].enabled_by.is_empty());

    // Enabled user output
    assert_eq!(listings[2].kind, ListingKind::User);
    assert!(listings[2].summary.enabled);
    assert_eq!(
        listings[2].summary.target,
        TargetDisplay::Path(hp(".config/nvim/init.lua"))
    );
    assert_eq!(listings[2].enabled_by, vec![src_loc("profile.toml", 1)]);
    assert_eq!(listings[2].ownership, Some(Ownership::Full));
    assert_eq!(listings[2].permissions, Permissions::new(0o644));
    assert_eq!(listings[2].takeover, Some(false));

    // Built-in without Linux target
    assert_eq!(listings[3].kind, ListingKind::Builtin);
    assert!(!listings[3].summary.enabled);
    assert!(matches!(
        &listings[3].summary.target,
        TargetDisplay::Unavailable(reason) if reason.contains("linux")
    ));
}

#[test]
fn find_outputs_checks_all_outputs_whole_module_rule_verbatim_and_undetermined() {
    let fs = MemFs::new();
    write_src(&fs, "templates/direct.j2", "fg = {{ theme.foreground }}\n");
    write_src(&fs, "templates/whole.j2", "{% if theme %}yes{% endif %}\n");
    write_src(&fs, "templates/other.j2", "size = {{ font.size }}\n");
    write_src(&fs, "templates/broken.j2", "{{ theme.foreground");
    // Note: verbatim source `files/missing.bin` is intentionally NOT created;
    // find_outputs must not open verbatim files (04 A9).

    let host = linux_host();
    let layout = layout();
    let local = LocalSettings::default();

    let config = EffectiveConfig::builder()
        .module(theme_module())
        .module(font_module())
        .output(output_def(
            "direct",
            OutputKind::User,
            template_spec("templates/direct.j2"),
            linux_target("~/.config/direct.conf"),
        ))
        .output(output_def(
            "whole",
            OutputKind::User,
            template_spec("templates/whole.j2"),
            // No target on Linux and disabled — must still be checked (FR-QRY-004).
            PlatformTargets::new(None, Some(raw_path("~/.config/whole.conf")), None),
        ))
        .output(output_def(
            "other",
            OutputKind::User,
            template_spec("templates/other.j2"),
            linux_target("~/.config/other.conf"),
        ))
        .output(output_def(
            "broken",
            OutputKind::User,
            template_spec("templates/broken.j2"),
            linux_target("~/.config/broken.conf"),
        ))
        .output(output_def(
            "missing_tpl",
            OutputKind::User,
            template_spec("templates/does-not-exist.j2"),
            linux_target("~/.config/missing.conf"),
        ))
        .output(output_def(
            "raw_copy",
            OutputKind::User,
            verbatim_spec("files/missing.bin"),
            linux_target("~/.config/raw.bin"),
        ))
        .rule(rule(0, None, None, &[], &["direct"], vec![]))
        .build();

    let values = ResolvedValues::default();
    let engine = TemplateEngine::new(RenderLimits::default());
    let sources = SourceLoader::new(&fs, &layout, &engine);
    let service = QueryService::new(&fs, &host, &layout, &config, &local, &values, &sources);

    // Querying a specific field matches both direct reference and whole-module reference.
    let mut diags = Diagnostics::new();
    let res = service
        .find_outputs(
            &RefQuery::Field("theme.foreground".parse().unwrap()),
            &mut diags,
        )
        .unwrap();
    let found_names: Vec<&str> = res.outputs.iter().map(|o| o.name.as_str()).collect();
    let undet_names: Vec<&str> = res.undetermined.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(found_names, ["direct", "whole"]);
    assert_eq!(undet_names, ["broken", "missing_tpl"]);
    assert!(diags.has_errors());
    assert!(diags.contains(codes::TEMPLATE_SYNTAX));
    assert!(diags.contains(codes::TEMPLATE_READ_FAILED));
    assert!(res.outputs[0].enabled);
    assert!(!res.outputs[1].enabled);
    assert!(matches!(
        res.outputs[1].target,
        TargetDisplay::Unavailable(_)
    ));

    // Querying `theme.background` still matches `whole` (conservative whole-module rule)
    // but NOT `direct`.
    let mut diags = Diagnostics::new();
    let res = service
        .find_outputs(
            &RefQuery::Field("theme.background".parse().unwrap()),
            &mut diags,
        )
        .unwrap();
    let found_names: Vec<&str> = res.outputs.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(found_names, ["whole"]);

    // Querying module `font` matches `other`.
    let mut diags = Diagnostics::new();
    let res = service
        .find_outputs(&RefQuery::Module("font".parse().unwrap()), &mut diags)
        .unwrap();
    let found_names: Vec<&str> = res.outputs.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(found_names, ["other"]);
}

#[test]
fn describe_output_by_name_lists_template_references_and_handles_verbatim() {
    let fs = MemFs::new();
    write_src(
        &fs,
        "templates/app.j2",
        "fg = {{ theme.foreground }}\nsize = {{ font.size }}\n",
    );

    let host = linux_host();
    let layout = layout();
    let local = LocalSettings::default();
    let config = EffectiveConfig::builder()
        .module(theme_module())
        .module(font_module())
        .output(output_def(
            "app",
            OutputKind::User,
            template_spec("templates/app.j2"),
            linux_target("~/.config/app.conf"),
        ))
        .output(output_def(
            "copy",
            OutputKind::User,
            verbatim_spec("files/not-opened.bin"),
            linux_target("~/.config/copy.bin"),
        ))
        .rule(rule(0, None, None, &[], &["app"], vec![]))
        .build();

    let values = ResolvedValues::default();
    let engine = TemplateEngine::new(RenderLimits::default());
    let sources = SourceLoader::new(&fs, &layout, &engine);
    let service = QueryService::new(&fs, &host, &layout, &config, &local, &values, &sources);

    let mut diags = Diagnostics::new();
    let descs = service
        .describe_output(&OutputKey::Name("app".parse().unwrap()), &mut diags)
        .unwrap();
    assert!(diags.is_empty());
    assert_eq!(descs.len(), 1);
    assert_eq!(descs[0].summary.name.as_str(), "app");
    assert!(descs[0].summary.enabled);
    assert_eq!(
        descs[0].references.fields,
        BTreeSet::from([
            "font.size".parse::<FieldRef>().unwrap(),
            "theme.foreground".parse::<FieldRef>().unwrap(),
        ])
    );

    // Verbatim copy returns empty references without opening the file.
    let mut diags = Diagnostics::new();
    let descs = service
        .describe_output(&OutputKey::Name("copy".parse().unwrap()), &mut diags)
        .unwrap();
    assert!(diags.is_empty());
    assert_eq!(descs.len(), 1);
    assert!(descs[0].references.fields.is_empty());
    assert!(descs[0].references.whole_modules.is_empty());
}

#[test]
fn describe_output_by_path_matches_normalized_collisions_and_case_insensitive_homes() {
    let fs = MemFs::new();
    write_src(&fs, "templates/a.j2", "a = {{ theme.foreground }}\n");
    write_src(&fs, "templates/b.j2", "b = {{ font.size }}\n");

    let host = linux_host();
    let layout = layout();
    let local = LocalSettings::default();
    let config = EffectiveConfig::builder()
        .module(theme_module())
        .module(font_module())
        .output(output_def(
            "first",
            OutputKind::User,
            template_spec("templates/a.j2"),
            linux_target("~/.config/app.conf"),
        ))
        .output(output_def(
            "second",
            OutputKind::User,
            template_spec("templates/b.j2"),
            linux_target("~/sub/../.config/app.conf"),
        ))
        .build();

    let values = ResolvedValues::default();
    let engine = TemplateEngine::new(RenderLimits::default());
    let sources = SourceLoader::new(&fs, &layout, &engine);
    let service = QueryService::new(&fs, &host, &layout, &config, &local, &values, &sources);

    // Normalized path with `..` matches both colliding outputs.
    let mut diags = Diagnostics::new();
    let descs = service
        .describe_output(
            &OutputKey::Path(PathBuf::from("/home/u/x/../.config/app.conf")),
            &mut diags,
        )
        .unwrap();
    assert!(diags.is_empty());
    let names: Vec<&str> = descs.iter().map(|d| d.summary.name.as_str()).collect();
    assert_eq!(names, ["first", "second"]);

    // Case-insensitive home (Windows-style): matches both when `.config` does not
    // exist yet and when `.config` already exists.
    let ci_inner = MemFs::new();
    write_src(&ci_inner, "templates/a.j2", "a = {{ theme.foreground }}\n");
    let ci_fs = CaseInsensitiveFs::new(ci_inner);
    let win_host = windows_host();
    let win_config = EffectiveConfig::builder()
        .module(theme_module())
        .output(output_def(
            "winapp",
            OutputKind::User,
            template_spec("templates/a.j2"),
            PlatformTargets::new(None, None, Some(raw_path("~/.config/app.conf"))),
        ))
        .build();
    let ci_sources = SourceLoader::new(&ci_fs, &layout, &engine);
    let ci_service = QueryService::new(
        &ci_fs,
        &win_host,
        &layout,
        &win_config,
        &local,
        &values,
        &ci_sources,
    );

    // Before `.config` exists:
    let mut diags = Diagnostics::new();
    let descs = ci_service
        .describe_output(
            &OutputKey::Path(PathBuf::from("C:\\Users\\u\\.Config\\APP.CONF")),
            &mut diags,
        )
        .unwrap();
    assert!(diags.is_empty());
    assert_eq!(descs.len(), 1);
    assert_eq!(descs[0].summary.name.as_str(), "winapp");

    // After `.config` exists:
    ci_fs.inner.mkdir(".config");
    let mut diags = Diagnostics::new();
    let descs = ci_service
        .describe_output(
            &OutputKey::Path(PathBuf::from("C:\\Users\\u\\.CONFIG\\app.conf")),
            &mut diags,
        )
        .unwrap();
    assert!(diags.is_empty());
    assert_eq!(descs.len(), 1);
    assert_eq!(descs[0].summary.name.as_str(), "winapp");
}

#[test]
fn describe_value_shows_winner_overridden_optional_and_conflicted() {
    let fs = MemFs::new();
    let host = linux_host();
    let layout = layout();

    let fg_field: FieldRef = "theme.foreground".parse().unwrap();
    let bg_field: FieldRef = "theme.background".parse().unwrap();
    let size_field: FieldRef = "font.size".parse().unwrap();

    let assign = |field: &FieldRef, raw: RawValue, rel: &str, line: u32| Assignment {
        field: field.clone(),
        value: Located::new(raw, src_loc(rel, line)),
        key_at: src_loc(rel, line),
    };

    let config = EffectiveConfig::builder()
        .module(theme_module())
        .module(font_module())
        .assignment(assign(
            &fg_field,
            RawValue::String("#111111".into()),
            "modules/theme.toml",
            2,
        ))
        .rule(rule(
            0,
            Some("work"),
            Some(Platform::Linux),
            &[],
            &[],
            vec![assign(
                &fg_field,
                RawValue::String("#222222".into()),
                "profile.toml",
                5,
            )],
        ))
        // Conflicted in the user module layer:
        .assignment(assign(
            &size_field,
            RawValue::Integer(12),
            "modules/a.toml",
            2,
        ))
        .assignment(assign(
            &size_field,
            RawValue::Integer(14),
            "modules/b.toml",
            4,
        ))
        .build();

    let local = LocalSettings {
        values: vec![assign(
            &fg_field,
            RawValue::String("#333333".into()),
            "local.toml",
            3,
        )],
        ..LocalSettings::default()
    };

    let mut resolve_diags = Diagnostics::new();
    let values = ValueResolver::resolve(&config, &host, &local, &mut resolve_diags);
    assert!(resolve_diags.contains(codes::VALUES_DUPLICATE));

    let engine = TemplateEngine::new(RenderLimits::default());
    let sources = SourceLoader::new(&fs, &layout, &engine);
    let service = QueryService::new(&fs, &host, &layout, &config, &local, &values, &sources);

    // Winning layer + overridden lower layers (highest first)
    let mut diags = Diagnostics::new();
    let fg_desc = service.describe_value(&fg_field, &mut diags).unwrap();
    assert!(diags.is_empty());
    assert_eq!(fg_desc.field, fg_field);
    assert_eq!(
        fg_desc.declared_at,
        SourceLocation::new(Origin::Builtin("builtin:modules"))
    );
    assert_eq!(
        fg_desc.value.as_ref().unwrap().value,
        RawValue::String("#333333".into())
    );
    assert_eq!(fg_desc.source.as_ref().unwrap().layer, Layer::Local);
    let overridden_layers: Vec<Layer> = fg_desc.overridden.iter().map(|s| s.layer).collect();
    assert_eq!(
        overridden_layers,
        [Layer::Profile, Layer::UserModule, Layer::BuiltinDefault]
    );
    assert_eq!(
        fg_desc.overridden[0].rule.as_ref().unwrap().id.as_deref(),
        Some("work")
    );

    // Optional field with no value in any layer
    let mut diags = Diagnostics::new();
    let bg_desc = service.describe_value(&bg_field, &mut diags).unwrap();
    assert!(diags.is_empty());
    assert!(bg_desc.value.is_none());
    assert!(bg_desc.source.is_none());
    assert!(bg_desc.overridden.is_empty());

    // Conflicted field with existing diagnostics from ValueResolver: fails without
    // duplicating the `values.duplicate` diagnostic.
    let before_count = resolve_diags.len();
    assert!(
        service
            .describe_value(&size_field, &mut resolve_diags)
            .is_err()
    );
    assert_eq!(resolve_diags.len(), before_count);

    // Conflicted field with fresh diagnostics: records `values.duplicate` and fails.
    let mut fresh_diags = Diagnostics::new();
    assert!(
        service
            .describe_value(&size_field, &mut fresh_diags)
            .is_err()
    );
    assert_eq!(fresh_diags.len(), 1);
    let d = fresh_diags.iter().next().unwrap();
    assert_eq!(d.code, codes::VALUES_DUPLICATE);
    assert!(d.subjects.contains(&Subject::Field(size_field)));
}

#[test]
fn query_error_codes_include_similar_name_hints() {
    let fs = MemFs::new();
    let host = linux_host();
    let layout = layout();
    let local = LocalSettings::default();

    let config = EffectiveConfig::builder()
        .module(theme_module())
        .module(font_module())
        .output(output_def(
            "ghostty",
            OutputKind::Builtin,
            template_spec("templates/ghostty.j2"),
            linux_target("~/.config/ghostty/config"),
        ))
        .removed_builtin("alacritty".parse().unwrap(), src_loc("manifest.toml", 12))
        .build();

    let values = ResolvedValues::builder()
        .value(
            "theme.foreground".parse().unwrap(),
            Located::new(RawValue::String("#ffffff".into()), src_loc("local.toml", 1)),
            ValueSource {
                layer: Layer::Local,
                at: src_loc("local.toml", 1),
                rule: None,
            },
            vec![],
        )
        .build();
    let engine = TemplateEngine::new(RenderLimits::default());
    let sources = SourceLoader::new(&fs, &layout, &engine);
    let service = QueryService::new(&fs, &host, &layout, &config, &local, &values, &sources);

    // query.unknown-module with close typo
    let mut diags = Diagnostics::new();
    assert!(
        service
            .find_outputs(
                &RefQuery::Module("them".parse::<ModuleName>().unwrap()),
                &mut diags
            )
            .is_err()
    );
    let d = diags.iter().next().unwrap();
    assert_eq!(d.code, codes::QUERY_UNKNOWN_MODULE);
    assert!(
        d.hint.as_deref().is_some_and(|h| h.contains("theme")),
        "{d:?}"
    );

    // query.unknown-field with close typo
    let mut diags = Diagnostics::new();
    assert!(
        service
            .describe_value(&"theme.forground".parse().unwrap(), &mut diags)
            .is_err()
    );
    let d = diags.iter().next().unwrap();
    assert_eq!(d.code, codes::QUERY_UNKNOWN_FIELD);
    assert!(
        d.hint.as_deref().is_some_and(|h| h.contains("foreground")),
        "{d:?}"
    );

    // query.unknown-output with close typo
    let mut diags = Diagnostics::new();
    assert!(
        service
            .describe_output(&OutputKey::Name("ghosty".parse().unwrap()), &mut diags)
            .is_err()
    );
    let d = diags.iter().next().unwrap();
    assert_eq!(d.code, codes::QUERY_UNKNOWN_OUTPUT);
    assert!(
        d.hint.as_deref().is_some_and(|h| h.contains("ghostty")),
        "{d:?}"
    );

    // query.unknown-output for removed built-in
    let mut diags = Diagnostics::new();
    assert!(
        service
            .describe_output(&OutputKey::Name("alacritty".parse().unwrap()), &mut diags)
            .is_err()
    );
    let d = diags.iter().next().unwrap();
    assert_eq!(d.code, codes::QUERY_UNKNOWN_OUTPUT);
    assert_eq!(d.primary, Some(src_loc("manifest.toml", 12)));

    // query.no-match for path in home that no output targets
    let mut diags = Diagnostics::new();
    assert!(
        service
            .describe_output(
                &OutputKey::Path(PathBuf::from("/home/u/.bashrc")),
                &mut diags
            )
            .is_err()
    );
    let d = diags.iter().next().unwrap();
    assert_eq!(d.code, codes::QUERY_NO_MATCH);
    assert!(d.subjects.contains(&Subject::Path(hp(".bashrc"))));

    // query.path for path outside home
    let mut diags = Diagnostics::new();
    assert!(
        service
            .describe_output(&OutputKey::Path(PathBuf::from("/etc/hosts")), &mut diags)
            .is_err()
    );
    let d = diags.iter().next().unwrap();
    assert_eq!(d.code, codes::QUERY_PATH);

    // query.path for home itself
    let mut diags = Diagnostics::new();
    assert!(
        service
            .describe_output(&OutputKey::Path(PathBuf::from("/home/u")), &mut diags)
            .is_err()
    );
    let d = diags.iter().next().unwrap();
    assert_eq!(d.code, codes::QUERY_PATH);
}
