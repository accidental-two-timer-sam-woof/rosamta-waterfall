//! The keys of the four configuration files (SDS §4.3, §5.4, §5.5, §5.7,
//! §5.8). `ConfigLoader` and the `schema` command share this data.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Manifest,
    Module,
    Profile,
    Local,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyDoc {
    /// For example `outputs.<name>.target` or `rules[].tags`.
    pub key: &'static str,
    pub toml_type: &'static str,
    pub required: bool,
    pub default: Option<&'static str>,
    pub description: &'static str,
}

const MANIFEST_KEYS: &[KeyDoc] = &[
    KeyDoc {
        key: "outputs.<name>.template",
        toml_type: "string",
        required: false,
        default: None,
        description: "Template path relative to the source directory, or builtin:<name>; mutually exclusive with copy",
    },
    KeyDoc {
        key: "outputs.<name>.copy",
        toml_type: "string",
        required: false,
        default: None,
        description: "Verbatim source file path relative to the source directory; mutually exclusive with template",
    },
    KeyDoc {
        key: "outputs.<name>.target",
        toml_type: "string | table",
        required: true,
        default: None,
        description: "Target path for all platforms, or a table with linux, macos, and windows keys",
    },
    KeyDoc {
        key: "outputs.<name>.target.linux",
        toml_type: "string",
        required: false,
        default: None,
        description: "Target path on Linux",
    },
    KeyDoc {
        key: "outputs.<name>.target.macos",
        toml_type: "string",
        required: false,
        default: None,
        description: "Target path on macOS",
    },
    KeyDoc {
        key: "outputs.<name>.target.windows",
        toml_type: "string",
        required: false,
        default: None,
        description: "Target path on Windows",
    },
    KeyDoc {
        key: "outputs.<name>.ownership",
        toml_type: "string",
        required: false,
        default: Some("\"full\""),
        description: "Ownership mode: \"full\" or \"create-only\"",
    },
    KeyDoc {
        key: "outputs.<name>.permissions",
        toml_type: "string",
        required: false,
        default: None,
        description: "Octal file permissions from \"400\" to \"777\" (owner read bit 0400 required)",
    },
    KeyDoc {
        key: "outputs.<name>.takeover",
        toml_type: "boolean",
        required: false,
        default: Some("false"),
        description: "Whether to take over an existing unmanaged file at the target path",
    },
    KeyDoc {
        key: "builtin.<name>.template",
        toml_type: "string",
        required: false,
        default: None,
        description: "Override the built-in output's template path or builtin:<name>; replaces copy",
    },
    KeyDoc {
        key: "builtin.<name>.copy",
        toml_type: "string",
        required: false,
        default: None,
        description: "Replace the built-in output's source with a verbatim file path",
    },
    KeyDoc {
        key: "builtin.<name>.target",
        toml_type: "string | table",
        required: false,
        default: None,
        description: "Override target path: string replaces all platforms; table merges per platform",
    },
    KeyDoc {
        key: "builtin.<name>.target.linux",
        toml_type: "string",
        required: false,
        default: None,
        description: "Override the built-in output's target path on Linux",
    },
    KeyDoc {
        key: "builtin.<name>.target.macos",
        toml_type: "string",
        required: false,
        default: None,
        description: "Override the built-in output's target path on macOS",
    },
    KeyDoc {
        key: "builtin.<name>.target.windows",
        toml_type: "string",
        required: false,
        default: None,
        description: "Override the built-in output's target path on Windows",
    },
    KeyDoc {
        key: "builtin.<name>.ownership",
        toml_type: "string",
        required: false,
        default: None,
        description: "Override ownership mode: \"full\" or \"create-only\"",
    },
    KeyDoc {
        key: "builtin.<name>.permissions",
        toml_type: "string",
        required: false,
        default: None,
        description: "Override octal file permissions from \"400\" to \"777\" (owner read bit 0400 required)",
    },
    KeyDoc {
        key: "builtin.<name>.takeover",
        toml_type: "boolean",
        required: false,
        default: None,
        description: "Override whether to take over an existing unmanaged file at the target path",
    },
    KeyDoc {
        key: "builtin.<name>.removed",
        toml_type: "boolean",
        required: false,
        default: Some("false"),
        description: "Remove a built-in output from the effective manifest; must not be combined with other keys when true",
    },
];

