//! Tests of the built-in templates (SDS §5.6, §5.9, FR-TPL-002, DATA-002).

#![allow(
    clippy::unwrap_used,
    clippy::type_complexity,
    clippy::result_large_err,
    reason = "test helpers"
)]

use std::collections::{BTreeMap, BTreeSet};

use crate::config::{BuiltinTemplate, FieldDecl, FieldType, FieldValue, ModuleDecl, ModuleSet};
use crate::diag::{Diagnostics, Origin, SourceLocation};
use crate::host::Platform;
use crate::name::{FieldName, ModuleName};
use crate::template::{
    CompiledTemplate, HostValues, RenderLimits, TemplateEngine, TemplateText, TemplateValues,
};

const ANSI: [[u8; 3]; 16] = [
    [0x00, 0x00, 0x00],
    [0xcd, 0x00, 0x00],
    [0x00, 0xcd, 0x00],
    [0xcd, 0xcd, 0x00],
    [0x00, 0x00, 0xee],
    [0xcd, 0x00, 0xcd],
    [0x00, 0xcd, 0xcd],
    [0xe5, 0xe5, 0xe5],
    [0x7f, 0x7f, 0x7f],
    [0xff, 0x00, 0x00],
    [0x00, 0xff, 0x00],
    [0xff, 0xff, 0x00],
    [0x5c, 0x5c, 0xff],
    [0xff, 0x00, 0xff],
    [0x00, 0xff, 0xff],
    [0xff, 0xff, 0xff],
];

const ACTIONS: [&str; 9] = [
    "copy",
    "paste",
    "new_tab",
    "close_tab",
    "next_tab",
    "previous_tab",
    "increase_font_size",
    "decrease_font_size",
    "reset_font_size",
];

/// The §5.6 fields with their defaults; optional fields have none.
fn defaults() -> BTreeMap<&'static str, Vec<(&'static str, Option<FieldValue>)>> {
    let ansi = FieldValue::List(ANSI.iter().map(|c| FieldValue::Color(*c)).collect());
    BTreeMap::from([
        (
            "theme",
            vec![
                ("foreground", Some(FieldValue::Color(ANSI[7]))),
                ("background", Some(FieldValue::Color(ANSI[0]))),
                ("cursor", None),
                ("ansi", Some(ansi)),
                ("opacity", None),
            ],
        ),
        ("font", vec![("family", None), ("size", None)]),
        (
            "shellrc",
            vec![("env", None), ("aliases", None), ("path", None)],
        ),
        (
            "terminal",
            vec![
                ("cursor_shape", None),
                ("scrollback", None),
                ("keybindings", None),
            ],
        ),
    ])
}

fn string_map(pairs: &[(&str, &str)]) -> FieldValue {
    FieldValue::Map(
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), FieldValue::String((*v).to_owned())))
            .collect(),
    )
}

/// A value different from the default for every field.
fn sample(module: &str, field: &str) -> FieldValue {
    match (module, field) {
        ("theme", "ansi") => {
            let mut colors: Vec<FieldValue> = ANSI.iter().map(|c| FieldValue::Color(*c)).collect();
            colors[15] = FieldValue::Color([0x12, 0x34, 0x56]);
            FieldValue::List(colors)
        }
        ("theme", "opacity") => FieldValue::Decimal(0.85),
        ("theme", _) => FieldValue::Color([0x12, 0x34, 0x56]),
        ("font", "family") => FieldValue::String("Iosevka \"Term\"".to_owned()),
        ("font", "size") => FieldValue::Decimal(13.5),
        ("shellrc", "env") => string_map(&[("EDITOR", "nvim"), ("PAGER", "less -R 'x'")]),
        ("shellrc", "aliases") => string_map(&[("ll", "ls -l"), ("g", "git")]),
        ("shellrc", "path") => FieldValue::List(vec![
            FieldValue::String("/opt/bin".to_owned()),
            FieldValue::String("/usr/local/go/bin".to_owned()),
        ]),
        ("terminal", "cursor_shape") => FieldValue::Enum("beam".to_owned()),
        ("terminal", "scrollback") => FieldValue::Integer(5000),
        ("terminal", "keybindings") => keybindings(),
        _ => panic!("no sample for {module}.{field}"),
    }
}

fn keybindings() -> FieldValue {
    let keys = [
        "ctrl+shift+c",
        "ctrl+shift+v",
        "ctrl+shift+t",
        "ctrl+shift+w",
        "ctrl+tab",
        "ctrl+shift+tab",
        "ctrl+plus",
        "ctrl+minus",
        "ctrl+0",
    ];
    FieldValue::Map(
        keys.iter()
            .zip(ACTIONS)
            .map(|(k, a)| ((*k).to_owned(), FieldValue::Enum(a.to_owned())))
            .collect(),
    )
}

fn host(os: Platform) -> HostValues {
    HostValues {
        os,
        hostname: "box".to_owned(),
        tags: BTreeSet::new(),
    }
}

