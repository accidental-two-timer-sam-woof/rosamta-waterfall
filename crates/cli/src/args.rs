//! Converts arguments into core requests (SDS §9.2): path arguments, the
//! `--set` values, the `modify` patch, and name-or-path decisions.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

use rosamta_core::config::{Ownership, RawValue, SourceSpec, TemplateRef};
use rosamta_core::diag::{Checked, Diagnostic, Diagnostics, Located, Origin, SourceLocation};
use rosamta_core::host::{HostContext, Platform};
use rosamta_core::manage::{OutputPropertyPatch, PatchValue};
use rosamta_core::name::{FieldRef, NameError, OutputName, Permissions};
use rosamta_core::path::{HomePath, RawPath, SourceRelPath};
use rosamta_core::plan::{Choices, DriftChoice, Selector};
use rosamta_core::query::{OutputKey, RefQuery};

use crate::cli::{self, ChoicesArgs, ModifyArgs, Property};

/// `query refs`: a field when the text has a `.`, otherwise a module.
pub(crate) fn parse_ref_query(text: &str) -> Result<RefQuery, NameError> {
    if text.contains('.') {
        text.parse::<FieldRef>().map(RefQuery::Field)
    } else {
        text.parse().map(RefQuery::Module)
    }
}

/// `--set <module>.<field>=<value>`. The text after the first `=` is a TOML
/// value when it parses completely as one, except that a date-time keeps
/// its original text; otherwise the whole text is a string (§9.2).
pub(crate) fn parse_set(text: &str) -> Result<(FieldRef, RawValue), String> {
    let (field, value) = text
        .split_once('=')
        .ok_or_else(|| "expected MODULE.FIELD=VALUE".to_owned())?;
    let field: FieldRef = field.parse().map_err(|e: NameError| e.to_string())?;
    let at = SourceLocation::new(argument_origin("--set", OsStr::new(text)));
    let raw = match value.parse::<toml_edit::Value>() {
        Ok(toml_edit::Value::Datetime(_)) | Err(_) => RawValue::String(value.to_owned()),
        Ok(parsed) => toml_value(&parsed, &at),
    };
    Ok((field, raw))
}

fn toml_value(value: &toml_edit::Value, at: &SourceLocation) -> RawValue {
    use toml_edit::Value;
    let located = |v: &Value| Located::new(toml_value(v, at), at.clone());
    match value {
        Value::String(s) => RawValue::String(s.value().clone()),
        Value::Integer(i) => RawValue::Integer(*i.value()),
        Value::Float(f) => RawValue::Float(*f.value()),
        Value::Boolean(b) => RawValue::Boolean(*b.value()),
        Value::Datetime(d) => RawValue::Datetime(d.value().to_string()),
        Value::Array(items) => RawValue::Array(items.iter().map(located).collect()),
        Value::InlineTable(table) => RawValue::Table(
            table
                .iter()
                .map(|(k, v)| (k.to_owned(), located(v)))
                .collect(),
        ),
    }
}

/// `modify --target [<platform>=]<path>`, kept as written for the manifest.
pub(crate) fn parse_target(text: &str) -> Result<(Option<Platform>, RawPath), String> {
    let (platform, path) = match text.split_once('=') {
        Some(("linux", path)) => (Some(Platform::Linux), path),
        Some(("macos", path)) => (Some(Platform::Macos), path),
        Some(("windows", path)) => (Some(Platform::Windows), path),
        _ => (None, text),
    };
    let path = RawPath::parse(path).map_err(|e| e.to_string())?;
    Ok((platform, path))
}

/// `modify --template` and `--copy`, relative to the source directory.
pub(crate) fn parse_source_rel(text: &str) -> Result<SourceRelPath, String> {
    SourceRelPath::parse(text).map_err(|e| e.to_string())
}

/// `modify --permissions`: three octal digits with an optional leading `0`
/// (§5.4). The owner read bit is checked by `ManifestService`.
pub(crate) fn parse_permissions(text: &str) -> Result<Permissions, String> {
    let digits = text
        .strip_prefix('0')
        .filter(|d| d.len() == 3)
        .unwrap_or(text);
    if digits.len() != 3 || !digits.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
        return Err(format!(
            "invalid permissions {text:?}: expected octal digits such as 0600"
        ));
    }
    u16::from_str_radix(digits, 8)
        .ok()
        .and_then(Permissions::new)
        .ok_or_else(|| format!("invalid permissions {text:?}"))
}

