//! `TempJournal` on `MemFs`: registering temporary files, cleaning a batch,
//! and stale batches left by an earlier run (SDS §4.13, §6.5).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use rosamta_core::diag::{DiagCode, Diagnostics, codes};
use rosamta_core::host::{HostContext, Platform};
use rosamta_core::journal::TempJournal;
use rosamta_core::path::HomePath;
use rosamta_core::ports::{EntryKind, WriteLock};
use rosamta_testkit::MemFs;

const STATE: &str = ".local/state/rosamta";
const TXN: &str = ".local/state/rosamta/txn";

fn p(text: &str) -> HomePath {
    HomePath::parse(text).unwrap()
}

fn host() -> HostContext {
    HostContext::new(
        Platform::Linux,
        "host".into(),
        PathBuf::from("/home/u"),
        Vec::new(),
    )
}

fn lock(fs: &MemFs) -> WriteLock {
    WriteLock::acquire(fs, &p(STATE), &mut Diagnostics::new()).unwrap()
}

fn codes_of(diags: &Diagnostics) -> Vec<DiagCode> {
    diags.iter().map(|d| d.code).collect()
}

fn journal_text(fs: &MemFs, op: &str) -> String {
    String::from_utf8(fs.read(&format!("{TXN}/{op}/journal")).unwrap()).unwrap()
}

