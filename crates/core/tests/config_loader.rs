//! Integration tests for `ConfigLoader`, `parse_manifest`, `schema`, and
//! `builtin` using `MemFs` (SDS §4.3, §5.3–§5.8, §9.9).
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use rosamta_core::config::schema::{self, FileKind};
use rosamta_core::config::{
    ConfigLoader, OutputKind, Ownership, RawValue, SourceSpec, TemplateRef, parse_manifest,
};
use rosamta_core::diag::{Diagnostics, Origin, codes};
use rosamta_core::host::{HostContext, Platform};
use rosamta_core::name::{FieldRef, ModuleName, OutputName};
use rosamta_core::path::SourceRelPath;
use rosamta_testkit::MemFs;

fn linux_host(env: &[(&str, &str)]) -> HostContext {
    HostContext::new(
        Platform::Linux,
        "workbox".into(),
        PathBuf::from("/home/u"),
        env.iter().map(|(k, v)| ((*k).into(), (*v).into())),
    )
}

#[test]
fn load_layout_and_load_succeed_with_schema_examples() {
    let fs = MemFs::new();
    let host = linux_host(&[]);

    fs.write_file(
        ".config/rosamta/local.toml",
        schema::example(FileKind::Local).as_bytes(),
    );
    fs.write_file(
        "dotfiles/manifest.toml",
        schema::example(FileKind::Manifest).as_bytes(),
    );
    fs.write_file(
        "dotfiles/modules/colors.toml",
        schema::example(FileKind::Module).as_bytes(),
    );
    fs.write_file(
        "dotfiles/profile.toml",
        schema::example(FileKind::Profile).as_bytes(),
    );

    let loader = ConfigLoader::new(&fs, &host);
    let mut diags = Diagnostics::new();
    let (local, layout) = loader.load_layout(&mut diags).unwrap();
    assert!(diags.is_empty(), "{:?}", diags.iter().collect::<Vec<_>>());
    assert_eq!(layout.source().as_str(), "dotfiles");
    assert!(local.file.is_some());
    assert!(local.tags.contains(&"work".parse().unwrap()));
    assert!(local.tags.contains(&"laptop".parse().unwrap()));
    assert_eq!(local.values.len(), 1);

    let cfg = loader.load(&layout, &mut diags);
    assert!(diags.is_empty(), "{:?}", diags.iter().collect::<Vec<_>>());
    assert!(cfg.is_complete());
    assert!(cfg.manifest_file.is_some());

    // User outputs + built-in outputs (ghostty overridden).
    let gitconfig = cfg.manifest.get(&"gitconfig".parse().unwrap()).unwrap();
    assert_eq!(gitconfig.kind, OutputKind::User);
    assert_eq!(gitconfig.ownership.value, Ownership::Full);
    assert!(!gitconfig.takeover.value);

    let ghostty = cfg.manifest.get(&"ghostty".parse().unwrap()).unwrap();
    assert_eq!(ghostty.kind, OutputKind::BuiltinOverridden);
    assert_eq!(
        ghostty.source.value,
        SourceSpec::Template(TemplateRef::User(
            SourceRelPath::parse("templates/ghostty.j2").unwrap()
        ))
    );
    assert_eq!(
        ghostty.targets.get(Platform::Linux).unwrap().value.as_str(),
        "~/.config/ghostty/rosamta"
    );
    assert_eq!(
        ghostty.targets.get(Platform::Macos).unwrap().value.as_str(),
        "~/.config/ghostty/config"
    );

    // Built-in modules + user module `prompt`.
    assert!(cfg.modules.get(&"theme".parse().unwrap()).unwrap().builtin);
    let prompt = cfg.modules.get(&"prompt".parse().unwrap()).unwrap();
    assert!(!prompt.builtin);
    assert_eq!(prompt.version, Some(1));
    assert_eq!(cfg.assignments.len(), 3);
    assert_eq!(cfg.profile.rules.len(), 3);
    assert_eq!(cfg.profile.rules[2].id.as_deref(), Some("work"));
}