/// A path on the filesystem: a leading `~` or `~/` becomes home, because a
/// quoted `~` is not expanded by the shell and Windows shells never expand
/// it; a relative path is resolved against `cwd` (§9.2).
pub(crate) fn absolute_path(
    arg: &OsStr,
    home: &Path,
    cwd: Option<&Path>,
) -> Result<PathBuf, &'static str> {
    let path = Path::new(arg);
    let mut components = path.components();
    if components.next() == Some(Component::Normal(OsStr::new("~"))) {
        let rest = components.as_path();
        return Ok(if rest.as_os_str().is_empty() {
            home.to_path_buf()
        } else {
            home.join(rest)
        });
    }
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    cwd.map(|cwd| cwd.join(path))
        .ok_or("the current directory is not available")
}

/// `Origin::Argument` with the option and its text, such as
/// `--overwrite '~/x'`.
pub(crate) fn argument_origin(option: &str, text: &OsStr) -> Origin {
    Origin::Argument(format!("{option} '{}'", text.to_string_lossy()))
}

/// `query output`: a name when the text has the output name format,
/// otherwise a path. `./<name>` asks for a file named like an output.
pub(crate) fn output_key(
    arg: &OsStr,
    host: &HostContext,
    cwd: Option<&Path>,
    diags: &mut Diagnostics,
) -> Checked<OutputKey> {
    if let Some(name) = arg.to_str().and_then(|s| s.parse::<OutputName>().ok()) {
        return Ok(OutputKey::Name(name));
    }
    absolute_path(arg, &host.home, cwd)
        .map(OutputKey::Path)
        .map_err(|reason| {
            diags.error(
                Diagnostic::new(
                    rosamta_core::diag::codes::QUERY_PATH,
                    format!("cannot resolve {}: {reason}", arg.to_string_lossy()),
                )
                .with_primary(SourceLocation::new(argument_origin("query output", arg))),
            )
        })
}

/// The handling options as `Choices` (§9.2). Paths become `HomePath`s
/// located at the argument; a path that cannot be converted cannot match
/// any plan item, so it is `choices.unknown-target`.
pub(crate) fn choices(
    args: &ChoicesArgs,
    host: &HostContext,
    cwd: Option<&Path>,
    diags: &mut Diagnostics,
) -> Checked<Choices> {
    let mut failed = None;
    let mut selector = |option: &str, arg: &OsStr, diags: &mut Diagnostics| {
        let origin = argument_origin(option, arg);
        let converted = absolute_path(arg, &host.home, cwd)
            .map_err(str::to_owned)
            .and_then(|abs| HomePath::from_absolute(&abs, host).map_err(|e| e.to_string()));
        match converted {
            Ok(path) => Some(Selector::Path(Located::new(
                path,
                SourceLocation::new(origin),
            ))),
            Err(reason) => {
                let diag = Diagnostic::new(
                    rosamta_core::diag::codes::CHOICES_UNKNOWN_TARGET,
                    format!(
                        "{option} {}: {reason}; no planned target can match it",
                        arg.to_string_lossy()
                    ),
                )
                .with_primary(SourceLocation::new(origin))
                .with_hint("check the path for typos; `rosamta status` lists the planned targets");
                failed = Some(diags.error(diag));
                None
            }
        }
    };

    let mut drift = Vec::new();
    for (option, paths, choice) in [
        ("--overwrite", &args.overwrite, DriftChoice::Overwrite),
        ("--accept", &args.accept, DriftChoice::Accept),
    ] {
        for arg in paths {
            if let Some(s) = selector(option, arg, diags) {
                drift.push((s, choice));
            }
        }
    }
    if args.overwrite_all {
        drift.push((Selector::All, DriftChoice::Overwrite));
    }
    if args.accept_all {
        drift.push((Selector::All, DriftChoice::Accept));
    }
    let mut delete_modified = Vec::new();
    for arg in &args.delete_modified {
        if let Some(s) = selector("--delete-modified", arg, diags) {
            delete_modified.push(s);
        }
    }
    if args.delete_modified_all {
        delete_modified.push(Selector::All);
    }
    match failed {
        Some(reported) => Err(reported),
        None => Ok(Choices {
            strict: args.strict,
            drift,
            delete_modified,
        }),
    }
}

