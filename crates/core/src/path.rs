//! Home-relative paths (SDS C2 `path`).

use std::fmt;
use std::path::{Component, Path};

use crate::host::{HostContext, Platform};

/// A normalized path relative to the home directory, with `/` as the separator.
///
/// It is never empty, never absolute, and has no `.`, `..`, or empty components.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HomePath(String);

impl HomePath {
    pub fn parse(rel: &str) -> Result<Self, &'static str> {
        if rel.is_empty() || rel.starts_with('/') || rel.contains('\\') {
            return Err("must be a non-empty normalized relative path");
        }
        for comp in rel.split('/') {
            if comp.is_empty() || comp == "." || comp == ".." {
                return Err("path contains unnormalized component");
            }
        }
        Ok(Self(rel.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }

    /// The number of components.
    pub fn depth(&self) -> usize {
        self.components().count()
    }

    /// The last component.
    pub fn file_name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }

    /// The parent directory, or `None` for a path directly under home.
    pub fn parent(&self) -> Option<HomePath> {
        self.0
            .rsplit_once('/')
            .map(|(parent, _)| Self(parent.to_owned()))
    }

    /// An absolute path given on the command line, such as a file to add
    /// (§6.1 steps 3–5).
    pub fn from_absolute(path: &Path, host: &HostContext) -> Result<HomePath, PathError> {
        let text = path.to_str().ok_or(PathError::NotUtf8)?;
        normalize_expanded(text, host)
    }

    /// Appends a component that is known to be valid, such as a fixed file
    /// name or a batch ID.
    pub(crate) fn join_known(&self, name: &str) -> HomePath {
        debug_assert!(check_component(name).is_ok() && name != "." && name != "..");
        Self(format!("{}/{name}", self.0))
    }

    /// Appends one component.
    pub fn join(&self, name: &str) -> Result<HomePath, &'static str> {
        Self::parse(&format!("{}/{name}", self.0))
    }

    /// Whether `self` is `other` or lies inside it, comparing whole
    /// components.
    pub fn starts_with(&self, other: &HomePath) -> bool {
        let mut mine = self.components();
        other.components().all(|c| mine.next() == Some(c))
    }

    /// The paths from the first component down to `self`, shortest first.
    pub fn ancestors_and_self(&self) -> Vec<HomePath> {
        let mut out = Vec::new();
        let mut end = 0;
        for comp in self.components() {
            end += comp.len();
            out.push(Self(self.0[..end].to_owned()));
            end += 1;
        }
        out
    }
}

impl fmt::Display for HomePath {
    /// Shown as `~/a/b`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "~/{}", self.0)
    }
}

/// Why a path in a configuration file or argument was rejected (§5.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathSyntaxError {
    pub text: String,
    pub reason: &'static str,
}

impl fmt::Display for PathSyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid path {:?}: {}", self.text, self.reason)
    }
}

impl std::error::Error for PathSyntaxError {}

/// A path as written in the manifest `target`, the local `source`, or an
/// `XDG_*` variable, with its syntax checked (§5.4): a sequence of text,
/// `~`, and `${NAME}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawPath {
    text: String,
    pieces: Vec<Piece>,
}

/// One part of a [`RawPath`].
#[derive(Debug, Clone, PartialEq, Eq)]
enum Piece {
    /// Text to use as written, with `$$` already turned into `$`.
    Text(String),
    /// `~` at the start.
    Home,
    /// `${NAME}`
    Var(String),
}

fn is_variable_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