#[test]
fn missing_optional_files_succeed_and_missing_manifest_reports_error() {
    let fs = MemFs::new();
    let host = linux_host(&[]);
    let loader = ConfigLoader::new(&fs, &host);

    // Missing local.toml -> empty LocalSettings with default layout.
    let mut diags = Diagnostics::new();
    let (local, layout) = loader.load_layout(&mut diags).unwrap();
    assert!(diags.is_empty());
    assert!(local.file.is_none());
    assert!(local.source.is_none());
    assert!(local.tags.is_empty());

    // Missing manifest.toml -> config.missing-manifest, incomplete.
    let cfg = loader.load(&layout, &mut diags);
    assert!(!cfg.is_complete());
    assert!(diags.contains(codes::CONFIG_MISSING_MANIFEST));
    assert!(cfg.manifest_file.is_none());
    assert!(cfg.profile.rules.is_empty());
    assert!(cfg.modules.get(&"theme".parse().unwrap()).is_some());

    // Add minimal manifest.toml without profile.toml or modules/ -> complete.
    fs.write_file(".local/share/rosamta/manifest.toml", b"");
    let mut diags = Diagnostics::new();
    let cfg = loader.load(&layout, &mut diags);
    assert!(diags.is_empty());
    assert!(cfg.is_complete());
    assert_eq!(cfg.manifest.outputs().count(), 4); // 4 built-ins
}

#[test]
fn read_failed_for_symlinks_and_oversized_files() {
    let fs = MemFs::new();
    let host = linux_host(&[]);
    let loader = ConfigLoader::new(&fs, &host);

    // Symlink local.toml -> config.read-failed.
    fs.symlink(".config/rosamta/local.toml", "/etc/hosts");
    let mut diags = Diagnostics::new();
    assert!(loader.load_layout(&mut diags).is_err());
    assert!(diags.contains(codes::CONFIG_READ_FAILED));

    // Remove symlink local.toml, make manifest.toml a symlink and a module > 4 MiB.
    fs.remove(".config/rosamta/local.toml");
    let mut diags = Diagnostics::new();
    let (_, layout) = loader.load_layout(&mut diags).unwrap();

    fs.symlink(".local/share/rosamta/manifest.toml", "other.toml");
    let oversized = vec![b' '; 4 * 1024 * 1024 + 1];
    fs.write_file(".local/share/rosamta/modules/huge.toml", &oversized);

    let cfg = loader.load(&layout, &mut diags);
    assert!(!cfg.is_complete());
    let read_fails = diags
        .iter()
        .filter(|d| d.code == codes::CONFIG_READ_FAILED)
        .count();
    assert_eq!(read_fails, 2);
}

#[test]
fn not_utf8_and_bom_crlf_line_numbers() {
    let fs = MemFs::new();
    let host = linux_host(&[]);
    let loader = ConfigLoader::new(&fs, &host);
    let mut diags = Diagnostics::new();
    let (_, layout) = loader.load_layout(&mut diags).unwrap();

    // Invalid UTF-8 on line 2 of manifest.toml.
    fs.write_file(".local/share/rosamta/manifest.toml", b"# ok\n\xff\xfe\n");
    let cfg = loader.load(&layout, &mut diags);
    assert!(!cfg.is_complete());
    let d = diags
        .iter()
        .find(|d| d.code == codes::CONFIG_NOT_UTF8)
        .unwrap();
    assert_eq!(d.primary.as_ref().and_then(|l| l.line), Some(2));

    // BOM + CRLF preserves line numbers and normalizes multiline strings to LF.
    let mut bom_crlf = Vec::from("\u{feff}");
    bom_crlf
        .extend_from_slice(b"[values.theme]\r\nforeground = \"\"\"\r\nline1\r\nline2\"\"\"\r\n");
    fs.write_file(".local/share/rosamta/manifest.toml", b"");
    fs.write_file(".local/share/rosamta/modules/a.toml", &bom_crlf);
    let mut diags = Diagnostics::new();
    let cfg = loader.load(&layout, &mut diags);
    assert!(diags.is_empty(), "{:?}", diags.iter().collect::<Vec<_>>());
    assert!(cfg.is_complete());
    assert_eq!(cfg.assignments.len(), 1);
    assert_eq!(cfg.assignments[0].key_at.line, Some(2));
    assert_eq!(
        cfg.assignments[0].value.value,
        RawValue::String("line1\nline2".into())
    );
}