/// The `modify` patch. Setting and resetting the same property is an
/// argument error, and so is setting one platform's target twice (§9.2).
/// A target for all platforms comes before single-platform targets, so
/// `--target ~/.x --target windows=…` overrides only Windows.
pub(crate) fn modify_patch(args: &ModifyArgs) -> Result<OutputPropertyPatch, String> {
    let reset = |p: Property| args.reset.contains(&p);
    let both = |name: &str| Err(format!("{name} is both set and reset"));

    let source = match (&args.template, &args.copy) {
        (Some(_), _) | (_, Some(_)) if reset(Property::Source) => return both("the source"),
        (Some(rel), _) => PatchValue::Set(SourceSpec::Template(TemplateRef::User(rel.clone()))),
        (_, Some(rel)) => PatchValue::Set(SourceSpec::Verbatim(rel.clone())),
        _ if reset(Property::Source) => PatchValue::Reset,
        _ => PatchValue::Keep,
    };

    // Keyed by platform; `None` sorts first and means all platforms.
    let mut target: BTreeMap<Option<Platform>, PatchValue<RawPath>> = BTreeMap::new();
    for (platform, path) in &args.target {
        if target
            .insert(*platform, PatchValue::Set(path.clone()))
            .is_some()
        {
            return Err(format!(
                "--target is given twice for {}",
                platform.map_or("all platforms", Platform::as_str)
            ));
        }
    }
    for (property, platform) in [
        (Property::Target, None),
        (Property::TargetLinux, Some(Platform::Linux)),
        (Property::TargetMacos, Some(Platform::Macos)),
        (Property::TargetWindows, Some(Platform::Windows)),
    ] {
        if !reset(property) {
            continue;
        }
        let overlaps = target
            .keys()
            .any(|set| set.is_none() || platform.is_none() || *set == platform);
        if overlaps {
            return both(&format!(
                "the target for {}",
                platform.map_or("all platforms", Platform::as_str)
            ));
        }
    }
    for (property, platform) in [
        (Property::Target, None),
        (Property::TargetLinux, Some(Platform::Linux)),
        (Property::TargetMacos, Some(Platform::Macos)),
        (Property::TargetWindows, Some(Platform::Windows)),
    ] {
        if reset(property) {
            target.insert(platform, PatchValue::Reset);
        }
    }

    fn one<T>(set: Option<T>, reset: bool, name: &str) -> Result<PatchValue<T>, String> {
        match (set, reset) {
            (Some(_), true) => Err(format!("{name} is both set and reset")),
            (Some(v), false) => Ok(PatchValue::Set(v)),
            (None, true) => Ok(PatchValue::Reset),
            (None, false) => Ok(PatchValue::Keep),
        }
    }
    Ok(OutputPropertyPatch {
        source,
        target: target.into_iter().collect(),
        ownership: one(
            args.ownership.map(|o| match o {
                cli::Ownership::Full => Ownership::Full,
                cli::Ownership::CreateOnly => Ownership::CreateOnly,
            }),
            reset(Property::Ownership),
            "ownership",
        )?,
        permissions: one(
            args.permissions,
            reset(Property::Permissions),
            "permissions",
        )?,
        takeover: one(args.takeover, reset(Property::Takeover), "takeover")?,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use clap::Parser;

    use super::*;
    use crate::cli::{Cli, Command};

    #[test]
    fn ref_query_is_a_field_only_with_a_dot() {
        assert!(matches!(parse_ref_query("git"), Ok(RefQuery::Module(_))));
        assert!(matches!(
            parse_ref_query("git.email"),
            Ok(RefQuery::Field(_))
        ));
        assert!(parse_ref_query("1git").is_err());
        assert!(parse_ref_query("git.1email").is_err());
    }

    fn set_value(text: &str) -> RawValue {
        parse_set(text).unwrap().1
    }

    #[test]
    fn set_values_are_toml_when_they_parse_completely() {
        let (field, _) = parse_set("font.size=14").unwrap();
        assert_eq!(field.to_string(), "font.size");
        assert_eq!(set_value("font.size=14"), RawValue::Integer(14));
        assert_eq!(set_value("a.b=true"), RawValue::Boolean(true));
        assert_eq!(set_value("a.b=1.5"), RawValue::Float(1.5));
        assert_eq!(
            set_value("a.b=\"#ff0000\""),
            RawValue::String("#ff0000".into())
        );
        assert_eq!(set_value("a.b=\"true\""), RawValue::String("true".into()));
        let RawValue::Array(items) = set_value("path.dirs=[\"~/bin\", 2]") else {
            panic!("expected an array");
        };
        assert_eq!(items[0].value, RawValue::String("~/bin".into()));
        assert_eq!(items[1].value, RawValue::Integer(2));
        assert_eq!(
            items[0].at.origin,
            Origin::Argument("--set 'path.dirs=[\"~/bin\", 2]'".into())
        );
    }

    #[test]
    fn set_values_fall_back_to_the_text() {
        for (text, expected) in [
            ("theme.bg=#ff0000", "#ff0000"),
            ("prompt.style=block", "block"),
            ("font.family=JetBrains Mono", "JetBrains Mono"),
            ("a.b=x=y", "x=y"),
            ("a.b=", ""),
            // A date-time keeps the original text.
            ("a.b=1979-05-27", "1979-05-27"),
        ] {
            assert_eq!(set_value(text), RawValue::String(expected.into()), "{text}");
        }
        assert!(parse_set("nofield").is_err());
        assert!(parse_set("a=1").is_err());
        assert!(parse_set("1a.b=1").is_err());
    }

    #[test]
    fn permissions_accept_three_octal_digits_and_a_leading_zero() {
        assert_eq!(parse_permissions("0600").unwrap().bits(), 0o600);
        assert_eq!(parse_permissions("644").unwrap().bits(), 0o644);
        for bad in ["", "60", "0o600", "0800", "1600", "00600", "rw"] {
            assert!(parse_permissions(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn target_takes_an_optional_platform_prefix() {
        let (p, path) = parse_target("windows=${APPDATA}/x").unwrap();
        assert_eq!(p, Some(Platform::Windows));
        assert_eq!(path.as_str(), "${APPDATA}/x");
        let (p, path) = parse_target("~/.config/x").unwrap();
        assert_eq!(p, None);
        assert_eq!(path.as_str(), "~/.config/x");
        assert!(parse_target("linux=").is_err());
    }

    #[test]
    fn path_arguments_expand_tilde_and_resolve_relative_paths() {
        let root = if cfg!(windows) { "C:\\" } else { "/" };
        let home = Path::new(root).join("home").join("u");
        let cwd = Path::new(root).join("work");
        let abs = |arg: &str| absolute_path(OsStr::new(arg), &home, Some(&cwd)).unwrap();
        assert_eq!(abs("~"), home);
        assert_eq!(abs("~/.gitconfig"), home.join(".gitconfig"));
        assert_eq!(abs("notes.txt"), cwd.join("notes.txt"));
        assert_eq!(abs("./~"), cwd.join("~"));
        assert_eq!(abs("~other/x"), cwd.join("~other/x"));
        let elsewhere = Path::new(root).join("etc").join("x");
        assert_eq!(abs(elsewhere.to_str().unwrap()), elsewhere);
        assert!(absolute_path(OsStr::new("rel"), &home, None).is_err());
    }

    fn modify(args: &[&str]) -> Result<OutputPropertyPatch, String> {
        let cli =
            Cli::try_parse_from(["rosamta", "modify", "gitconfig"].iter().chain(args)).unwrap();
        let Command::Modify(args) = cli.command else {
            panic!("expected modify");
        };
        modify_patch(&args)
    }

    #[test]
    fn modify_patch_orders_targets_and_rejects_set_and_reset() {
        let patch = modify(&["--target", "windows=${APPDATA}/x", "--target", "~/.x"]).unwrap();
        let platforms: Vec<_> = patch.target.iter().map(|(p, _)| *p).collect();
        assert_eq!(platforms, [None, Some(Platform::Windows)]);

        let patch = modify(&["--copy", "files/x", "--reset", "permissions"]).unwrap();
        assert!(matches!(
            patch.source,
            PatchValue::Set(SourceSpec::Verbatim(_))
        ));
        assert_eq!(patch.permissions, PatchValue::Reset);
        assert_eq!(patch.ownership, PatchValue::Keep);

        let patch = modify(&["--reset", "target.linux", "--target", "macos=~/.y"]).unwrap();
        assert_eq!(patch.target.len(), 2);

        for bad in [
            &["--permissions", "0600", "--reset", "permissions"][..],
            &["--template", "a.j2", "--reset", "source"],
            &["--target", "~/.x", "--reset", "target.linux"],
            &["--target", "linux=~/.x", "--reset", "target"],
            &["--target", "linux=~/.x", "--reset", "target.linux"],
            &["--target", "~/.x", "--target", "~/.y"],
            &["--takeover", "true", "--reset", "takeover"],
        ] {
            assert!(modify(bad).is_err(), "{bad:?}");
        }
    }
}
