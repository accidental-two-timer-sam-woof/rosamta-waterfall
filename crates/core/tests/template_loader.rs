//! `SourceLoader` against an in-memory home (SDS §4.5).

#![allow(
    clippy::unwrap_used,
    clippy::type_complexity,
    clippy::result_large_err,
    reason = "test helpers"
)]

use std::collections::BTreeMap;

use rosamta_core::config::{
    BuiltinTemplate, OutputDefinition, OutputKind, Ownership, PlatformTargets, SourceSpec,
    TemplateRef,
};
use rosamta_core::diag::{
    DiagCode, Diagnostic, Diagnostics, Located, Origin, SourceLocation, codes,
};
use rosamta_core::host::Platform;
use rosamta_core::layout::Layout;
use rosamta_core::path::{HomePath, SourceRelPath};
use rosamta_core::template::{
    HostValues, LoadedSource, MAX_TEMPLATE_BYTES, MAX_VERBATIM_BYTES, RenderLimits, SourceLoader,
    TemplateEngine, TemplateValues,
};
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

fn output(source: SourceSpec) -> OutputDefinition {
    let at = SourceLocation::at(
        Origin::Source(SourceRelPath::parse("manifest.toml").unwrap()),
        3,
        1,
    );
    OutputDefinition {
        name: "app".parse().unwrap(),
        kind: OutputKind::User,
        declared_at: at.clone(),
        source: Located::new(source, at.clone()),
        targets: PlatformTargets::default(),
        ownership: Located::new(Ownership::Full, at.clone()),
        permissions: None,
        takeover: Located::new(false, at),
    }
}

fn template(rel: &str) -> OutputDefinition {
    output(SourceSpec::Template(TemplateRef::User(
        SourceRelPath::parse(rel).unwrap(),
    )))
}

fn verbatim(rel: &str) -> OutputDefinition {
    output(SourceSpec::Verbatim(SourceRelPath::parse(rel).unwrap()))
}

fn write(fs: &MemFs, rel: &str, bytes: &[u8]) {
    fs.write_file(&format!("{SOURCE}/{rel}"), bytes);
}

fn load(
    fs: &MemFs,
    def: &OutputDefinition,
    budget: Option<u64>,
) -> Result<LoadedSource, Vec<Diagnostic>> {
    let layout = layout();
    let engine = TemplateEngine::new(RenderLimits::default());
    let loader = SourceLoader::new(fs, &layout, &engine);
    let mut diags = Diagnostics::new();
    loader
        .load(def, budget, &mut diags)
        .map_err(|_| diags.iter().cloned().collect())
}

fn load_err(fs: &MemFs, def: &OutputDefinition, budget: Option<u64>) -> Diagnostic {
    let errs = load(fs, def, budget).unwrap_err();
    assert_eq!(errs.len(), 1, "{errs:?}");
    errs.into_iter().next().unwrap()
}

fn assert_code(d: &Diagnostic, code: DiagCode, rel: &str) {
    assert_eq!(d.code, code, "{d:?}");
    assert_eq!(
        d.primary.as_ref().unwrap().origin,
        Origin::Source(SourceRelPath::parse(rel).unwrap())
    );
    assert!(d.hint.is_some(), "{d:?}");
}

fn values() -> TemplateValues {
    let theme = BTreeMap::from([(
        "foreground".parse().unwrap(),
        Some(rosamta_core::config::FieldValue::Color([1, 2, 3])),
    )]);
    TemplateValues::for_tests(
        BTreeMap::from([("theme".parse().unwrap(), theme)]),
        HostValues {
            os: Platform::Linux,
            hostname: "box".to_owned(),
            tags: Default::default(),
        },
    )
}

#[test]
fn user_template_is_read_from_the_source_directory_and_compiled() {
    let fs = MemFs::new();
    write(&fs, "templates/app.j2", b"fg = {{ theme.foreground }}\n");
    let LoadedSource::Template(compiled) = load(&fs, &template("templates/app.j2"), None).unwrap()
    else {
        panic!("expected a template");
    };
    let field = "theme.foreground".parse().unwrap();
    assert!(compiled.references().mentions_field(&field));
    let mut diags = Diagnostics::new();
    let out = compiled.render(&values(), &mut diags).unwrap();
    assert_eq!(out, b"fg = #010203\n");
}

#[test]
fn templates_are_not_limited_by_the_budget() {
    let fs = MemFs::new();
    write(&fs, "t.j2", b"0123456789");
    assert!(matches!(
        load(&fs, &template("t.j2"), Some(0)),
        Ok(LoadedSource::Template(_))
    ));
}

#[test]
fn builtin_template_needs_no_file() {
    let fs = MemFs::new();
    let def = output(SourceSpec::Template(TemplateRef::Builtin(
        BuiltinTemplate::Ghostty,
    )));
    let LoadedSource::Template(compiled) = load(&fs, &def, None).unwrap() else {
        panic!("expected a template");
    };
    assert_eq!(compiled.meta().program.as_deref(), Some("ghostty"));
}

#[test]
fn verbatim_source_keeps_its_bytes_and_observation() {
    let fs = MemFs::new();
    write(&fs, "files/blob", b"\xff\x00raw");
    let LoadedSource::Verbatim { bytes, observation } =
        load(&fs, &verbatim("files/blob"), Some(1024)).unwrap()
    else {
        panic!("expected a verbatim source");
    };
    assert_eq!(bytes, b"\xff\x00raw");
    assert_eq!(observation.at.as_str(), ".local/share/rosamta/files/blob");
}