impl RawPath {
    /// Checks the §5.4 syntax: `~` at the start (alone or before `/`),
    /// `${NAME}`, `$$` for a literal `$`, and no `\`.
    pub fn parse(text: &str) -> Result<RawPath, PathSyntaxError> {
        let error = |reason| PathSyntaxError {
            text: text.to_owned(),
            reason,
        };
        if text.is_empty() {
            return Err(error("must not be empty"));
        }
        if text.contains('\\') {
            return Err(error("must use / as the separator"));
        }
        let mut pieces = Vec::new();
        let mut literal = String::new();
        let mut rest = text;
        if let Some(after) = text.strip_prefix('~') {
            if !after.is_empty() && !after.starts_with('/') {
                return Err(error("~ must be followed by / or end the path"));
            }
            pieces.push(Piece::Home);
            rest = after;
        }
        let mut chars = rest.char_indices();
        while let Some((i, c)) = chars.next() {
            if c != '$' {
                literal.push(c);
                continue;
            }
            match rest[i + 1..].chars().next() {
                Some('$') => {
                    chars.next();
                    literal.push('$');
                }
                Some('{') => {
                    let Some(len) = rest[i + 2..].find('}') else {
                        return Err(error("${ is not closed with }"));
                    };
                    let name = &rest[i + 2..i + 2 + len];
                    if !is_variable_name(name) {
                        return Err(error("variable name must match [A-Za-z_][A-Za-z0-9_]*"));
                    }
                    if !literal.is_empty() {
                        pieces.push(Piece::Text(std::mem::take(&mut literal)));
                    }
                    pieces.push(Piece::Var(name.to_owned()));
                    // Skip `{`, the name, and `}`.
                    for _ in 0..name.chars().count() + 2 {
                        chars.next();
                    }
                }
                _ => return Err(error("$ must be written as $$ or ${NAME}")),
            }
        }
        if !literal.is_empty() {
            pieces.push(Piece::Text(literal));
        }
        Ok(RawPath {
            text: text.to_owned(),
            pieces,
        })
    }

    /// §6.1 steps 1–5.
    pub fn expand(&self, host: &HostContext) -> Result<HomePath, PathError> {
        let mut expanded = String::new();
        for piece in &self.pieces {
            match piece {
                Piece::Text(text) => expanded.push_str(text),
                Piece::Home => expanded.push_str(host.home.to_str().ok_or(PathError::NotUtf8)?),
                Piece::Var(name) => {
                    let value = host
                        .env(name)
                        .ok_or_else(|| PathError::UndefinedVariable(name.clone()))?;
                    expanded.push_str(value.to_str().ok_or(PathError::NotUtf8)?);
                }
            }
        }
        normalize_expanded(&expanded, host)
    }

    /// The text as written.
    pub fn as_str(&self) -> &str {
        &self.text
    }
}

/// Why a path could not be turned into a [`HomePath`] (§6.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathError {
    /// `${NAME}` names a variable that is not set.
    UndefinedVariable(String),
    /// The expanded path is not absolute, or is a UNC or device path.
    NotAbsolute(String),
    /// The path is outside home.
    OutsideHome(String),
    /// The path is home itself.
    IsHome,
    /// A component breaks the §6.1 step 5 rules.
    InvalidComponent {
        component: String,
        reason: &'static str,
    },
    NotUtf8,
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UndefinedVariable(name) => write!(f, "variable {name} is not set"),
            Self::NotAbsolute(path) => write!(f, "{path} is not an absolute path"),
            Self::OutsideHome(path) => write!(f, "{path} is outside the home directory"),
            Self::IsHome => f.write_str("the path is the home directory itself"),
            Self::InvalidComponent { component, reason } => write!(f, "{component:?}: {reason}"),
            Self::NotUtf8 => f.write_str("the path is not valid UTF-8"),
        }
    }
}

impl std::error::Error for PathError {}

/// A relative path inside the source directory: the `template` and `copy`
/// keys of the manifest (§4.1).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceRelPath(String);