#[test]
fn staged_names_are_journaled_and_finish_removes_them() {
    let fs = MemFs::new();
    fs.mkdir(".config/app");
    let lock = lock(&fs);
    let bound = lock.bind(&fs).unwrap();
    let mut journal = TempJournal::open(&bound, &p(STATE), "forget").unwrap();
    assert_eq!(
        fs.kind(&format!("{TXN}/forget")),
        Some(EntryKind::Directory)
    );
    assert_eq!(fs.mode(&format!("{TXN}/forget")), Some(0o700));

    let nested = journal.stage(&p(".config/app/init.lua")).unwrap();
    let top = journal.stage(&p(".gitconfig")).unwrap();
    assert_eq!(nested.at().parent(), Some(p(".config/app")));
    assert_eq!(top.at().parent(), None);
    let text = journal_text(&fs, "forget");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert!(lines[0].contains(r#""parent":".config/app""#), "{text}");
    assert!(lines[1].contains(r#""parent":null"#), "{text}");
    let home = format!("{:016x}", fs.home_id().file);
    assert!(lines[1].contains(&home), "{text}");

    // Both temporary files were created by bound operations, then left.
    fs.write_file(nested.at().as_str(), b"partial");
    fs.write_file(top.at().as_str(), b"partial");
    let mut diags = Diagnostics::new();
    journal.finish(&mut diags);
    assert!(diags.is_empty(), "{:?}", codes_of(&diags));
    assert_eq!(fs.kind(nested.at().as_str()), None);
    assert_eq!(fs.kind(top.at().as_str()), None);
    assert_eq!(fs.kind(&format!("{TXN}/forget")), None);
}

#[test]
fn a_taken_name_gets_a_suffix() {
    let fs = MemFs::new();
    let lock = lock(&fs);
    let bound = lock.bind(&fs).unwrap();
    fs.mkdir(&format!("{TXN}/add"));
    fs.mkdir(&format!("{TXN}/add-2"));
    let mut journal = TempJournal::open(&bound, &p(STATE), "add").unwrap();
    journal.stage(&p(".x")).unwrap();
    assert!(fs.read(&format!("{TXN}/add-3/journal")).is_some());
    assert!(fs.read(&format!("{TXN}/add/journal")).is_none());
}

#[test]
fn staging_needs_an_existing_parent() {
    let fs = MemFs::new();
    let lock = lock(&fs);
    let bound = lock.bind(&fs).unwrap();
    let mut journal = TempJournal::open(&bound, &p(STATE), "add").unwrap();
    assert!(journal.stage(&p(".missing/file")).is_err());
    assert!(fs.read(&format!("{TXN}/add/journal")).is_none());
}

#[test]
fn a_temp_that_cannot_be_removed_keeps_the_batch() {
    let fs = MemFs::new();
    let lock = lock(&fs);
    let bound = lock.bind(&fs).unwrap();
    let mut journal = TempJournal::open(&bound, &p(STATE), "add").unwrap();
    let temp = journal.stage(&p(".x")).unwrap();
    // Something replaced the name with a directory: never deleted.
    fs.mkdir(temp.at().as_str());
    let mut diags = Diagnostics::new();
    journal.finish(&mut diags);
    assert!(diags.iter().all(|d| d.code == codes::APPLY_CLEANUP));
    assert!(!diags.is_empty());
    assert_eq!(fs.kind(temp.at().as_str()), Some(EntryKind::Directory));
    assert!(fs.read(&format!("{TXN}/add/journal")).is_some());
}

#[test]
fn a_swapped_batch_directory_is_kept() {
    let fs = MemFs::new();
    let lock = lock(&fs);
    let bound = lock.bind(&fs).unwrap();
    let journal = TempJournal::open(&bound, &p(STATE), "add").unwrap();
    fs.rename(&format!("{TXN}/add"), &format!("{TXN}/moved"));
    fs.mkdir(&format!("{TXN}/add"));
    fs.write_file(&format!("{TXN}/add/keep"), b"k");
    let mut diags = Diagnostics::new();
    journal.finish(&mut diags);
    assert_eq!(codes_of(&diags), vec![codes::APPLY_CLEANUP]);
    assert!(fs.read(&format!("{TXN}/add/keep")).is_some());
}

/// Leaves a batch as a stopped run would: journaled temporary files that
/// exist, and the batch directory.
fn stopped_run(fs: &MemFs, op: &str, targets: &[&str]) -> Vec<HomePath> {
    let lock = lock(fs);
    let bound = lock.bind(fs).unwrap();
    let mut journal = TempJournal::open(&bound, &p(STATE), op).unwrap();
    let temps: Vec<HomePath> = targets
        .iter()
        .map(|t| journal.stage(&p(t)).unwrap().at().clone())
        .collect();
    for temp in &temps {
        fs.write_file(temp.as_str(), b"partial");
    }
    std::mem::forget(journal);
    temps
}

#[test]
fn stale_batches_are_cleaned_from_their_journal() {
    let fs = MemFs::new();
    fs.mkdir(".config");
    let temps = stopped_run(&fs, "20261110T020304Z", &[".config/a", ".b"]);
    // An unregistered file with a temporary name is never touched.
    fs.write_file(".config/.c.rosamta-tmp.1.1", b"not ours");
    let lock = lock(&fs);
    let bound = lock.bind(&fs).unwrap();
    let mut diags = Diagnostics::new();
    TempJournal::clean_stale(&bound, &host(), &mut diags);
    assert_eq!(codes_of(&diags), vec![codes::APPLY_STALE_BATCH]);
    assert!(diags.iter().next().unwrap().message.contains("cleaned"));
    for temp in temps {
        assert_eq!(fs.kind(temp.as_str()), None, "{temp}");
    }
    assert_eq!(fs.kind(&format!("{TXN}/20261110T020304Z")), None);
    assert!(fs.read(".config/.c.rosamta-tmp.1.1").is_some());
}

#[test]
fn a_torn_last_line_is_skipped_during_cleanup() {
    let fs = MemFs::new();
    let temps = stopped_run(&fs, "op", &[".a", ".b"]);
    let file = format!("{TXN}/op/journal");
    let mut text = fs.read(&file).unwrap();
    text.truncate(text.len() - 10);
    fs.write_file(&file, &text);
    let lock = lock(&fs);
    let bound = lock.bind(&fs).unwrap();
    let mut diags = Diagnostics::new();
    TempJournal::clean_stale(&bound, &host(), &mut diags);
    assert_eq!(codes_of(&diags), vec![codes::APPLY_STALE_BATCH]);
    assert_eq!(fs.kind(temps[0].as_str()), None);
    // Never registered completely, so never deleted.
    assert!(fs.read(temps[1].as_str()).is_some());
    assert_eq!(fs.kind(&format!("{TXN}/op")), None);
}

#[test]
fn a_corrupt_line_keeps_the_whole_batch() {
    let fs = MemFs::new();
    let temps = stopped_run(&fs, "op", &[".a", ".b"]);
    let file = format!("{TXN}/op/journal");
    let text = String::from_utf8(fs.read(&file).unwrap()).unwrap();
    fs.write_file(&file, text.replacen(".a.", ".z.", 1).as_bytes());
    let lock = lock(&fs);
    let bound = lock.bind(&fs).unwrap();
    let mut diags = Diagnostics::new();
    TempJournal::clean_stale(&bound, &host(), &mut diags);
    assert_eq!(
        codes_of(&diags),
        vec![codes::RECOVERY_JOURNAL_CORRUPT, codes::APPLY_STALE_BATCH]
    );
    for temp in temps {
        assert!(fs.read(temp.as_str()).is_some(), "{temp}");
    }
    assert!(fs.read(&file).is_some());
}

#[test]
fn a_temp_in_a_replaced_directory_is_kept() {
    let fs = MemFs::new();
    fs.mkdir(".config");
    let temps = stopped_run(&fs, "op", &[".config/a"]);
    fs.rename(".config", ".config-old");
    fs.mkdir(".config");
    fs.write_file(temps[0].as_str(), b"someone else's");
    let lock = lock(&fs);
    let bound = lock.bind(&fs).unwrap();
    let mut diags = Diagnostics::new();
    TempJournal::clean_stale(&bound, &host(), &mut diags);
    assert!(diags.contains(codes::APPLY_CLEANUP));
    assert!(diags.contains(codes::APPLY_STALE_BATCH));
    assert!(fs.read(temps[0].as_str()).is_some());
    assert!(fs.read(&format!("{TXN}/op/journal")).is_some());
}

#[test]
fn a_temp_under_a_path_that_became_a_file_counts_as_cleaned() {
    let fs = MemFs::new();
    fs.mkdir(".d");
    fs.mkdir(".a/b");
    let lock = lock(&fs);
    let bound = lock.bind(&fs).unwrap();
    let mut journal = TempJournal::open(&bound, &p(STATE), "add").unwrap();
    let near = journal.stage(&p(".d/x")).unwrap();
    let deep = journal.stage(&p(".a/b/y")).unwrap();
    fs.write_file(near.at().as_str(), b"partial");
    fs.write_file(deep.at().as_str(), b"partial");
    fs.remove(".d");
    fs.write_file(".d", b"file d");
    fs.remove(".a");
    fs.write_file(".a", b"file a");
    let mut diags = Diagnostics::new();
    journal.finish(&mut diags);
    assert!(diags.is_empty(), "{:?}", codes_of(&diags));
    assert_eq!(fs.kind(&format!("{TXN}/add")), None);
    assert_eq!(fs.read(".d").unwrap(), b"file d");
    assert_eq!(fs.read(".a").unwrap(), b"file a");
}

#[test]
fn a_stale_batch_under_a_path_that_became_a_file_is_cleaned() {
    let fs = MemFs::new();
    fs.mkdir(".d");
    stopped_run(&fs, "op", &[".d/x"]);
    fs.remove(".d");
    fs.write_file(".d", b"file d");
    let lock = lock(&fs);
    let bound = lock.bind(&fs).unwrap();
    let mut diags = Diagnostics::new();
    TempJournal::clean_stale(&bound, &host(), &mut diags);
    assert_eq!(codes_of(&diags), vec![codes::APPLY_STALE_BATCH]);
    assert_eq!(fs.kind(&format!("{TXN}/op")), None);
    assert_eq!(fs.read(".d").unwrap(), b"file d");
}

#[test]
fn a_temp_under_a_symlinked_parent_keeps_the_batch() {
    let fs = MemFs::new();
    fs.mkdir(".d");
    fs.mkdir("elsewhere");
    let temps = stopped_run(&fs, "op", &[".d/x"]);
    fs.rename(temps[0].as_str(), "elsewhere/kept");
    fs.remove(".d");
    fs.symlink(".d", "elsewhere");
    let lock = lock(&fs);
    let bound = lock.bind(&fs).unwrap();
    let mut diags = Diagnostics::new();
    TempJournal::clean_stale(&bound, &host(), &mut diags);
    assert!(diags.contains(codes::APPLY_CLEANUP));
    assert!(fs.read(&format!("{TXN}/op/journal")).is_some());
    assert!(fs.read("elsewhere/kept").is_some());
}

#[test]
fn nothing_to_clean_reports_nothing() {
    let fs = MemFs::new();
    let mut diags = Diagnostics::new();
    TempJournal::report_stale(&fs, &fs, &host(), &mut diags);
    let lock = lock(&fs);
    let bound = lock.bind(&fs).unwrap();
    TempJournal::clean_stale(&bound, &host(), &mut diags);
    assert!(diags.is_empty());
}

#[test]
fn report_stale_only_reports() {
    let fs = MemFs::new();
    let temps = stopped_run(&fs, "op", &[".a"]);
    let mut diags = Diagnostics::new();
    TempJournal::report_stale(&fs, &fs, &host(), &mut diags);
    assert_eq!(codes_of(&diags), vec![codes::APPLY_STALE_BATCH]);
    assert!(fs.read(temps[0].as_str()).is_some());
    assert!(fs.read(&format!("{TXN}/op/journal")).is_some());
    // The shared guard was released after the scan.
    lock(&fs);
}

#[test]
fn report_stale_defers_to_a_running_writer() {
    let fs = MemFs::new();
    stopped_run(&fs, "op", &[".a"]);
    fs.set_external_write_lock(true);
    let mut diags = Diagnostics::new();
    TempJournal::report_stale(&fs, &fs, &host(), &mut diags);
    assert_eq!(codes_of(&diags), vec![codes::LOCK_APPLY_IN_PROGRESS]);
}