#[test]
fn template_that_is_not_utf8_is_rejected() {
    let fs = MemFs::new();
    write(&fs, "t.j2", b"a\nb\xff\n");
    let err = load_err(&fs, &template("t.j2"), None);
    assert_code(&err, codes::TEMPLATE_NOT_UTF8, "t.j2");
    assert_eq!(err.primary.unwrap().line, Some(2));
}

#[test]
fn missing_source_fails_to_read() {
    let fs = MemFs::new();
    let err = load_err(&fs, &template("missing.j2"), None);
    assert_code(&err, codes::TEMPLATE_READ_FAILED, "missing.j2");
    let err = load_err(&fs, &verbatim("files/missing"), None);
    assert_code(&err, codes::TEMPLATE_READ_FAILED, "files/missing");
}

#[test]
fn link_in_the_path_fails_to_read() {
    let fs = MemFs::new();
    fs.mkdir("elsewhere");
    fs.write_file("elsewhere/t.j2", b"x");
    fs.symlink(&format!("{SOURCE}/templates"), "../../../elsewhere");
    let err = load_err(&fs, &template("templates/t.j2"), None);
    assert_code(&err, codes::TEMPLATE_READ_FAILED, "templates/t.j2");
}

#[test]
fn template_over_4_mib_fails_without_reading() {
    let fs = MemFs::new();
    let size = MAX_TEMPLATE_BYTES as usize + 1;
    write(&fs, "big.j2", &vec![b'x'; size]);
    let err = load_err(&fs, &template("big.j2"), None);
    assert_code(&err, codes::TEMPLATE_READ_FAILED, "big.j2");
    assert!(
        err.message.contains(&MAX_TEMPLATE_BYTES.to_string()),
        "{err:?}"
    );
    assert!(err.message.contains(&size.to_string()), "{err:?}");
}

#[test]
fn verbatim_over_16_mib_fails_even_with_a_smaller_budget() {
    let fs = MemFs::new();
    let size = MAX_VERBATIM_BYTES as usize + 1;
    write(&fs, "files/big", &vec![0; size]);
    for budget in [None, Some(10), Some(u64::MAX)] {
        let err = load_err(&fs, &verbatim("files/big"), budget);
        assert_code(&err, codes::TEMPLATE_READ_FAILED, "files/big");
        assert!(
            err.message.contains(&MAX_VERBATIM_BYTES.to_string()),
            "{err:?}"
        );
    }
}

#[test]
fn verbatim_over_the_budget_reports_budget_exceeded() {
    let fs = MemFs::new();
    write(&fs, "files/data", &[7; 100]);
    let err = load_err(&fs, &verbatim("files/data"), Some(99));
    assert_code(&err, codes::PLAN_BUDGET_EXCEEDED, "files/data");
    assert!(err.message.contains("100"), "{err:?}");
    assert!(err.message.contains("99"), "{err:?}");
    assert!(load(&fs, &verbatim("files/data"), Some(100)).is_ok());
    assert!(load(&fs, &verbatim("files/data"), None).is_ok());
}

#[test]
fn references_of_a_verbatim_copy_do_not_open_it() {
    let fs = MemFs::new();
    let layout = layout();
    let engine = TemplateEngine::new(RenderLimits::default());
    let loader = SourceLoader::new(&fs, &layout, &engine);
    let mut diags = Diagnostics::new();
    let refs = loader
        .references(&verbatim("files/missing"), &mut diags)
        .unwrap();
    assert_eq!(refs, Default::default());
    assert!(diags.is_empty());

    write(&fs, "t.j2", b"{{ font.family }}{{ theme[k] }}");
    let refs = loader.references(&template("t.j2"), &mut diags).unwrap();
    assert!(refs.mentions_field(&"font.family".parse().unwrap()));
    assert!(refs.whole_modules.contains(&"theme".parse().unwrap()));

    let err = loader.references(&template("missing.j2"), &mut diags);
    assert!(err.is_err());
    assert!(diags.contains(codes::TEMPLATE_READ_FAILED));
}

#[test]
fn template_cannot_include_a_file_from_the_source_directory() {
    let fs = MemFs::new();
    write(&fs, "part.j2", b"secret");
    write(&fs, "t.j2", b"{% include \"part.j2\" %}");
    let LoadedSource::Template(compiled) = load(&fs, &template("t.j2"), None).unwrap() else {
        panic!("expected a template");
    };
    let mut diags = Diagnostics::new();
    assert!(compiled.render(&values(), &mut diags).is_err());
    let err = diags.iter().next().unwrap();
    assert_code(err, codes::TEMPLATE_INCLUDE, "t.j2");
    assert_eq!(err.primary.as_ref().unwrap().line, Some(1));
}

#[test]
fn syntax_error_locates_the_source_file() {
    let fs = MemFs::new();
    write(&fs, "t.j2", b"a\n{% if x %}\n");
    let err = load_err(&fs, &template("t.j2"), None);
    assert_code(&err, codes::TEMPLATE_SYNTAX, "t.j2");
    assert_eq!(err.primary.unwrap().line, Some(2));
}
