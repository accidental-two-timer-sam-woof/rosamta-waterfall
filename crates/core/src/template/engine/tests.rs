//! Unit tests of the environment, references, rendering, and errors.

#![allow(
    clippy::unwrap_used,
    clippy::type_complexity,
    clippy::result_large_err,
    reason = "test helpers"
)]

use std::collections::{BTreeMap, BTreeSet};

use crate::config::{FieldDecl, FieldType, FieldValue, ModuleDecl, ModuleSet};
use crate::diag::{DiagCode, Diagnostic, Diagnostics, Origin, SourceLocation, codes};
use crate::host::Platform;
use crate::name::{FieldRef, ModuleName};
use crate::path::SourceRelPath;
use crate::template::{
    CompiledTemplate, HostValues, LoadedSource, RenderLimits, TemplateEngine, TemplateText,
    TemplateValues,
};

fn origin() -> Origin {
    Origin::Source(SourceRelPath::parse("templates/app.j2").unwrap())
}

fn text(source: &str) -> TemplateText {
    TemplateText {
        origin: origin(),
        text: source.to_owned(),
        observation: None,
    }
}

fn s(v: &str) -> Option<FieldValue> {
    Some(FieldValue::String(v.to_owned()))
}

fn host() -> HostValues {
    HostValues {
        os: Platform::Linux,
        hostname: "box".to_owned(),
        tags: ["work", "laptop"]
            .iter()
            .map(|t| t.parse().unwrap())
            .collect(),
    }
}

/// `theme` and `font` with a few fields, as in the §2.3 probe.
fn values() -> TemplateValues {
    values_with(&[
        (
            "theme",
            vec![
                ("foreground", Some(FieldValue::Color([0xd0, 0xd0, 0xd0]))),
                ("cursor", Some(FieldValue::Color([0xff, 0xff, 0xff]))),
                ("selection", Some(FieldValue::Color([0x44, 0x44, 0x44]))),
                ("opacity", None),
            ],
        ),
        ("font", vec![("family", s("Iosevka")), ("size", None)]),
    ])
}

fn values_with(modules: &[(&str, Vec<(&str, Option<FieldValue>)>)]) -> TemplateValues {
    let modules = modules
        .iter()
        .map(|(m, fields)| {
            let fields = fields
                .iter()
                .map(|(f, v)| (f.parse().unwrap(), v.clone()))
                .collect();
            (m.parse().unwrap(), fields)
        })
        .collect();
    TemplateValues::for_tests(modules, host())
}

fn compile_with(limits: RenderLimits, source: &str) -> Result<CompiledTemplate, Vec<Diagnostic>> {
    let mut diags = Diagnostics::new();
    TemplateEngine::new(limits)
        .compile(text(source), &mut diags)
        .map_err(|_| diags.iter().cloned().collect())
}

fn compile(source: &str) -> CompiledTemplate {
    compile_with(RenderLimits::default(), source).unwrap()
}

fn compile_err(source: &str) -> Diagnostic {
    let errs = compile_with(RenderLimits::default(), source).unwrap_err();
    assert_eq!(errs.len(), 1, "{errs:?}");
    errs.into_iter().next().unwrap()
}

fn render_with(
    limits: RenderLimits,
    source: &str,
    values: &TemplateValues,
) -> Result<String, Diagnostic> {
    let compiled = compile_with(limits, source).unwrap();
    let mut diags = Diagnostics::new();
    match compiled.render(values, &mut diags) {
        Ok(bytes) => {
            assert!(diags.is_empty());
            Ok(String::from_utf8(bytes).unwrap())
        }
        Err(_) => {
            assert_eq!(diags.len(), 1, "{diags:?}");
            Err(diags.iter().next().cloned().unwrap())
        }
    }
}

fn render(source: &str) -> String {
    render_with(RenderLimits::default(), source, &values()).unwrap()
}

fn render_err(source: &str) -> Diagnostic {
    render_with(RenderLimits::default(), source, &values()).unwrap_err()
}