#[test]
fn manifest_errors_cover_all_manifest_codes_and_broken_targets() {
    let fs = MemFs::new();
    let host = linux_host(&[]);
    let loader = ConfigLoader::new(&fs, &host);
    let mut diags = Diagnostics::new();
    let (_, layout) = loader.load_layout(&mut diags).unwrap();

    let manifest_toml = r#"
top_bogus = 1

[outputs.ghostty]
copy = "files/g"
target = "~/.g"

[outputs.both_sources]
copy = "files/a"
template = "templates/a.j2"
target = "~/.a"

[outputs.no_target]
copy = "files/b"

[outputs.bad_perm]
copy = "files/c"
target.linux = "~/.c"
target.windows = 'C:\bad'
permissions = "0200"
unknown_prop = 42

[outputs.good_one]
copy = "files/good"
target = "~/.good"

[builtin.ghotty]
takeover = true

[builtin.alacritty]
removed = true
takeover = true

[builtin.powershell]
removed = true
"#;
    fs.write_file(
        ".local/share/rosamta/manifest.toml",
        manifest_toml.as_bytes(),
    );
    let cfg = loader.load(&layout, &mut diags);

    assert!(!cfg.is_complete());
    assert!(diags.contains(codes::CONFIG_UNKNOWN_KEY));
    assert!(diags.contains(codes::CONFIG_BUILTIN_NAME));
    assert!(diags.contains(codes::CONFIG_SOURCE_CHOICE));
    assert!(diags.contains(codes::CONFIG_MISSING_KEY));
    assert!(diags.contains(codes::CONFIG_INVALID_VALUE));
    assert!(diags.contains(codes::CONFIG_UNKNOWN_BUILTIN));
    assert!(diags.contains(codes::CONFIG_REMOVED_WITH_PROPERTIES));

    // Unknown built-in hints at `ghostty`.
    let unknown_builtin = diags
        .iter()
        .find(|d| d.code == codes::CONFIG_UNKNOWN_BUILTIN)
        .unwrap();
    assert!(
        unknown_builtin
            .hint
            .as_deref()
            .is_some_and(|h| h.contains("ghostty"))
    );

    // Valid outputs still entered the manifest despite sibling errors.
    assert!(cfg.manifest.get(&"good_one".parse().unwrap()).is_some());
    // Removed built-in is in removed_builtins and is_declared, not in outputs.
    let ps: OutputName = "powershell".parse().unwrap();
    assert!(cfg.manifest.get(&ps).is_none());
    assert!(cfg.is_declared(&ps));
    assert_eq!(cfg.manifest.removed_builtins().count(), 1);

    // Broken output with one valid platform target is in broken_targets + is_declared.
    let bad_perm: OutputName = "bad_perm".parse().unwrap();
    assert!(cfg.manifest.get(&bad_perm).is_none());
    assert!(cfg.is_declared(&bad_perm));
    let bt = cfg
        .manifest
        .broken_targets()
        .find(|(n, _)| *n == &bad_perm)
        .map(|(_, t)| t)
        .unwrap();
    assert!(bt.get(Platform::Linux).is_some());
    assert!(bt.get(Platform::Windows).is_none());

    // Broken output with NO valid target is declared but not in broken_targets.
    let no_target: OutputName = "no_target".parse().unwrap();
    assert!(cfg.is_declared(&no_target));
    assert!(cfg.manifest.broken_targets().all(|(n, _)| n != &no_target));
}

#[test]
fn duplicate_output_scan_and_syntax_errors() {
    let origin = Origin::Source(SourceRelPath::parse("manifest.toml").unwrap());

    // Three declarations of `same` (including quoted key) + two of `other`.
    let text = r#"
outputs.same = { copy = "files/a", target = "~/.a" }

[outputs.same]
copy = "files/b"
target = "~/.b"

[outputs . "same"]
copy = "files/c"
target = "~/.c"

[outputs.other]
copy = "files/d"
target = "~/.d"

[outputs.other]
copy = "files/e"
target = "~/.e"
"#;
    let mut diags = Diagnostics::new();
    assert!(parse_manifest(text, &origin, &mut diags).is_err());
    let dups: Vec<_> = diags
        .iter()
        .filter(|d| d.code == codes::CONFIG_DUPLICATE)
        .collect();
    assert_eq!(dups.len(), 2);

    let same = dups.iter().find(|d| d.message.contains("same")).unwrap();
    assert_eq!(same.primary.as_ref().and_then(|l| l.line), Some(2));
    let related_lines: Vec<_> = same.related.iter().filter_map(|(l, _)| l.line).collect();
    assert_eq!(related_lines, [4, 8]);

    // Pure syntax error reports config.syntax.
    let mut diags = Diagnostics::new();
    assert!(parse_manifest("[outputs.a\ncopy = 1", &origin, &mut diags).is_err());
    assert!(diags.contains(codes::CONFIG_SYNTAX));
}