impl SourceRelPath {
    /// Accepts only `/`-separated relative paths without `\`. Drops `.`
    /// and empty components; `..` removes the previous component and fails
    /// when it would leave the source directory. Each component follows the
    /// §6.1 step 5 rules on every platform.
    pub fn parse(text: &str) -> Result<Self, PathSyntaxError> {
        let error = |reason| PathSyntaxError {
            text: text.to_owned(),
            reason,
        };
        if text.starts_with('/') {
            return Err(error("must be relative to the source directory"));
        }
        if text.contains('\\') {
            return Err(error("must use / as the separator"));
        }
        let mut parts: Vec<&str> = Vec::new();
        for comp in text.split('/') {
            match comp {
                "" | "." => {}
                ".." => {
                    if parts.pop().is_none() {
                        return Err(error("leaves the source directory"));
                    }
                }
                name => {
                    if let Err(reason) = check_component(name) {
                        return Err(error(reason));
                    }
                    parts.push(name);
                }
            }
        }
        if parts.is_empty() {
            return Err(error("must name a file in the source directory"));
        }
        Ok(Self(parts.join("/")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }
}

impl fmt::Display for SourceRelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The §6.1 step 5 component rules, checked on every platform.
pub(crate) fn check_component(name: &str) -> Result<(), &'static str> {
    if name.is_empty() {
        return Err("path contains an empty component");
    }
    if name
        .chars()
        .any(|c| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
    {
        return Err("path component contains a character Windows does not allow");
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err("path component ends with a dot or a space");
    }
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && matches!(stem.as_bytes()[3], b'1'..=b'9'));
    if reserved {
        return Err("path component is a reserved Windows device name");
    }
    Ok(())
}

/// An absolute path split into its root and normalized components.
struct AbsolutePath {
    /// The drive letter on Windows; always `None` elsewhere.
    drive: Option<char>,
    components: Vec<String>,
}

/// §6.1 steps 2–3: checks that `text` is absolute, splits it on the
/// platform's separators, drops `.` and empty components, and lets `..`
/// remove the previous component. A `..` at the root is dropped.
fn split_absolute(text: &str, host: &HostContext) -> Option<AbsolutePath> {
    let windows = host.platform == Platform::Windows;
    let (drive, rest) = if windows {
        let mut chars = text.chars();
        match (chars.next(), chars.next(), chars.next()) {
            (Some(letter), Some(':'), Some('/' | '\\')) if letter.is_ascii_alphabetic() => {
                (Some(letter), &text[2..])
            }
            _ => return None,
        }
    } else {
        (None, text.strip_prefix('/')?)
    };
    let separators: &[char] = if windows { &['/', '\\'] } else { &['/'] };
    let mut components: Vec<String> = Vec::new();
    for comp in rest.split(separators) {
        match comp {
            "" | "." => {}
            ".." => {
                components.pop();
            }
            name => components.push(name.to_owned()),
        }
    }
    Some(AbsolutePath { drive, components })
}

/// §6.1 steps 2–5 on text that is already expanded.
fn normalize_expanded(text: &str, host: &HostContext) -> Result<HomePath, PathError> {
    let windows = host.platform == Platform::Windows;
    let abs = split_absolute(text, host).ok_or_else(|| PathError::NotAbsolute(text.to_owned()))?;

    let same = |a: &str, b: &str| {
        if windows {
            a.to_lowercase() == b.to_lowercase()
        } else {
            a == b
        }
    };
    let homes = [Some(host.home.as_path()), host.home_real()];
    let mut rest = None;
    for home in homes.into_iter().flatten() {
        let home_text = home.to_str().ok_or(PathError::NotUtf8)?;
        let Some(home) = split_absolute(home_text, host) else {
            return Err(PathError::NotAbsolute(home_text.to_owned()));
        };
        let drive_matches = match (home.drive, abs.drive) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(&b),
            (a, b) => a == b,
        };
        // A home that is a filesystem root contains everything and is
        // rejected at startup (§6.1); it never matches here.
        if drive_matches
            && !home.components.is_empty()
            && abs.components.len() >= home.components.len()
            && home
                .components
                .iter()
                .zip(&abs.components)
                .all(|(h, c)| same(h, c))
        {
            rest = Some(&abs.components[home.components.len()..]);
            break;
        }
    }
    let rest = rest.ok_or_else(|| PathError::OutsideHome(text.to_owned()))?;
    if rest.is_empty() {
        return Err(PathError::IsHome);
    }