fn assert_at(d: &Diagnostic, code: DiagCode, line: u32) {
    assert_eq!(d.code, code, "{d:?}");
    let at = d.primary.as_ref().unwrap();
    assert_eq!(at.origin, origin());
    assert_eq!(at.line, Some(line), "{d:?}");
    assert!(d.hint.is_some(), "{d:?}");
}

// --- The public names (MNT-001) -----------------------------------------

#[test]
fn host_variables() {
    assert_eq!(render("{{ host.os }}"), "linux");
    assert_eq!(render("{{ host.hostname }}"), "box");
    assert_eq!(render("{{ host.tags | join(',') }}"), "laptop,work");
}

#[test]
fn rgb_function() {
    assert_eq!(
        render("{{ rgb(theme.foreground) | join(' ') }}"),
        "208 208 208"
    );
    assert_eq!(render("{{ rgb('#FF8000') | join(' ') }}"), "255 128 0");
    let err = render_err("\n{{ rgb('red') }}");
    assert_at(&err, codes::TEMPLATE_RENDER, 2);
    assert!(err.message.contains("color"), "{err:?}");
}

#[test]
fn rgb_unit_function() {
    assert_eq!(
        render("{{ rgb_unit('#ff0033') | join(' ') }}"),
        "1.0 0.0 0.2"
    );
    assert_eq!(render_err("{{ rgb_unit(1) }}").code, codes::TEMPLATE_RENDER);
}

#[test]
fn none_test() {
    let source = "{% if theme.opacity is not none %}opacity{% endif %}{% if theme.opacity is none %}unset{% endif %}";
    assert_eq!(render(source), "unset");
    assert_eq!(render("{{ font.family is none }}"), "False");
}

#[test]
fn lower_and_upper_filters() {
    assert_eq!(render("{{ 'AbC' | lower }}{{ 'AbC' | upper }}"), "abcABC");
}

#[test]
fn replace_filter() {
    assert_eq!(render("{{ 'a-b-c' | replace('-', '+') }}"), "a+b+c");
}

#[test]
fn split_and_join_filters() {
    assert_eq!(render("{{ ('a+b+c' | split('+'))[-1] }}"), "c");
    assert_eq!(render("{{ 'a+b' | split('+') | join(', ') }}"), "a, b");
    assert_eq!(render("{{ [1, 2] | join('') }}"), "12");
    assert_eq!(
        render_err("{{ 'ab' | split('') }}").code,
        codes::TEMPLATE_RENDER
    );
    assert_eq!(
        render_err("{{ 'ab' | join(',') }}").code,
        codes::TEMPLATE_RENDER
    );
}

#[test]
fn items_filter_sorts_by_name() {
    assert_eq!(
        render("{% for k, v in {'b': 2, 'a': 1} | items %}{{ k }}={{ v }};{% endfor %}"),
        "a=1;b=2;"
    );
    assert_eq!(render_err("{{ [1] | items }}").code, codes::TEMPLATE_RENDER);
}

#[test]
fn length_filter() {
    assert_eq!(
        render("{{ 'héllo' | length }} {{ [1, 2] | length }} {{ {'a': 1} | length }}"),
        "5 2 1"
    );
}

#[test]
fn tojson_filter_escapes_control_characters() {
    assert_eq!(render("{{ font.family | tojson }}"), "\"Iosevka\"");
    let v = values_with(&[("m", vec![("s", s("a\"b\\c\n\t\u{7f}\u{80}\u{1f}é"))])]);
    assert_eq!(
        render_with(RenderLimits::default(), "{{ m.s | tojson }}", &v).unwrap(),
        r#""a\"b\\c\u000a\u0009\u007f\u0080\u001fé""#
    );
    assert_eq!(
        render("{{ {'b': [1, 2.5, true, none], 'a': 'x'} | tojson }}"),
        r#"{"a":"x","b":[1,2.5,true,null]}"#
    );
}

#[test]
fn sh_quote_filter() {
    assert_eq!(
        render("{{ \"it's $HOME\" | sh_quote }}"),
        r"'it'\''s $HOME'"
    );
    assert_eq!(render("{{ 3 | sh_quote }}"), "'3'");
    assert_eq!(
        render_err("{{ none | sh_quote }}").code,
        codes::TEMPLATE_RENDER
    );
}

