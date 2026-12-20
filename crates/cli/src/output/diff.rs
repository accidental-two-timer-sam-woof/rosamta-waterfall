//! Unified diffs of planned contents (SDS §9.4, IF-003).
//!
//! The output is meant for GNU `patch --binary -p1` run in home: names are
//! relative to home with `a/` and `b/` prefixes, `/dev/null` stands for a
//! side that does not exist, and a last line without a newline is marked
//! with `\ No newline at end of file`. Lines end only at `\n`, so a lone
//! `\r` stays inside its line and CRLF endings pass through unchanged.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::ops::Range;
use std::time::{Duration, Instant};

use similar::{Algorithm, DiffOp, DiffTag};

/// Lines of context around each change.
const CONTEXT: usize = 3;

/// What to show for one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FileDiff {
    /// A unified diff, ending in a newline.
    Text(String),
    /// Either side is not UTF-8 or contains a NUL character; holds the
    /// `Binary files a/<path> and b/<path> differ` line.
    Binary(String),
    Skipped(SkipReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SkipReason {
    /// Computing the diff took longer than the limit.
    Timeout,
    /// Either side is larger than the limit.
    TooLarge,
}

impl SkipReason {
    /// The §9.6 string, also used in the text output.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Timeout => "timeout",
            Self::TooLarge => "too-large",
        }
    }
}

/// Per-file limits (SDS §9.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    pub timeout: Duration,
    pub max_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(2),
            max_bytes: 16 * 1024 * 1024,
        }
    }
}

/// Compares `old` and `new` of the file at `path`, a `/`-separated path
/// relative to home. `None` is a side that does not exist. Returns `None`
/// when there is nothing to show: equal contents, or two empty sides.
pub(crate) fn diff(path: &str, old: Option<&[u8]>, new: Option<&[u8]>) -> Option<FileDiff> {
    diff_with(Limits::default(), path, old, new)
}

pub(crate) fn diff_with(
    limits: Limits,
    path: &str,
    old: Option<&[u8]>,
    new: Option<&[u8]>,
) -> Option<FileDiff> {
    let old_bytes = old.unwrap_or_default();
    let new_bytes = new.unwrap_or_default();
    if old_bytes == new_bytes {
        return None;
    }
    if old_bytes.len() > limits.max_bytes || new_bytes.len() > limits.max_bytes {
        return Some(FileDiff::Skipped(SkipReason::TooLarge));
    }
    let (Some(old_text), Some(new_text)) = (as_text(old_bytes), as_text(new_bytes)) else {
        return Some(FileDiff::Binary(binary_line(
            path,
            old.is_some(),
            new.is_some(),
        )));
    };

    let old_lines: Vec<&str> = old_text.split_inclusive('\n').collect();
    let new_lines: Vec<&str> = new_text.split_inclusive('\n').collect();
    let started = Instant::now();
    let ops = similar::capture_diff_slices_deadline(
        Algorithm::Myers,
        &old_lines,
        &new_lines,
        Some(started + limits.timeout),
    );
    // Past the deadline `similar` gives up on a minimal diff; the result
    // would still apply but can be far larger than the change, so it is
    // not shown.
    if started.elapsed() >= limits.timeout {
        return Some(FileDiff::Skipped(SkipReason::Timeout));
    }

    let (old_name, new_name) = header_names(path, old.is_some(), new.is_some());
    let mut out = format!("--- {old_name}\n+++ {new_name}\n");
    for hunk in similar::group_diff_ops(ops, CONTEXT) {
        write_hunk(&mut out, &hunk, &old_lines, &new_lines);
    }
    Some(FileDiff::Text(out))
}

/// `Binary files a/<path> and b/<path> differ`.
fn binary_line(path: &str, old_exists: bool, new_exists: bool) -> String {
    let (old_name, new_name) = header_names(path, old_exists, new_exists);
    format!("Binary files {old_name} and {new_name} differ")
}

fn as_text(bytes: &[u8]) -> Option<&str> {
    if bytes.contains(&0) {
        return None;
    }
    std::str::from_utf8(bytes).ok()
}

fn header_names(path: &str, old_exists: bool, new_exists: bool) -> (String, String) {
    let name = |exists: bool, prefix: &str| {
        if exists {
            quote_path(&format!("{prefix}{path}")).into_owned()
        } else {
            "/dev/null".to_owned()
        }
    };
    (name(old_exists, "a/"), name(new_exists, "b/"))
}

