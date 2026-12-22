//! The journal file format, temporary file cleanup, and stale batch
//! cleanup (SDS §4.13).
//!
//! Each line is an 8-digit hexadecimal CRC32, a space, and a JSON object
//! with `parent`, `dir_id`, and `name`. `parent` is `null` when the
//! temporary file sits directly in home (for example next to
//! `~/.gitconfig`), and `dir_id` is then the identity of home itself; it is
//! passed to `BoundFs::remove_temp` as `None`.

use serde_json::{Map, Value};

use crate::diag::{Diagnostic, Diagnostics, Subject, codes};
use crate::host::HostContext;
use crate::layout::Layout;
use crate::path::HomePath;
use crate::ports::{
    BoundFs, Content, EntryKind, FsError, FsErrorKind, FsLockProbe, FsObserve, FsOp, LockProbe,
    Observation, PersistentId, StagedTemp, StaleWhat, is_temp_name,
};

/// The journal's name inside its batch directory.
const JOURNAL: &str = "journal";

/// A journal holds one short line per temporary file; anything this large
/// is not one rosamta wrote.
const MAX_JOURNAL_BYTES: u64 = 16 << 20;

/// How many `-n` suffixes `open` tries before giving up.
const MAX_ATTEMPTS: u32 = 1000;

pub(super) struct Journal<'a> {
    bound: &'a BoundFs<'a>,
    /// The batch directory as `open` created it; `finish` checks the
    /// `list_tree` root against it (§4.13).
    dir: Observation,
    file: HomePath,
    staged: Vec<Entry>,
}

/// One journal line as `stage` wrote it. `finish` passes these to
/// `BoundFs::remove_temp` as they are, so the directory is checked against
/// the identity taken when the name was registered, without reading the
/// journal again.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    parent: Option<HomePath>,
    dir_id: PersistentId,
    name: String,
}

pub(super) fn open<'a>(
    bound: &'a BoundFs<'a>,
    state_dir: &HomePath,
    op_id: &str,
) -> Result<Journal<'a>, FsError> {
    let root = Layout::txn_root(state_dir);
    bound.ensure_private_dir(&root)?;
    for attempt in 1..=MAX_ATTEMPTS {
        let name = if attempt == 1 {
            op_id.to_owned()
        } else {
            format!("{op_id}-{attempt}")
        };
        let at = root
            .join(&name)
            .map_err(|_| FsError::new(FsErrorKind::Io, root.clone()))?;
        let expect = bound.observe().inspect(&at, Content::Discard)?.observation;
        if expect.kind().is_some() {
            continue;
        }
        let created = bound
            .prepare(FsOp::CreateDir {
                expect: &expect,
                private: true,
            })
            .and_then(|prepared| prepared.execute())
            .and_then(|executed| executed.confirm());
        match created {
            Ok(outcome) => {
                return Ok(Journal {
                    bound,
                    dir: outcome.result,
                    file: at.join_known(JOURNAL),
                    staged: Vec::new(),
                });
            }
            Err(err) if taken(&err) => {}
            Err(err) => return Err(err),
        }
    }
    Err(FsError::new(FsErrorKind::AlreadyExists, root))
}

/// The name appeared between the observation and the create.
fn taken(err: &FsError) -> bool {
    matches!(
        err.kind,
        FsErrorKind::AlreadyExists | FsErrorKind::Stale(StaleWhat::Occupied)
    )
}

pub(super) fn dir<'j>(journal: &'j Journal<'_>) -> &'j HomePath {
    &journal.dir.at
}

pub(super) fn stage(journal: &mut Journal<'_>, target: &HomePath) -> Result<StagedTemp, FsError> {
    let fs = journal.bound.observe();
    let temp = journal.bound.raw_temp_name(target);
    let parent = temp.parent();
    let dir_id = match &parent {
        None => fs.home_id()?,
        Some(dir) => {
            let observed = fs.inspect(dir, Content::Discard)?.observation;
            match (observed.kind(), observed.id()) {
                (Some(EntryKind::Directory), Some(id)) => id,
                (Some(kind), _) => {
                    return Err(FsError::new(FsErrorKind::NotRegular(kind), dir.clone()));
                }
                (None, _) => return Err(FsError::new(FsErrorKind::NotFound, dir.clone())),
            }
        }
    }
    .persistent();
    let entry = Entry {
        parent,
        dir_id,
        name: temp.file_name().to_owned(),
    };
    journal
        .bound
        .append_line(&journal.file, &format_line(&entry))?;
    journal.staged.push(entry);
    Ok(StagedTemp::new(temp))
}