#[test]
fn ps_quote_filter() {
    assert_eq!(render("{{ \"it's $env:X\" | ps_quote }}"), "'it''s $env:X'");
    assert_eq!(
        render("{{ 'a\u{2019}b' | ps_quote }}"),
        "'a\u{2019}\u{2019}b'"
    );
}

#[test]
fn unregistered_builtins_are_unknown() {
    for source in [
        "{{ 'a' | title }}",
        "{{ 'x' | default('y') }}",
        "{% for i in range(3) %}{% endfor %}",
        "{{ namespace() }}",
        "{{ 1 is defined }}",
        "{{ 'a' | safe }}",
        "{{ 'a' | escape }}",
        "{{ 'a'.upper() }}",
    ] {
        let err = render_err(source);
        assert_eq!(err.code, codes::TEMPLATE_RENDER, "{source}: {err:?}");
    }
}

#[test]
fn global_names_are_host_and_the_functions() {
    assert_eq!(TemplateEngine::global_names(), ["host", "rgb", "rgb_unit"]);
}

// --- Environment settings (§2.3) -----------------------------------------

#[test]
fn trailing_newline_is_kept_and_nothing_is_escaped() {
    assert_eq!(render("<&>\n"), "<&>\n");
    assert_eq!(render("{{ '<&\">' }}\n\n"), "<&\">\n\n");
}

#[test]
fn optional_field_without_value_is_none() {
    assert_eq!(
        render("{% if theme.opacity is not none %}opacity = 1\n{% endif %}end\n"),
        "end\n"
    );
}

#[test]
fn colors_render_as_lowercase_hex() {
    let v = values_with(&[(
        "theme",
        vec![("fg", Some(FieldValue::Color([0xab, 0, 0x0f])))],
    )]);
    assert_eq!(
        render_with(RenderLimits::default(), "{{ theme.fg }}", &v).unwrap(),
        "#ab000f"
    );
}

#[test]
fn field_values_render_as_their_kinds() {
    let map = BTreeMap::from([("EDITOR".to_owned(), FieldValue::String("nvim".to_owned()))]);
    let v = values_with(&[(
        "m",
        vec![
            ("i", Some(FieldValue::Integer(-3))),
            ("d", Some(FieldValue::Decimal(0.5))),
            ("w", Some(FieldValue::Decimal(13.0))),
            ("b", Some(FieldValue::Boolean(true))),
            ("e", Some(FieldValue::Enum("beam".to_owned()))),
            ("l", Some(FieldValue::List(vec![FieldValue::Integer(1)]))),
            ("map", Some(FieldValue::Map(map))),
        ],
    )]);
    let out = render_with(
        RenderLimits::default(),
        "{{ m.i }} {{ m.d }} {{ m.w }} {{ m.b }} {{ m.e }} {{ m.l[0] }} {{ m.map.EDITOR }}",
        &v,
    )
    .unwrap();
    assert_eq!(out, "-3 0.5 13.0 True beam 1 nvim");
}

#[test]
fn metadata_comment_renders_as_nothing() {
    let source = "{#- rosamta\nprogram = \"ghostty\"\nformat_version = \"1.2\"\n[requires]\ntheme = 1\n-#}\nfg = {{ theme.foreground }}\n";
    let compiled = compile(source);
    assert_eq!(compiled.meta().program.as_deref(), Some("ghostty"));
    assert_eq!(compiled.meta().format_version.as_deref(), Some("1.2"));
    assert_eq!(render(source), "fg = #d0d0d0\n");
    let err = render_err(&source.replace("foreground", "forground"));
    assert_at(&err, codes::TEMPLATE_RENDER, 7);
}

#[test]
fn metadata_and_syntax_errors_are_both_reported() {
    let errs = compile_with(
        RenderLimits::default(),
        "{#- rosamta\nprogram = 1\n-#}\n{% if %}",
    )
    .unwrap_err();
    let found: Vec<_> = errs.iter().map(|d| d.code).collect();
    assert_eq!(found, [codes::TEMPLATE_META, codes::TEMPLATE_SYNTAX]);
}

// --- References (§2.3 probe table) ---------------------------------------

