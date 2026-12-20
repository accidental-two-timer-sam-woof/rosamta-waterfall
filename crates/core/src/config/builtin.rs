//! Built-in modules, outputs, and templates compiled into the executable
//! (SDS §4.2, §5.6, DC-004).

use std::sync::OnceLock;

use super::ModuleSet;
use super::module::parse_module_file;
use crate::diag::{Diagnostics, Origin};

/// The built-in templates (§5.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BuiltinTemplate {
    Ghostty,
    Alacritty,
    PosixShell,
    Powershell,
}

impl BuiltinTemplate {
    pub const ALL: [Self; 4] = [
        Self::Ghostty,
        Self::Alacritty,
        Self::PosixShell,
        Self::Powershell,
    ];

    /// The name after `builtin:`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Ghostty => "ghostty",
            Self::Alacritty => "alacritty",
            Self::PosixShell => "posix-shell",
            Self::Powershell => "powershell",
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::Ghostty => include_str!("builtin/ghostty.j2"),
            Self::Alacritty => include_str!("builtin/alacritty.j2"),
            Self::PosixShell => include_str!("builtin/posix-shell.j2"),
            Self::Powershell => include_str!("builtin/powershell.j2"),
        }
    }
}

static BUILTIN_MODULES: OnceLock<ModuleSet> = OnceLock::new();

/// The built-in module declarations (§5.6). Preflight and `schema builtin`
/// use the same set.
pub fn modules() -> &'static ModuleSet {
    BUILTIN_MODULES.get_or_init(|| {
        let mut diags = Diagnostics::new();
        let origin = Origin::Builtin("builtin:modules");
        let parsed = parse_module_file(
            include_str!("builtin/modules.toml"),
            &origin,
            true,
            &mut diags,
        );
        assert!(
            !parsed.had_error && parsed.assignments.is_empty() && diags.is_empty(),
            "built-in modules.toml has errors: {:?}",
            diags.iter().collect::<Vec<_>>()
        );
        ModuleSet::new(parsed.modules)
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::config::{FieldType, FieldValue, KeyFormat};
    use crate::name::{FieldRef, ModuleName};

    #[test]
    fn builtin_template_names_round_trip() {
        for t in BuiltinTemplate::ALL {
            assert_eq!(BuiltinTemplate::from_name(t.name()), Some(t));
            assert!(!t.text().is_empty());
        }
        assert_eq!(BuiltinTemplate::from_name("nvim"), None);
    }

    #[test]
    fn builtin_modules_load_cleanly_and_match_sds_5_6() {
        let set = modules();
        let names: Vec<_> = set.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["font", "shellrc", "terminal", "theme"]);

        for m in set.iter() {
            assert!(m.builtin, "module {} must be marked builtin", m.name);
            assert_eq!(m.version, Some(1), "module {} version", m.name);
            for field in m.fields.values() {
                if field.required {
                    assert!(
                        field.default.is_some(),
                        "required built-in field {}.{} must have a default (DATA-003)",
                        m.name,
                        field.name
                    );
                }
            }
        }

        let field = |s: &str| set.field(&s.parse::<FieldRef>().unwrap()).unwrap();

        // theme
        let fg = field("theme.foreground");
        assert_eq!(fg.ty, FieldType::Color);
        assert!(fg.required);
        assert_eq!(fg.default, Some(FieldValue::Color([0xe5, 0xe5, 0xe5])));

        let bg = field("theme.background");
        assert_eq!(bg.ty, FieldType::Color);
        assert!(bg.required);
        assert_eq!(bg.default, Some(FieldValue::Color([0x00, 0x00, 0x00])));

        let cursor = field("theme.cursor");
        assert_eq!(cursor.ty, FieldType::Color);
        assert!(!cursor.required);
        assert_eq!(cursor.default, None);

        let ansi = field("theme.ansi");
        assert_eq!(
            ansi.ty,
            FieldType::List {
                items: Box::new(FieldType::Color),
                min_items: Some(16),
                max_items: Some(16),
            }
        );
        assert!(ansi.required);
        let Some(FieldValue::List(palette)) = &ansi.default else {
            panic!("theme.ansi default must be a list");
        };
        assert_eq!(palette.len(), 16);
        assert_eq!(palette[0], FieldValue::Color([0x00, 0x00, 0x00]));
        assert_eq!(palette[7], FieldValue::Color([0xe5, 0xe5, 0xe5]));
        assert_eq!(palette[15], FieldValue::Color([0xff, 0xff, 0xff]));

        let opacity = field("theme.opacity");
        assert_eq!(
            opacity.ty,
            FieldType::Decimal {
                min: Some(0.0),
                max: Some(1.0)
            }
        );
        assert!(!opacity.required);

        // font
        assert_eq!(field("font.family").ty, FieldType::String);
        assert_eq!(
            field("font.size").ty,
            FieldType::Decimal {
                min: Some(1.0),
                max: Some(200.0)
            }
        );

        // shellrc
        assert_eq!(
            field("shellrc.env").ty,
            FieldType::Map {
                keys: KeyFormat::Identifier,
                values: Box::new(FieldType::String),
            }
        );
        assert_eq!(
            field("shellrc.aliases").ty,
            FieldType::Map {
                keys: KeyFormat::Word,
                values: Box::new(FieldType::String),
            }
        );
        assert_eq!(
            field("shellrc.path").ty,
            FieldType::List {
                items: Box::new(FieldType::String),
                min_items: None,
                max_items: None,
            }
        );

        // terminal
        assert_eq!(
            field("terminal.cursor_shape").ty,
            FieldType::Enum {
                options: vec!["block".into(), "beam".into(), "underline".into()],
            }
        );
        assert_eq!(
            field("terminal.scrollback").ty,
            FieldType::Integer {
                min: Some(0),
                max: Some(100_000),
            }
        );
        assert_eq!(
            field("terminal.keybindings").ty,
            FieldType::Map {
                keys: KeyFormat::Word,
                values: Box::new(FieldType::Enum {
                    options: vec![
                        "copy".into(),
                        "paste".into(),
                        "new_tab".into(),
                        "close_tab".into(),
                        "next_tab".into(),
                        "previous_tab".into(),
                        "increase_font_size".into(),
                        "decrease_font_size".into(),
                        "reset_font_size".into(),
                    ],
                }),
            }
        );

        assert_eq!(
            set.get(&"theme".parse::<ModuleName>().unwrap())
                .unwrap()
                .fields
                .len(),
            5
        );
    }
}