    for comp in rest {
        let invalid = |reason| PathError::InvalidComponent {
            component: comp.clone(),
            reason,
        };
        if comp.contains('\0') {
            return Err(invalid("path component contains a NUL character"));
        }
        if windows {
            check_component(comp).map_err(invalid)?;
        } else if comp.contains('\\') {
            return Err(invalid("path component contains a backslash"));
        }
    }
    HomePath::parse(&rest.join("/")).map_err(|reason| PathError::InvalidComponent {
        component: rest.join("/"),
        reason,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HomePathError {
    /// The home directory is relative or a filesystem root.
    RootHome,
    OutsideHome,
    Invalid(&'static str),
}

/// Strips `home` from `target`, comparing whole path components so that
/// `/home/bob2/.bashrc` is not inside `/home/bob`.
///
/// `home` must be absolute and must not be a filesystem root such as `/` or
/// `C:\`.
pub fn strip_home_prefix(home: &Path, target: &Path) -> Result<HomePath, HomePathError> {
    if !home.is_absolute() || home.parent().is_none() {
        return Err(HomePathError::RootHome);
    }
    let rel = target
        .strip_prefix(home)
        .map_err(|_| HomePathError::OutsideHome)?;
    let mut parts = Vec::new();
    for component in rel.components() {
        let Component::Normal(name) = component else {
            return Err(HomePathError::Invalid(
                "path contains unnormalized component",
            ));
        };
        parts.push(
            name.to_str()
                .ok_or(HomePathError::Invalid("non-UTF-8 path"))?,
        );
    }
    HomePath::parse(&parts.join("/")).map_err(HomePathError::Invalid)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// Turns a Unix-style absolute path into an absolute path on this platform.
    fn abs(unix: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!("C:{}", unix.replace('/', "\\")))
        } else {
            PathBuf::from(unix)
        }
    }

    #[test]
    fn path_containment_is_component_wise_and_rejects_root_home() {
        assert_eq!(
            strip_home_prefix(&abs("/"), &abs("/etc/passwd")),
            Err(HomePathError::RootHome)
        );
        assert_eq!(
            strip_home_prefix(&abs("/home/bob"), &abs("/home/bob2/.bashrc")),
            Err(HomePathError::OutsideHome)
        );
        let ok = strip_home_prefix(&abs("/home/bob"), &abs("/home/bob/.config/app.toml")).unwrap();
        assert_eq!(ok.as_str(), ".config/app.toml");
    }

    #[test]
    fn home_path_navigation_is_component_wise() {
        let p = HomePath::parse(".config/app/init.lua").unwrap();
        assert_eq!(p.file_name(), "init.lua");
        assert_eq!(p.parent().unwrap().as_str(), ".config/app");
        assert_eq!(p.depth(), 3);
        assert!(p.starts_with(&HomePath::parse(".config").unwrap()));
        assert!(!p.starts_with(&HomePath::parse(".conf").unwrap()));
        let chain: Vec<_> = p
            .ancestors_and_self()
            .iter()
            .map(|a| a.to_string())
            .collect();
        assert_eq!(
            chain,
            ["~/.config", "~/.config/app", "~/.config/app/init.lua"]
        );
        assert!(HomePath::parse("x").unwrap().parent().is_none());
        assert!(p.join("..").is_err());
    }

    #[test]
    fn source_rel_path_normalizes_and_stays_inside_the_source() {
        let ok = SourceRelPath::parse("templates/./a//../ghostty.j2").unwrap();
        assert_eq!(ok.as_str(), "templates/ghostty.j2");
        for bad in [
            "../x",
            "/abs",
            "a\\b",
            "",
            ".",
            "a/CON.txt",
            "a/b.",
            "a:b",
            "com1",
        ] {
            assert!(SourceRelPath::parse(bad).is_err(), "{bad:?}");
        }
        assert!(SourceRelPath::parse("console.txt").is_ok());
        assert!(SourceRelPath::parse("com10").is_ok());
    }

    fn host(platform: Platform, home: &str, env: &[(&str, &str)]) -> HostContext {
        HostContext::new(
            platform,
            "host".into(),
            PathBuf::from(home),
            env.iter().map(|(k, v)| ((*k).into(), (*v).into())),
        )
    }

    fn linux() -> HostContext {
        host(Platform::Linux, "/home/u", &[("XDG", "/home/u/.cfg")])
    }

    fn windows() -> HostContext {
        host(
            Platform::Windows,
            "C:\\Users\\u",
            &[("AppData", "C:\\Users\\u\\AppData\\Roaming")],
        )
    }

    fn expand(host: &HostContext, text: &str) -> Result<String, PathError> {
        RawPath::parse(text)
            .unwrap()
            .expand(host)
            .map(|p| p.as_str().to_owned())
    }

    fn invalid(component: &str, reason: &'static str) -> PathError {
        PathError::InvalidComponent {
            component: component.to_owned(),
            reason,
        }
    }

    const DEVICE: &str = "path component is a reserved Windows device name";
    const FORBIDDEN: &str = "path component contains a character Windows does not allow";
    const TRAILING: &str = "path component ends with a dot or a space";

    #[test]
    fn raw_path_syntax_accepts_and_rejects() {
        for ok in [
            "~",
            "~/a",
            "/etc/x",
            "${HOME}/a",
            "a${X}b${Y}",
            "~/$$HOME",
            "~/a~b",
            "C:/Users",
            "$${X}",
        ] {
            let parsed = RawPath::parse(ok).unwrap();
            assert_eq!(parsed.as_str(), ok);
        }
        let name = "variable name must match [A-Za-z_][A-Za-z0-9_]*";
        let dollar = "$ must be written as $$ or ${NAME}";
        let tilde = "~ must be followed by / or end the path";
        let bad = [
            ("", "must not be empty"),
            ("~/a\\b", "must use / as the separator"),
            ("C:\\Users", "must use / as the separator"),
            ("~user/a", tilde),
            ("~~", tilde),
            ("~/${X", "${ is not closed with }"),
            ("~/${}", name),
            ("~/${1A}", name),
            ("~/${A-B}", name),
            ("~/$HOME", dollar),
            ("~/a$", dollar),
        ];
        for (text, reason) in bad {
            assert_eq!(
                RawPath::parse(text),
                Err(PathSyntaxError {
                    text: text.to_owned(),
                    reason
                }),
                "{text:?}"
            );
        }
    }

    #[test]
    fn unix_expansion_normalizes_and_checks_home() {
        let h = linux();
        let ok = [
            ("~/.bashrc", ".bashrc"),
            // FR-PLN-010
            ("~/a/../b.conf", "b.conf"),
            ("~/a/./b//c", "a/b/c"),
            ("~/a/b/../../c", "c"),
            ("/home/u/x", "x"),
            ("/home/u/../u/x", "x"),
            ("/home//u/./x", "x"),
            ("${XDG}/rosamta", ".cfg/rosamta"),
            ("~/$$x", "$x"),
            ("~/a$${XDG}", "a${XDG}"),
            // Windows rules do not apply on Linux.
            ("~/con", "con"),
            ("~/a:b", "a:b"),
            ("~/a.", "a."),
        ];
        for (text, want) in ok {
            assert_eq!(expand(&h, text), Ok(want.to_owned()), "{text}");
        }
        let err = [
            ("~", PathError::IsHome),
            ("~/a/..", PathError::IsHome),
            ("/home/u/", PathError::IsHome),
            ("~/..", PathError::OutsideHome("/home/u/..".into())),
            ("/home/u2/x", PathError::OutsideHome("/home/u2/x".into())),
            ("/home/U/x", PathError::OutsideHome("/home/U/x".into())),
            ("/etc/passwd", PathError::OutsideHome("/etc/passwd".into())),
            ("etc/passwd", PathError::NotAbsolute("etc/passwd".into())),
            (
                "C:/Users/u/x",
                PathError::NotAbsolute("C:/Users/u/x".into()),
            ),
            ("${NOPE}/x", PathError::UndefinedVariable("NOPE".into())),
            ("${xdg}/x", PathError::UndefinedVariable("xdg".into())),
        ];
        for (text, want) in err {
            assert_eq!(expand(&h, text), Err(want), "{text}");
        }
    }

    #[test]
    fn unix_backslash_from_a_variable_is_rejected_in_a_component() {
        let h = host(Platform::Linux, "/home/u", &[("V", "/home/u/a\\b")]);
        assert_eq!(
            expand(&h, "${V}"),
            Err(invalid("a\\b", "path component contains a backslash"))
        );
    }

    #[test]
    fn variable_values_are_not_expanded_again() {
        let h = host(Platform::Linux, "/home/u", &[("V", "~/$$/${V}")]);
        assert_eq!(expand(&h, "/home/u/${V}"), Ok("~/$$/${V}".to_owned()));
    }

    #[test]
    fn home_real_path_is_also_accepted() {
        let h = host(Platform::Linux, "/home/u", &[]).with_home_real("/var/home/u".into());
        assert_eq!(expand(&h, "/var/home/u/.bashrc"), Ok(".bashrc".into()));
        assert_eq!(expand(&h, "/home/u/.bashrc"), Ok(".bashrc".into()));
        assert_eq!(expand(&h, "/var/home/u"), Err(PathError::IsHome));
        assert_eq!(
            expand(&h, "/var/home/other/x"),
            Err(PathError::OutsideHome("/var/home/other/x".into()))
        );
        let wh =
            host(Platform::Windows, "C:\\Users\\u", &[]).with_home_real("D:\\Profiles\\U".into());
        assert_eq!(expand(&wh, "d:/profiles/u/x"), Ok("x".into()));
    }

    #[test]
    fn root_home_never_contains_a_path() {
        let h = host(Platform::Linux, "/", &[]);
        assert_eq!(
            expand(&h, "/etc/x"),
            Err(PathError::OutsideHome("/etc/x".into()))
        );
    }

    #[test]
    fn windows_expansion_accepts_both_separators_and_ignores_case() {
        let h = windows();
        let ok = [
            ("~/.config/app.conf", ".config/app.conf"),
            ("~/a/../b.conf", "b.conf"),
            ("c:/users/U/x", "x"),
            ("C:/USERS/u/x/./y", "x/y"),
            ("${AppData}/app/a.toml", "AppData/Roaming/app/a.toml"),
            ("${APPDATA}/x", "AppData/Roaming/x"),
            ("~/console.txt", "console.txt"),
            ("~/com10", "com10"),
            ("~/CON/../x", "x"),
        ];
        for (text, want) in ok {
            assert_eq!(expand(&h, text), Ok(want.to_owned()), "{text}");
        }
        // Variable values may use `\`, and `..` in them is resolved.
        let h = host(
            Platform::Windows,
            "C:\\Users\\u",
            &[("P", "C:\\Users\\U\\a\\..\\b")],
        );
        assert_eq!(expand(&h, "${P}/c"), Ok("b/c".into()));
    }

    #[test]
    fn windows_rejects_non_drive_paths() {
        let h = windows();
        for text in [
            "//server/share/x",
            "/Users/u/x",
            "C:Users/u/x",
            "relative/x",
            "1:/Users/u/x",
        ] {
            assert!(
                matches!(expand(&h, text), Err(PathError::NotAbsolute(_))),
                "{text}"
            );
        }
        // UNC and device paths can only come from variable values, because
        // manifest text cannot hold a backslash.
        for value in [
            "\\\\server\\share\\x",
            "\\\\?\\C:\\Users\\u\\x",
            "\\\\.\\C:\\Users\\u\\x",
        ] {
            let h = host(Platform::Windows, "C:\\Users\\u", &[("P", value)]);
            assert_eq!(
                expand(&h, "${P}"),
                Err(PathError::NotAbsolute(value.to_owned())),
                "{value}"
            );
        }
        assert_eq!(
            expand(&h, "D:/Users/u/x"),
            Err(PathError::OutsideHome("D:/Users/u/x".into()))
        );
        assert_eq!(
            expand(&h, "C:/Users/u2/x"),
            Err(PathError::OutsideHome("C:/Users/u2/x".into()))
        );
        assert_eq!(expand(&h, "C:/"), Err(PathError::OutsideHome("C:/".into())));
        assert_eq!(expand(&h, "c:/USERS/U"), Err(PathError::IsHome));
    }

    #[test]
    fn windows_component_rules_apply_after_normalization() {
        let h = windows();
        let cases = [
            ("~/CON", "CON", DEVICE),
            ("~/a/nul.txt", "nul.txt", DEVICE),
            ("~/Com1", "Com1", DEVICE),
            ("~/lpt9.log", "lpt9.log", DEVICE),
            ("~/a.", "a.", TRAILING),
            ("~/a ", "a ", TRAILING),
            ("~/a:stream", "a:stream", FORBIDDEN),
            ("~/a<b", "a<b", FORBIDDEN),
            ("~/a|b", "a|b", FORBIDDEN),
            ("~/a?b", "a?b", FORBIDDEN),
            ("~/a*b", "a*b", FORBIDDEN),
            ("~/a\"b", "a\"b", FORBIDDEN),
            ("~/a\tb", "a\tb", FORBIDDEN),
        ];
        for (text, component, reason) in cases {
            assert_eq!(
                expand(&h, text),
                Err(invalid(component, reason)),
                "{text:?}"
            );
        }
    }

    #[test]
    fn windows_variable_value_with_backslashes_is_split() {
        let h = host(
            Platform::Windows,
            "C:\\Users\\u",
            &[("P", "C:\\Users\\u\\con\\x")],
        );
        assert_eq!(expand(&h, "${P}"), Err(invalid("con", DEVICE)));
    }

    #[test]
    fn nul_is_rejected_on_every_platform() {
        let h = host(Platform::Linux, "/home/u", &[("P", "/home/u/a\0b")]);
        assert_eq!(
            expand(&h, "${P}"),
            Err(invalid("a\0b", "path component contains a NUL character"))
        );
    }

    #[test]
    fn relative_home_is_reported() {
        let h = host(Platform::Linux, "home/u", &[]);
        assert_eq!(
            expand(&h, "~/x"),
            Err(PathError::NotAbsolute("home/u/x".into()))
        );
    }

    #[test]
    fn from_absolute_follows_steps_three_to_five() {
        let h = linux();
        let ok = HomePath::from_absolute(Path::new("/home/u/.config/../.bashrc"), &h).unwrap();
        assert_eq!(ok.as_str(), ".bashrc");
        assert_eq!(
            HomePath::from_absolute(Path::new("/home/u"), &h),
            Err(PathError::IsHome)
        );
        assert_eq!(
            HomePath::from_absolute(Path::new("/tmp/x"), &h),
            Err(PathError::OutsideHome("/tmp/x".into()))
        );
        assert_eq!(
            HomePath::from_absolute(Path::new("x"), &h),
            Err(PathError::NotAbsolute("x".into()))
        );
        let w = windows();
        assert_eq!(
            HomePath::from_absolute(Path::new("c:\\users\\U\\Docs\\a.txt"), &w)
                .unwrap()
                .as_str(),
            "Docs/a.txt"
        );
        assert_eq!(
            HomePath::from_absolute(Path::new("\\\\?\\C:\\Users\\u\\x"), &w),
            Err(PathError::NotAbsolute("\\\\?\\C:\\Users\\u\\x".into()))
        );
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_is_reported() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let h = linux();
        let bad = Path::new(OsStr::from_bytes(b"/home/u/\xff"));
        assert_eq!(HomePath::from_absolute(bad, &h), Err(PathError::NotUtf8));
        let h = HostContext::new(
            Platform::Linux,
            "h".into(),
            PathBuf::from("/home/u"),
            [("P".into(), OsStr::from_bytes(b"/home/u/\xff").to_owned())],
        );
        assert_eq!(expand(&h, "${P}"), Err(PathError::NotUtf8));
    }
}