fn values(
    modules: &BTreeMap<&'static str, Vec<(&'static str, Option<FieldValue>)>>,
    os: Platform,
) -> TemplateValues {
    let modules: BTreeMap<ModuleName, BTreeMap<FieldName, Option<FieldValue>>> = modules
        .iter()
        .map(|(m, fields)| {
            let fields = fields
                .iter()
                .map(|(f, v)| (f.parse().unwrap(), v.clone()))
                .collect();
            (m.parse().unwrap(), fields)
        })
        .collect();
    TemplateValues::for_tests(modules, host(os))
}

fn compile(t: BuiltinTemplate) -> CompiledTemplate {
    let mut diags = Diagnostics::new();
    let compiled = TemplateEngine::new(RenderLimits::default()).compile(
        TemplateText {
            origin: Origin::Builtin("builtin:test"),
            text: t.text().to_owned(),
            observation: None,
        },
        &mut diags,
    );
    assert!(diags.is_empty(), "{}: {diags:?}", t.name());
    compiled.unwrap()
}

fn render(t: BuiltinTemplate, v: &TemplateValues) -> String {
    let mut diags = Diagnostics::new();
    let out = compile(t).render(v, &mut diags);
    assert!(diags.is_empty(), "{}: {diags:?}", t.name());
    String::from_utf8(out.unwrap()).unwrap()
}

fn all_set() -> BTreeMap<&'static str, Vec<(&'static str, Option<FieldValue>)>> {
    let mut modules = defaults();
    for (module, fields) in &mut modules {
        for (field, value) in fields {
            *value = Some(sample(module, field));
        }
    }
    modules
}

/// The modules of §5.6 as declarations, for `unknown_references`.
fn builtin_modules() -> ModuleSet {
    let at = SourceLocation::new(Origin::Builtin("builtin:test"));
    ModuleSet::new(defaults().into_iter().map(|(m, fields)| {
        ModuleDecl {
            name: m.parse().unwrap(),
            builtin: true,
            version: Some(1),
            fields: fields
                .into_iter()
                .map(|(f, _)| {
                    let name: FieldName = f.parse().unwrap();
                    let decl = FieldDecl {
                        name: name.clone(),
                        ty: FieldType::String,
                        required: false,
                        description: None,
                        default: None,
                        declared_at: at.clone(),
                    };
                    (name, decl)
                })
                .collect(),
            declared_at: at.clone(),
        }
    }))
}

#[test]
fn every_builtin_template_has_program_and_format_version() {
    let expected = [
        (
            BuiltinTemplate::Ghostty,
            "ghostty",
            "1.2",
            &["theme", "font", "terminal"][..],
        ),
        (
            BuiltinTemplate::Alacritty,
            "alacritty",
            "0.15",
            &["theme", "font", "terminal"],
        ),
        (
            BuiltinTemplate::PosixShell,
            "sh",
            "POSIX.1-2017",
            &["shellrc"],
        ),
        (
            BuiltinTemplate::Powershell,
            "powershell",
            "5.1",
            &["shellrc"],
        ),
    ];
    for (t, program, version, modules) in expected {
        let compiled = compile(t);
        let meta = compiled.meta();
        assert_eq!(meta.program.as_deref(), Some(program), "{}", t.name());
        assert_eq!(
            meta.format_version.as_deref(),
            Some(version),
            "{}",
            t.name()
        );
        let required: Vec<&str> = meta.requires.keys().map(ModuleName::as_str).collect();
        let mut modules = modules.to_vec();
        modules.sort_unstable();
        assert_eq!(required, modules, "{}", t.name());
        assert!(meta.requires.values().all(|v| v.value == [1]));
        let refs = compiled.references();
        for m in &modules {
            assert!(
                refs.mentions_module(&m.parse().unwrap()),
                "{} {m}",
                t.name()
            );
        }
        assert!(
            compiled.unknown_references(&builtin_modules()).is_empty(),
            "{}: {:?}",
            t.name(),
            compiled.unknown_references(&builtin_modules())
        );
    }
}

#[test]
fn every_builtin_field_changes_some_output() {
    let platforms = [Platform::Linux, Platform::Macos, Platform::Windows];
    let outputs = |modules| {
        let mut out = Vec::new();
        for os in platforms {
            let v = values(&modules, os);
            for t in BuiltinTemplate::ALL {
                out.push(render(t, &v));
            }
        }
        out
    };
    let base = outputs(defaults());
    for (module, fields) in defaults() {
        for (field, _) in fields {
            let mut changed = defaults();
            for (f, value) in changed.get_mut(module).unwrap() {
                if *f == field {
                    *value = Some(sample(module, field));
                }
            }
            assert_ne!(outputs(changed), base, "{module}.{field} changes no output");
        }
    }
}