const MODULE_KEYS: &[KeyDoc] = &[
    KeyDoc {
        key: "modules.<name>.version",
        toml_type: "integer",
        required: false,
        default: None,
        description: "Module format version checked against template metadata",
    },
    KeyDoc {
        key: "modules.<name>.fields.<field>.type",
        toml_type: "string",
        required: true,
        default: None,
        description: "Field type: \"string\", \"integer\", \"decimal\", \"boolean\", \"color\", \"enum\", \"list\", or \"map\"",
    },
    KeyDoc {
        key: "modules.<name>.fields.<field>.required",
        toml_type: "boolean",
        required: false,
        default: Some("false"),
        description: "Whether the field must have a value before rendering",
    },
    KeyDoc {
        key: "modules.<name>.fields.<field>.description",
        toml_type: "string",
        required: false,
        default: None,
        description: "Human-readable description of the field",
    },
    KeyDoc {
        key: "modules.<name>.fields.<field>.min",
        toml_type: "integer | float",
        required: false,
        default: None,
        description: "Inclusive lower bound for integer or decimal fields",
    },
    KeyDoc {
        key: "modules.<name>.fields.<field>.max",
        toml_type: "integer | float",
        required: false,
        default: None,
        description: "Inclusive upper bound for integer or decimal fields",
    },
    KeyDoc {
        key: "modules.<name>.fields.<field>.options",
        toml_type: "array<string>",
        required: false,
        default: None,
        description: "Allowed values for an enum field (required for enum, non-empty, unique)",
    },
    KeyDoc {
        key: "modules.<name>.fields.<field>.items",
        toml_type: "inline table",
        required: false,
        default: None,
        description: "Element type declaration for a list field (required for list)",
    },
    KeyDoc {
        key: "modules.<name>.fields.<field>.min_items",
        toml_type: "integer",
        required: false,
        default: None,
        description: "Minimum number of elements for a list field",
    },
    KeyDoc {
        key: "modules.<name>.fields.<field>.max_items",
        toml_type: "integer",
        required: false,
        default: None,
        description: "Maximum number of elements for a list field",
    },
    KeyDoc {
        key: "modules.<name>.fields.<field>.keys",
        toml_type: "string",
        required: false,
        default: Some("\"word\""),
        description: "Key format for a map field: \"identifier\" or \"word\"",
    },
    KeyDoc {
        key: "modules.<name>.fields.<field>.values",
        toml_type: "inline table",
        required: false,
        default: None,
        description: "Value type declaration for a map field (required for map)",
    },
    KeyDoc {
        key: "values.<module>.<field>",
        toml_type: "any",
        required: false,
        default: None,
        description: "Field value assignment at override layer 2 (user module)",
    },
];

const PROFILE_KEYS: &[KeyDoc] = &[
    KeyDoc {
        key: "rules[].id",
        toml_type: "string",
        required: false,
        default: None,
        description: "Optional rule identifier, unique within profile.toml",
    },
    KeyDoc {
        key: "rules[].os",
        toml_type: "string",
        required: false,
        default: None,
        description: "Match platform: \"linux\", \"macos\", or \"windows\"",
    },
    KeyDoc {
        key: "rules[].hostname",
        toml_type: "string",
        required: false,
        default: None,
        description: "Match hostname (ASCII case-insensitive)",
    },
    KeyDoc {
        key: "rules[].tags",
        toml_type: "array<string>",
        required: false,
        default: None,
        description: "Match hosts that have all listed local tags",
    },
    KeyDoc {
        key: "rules[].enable",
        toml_type: "array<string>",
        required: false,
        default: None,
        description: "Output names enabled when the rule matches",
    },
    KeyDoc {
        key: "rules[].values.<module>.<field>",
        toml_type: "any",
        required: false,
        default: None,
        description: "Field value overrides at layer 3 when the rule matches",
    },
];

const LOCAL_KEYS: &[KeyDoc] = &[
    KeyDoc {
        key: "source",
        toml_type: "string",
        required: false,
        default: None,
        description: "Path to the source directory inside home (supports ~ and ${VAR})",
    },
    KeyDoc {
        key: "tags",
        toml_type: "array<string>",
        required: false,
        default: None,
        description: "Tags assigned to this host",
    },
    KeyDoc {
        key: "values.<module>.<field>",
        toml_type: "any",
        required: false,
        default: None,
        description: "Field value overrides at layer 4 (local host)",
    },
];

const MANIFEST_EXAMPLE: &str = "\
# Copy a file verbatim to the same target on every platform.
[outputs.gitconfig]
copy = \"files/.gitconfig\"
target = \"~/.gitconfig\"

[outputs.nvim]
copy = \"files/.config/nvim/init.lua\"
target.linux = \"~/.config/nvim/init.lua\"
target.macos = \"~/.config/nvim/init.lua\"
target.windows = \"${LOCALAPPDATA}/nvim/init.lua\"
takeover = true

[outputs.ssh-config]
template = \"templates/ssh_config.j2\"
target = \"~/.ssh/config\"
permissions = \"0600\"