pub(super) fn finish(journal: Journal<'_>, diags: &mut Diagnostics) {
    clean_batch(journal.bound, &journal.dir, &journal.staged, diags);
}

/// Whether the entry's parent directory, or one of its ancestors, is no longer
/// a directory, as when rollback restores a file this batch had replaced with
/// one. The temporary file went with it and counts as cleaned (§4.13). `err.at`
/// at the temporary path itself does not match.
fn parent_is_now_a_file(entry: &Entry, err: &FsError) -> bool {
    matches!(err.kind, FsErrorKind::NotRegular(_))
        && entry
            .parent
            .as_ref()
            .is_some_and(|parent| parent.starts_with(&err.at))
}

/// Removes the registered temporary files, then the batch directory when
/// none remain (§4.13). Returns whether the directory is gone.
fn clean_batch(
    bound: &BoundFs<'_>,
    dir: &Observation,
    entries: &[Entry],
    diags: &mut Diagnostics,
) -> bool {
    let mut remaining = false;
    for entry in entries {
        if let Err(err) = bound.remove_temp(entry.parent.as_ref(), &entry.dir_id, &entry.name) {
            if parent_is_now_a_file(entry, &err) {
                continue;
            }
            remaining = true;
            cleanup_warning(
                diags,
                &err.at,
                format!("cannot remove a temporary file: {err}"),
            );
        }
    }
    if remaining {
        cleanup_warning(
            diags,
            &dir.at,
            format!(
                "kept {} and its journal because temporary files remain; \
                 the next writing command cleans them",
                dir.at
            ),
        );
        return false;
    }
    let listing = match bound.observe().list_tree(&dir.at) {
        Ok(listing) => listing,
        Err(err) => {
            cleanup_warning(diags, &dir.at, format!("cannot list {}: {err}", dir.at));
            return false;
        }
    };
    if listing.root.id() != dir.id() || listing.root.parents != dir.parents {
        cleanup_warning(
            diags,
            &dir.at,
            format!("kept {}: it was replaced by another directory", dir.at),
        );
        return false;
    }
    let removed = bound
        .prepare(FsOp::RemoveTree {
            expect: &listing.root,
            listing: &listing,
        })
        .and_then(|prepared| prepared.execute())
        .and_then(|executed| executed.confirm());
    match removed {
        Ok(outcome) if outcome.kept.is_empty() => true,
        Ok(outcome) => {
            cleanup_warning(
                diags,
                &dir.at,
                format!(
                    "kept {} because entries changed while it was removed: {}",
                    dir.at,
                    outcome.kept.join(", ")
                ),
            );
            false
        }
        Err(err) => {
            cleanup_warning(diags, &dir.at, format!("cannot remove {}: {err}", dir.at));
            false
        }
    }
}

fn cleanup_warning(diags: &mut Diagnostics, at: &HomePath, message: String) {
    diags.warning(
        Diagnostic::new(codes::APPLY_CLEANUP, message).with_subject(Subject::Path(at.clone())),
    );
}

pub(super) fn clean_stale(bound: &BoundFs<'_>, host: &HostContext, diags: &mut Diagnostics) {
    let Ok(state_dir) = crate::layout::Layout::state_dir(host, diags) else {
        return;
    };
    let fs = bound.observe();
    let Some(batches) = batch_dirs(fs, &state_dir, diags) else {
        return;
    };
    for at in batches {
        let cleaned = clean_stale_batch(bound, &at, diags);
        let message = if cleaned {
            format!("found temporary files left by an earlier run in {at}; cleaned them")
        } else {
            format!(
                "found temporary files left by an earlier run in {at}; \
                 could not clean them this time"
            )
        };
        diags.warning(
            Diagnostic::new(codes::APPLY_STALE_BATCH, message).with_subject(Subject::Path(at)),
        );
    }
}

