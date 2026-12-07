//! Built-in modules, outputs, and templates compiled into the executable
//! (SDS §4.2, §5.6, DC-004).

use super::ModuleSet;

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

/// The built-in module declarations (§5.6). Preflight and `schema builtin`
/// use the same set.
pub fn modules() -> &'static ModuleSet {
    todo!("§5.6 built-in modules from builtin/modules.toml")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_template_names_round_trip() {
        for t in BuiltinTemplate::ALL {
            assert_eq!(BuiltinTemplate::from_name(t.name()), Some(t));
            assert!(!t.text().is_empty());
        }
        assert_eq!(BuiltinTemplate::from_name("nvim"), None);
    }
}