#[test]
fn alacritty_output_is_valid_toml() {
    for os in [Platform::Linux, Platform::Macos, Platform::Windows] {
        for modules in [defaults(), all_set()] {
            let out = render(BuiltinTemplate::Alacritty, &values(&modules, os));
            if let Err(e) = toml_edit::Document::parse(out.as_str()) {
                panic!("{e}\n{out}");
            }
        }
    }
}

#[test]
fn defaults_render_only_the_required_settings() {
    let v = values(&defaults(), Platform::Linux);
    let ghostty = render(BuiltinTemplate::Ghostty, &v);
    assert!(
        ghostty.starts_with("foreground = #e5e5e5\nbackground = #000000\n"),
        "{ghostty}"
    );
    assert!(ghostty.contains("palette = 15=#ffffff\n"));
    assert!(!ghostty.contains("cursor-color"));
    assert!(!ghostty.contains("font-family"));
    assert_eq!(render(BuiltinTemplate::PosixShell, &v), "");
    assert_eq!(render(BuiltinTemplate::Powershell, &v), "");
}

#[test]
fn ghostty_maps_every_action() {
    let out = render(
        BuiltinTemplate::Ghostty,
        &values(&all_set(), Platform::Linux),
    );
    for line in [
        "keybind = ctrl+shift+c=copy_to_clipboard",
        "keybind = ctrl+shift+v=paste_from_clipboard",
        "keybind = ctrl+shift+t=new_tab",
        "keybind = ctrl+shift+w=close_tab",
        "keybind = ctrl+tab=next_tab",
        "keybind = ctrl+shift+tab=previous_tab",
        "keybind = ctrl+plus=increase_font_size:1",
        "keybind = ctrl+minus=decrease_font_size:1",
        "keybind = ctrl+0=reset_font_size",
        "cursor-style = bar",
        "font-family = \"Iosevka \\\"Term\\\"\"",
        "font-size = 13.5",
        "cursor-color = #123456",
        "background-opacity = 0.85",
    ] {
        assert!(out.lines().any(|l| l == line), "{line:?} in\n{out}");
    }
}

#[test]
fn alacritty_maps_actions_it_supports() {
    let linux = render(
        BuiltinTemplate::Alacritty,
        &values(&all_set(), Platform::Linux),
    );
    let doc = toml_edit::Document::parse(linux.as_str()).unwrap();
    let bindings = doc["keyboard"]["bindings"].as_array_of_tables().unwrap();
    let actions: Vec<&str> = bindings
        .iter()
        .map(|b| b["action"].as_str().unwrap())
        .collect();
    // Sorted by key: ctrl+0, ctrl+minus, ctrl+plus, ctrl+shift+c, ...
    assert_eq!(
        actions,
        [
            "ResetFontSize",
            "DecreaseFontSize",
            "IncreaseFontSize",
            "Copy",
            "Paste"
        ]
    );
    let keys: Vec<&str> = bindings
        .iter()
        .map(|b| b["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["0", "-", "+", "C", "V"]);
    let copy = bindings.get(3).unwrap();
    assert_eq!(copy["mods"].as_str(), Some("Control|Shift"));
    assert_eq!(doc["scrolling"]["history"].as_integer(), Some(5000));
    assert_eq!(doc["cursor"]["style"]["shape"].as_str(), Some("Beam"));

    // Tabs exist only in the macOS build.
    let macos = render(
        BuiltinTemplate::Alacritty,
        &values(&all_set(), Platform::Macos),
    );
    for action in ["CreateNewTab", "SelectNextTab", "SelectPreviousTab"] {
        assert!(macos.contains(action), "{action} in\n{macos}");
    }
}

#[test]
fn shell_outputs_quote_values() {
    let v = values(&all_set(), Platform::Linux);
    assert_eq!(
        render(BuiltinTemplate::PosixShell, &v),
        "export EDITOR='nvim'\nexport PAGER='less -R '\\''x'\\'''\n\
         alias 'g=git'\nalias 'll=ls -l'\n\
         export PATH='/opt/bin:/usr/local/go/bin':\"$PATH\"\n"
    );
    assert_eq!(
        render(BuiltinTemplate::Powershell, &v),
        "[Environment]::SetEnvironmentVariable('EDITOR', 'nvim', 'Process')\n\
         [Environment]::SetEnvironmentVariable('PAGER', 'less -R ''x''', 'Process')\n\
         Remove-Item -LiteralPath 'Alias:g' -Force -ErrorAction SilentlyContinue\n\
         Set-Item -LiteralPath 'Function:g' -Value ([scriptblock]::Create('git @args'))\n\
         Remove-Item -LiteralPath 'Alias:ll' -Force -ErrorAction SilentlyContinue\n\
         Set-Item -LiteralPath 'Function:ll' -Value ([scriptblock]::Create('ls -l @args'))\n\
         $env:PATH = '/opt/bin;/usr/local/go/bin' + ';' + $env:PATH\n"
    );
}