/// One stale batch directory. The identity is taken before the journal is
/// read, so a directory swapped in after the read is not removed.
fn clean_stale_batch(bound: &BoundFs<'_>, at: &HomePath, diags: &mut Diagnostics) -> bool {
    let fs = bound.observe();
    let dir = match fs.inspect(at, Content::Discard) {
        Ok(inspection) if inspection.observation.kind() == Some(EntryKind::Directory) => {
            inspection.observation
        }
        Ok(_) => return false,
        Err(err) => {
            cleanup_warning(diags, at, format!("cannot inspect {at}: {err}"));
            return false;
        }
    };
    let file = at.join_known(JOURNAL);
    let bytes = match fs.read_file(&file, MAX_JOURNAL_BYTES) {
        Ok((bytes, _)) => bytes,
        // `open` creates the directory before the first line.
        Err(err) if err.kind == FsErrorKind::NotFound => Vec::new(),
        Err(err) => {
            cleanup_warning(diags, &file, format!("cannot read the journal: {err}"));
            return false;
        }
    };
    match parse_journal(&bytes) {
        Ok(entries) => clean_batch(bound, &dir, &entries, diags),
        Err(line) => {
            diags.warning(
                Diagnostic::new(
                    codes::RECOVERY_JOURNAL_CORRUPT,
                    format!(
                        "line {line} of {file} is damaged; kept {at} and deleted none of \
                         the files it lists"
                    ),
                )
                .with_subject(Subject::Path(file))
                .with_hint("check the listed temporary files, then delete the directory"),
            );
            false
        }
    }
}

/// The directories under `txn/`, or `None` when there is nothing to scan.
fn batch_dirs(
    fs: &dyn FsObserve,
    state_dir: &HomePath,
    diags: &mut Diagnostics,
) -> Option<Vec<HomePath>> {
    let root = Layout::txn_root(state_dir);
    match fs.list_dir(&root) {
        Ok(entries) => Some(
            entries
                .into_iter()
                .filter(|entry| entry.kind == EntryKind::Directory)
                .filter_map(|entry| root.join(&entry.name).ok())
                .collect(),
        ),
        Err(err) if err.kind == FsErrorKind::NotFound => None,
        Err(err) => {
            cleanup_warning(diags, &root, format!("cannot list {root}: {err}"));
            None
        }
    }
}

pub(super) fn report_stale(
    fs: &dyn FsObserve,
    probe: &dyn FsLockProbe,
    host: &HostContext,
    diags: &mut Diagnostics,
) {
    let Ok(state_dir) = Layout::state_dir(host, diags) else {
        return;
    };
    // Held until the scan ends, so no writer starts a batch meanwhile.
    let _guard = match probe.probe(&state_dir) {
        Ok(LockProbe::HeldByWriter) => {
            diags.warning(
                Diagnostic::new(
                    codes::LOCK_APPLY_IN_PROGRESS,
                    "another rosamta process is writing; what is shown may change when it \
                     finishes",
                )
                .with_subject(Subject::Path(state_dir.join_known("lock"))),
            );
            return;
        }
        Ok(LockProbe::Free(guard)) => Some(guard),
        Ok(LockProbe::Absent) => None,
        // Only a hint: without the probe nothing is reported.
        Err(_) => return,
    };
    let Some(batches) = batch_dirs(fs, &state_dir, diags) else {
        return;
    };
    for at in batches {
        diags.warning(
            Diagnostic::new(
                codes::APPLY_STALE_BATCH,
                format!("found temporary files left by an earlier run in {at}"),
            )
            .with_subject(Subject::Path(at))
            .with_hint("the next apply or other writing command cleans them"),
        );
    }
}

