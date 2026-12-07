//! Names with format rules and permission bits (SDS §4.1, §5.3, §5.4).
//!
//! Each name type checks its format once, when it is built, so later code
//! never checks it again.

use std::fmt;
use std::str::FromStr;

/// Why a name was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameError {
    /// The kind of name, for example `"output name"`.
    pub kind: &'static str,
    /// The text that was rejected.
    pub text: String,
    /// The format the text must follow.
    pub expected: &'static str,
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid {} {:?}: expected {}",
            self.kind, self.text, self.expected
        )
    }
}

impl std::error::Error for NameError {}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

fn is_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

macro_rules! name_type {
    ($(#[$doc:meta])* $name:ident, $kind:literal, $expected:literal, $check:expr) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl FromStr for $name {
            type Err = NameError;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                let check: fn(&str) -> bool = $check;
                if check(text) {
                    Ok(Self(text.to_owned()))
                } else {
                    Err(NameError {
                        kind: $kind,
                        text: text.to_owned(),
                        expected: $expected,
                    })
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

name_type!(
    /// An output name: `[A-Za-z0-9][A-Za-z0-9_-]*`.
    OutputName,
    "output name",
    "[A-Za-z0-9][A-Za-z0-9_-]*",
    |text| {
        let mut chars = text.chars();
        matches!(chars.next(), Some(c) if c.is_ascii_alphanumeric()) && chars.all(is_word_char)
    }
);

name_type!(
    /// A module name: `[A-Za-z_][A-Za-z0-9_]*`.
    ModuleName,
    "module name",
    "[A-Za-z_][A-Za-z0-9_]*",
    is_identifier
);

name_type!(
    /// A field name, with the same format as [`ModuleName`].
    FieldName,
    "field name",
    "[A-Za-z_][A-Za-z0-9_]*",
    is_identifier
);

name_type!(
    /// A host tag: `[A-Za-z0-9_-]+`.
    Tag,
    "tag",
    "[A-Za-z0-9_-]+",
    |text| !text.is_empty() && text.chars().all(is_word_char)
);

/// A field of a module, shown as `theme.foreground`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FieldRef {
    pub module: ModuleName,
    pub field: FieldName,
}

impl FromStr for FieldRef {
    type Err = NameError;

    /// Splits at the first `.`.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || NameError {
            kind: "field reference",
            text: text.to_owned(),
            expected: "<module>.<field>",
        };
        let (module, field) = text.split_once('.').ok_or_else(invalid)?;
        Ok(Self {
            module: module.parse().map_err(|_| invalid())?,
            field: field.parse().map_err(|_| invalid())?,
        })
    }
}

impl fmt::Display for FieldRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.module, self.field)
    }
}

/// Permission bits in `0..=0o777` (§5.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Permissions(u16);

impl Permissions {
    /// Returns `None` when `bits` is larger than `0o777`.
    pub const fn new(bits: u16) -> Option<Self> {
        if bits <= 0o777 {
            Some(Self(bits))
        } else {
            None
        }
    }

    pub const fn bits(self) -> u16 {
        self.0
    }
}

impl fmt::Display for Permissions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04o}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_their_formats() {
        assert!("nvim-work_2".parse::<OutputName>().is_ok());
        assert!("-nvim".parse::<OutputName>().is_err());
        assert!("_theme".parse::<ModuleName>().is_ok());
        assert!("2theme".parse::<ModuleName>().is_err());
        assert!("a-b".parse::<FieldName>().is_err());
        assert!("work-laptop".parse::<Tag>().is_ok());
        assert!("".parse::<Tag>().is_err());

        let field: Result<FieldRef, _> = "theme.foreground".parse();
        assert_eq!(
            field.map(|f| f.to_string()).ok().as_deref(),
            Some("theme.foreground")
        );
        assert!("theme".parse::<FieldRef>().is_err());
        assert!("theme.a.b".parse::<FieldRef>().is_err());

        assert_eq!(Permissions::new(0o644).map(Permissions::bits), Some(0o644));
        assert_eq!(Permissions::new(0o1000), None);
    }
}