/// Quotes a header path by Git's C string rules when it contains a space,
/// a quote, a backslash, or a control character, so that `patch` reads the
/// whole name.
pub(crate) fn quote_path(path: &str) -> Cow<'_, str> {
    let needs_quotes = path
        .chars()
        .any(|c| matches!(c, ' ' | '"' | '\\') || c.is_ascii_control());
    if !needs_quotes {
        return Cow::Borrowed(path);
    }
    let mut out = String::with_capacity(path.len() + 2);
    out.push('"');
    for c in path.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\x0b' => out.push_str("\\v"),
            '\x0c' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            c if c.is_ascii_control() => {
                let _ = write!(out, "\\{:03o}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    Cow::Owned(out)
}

/// `@@ -a,b +c,d @@`: an empty range starts at the line before it.
fn range(r: &Range<usize>) -> String {
    match r.len() {
        0 => format!("{},0", r.start),
        1 => format!("{}", r.start + 1),
        n => format!("{},{n}", r.start + 1),
    }
}

fn write_hunk(out: &mut String, ops: &[DiffOp], old: &[&str], new: &[&str]) {
    let (Some(first), Some(last)) = (ops.first(), ops.last()) else {
        return;
    };
    let old_range = first.old_range().start..last.old_range().end;
    let new_range = first.new_range().start..last.new_range().end;
    let _ = writeln!(out, "@@ -{} +{} @@", range(&old_range), range(&new_range));
    for op in ops {
        let (tag, old_r, new_r) = op.as_tag_tuple();
        match tag {
            DiffTag::Equal => write_lines(out, ' ', &old[old_r]),
            DiffTag::Delete => write_lines(out, '-', &old[old_r]),
            DiffTag::Insert => write_lines(out, '+', &new[new_r]),
            DiffTag::Replace => {
                write_lines(out, '-', &old[old_r]);
                write_lines(out, '+', &new[new_r]);
            }
        }
    }
}

fn write_lines(out: &mut String, tag: char, lines: &[&str]) {
    for line in lines {
        out.push(tag);
        out.push_str(line);
        if !line.ends_with('\n') {
            out.push_str("\n\\ No newline at end of file\n");
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn text(path: &str, old: Option<&str>, new: Option<&str>) -> String {
        match diff(path, old.map(str::as_bytes), new.map(str::as_bytes)) {
            Some(FileDiff::Text(text)) => text,
            other => panic!("expected a text diff, got {other:?}"),
        }
    }

    #[test]
    fn create_and_delete_use_dev_null() {
        assert_eq!(
            text(".config/ghostty/config", None, Some("a = 1\nb = 2\n")),
            "--- /dev/null\n+++ b/.config/ghostty/config\n@@ -0,0 +1,2 @@\n+a = 1\n+b = 2\n"
        );
        assert_eq!(
            text(".old", Some("x\n"), None),
            "--- a/.old\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\n"
        );
    }

    #[test]
    fn update_keeps_three_lines_of_context() {
        let old = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
        let new = "1\n2\n3\n4\nfive\n6\n7\n8\n9\n";
        assert_eq!(
            text(".rc", Some(old), Some(new)),
            "--- a/.rc\n+++ b/.rc\n@@ -2,7 +2,7 @@\n 2\n 3\n 4\n-5\n+five\n 6\n 7\n 8\n"
        );
    }

    #[test]
    fn missing_final_newline_is_marked() {
        assert_eq!(
            text(".rc", Some("a\nb"), Some("a\nc")),
            "--- a/.rc\n+++ b/.rc\n@@ -1,2 +1,2 @@\n a\n-b\n\\ No newline at end of file\n+c\n\\ No newline at end of file\n"
        );
        assert_eq!(
            text(".rc", Some("a\n"), Some("a")),
            "--- a/.rc\n+++ b/.rc\n@@ -1 +1 @@\n-a\n+a\n\\ No newline at end of file\n"
        );
    }

    #[test]
    fn lone_carriage_return_stays_in_its_line() {
        assert_eq!(
            text(".rc", Some("a\rb\n"), Some("a\rc\n")),
            "--- a/.rc\n+++ b/.rc\n@@ -1 +1 @@\n-a\rb\n+a\rc\n"
        );
    }

    #[test]
    fn equal_contents_have_no_diff() {
        assert_eq!(diff(".rc", Some(b"a\n"), Some(b"a\n")), None);
        assert_eq!(diff(".rc", None, Some(b"")), None);
    }

    #[test]
    fn binary_contents_are_not_shown() {
        assert_eq!(
            diff(".bin", Some(b"a\0b"), Some(b"a\n")),
            Some(FileDiff::Binary(
                "Binary files a/.bin and b/.bin differ".into()
            ))
        );
        assert_eq!(
            diff("my bin", None, Some(&[0xff, 0xfe])),
            Some(FileDiff::Binary(
                "Binary files /dev/null and \"b/my bin\" differ".into()
            ))
        );
    }

    #[test]
    fn limits_skip_large_or_slow_diffs() {
        let small = Limits {
            timeout: Duration::from_secs(2),
            max_bytes: 4,
        };
        assert_eq!(
            diff_with(small, ".rc", Some(b"abcde"), Some(b"a")),
            Some(FileDiff::Skipped(SkipReason::TooLarge))
        );
        let instant = Limits {
            timeout: Duration::ZERO,
            max_bytes: 1024,
        };
        assert_eq!(
            diff_with(instant, ".rc", Some(b"a\n"), Some(b"b\n")),
            Some(FileDiff::Skipped(SkipReason::Timeout))
        );
    }

    /// Applies each diff with GNU `patch --binary -p1` in a scratch home
    /// and checks the result byte for byte (§9.4). Skipped when GNU patch
    /// is not installed. Unix only: one name has a backslash.
    #[cfg(unix)]
    #[test]
    fn gnu_patch_reproduces_the_target() {
        use std::process::Command;

        let gnu = Command::new("patch")
            .arg("--version")
            .output()
            .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains("GNU patch"));
        if !gnu {
            eprintln!("skipped: GNU patch is not installed");
            return;
        }
        type Case = (&'static str, Option<&'static [u8]>, Option<&'static [u8]>);
        let cases: &[Case] = &[
            (
                ".config/app/config",
                Some(b"a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\nl\n"),
                Some(b"a\nB\nc\nd\ne\nf\ng\nh\ni\nj\nK\nl\nm\n"),
            ),
            (
                ".crlf",
                Some(b"one\r\ntwo\r\n"),
                Some(b"one\r\n2\r\nthree\r\n"),
            ),
            (".no-eol", Some(b"x\ny"), Some(b"x\nz")),
            (".add-eol", Some(b"x\ny"), Some(b"x\ny\n")),
            (".drop-eol", Some(b"x\ny\n"), Some(b"x\ny")),
            (".lone-cr", Some(b"a\rb\nc\n"), Some(b"a\rB\nc\n")),
            ("My Files/a \"quoted\" name", Some(b"old\n"), Some(b"new\n")),
            ("back\\slash\ttab", Some(b"1\n"), Some(b"2\n")),
            (".config/new/file", None, Some(b"created\nno eol")),
            (".old", Some(b"gone\n"), None),
            (
                "unicode-\u{fc}",
                Some("caf\u{e9}\n".as_bytes()),
                Some(b"tea\n"),
            ),
        ];
        let root = std::env::temp_dir().join(format!("rosamta-patch-test-{}", std::process::id()));
        let home = root.join("home");
        for (i, (path, old, new)) in cases.iter().enumerate() {
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&home).unwrap();
            let file = home.join(path);
            if let Some(old) = old {
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(&file, old).unwrap();
            }
            let Some(FileDiff::Text(text)) = diff(path, *old, *new) else {
                panic!("case {i}: expected a text diff");
            };
            let patch_file = root.join("change.patch");
            std::fs::write(&patch_file, &text).unwrap();
            let out = Command::new("patch")
                .args(["--binary", "-p1", "--batch", "--silent", "-d"])
                .arg(&home)
                .arg("-i")
                .arg(&patch_file)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "case {i} {path:?}: {}{}\n{text}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            match new {
                Some(new) => assert_eq!(&std::fs::read(&file).unwrap(), new, "case {i} {path:?}"),
                None => assert!(!file.exists(), "case {i} {path:?}: not deleted"),
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn header_paths_with_special_characters_are_quoted() {
        assert_eq!(quote_path("a/.config/app"), "a/.config/app");
        assert_eq!(quote_path("a/my file"), "\"a/my file\"");
        assert_eq!(quote_path("a/q\"\\"), "\"a/q\\\"\\\\\"");
        assert_eq!(quote_path("a/t\tn\n\x01"), "\"a/t\\tn\\n\\001\"");
        assert!(
            text("My Notes/x y", None, Some("a\n"))
                .starts_with("--- /dev/null\n+++ \"b/My Notes/x y\"\n")
        );
    }
}