fn fields(compiled: &CompiledTemplate) -> BTreeSet<String> {
    compiled
        .references()
        .fields
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn whole(compiled: &CompiledTemplate) -> BTreeSet<String> {
    compiled
        .references()
        .whole_modules
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

const PROBE: &str = r#"[colors.primary]
foreground = "{{ theme.foreground }}"
{% if theme.opacity is not none %}opacity = {{ theme.opacity }}
{% endif %}{% if host.os == "windows" %}shell = "{{ shellrc.windows_shell }}"
{% endif %}font = "{{ font.family }}"
{% for key in ["cursor", "selection"] %}{{ key }} = "{{ theme[key] }}"
{% endfor %}cursor_rgb = "{{ rgb(theme['cursor']) | join(',') }}"
"#;

#[test]
fn references_cover_untaken_branches_and_fall_back_to_the_module() {
    let compiled = compile(PROBE);
    assert_eq!(
        fields(&compiled),
        set(&[
            "font.family",
            "shellrc.windows_shell",
            "theme.foreground",
            "theme.opacity"
        ])
    );
    assert_eq!(whole(&compiled), set(&["theme"]));
    let theme: ModuleName = "theme".parse().unwrap();
    let shellrc: ModuleName = "shellrc".parse().unwrap();
    assert!(compiled.references().mentions_module(&shellrc));
    let cursor: FieldRef = "theme.cursor".parse().unwrap();
    assert!(compiled.references().mentions_field(&cursor));
    assert!(compiled.references().mentions_module(&theme));
    // The windows branch is not taken, so the missing module never errors.
    assert!(render(PROBE).contains("cursor_rgb = \"255,255,255\""));
}

#[test]
fn references_stop_at_the_field_and_skip_locals_and_metadata() {
    let compiled = compile(
        "{#- rosamta\nprogram = \"x\"\n-#}\n{{ shellrc.env.EDITOR }}{% set x = font %}{{ x.size }}\
         {% for c in theme.ansi %}{{ loop.index }}{{ c }}{% endfor %}\
         {% macro m(a) %}{{ a }}{{ terminal.keybindings }}{% endmacro %}{{ m(1) }}{{ host.tags }}",
    );
    assert_eq!(
        fields(&compiled),
        set(&["shellrc.env", "terminal.keybindings", "theme.ansi"])
    );
    assert_eq!(whole(&compiled), set(&["font"]));
}

#[test]
fn references_do_not_follow_include() {
    let compiled = compile("{{ theme.foreground }}\n{% include \"part.j2\" %}");
    assert_eq!(fields(&compiled), set(&["theme.foreground"]));
}

// --- Unknown references (USE-003) ----------------------------------------

fn module(name: &str, fields: &[&str]) -> ModuleDecl {
    let at = SourceLocation::new(Origin::Builtin("builtin:test"));
    ModuleDecl {
        name: name.parse().unwrap(),
        builtin: false,
        version: Some(1),
        fields: fields
            .iter()
            .map(|f| {
                let decl = FieldDecl {
                    name: f.parse().unwrap(),
                    ty: FieldType::String,
                    required: false,
                    description: None,
                    default: None,
                    declared_at: at.clone(),
                };
                (decl.name.clone(), decl)
            })
            .collect(),
        declared_at: at.clone(),
    }
}

#[test]
fn unknown_references_name_the_path_and_every_line() {
    let modules = ModuleSet::new([module("theme", &["foreground", "cursor"])]);
    let compiled = compile(
        "{{ theme.forground }}\n{% if false %}{{ theme . forground }}{% endif %}\n\
         {{ colors.red }}\n{{ host.home }}{{ host.os }}\n{{ theme.cursor }}{{ rgb(theme.cursor) }}\n\
         {{ shellrc }}",
    );
    let unknown = compiled.unknown_references(&modules);
    let found: Vec<(&str, Vec<(Option<u32>, Option<u32>)>)> = unknown
        .iter()
        .map(|u| {
            (
                u.path.as_str(),
                u.at.iter().map(|a| (a.line, a.column)).collect(),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            ("colors.red", vec![(Some(3), Some(4))]),
            ("host.home", vec![(Some(4), Some(4))]),
            ("shellrc", vec![(Some(6), Some(4))]),
            (
                "theme.forground",
                vec![(Some(1), Some(4)), (Some(2), Some(18))]
            ),
        ]
    );
    for u in &unknown {
        assert!(u.at.iter().all(|a| a.origin == origin()));
    }
}

#[test]
fn unknown_reference_written_only_in_strings_has_no_line() {
    let modules = ModuleSet::new([module("theme", &["foreground"])]);
    let compiled = compile("{{ theme['x'] }}{{ theme.x }}");
    let mut compiled_refs = compiled.unknown_references(&modules);
    assert_eq!(compiled_refs.len(), 1);
    let unknown = compiled_refs.remove(0);
    assert_eq!(unknown.path, "theme.x");
    assert_eq!(unknown.at.len(), 1);

    // The test builder has no text to search.
    let LoadedSource::Template(built) =
        LoadedSource::template_for_tests(Default::default(), compiled.references().clone())
    else {
        unreachable!()
    };
    let unknown = built.unknown_references(&modules);
    assert_eq!(unknown.len(), 1);
    assert!(unknown[0].at.is_empty());
}

// --- Errors (USE-003) -----------------------------------------------------

#[test]
fn misspelled_field_names_line_path_and_similar_fields() {
    let err = render_err("a\nb = \"{{ theme.forground }}\"\n");
    assert_at(&err, codes::TEMPLATE_RENDER, 2);
    assert!(err.message.contains("theme.forground"), "{err:?}");
    assert_eq!(err.hint.as_deref(), Some("did you mean foreground?"));
}

#[test]
fn unknown_field_without_similar_names_lists_the_fields() {
    let err = render_err("{{ font.weight }}");
    assert_eq!(
        err.hint.as_deref(),
        Some("the fields of font are: family, size")
    );
}

#[test]
fn missing_module_names_line_and_name() {
    let err = render_err("a\n\n{{ fonts.family }}\n");
    assert_at(&err, codes::TEMPLATE_RENDER, 3);
    assert!(err.message.contains("fonts.family"), "{err:?}");
    assert_eq!(err.hint.as_deref(), Some("did you mean font?"));
}

#[test]
fn missing_field_in_condition_fails() {
    let err = render_err("{% if theme.blink %}x{% endif %}\n");
    assert_at(&err, codes::TEMPLATE_RENDER, 1);
}

#[test]
fn unknown_filter_test_and_function_suggest_registered_names() {
    let err = render_err("\n{{ 'a' | uper }}");
    assert_at(&err, codes::TEMPLATE_RENDER, 2);
    assert!(err.message.contains("uper"));
    assert_eq!(err.hint.as_deref(), Some("did you mean upper?"));

    let err = render_err("{{ 1 is nne }}");
    assert_eq!(err.hint.as_deref(), Some("did you mean none?"));

    let err = render_err("{{ rbg('#000000') }}");
    assert!(err.message.contains("rbg"), "{err:?}");
    assert_eq!(err.hint.as_deref(), Some("did you mean rgb?"));

    let err = render_err("{{ range(3) }}");
    assert_eq!(
        err.hint.as_deref(),
        Some("the functions are: rgb, rgb_unit")
    );
}

#[test]
fn unclosed_if_reports_the_opening_line() {
    let err = compile_err("a\n{% if theme.opacity is not none %}\nb\nc\n");
    assert_at(&err, codes::TEMPLATE_SYNTAX, 2);
    assert!(err.hint.as_deref().unwrap().contains("endif"), "{err:?}");
}

#[test]
fn unclosed_block_is_found_at_its_opening_tag() {
    // MiniJinja itself reports the line of the last token here.
    let err = compile_err("{% for x in theme.ansi %}\n{{ x }}\n");
    assert_at(&err, codes::TEMPLATE_SYNTAX, 1);
    assert!(err.hint.as_deref().unwrap().contains("endfor"), "{err:?}");

    let err = compile_err(
        "{% set a = 1 %}{% if a %}\n{% for x in [1] %}{% set y %}1{% endset %}{% endfor %}\n{% macro m() %}\n",
    );
    assert_at(&err, codes::TEMPLATE_SYNTAX, 3);
    assert!(err.hint.as_deref().unwrap().contains("endmacro"), "{err:?}");
}

#[test]
fn unterminated_string_reports_its_opening_line() {
    let err = compile_err("a\n{{ \"oops }}\nb\nc\n");
    assert_at(&err, codes::TEMPLATE_SYNTAX, 2);
    assert_eq!(err.primary.unwrap().column, Some(4));
}

#[test]
fn include_import_from_and_extends_are_rejected() {
    for source in [
        "x\n{% include \"part.j2\" %}",
        "x\n{% include \"templates/app.j2\" %}",
        "x\n{% include \"../../secret\" ignore missing %}",
        "x\n{% import \"m.j2\" as m %}",
        "x\n{% from \"m.j2\" import a %}",
        "x\n{% extends \"base.j2\" %}",
    ] {
        let err = render_err(source);
        assert_at(&err, codes::TEMPLATE_INCLUDE, 2);
        assert!(err.hint.as_deref().unwrap().contains("macro"), "{err:?}");
    }
}

#[test]
fn include_in_an_untaken_branch_is_not_found() {
    assert_eq!(
        render("{% if false %}{% include \"x\" %}{% endif %}ok"),
        "ok"
    );
}

// --- Limits ---------------------------------------------------------------

#[test]
fn endless_loop_runs_out_of_fuel() {
    let limits = RenderLimits {
        fuel: 10_000,
        ..RenderLimits::default()
    };
    let source = "a\n{% for x in theme.foreground * 100000 %}{{ x }}{% endfor %}";
    let err = render_with(limits, source, &values()).unwrap_err();
    assert_at(&err, codes::TEMPLATE_FUEL_EXHAUSTED, 2);
}

#[test]
fn default_fuel_stops_a_long_loop() {
    let ten = "[1,2,3,4,5,6,7,8,9,10]";
    let mut source = String::new();
    for i in 0..8 {
        source.push_str(&format!("{{% for x{i} in {ten} %}}"));
    }
    source.push_str(&"{% endfor %}".repeat(8));
    let err = render_with(RenderLimits::default(), &source, &values()).unwrap_err();
    assert_eq!(err.code, codes::TEMPLATE_FUEL_EXHAUSTED);
}

#[test]
fn output_over_the_limit_fails() {
    let limits = RenderLimits {
        max_output_bytes: 10,
        ..RenderLimits::default()
    };
    assert_eq!(
        render_with(limits, "0123456789", &values()).unwrap(),
        "0123456789"
    );
    let err = render_with(limits, "0123456789\n", &values()).unwrap_err();
    assert_eq!(err.code, codes::TEMPLATE_OUTPUT_TOO_LARGE);
    assert_eq!(err.primary.unwrap().origin, origin());
    assert!(err.hint.is_some());
}

#[test]
fn output_limit_stops_a_loop_that_keeps_writing() {
    let limits = RenderLimits {
        max_output_bytes: 1024,
        ..RenderLimits::default()
    };
    let source = "{% for x in 'x' * 100000 %}{{ x }}{% endfor %}";
    let err = render_with(limits, source, &values()).unwrap_err();
    assert_eq!(err.code, codes::TEMPLATE_OUTPUT_TOO_LARGE);
}

#[test]
fn deep_recursion_is_a_render_error() {
    let limits = RenderLimits {
        recursion_limit: 20,
        ..RenderLimits::default()
    };
    let source = "{% macro f(n) %}{{ f(n) }}{% endmacro %}\n{{ f(1) }}";
    let err = render_with(limits, source, &values()).unwrap_err();
    assert_eq!(err.code, codes::TEMPLATE_RENDER);
    assert!(err.message.contains("recursion"), "{err:?}");
}

#[test]
fn test_builder_templates_cannot_render() {
    let LoadedSource::Template(compiled) =
        LoadedSource::template_for_tests(Default::default(), Default::default())
    else {
        unreachable!()
    };
    let mut diags = Diagnostics::new();
    assert!(compiled.render(&values(), &mut diags).is_err());
    assert!(diags.contains(codes::TEMPLATE_RENDER));
}