#[test]
fn module_errors_recursive_loading_and_duplicate_module() {
    let fs = MemFs::new();
    let host = linux_host(&[]);
    let loader = ConfigLoader::new(&fs, &host);
    let mut diags = Diagnostics::new();
    let (_, layout) = loader.load_layout(&mut diags).unwrap();

    fs.write_file(".local/share/rosamta/manifest.toml", b"");
    // Non-toml file under modules/ is ignored.
    fs.write_file(".local/share/rosamta/modules/README.md", b"not toml {{{");
    // Duplicate module across two nested files.
    fs.write_file(
        ".local/share/rosamta/modules/a/dup.toml",
        b"[modules.shared]\nversion = 1\n",
    );
    fs.write_file(
        ".local/share/rosamta/modules/b/dup.toml",
        b"[modules.shared]\nversion = 1\n",
    );
    // Invalid field declarations and disallowed `default` in user module.
    let bad_mod = r#"
[modules.bad.fields.bad_range]
type = "integer"
min = 10
max = 5

[modules.bad.fields.bad_enum]
type = "enum"
options = []

[modules.bad.fields.dup_enum]
type = "enum"
options = ["a", "a"]

[modules.bad.fields.wrong_constraint]
type = "string"
min = 1

[modules.bad.fields.no_default_allowed]
type = "string"
default = "hi"

[modules.good]
version = 2
[modules.good.fields.name]
type = "string"
"#;
    fs.write_file(
        ".local/share/rosamta/modules/fields.toml",
        bad_mod.as_bytes(),
    );

    let cfg = loader.load(&layout, &mut diags);
    assert!(!cfg.is_complete());
    assert!(diags.contains(codes::CONFIG_DUPLICATE_MODULE));
    assert!(diags.contains(codes::CONFIG_INVALID_FIELD_DECL));
    assert!(diags.contains(codes::CONFIG_UNKNOWN_KEY));

    // `good` module loaded cleanly despite `bad` having errors.
    let good: ModuleName = "good".parse().unwrap();
    assert_eq!(cfg.modules.get(&good).unwrap().version, Some(2));
    assert!(
        cfg.modules
            .field(&"good.name".parse::<FieldRef>().unwrap())
            .is_some()
    );
    // Duplicated `shared` module is excluded.
    assert!(cfg.modules.get(&"shared".parse().unwrap()).is_none());
}

#[test]
fn profile_duplicate_rule_id_and_layout_overlap() {
    let fs = MemFs::new();
    let host = linux_host(&[]);
    let loader = ConfigLoader::new(&fs, &host);

    // layout.overlap via local.toml `source`.
    fs.write_file(
        ".config/rosamta/local.toml",
        b"source = \"~/.config/rosamta\"\n",
    );
    let mut diags = Diagnostics::new();
    assert!(loader.load_layout(&mut diags).is_err());
    assert!(diags.contains(codes::LAYOUT_OVERLAP));

    // Fix local.toml and test profile.duplicate-rule-id.
    fs.write_file(".config/rosamta/local.toml", b"source = \"~/dots\"\n");
    fs.write_file("dots/manifest.toml", b"");
    fs.write_file(
        "dots/profile.toml",
        b"[[rules]]\nid = \"work\"\nenable = [\"ghostty\"]\n\n[[rules]]\nid = \"work\"\nenable = [\"alacritty\"]\n\n[[rules]]\nid = \"ok\"\nenable = [\"posix-shell\"]\n",
    );
    let mut diags = Diagnostics::new();
    let (_, layout) = loader.load_layout(&mut diags).unwrap();
    let cfg = loader.load(&layout, &mut diags);
    assert!(!cfg.is_complete());
    let dup = diags
        .iter()
        .find(|d| d.code == codes::PROFILE_DUPLICATE_RULE_ID)
        .unwrap();
    assert_eq!(dup.primary.as_ref().and_then(|l| l.line), Some(6));
    assert_eq!(dup.related[0].0.line, Some(2));
    // Independent rule checking: first and third rules still loaded.
    assert_eq!(cfg.profile.rules.len(), 2);
}