# Override a built-in output on Linux and use a custom template.
[builtin.ghostty]
target.linux = \"~/.config/ghostty/rosamta\"
template = \"templates/ghostty.j2\"
";

const MODULE_EXAMPLE: &str = "\
[values.theme]
foreground = \"#c0caf5\"
background = \"#1a1b26\"

[modules.prompt]
version = 1

[modules.prompt.fields.width]
type = \"integer\"
required = true
min = 1
max = 72
description = \"Maximum prompt width\"

[modules.prompt.fields.style]
type = \"enum\"
options = [\"plain\", \"powerline\"]

[values.prompt]
width = 40
";

const PROFILE_EXAMPLE: &str = "\
[[rules]]
enable = [\"gitconfig\", \"nvim\"]

[[rules]]
os = \"linux\"
tags = [\"laptop\"]
enable = [\"ghostty\"]

[[rules]]
id = \"work\"
tags = [\"work\"]
enable = [\"ssh-config\"]
[rules.values.font]
size = 13
";

const LOCAL_EXAMPLE: &str = "\
source = \"~/dotfiles\"
tags = [\"work\", \"laptop\"]

[values.font]
size = 14
";

pub fn keys(kind: FileKind) -> &'static [KeyDoc] {
    match kind {
        FileKind::Manifest => MANIFEST_KEYS,
        FileKind::Module => MODULE_KEYS,
        FileKind::Profile => PROFILE_KEYS,
        FileKind::Local => LOCAL_KEYS,
    }
}

/// An example file.
pub fn example(kind: FileKind) -> &'static str {
    match kind {
        FileKind::Manifest => MANIFEST_EXAMPLE,
        FileKind::Module => MODULE_EXAMPLE,
        FileKind::Profile => PROFILE_EXAMPLE,
        FileKind::Local => LOCAL_EXAMPLE,
    }
}

/// Immediate key names allowed directly under `prefix` for `kind`, derived
/// from [`keys`] in declaration order with duplicates removed.
///
/// For example, `allowed_keys(FileKind::Manifest, "outputs.<name>.")` returns
/// `["template", "copy", "target", "ownership", "permissions", "takeover"]`.
pub(super) fn allowed_keys(kind: FileKind, prefix: &str) -> Vec<&'static str> {
    let mut out = Vec::new();
    for doc in keys(kind) {
        let Some(rest) = doc.key.strip_prefix(prefix) else {
            continue;
        };
        let segment = rest.split('.').next().unwrap_or(rest);
        let name = segment.strip_suffix("[]").unwrap_or(segment);
        if !name.is_empty() && !name.starts_with('<') && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowed_keys_are_derived_from_schema_docs() {
        assert_eq!(allowed_keys(FileKind::Manifest, ""), ["outputs", "builtin"]);
        assert_eq!(
            allowed_keys(FileKind::Manifest, "outputs.<name>."),
            [
                "template",
                "copy",
                "target",
                "ownership",
                "permissions",
                "takeover"
            ]
        );
        assert_eq!(
            allowed_keys(FileKind::Manifest, "builtin.<name>."),
            [
                "template",
                "copy",
                "target",
                "ownership",
                "permissions",
                "takeover",
                "removed"
            ]
        );
        assert_eq!(
            allowed_keys(FileKind::Manifest, "outputs.<name>.target."),
            ["linux", "macos", "windows"]
        );
        assert_eq!(allowed_keys(FileKind::Module, ""), ["modules", "values"]);
        assert_eq!(
            allowed_keys(FileKind::Module, "modules.<name>."),
            ["version", "fields"]
        );
        assert_eq!(
            allowed_keys(FileKind::Module, "modules.<name>.fields.<field>."),
            [
                "type",
                "required",
                "description",
                "min",
                "max",
                "options",
                "items",
                "min_items",
                "max_items",
                "keys",
                "values"
            ]
        );
        assert_eq!(allowed_keys(FileKind::Profile, ""), ["rules"]);
        assert_eq!(
            allowed_keys(FileKind::Profile, "rules[]."),
            ["id", "os", "hostname", "tags", "enable", "values"]
        );
        assert_eq!(
            allowed_keys(FileKind::Local, ""),
            ["source", "tags", "values"]
        );
    }

    #[test]
    fn every_file_kind_has_non_empty_keys_and_example() {
        for kind in [
            FileKind::Manifest,
            FileKind::Module,
            FileKind::Profile,
            FileKind::Local,
        ] {
            assert!(!keys(kind).is_empty());
            assert!(!example(kind).is_empty());
            for doc in keys(kind) {
                assert!(!doc.key.is_empty());
                assert!(!doc.toml_type.is_empty());
                assert!(!doc.description.is_empty());
            }
        }
    }
}