fn format_line(entry: &Entry) -> String {
    let parent = match &entry.parent {
        Some(parent) => Value::String(parent.as_str().to_owned()).to_string(),
        None => "null".to_owned(),
    };
    let dir_id = match entry.dir_id.volume {
        Some(volume) => format!(
            r#"{{"volume":"{volume:016x}","file_id":"{:016x}"}}"#,
            entry.dir_id.file
        ),
        None => format!(r#"{{"file_id":"{:016x}"}}"#, entry.dir_id.file),
    };
    let name = Value::String(entry.name.clone()).to_string();
    let json = format!(r#"{{"parent":{parent},"dir_id":{dir_id},"name":{name}}}"#);
    format!("{:08x} {json}", crc32fast::hash(json.as_bytes()))
}

/// The entries of a journal, or the 1-based number of a damaged line.
///
/// A last line that is incomplete or fails its CRC32 was being written
/// when the process stopped and is skipped: its temporary file was not
/// created yet. Any other damaged line, or a line whose CRC32 matches but
/// whose content is invalid, makes the whole journal untrusted.
fn parse_journal(bytes: &[u8]) -> Result<Vec<Entry>, usize> {
    let mut lines: Vec<&[u8]> = bytes.split(|&b| b == b'\n').collect();
    // A complete journal ends with a newline, which leaves an empty piece.
    if lines.last().is_some_and(|last| last.is_empty()) {
        lines.pop();
    }
    let count = lines.len();
    let mut entries = Vec::with_capacity(count);
    for (i, line) in lines.into_iter().enumerate() {
        let last = i + 1 == count;
        match parse_line(line) {
            Line::Entry(entry) => entries.push(entry),
            Line::Torn if last => {}
            Line::Torn | Line::Invalid => return Err(i + 1),
        }
    }
    Ok(entries)
}

enum Line {
    Entry(Entry),
    /// Unframed or failing its CRC32: possibly cut short.
    Torn,
    /// The CRC32 matches, so the line is complete, but it is not valid.
    Invalid,
}

fn parse_line(line: &[u8]) -> Line {
    let Some((crc, json)) = line
        .split_first_chunk::<9>()
        .filter(|(head, _)| head[8] == b' ')
        .and_then(|(head, json)| {
            let hex = std::str::from_utf8(&head[..8]).ok()?;
            if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            Some((u32::from_str_radix(hex, 16).ok()?, json))
        })
    else {
        return Line::Torn;
    };
    if crc32fast::hash(json) != crc {
        return Line::Torn;
    }
    match parse_entry(json) {
        Some(entry) => Line::Entry(entry),
        None => Line::Invalid,
    }
}

fn parse_entry(json: &[u8]) -> Option<Entry> {
    let Value::Object(object) = serde_json::from_slice(json).ok()? else {
        return None;
    };
    if object.len() != 3 {
        return None;
    }
    // `parent` must be present: a missing key cannot be told apart from a
    // rewritten line, so it is not read as home.
    let parent = match object.get("parent")? {
        Value::Null => None,
        Value::String(text) => Some(HomePath::parse(text).ok()?),
        _ => return None,
    };
    let dir_id = parse_dir_id(object.get("dir_id")?)?;
    let name = object.get("name")?.as_str()?;
    if !is_temp_name(name) {
        return None;
    }
    Some(Entry {
        parent,
        dir_id,
        name: name.to_owned(),
    })
}

fn parse_dir_id(value: &Value) -> Option<PersistentId> {
    let Value::Object(object) = value else {
        return None;
    };
    let allowed = |key: &String| key == "file_id" || key == "volume";
    if !object.keys().all(allowed) {
        return None;
    }
    let file = hex(object, "file_id", 32)?;
    let volume = match object.get("volume") {
        None => None,
        Some(_) => Some(u64::try_from(hex(object, "volume", 16)?).ok()?),
    };
    Some(PersistentId { volume, file })
}

fn hex(object: &Map<String, Value>, key: &str, max_digits: usize) -> Option<u128> {
    let text = object.get(key)?.as_str()?;
    if text.is_empty() || text.len() > max_digits || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u128::from_str_radix(text, 16).ok()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn entry(parent: Option<&str>, file: u128) -> Entry {
        Entry {
            parent: parent.map(|p| HomePath::parse(p).unwrap()),
            dir_id: PersistentId { volume: None, file },
            name: ".config.rosamta-tmp.4242.3".to_owned(),
        }
    }

    fn line(json: &str) -> String {
        format!("{:08x} {json}", crc32fast::hash(json.as_bytes()))
    }

    fn journal(lines: &[String]) -> Vec<u8> {
        lines
            .iter()
            .flat_map(|l| format!("{l}\n").into_bytes())
            .collect()
    }

    #[test]
    fn lines_have_the_documented_form() {
        let text = format_line(&entry(Some(".config/ghostty"), 0x2f1));
        let json = r#"{"parent":".config/ghostty","dir_id":{"file_id":"00000000000002f1"},"name":".config.rosamta-tmp.4242.3"}"#;
        assert_eq!(text, line(json));
        let mut windows = entry(None, u128::MAX);
        windows.dir_id.volume = Some(0x1234);
        for e in [
            entry(Some(".config/ghostty"), 0x2f1),
            entry(None, 7),
            windows,
        ] {
            assert_eq!(parse_journal(&journal(&[format_line(&e)])), Ok(vec![e]));
        }
    }

    #[test]
    fn parent_null_missing_and_subdirectory_are_told_apart() {
        let name = r#""name":".a.rosamta-tmp.1.2""#;
        let id = r#""dir_id":{"file_id":"7"}"#;
        let root = line(&format!(r#"{{"parent":null,{id},{name}}}"#));
        let sub = line(&format!(r#"{{"parent":".config",{id},{name}}}"#));
        let missing = line(&format!(r#"{{{id},{name}}}"#));

        let parsed = parse_journal(&journal(&[root.clone(), sub])).unwrap();
        assert_eq!(parsed[0].parent, None);
        assert_eq!(parsed[1].parent.as_ref().unwrap().as_str(), ".config");
        assert_eq!(parsed[0].dir_id.file, 7);
        // A complete line without `parent` is damage even as the last line.
        assert_eq!(parse_journal(&journal(&[root, missing])), Err(2));
    }

    #[test]
    fn a_torn_last_line_is_skipped() {
        let good = format_line(&entry(Some(".x"), 1));
        let next = format_line(&entry(Some(".y"), 2));
        let cut = &next[..next.len() - 5];
        let mut bytes = journal(std::slice::from_ref(&good));
        bytes.extend_from_slice(cut.as_bytes());
        assert_eq!(parse_journal(&bytes), Ok(vec![entry(Some(".x"), 1)]));

        // Complete but with a wrong checksum, as after a torn rewrite.
        let bad_crc = format!("00000000{}", &next[8..]);
        assert_eq!(
            parse_journal(&journal(&[good.clone(), bad_crc.clone()]))
                .unwrap()
                .len(),
            1
        );
        // The same line anywhere else makes the journal untrusted.
        assert_eq!(parse_journal(&journal(&[bad_crc, good.clone()])), Err(1));
        assert_eq!(parse_journal(&journal(&["".into(), good])), Err(1));
        assert_eq!(parse_journal(b""), Ok(vec![]));
    }

    #[test]
    fn checksummed_lines_with_bad_content_are_corrupt() {
        let id = r#""dir_id":{"file_id":"7"}"#;
        for json in [
            format!(r#"{{"parent":null,{id},"name":"config"}}"#),
            format!(r#"{{"parent":null,{id},"name":".a/b.rosamta-tmp.1"}}"#),
            format!(r#"{{"parent":"/etc",{id},"name":".a.rosamta-tmp.1"}}"#),
            r#"{"parent":null,"dir_id":{"file_id":"zz"},"name":".a.rosamta-tmp.1"}"#.to_owned(),
            r#"{"parent":null,"dir_id":{"inode":"7"},"name":".a.rosamta-tmp.1"}"#.to_owned(),
            format!(r#"{{"parent":null,{id},"name":".a.rosamta-tmp.1","x":1}}"#),
            "not json".to_owned(),
        ] {
            assert_eq!(parse_journal(&journal(&[line(&json)])), Err(1), "{json}");
        }
    }
}
