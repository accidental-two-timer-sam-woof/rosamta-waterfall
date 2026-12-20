//! Runs the `FsMutate` conformance suite against the platform adapter on a
//! temporary home directory.

#![cfg(any(unix, windows))]

mod common;

use common::TempHome;
use rosamta_core::ports::PersistentId;
use rosamta_platform::DefaultFs;
use rosamta_testkit::conformance::{self, Fixture};

impl Fixture for TempHome {
    type Fs = DefaultFs;

    fn fs(&self) -> &DefaultFs {
        &self.fs
    }

    fn put_file(&self, path: &str, bytes: &[u8]) {
        TempHome::put_file(self, path, bytes);
    }

    fn put_dir(&self, path: &str) {
        TempHome::put_dir(self, path);
    }

    fn put_symlink(&self, path: &str, target: &str) {
        TempHome::put_symlink(self, path, target);
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        TempHome::read(self, path)
    }

    fn home_id(&self) -> PersistentId {
        TempHome::home_id(self)
    }

    fn put_mode(&self, path: &str, mode: u32) {
        TempHome::put_mode(self, path, mode);
    }

    fn read_link(&self, path: &str) -> Option<String> {
        TempHome::read_link(self, path)
    }

    fn put_rename(&self, from: &str, to: &str) {
        TempHome::put_rename(self, from, to);
    }
}

#[test]
fn platform_fs_create_file_never_overwrites() {
    conformance::create_file_never_overwrites(TempHome::new);
}

#[test]
fn platform_fs_replace_file_checks_the_observation() {
    conformance::replace_file_checks_the_observation(TempHome::new);
}

#[test]
fn platform_fs_delete_file_checks_the_observation() {
    conformance::delete_file_checks_the_observation(TempHome::new);
}

#[test]
fn platform_fs_links_in_the_path_are_rejected() {
    conformance::links_in_the_path_are_rejected(TempHome::new);
}

#[test]
fn platform_fs_create_dir_and_remove_only_empty_dirs() {
    conformance::create_dir_and_remove_only_empty_dirs(TempHome::new);
}

#[test]
fn platform_fs_exclusive_and_shared_locks_exclude_each_other() {
    conformance::exclusive_and_shared_locks_exclude_each_other(TempHome::new);
}

#[test]
fn platform_fs_bind_rejects_a_lock_from_another_instance() {
    conformance::bind_rejects_a_lock_from_another_instance(TempHome::new);
}

#[test]
fn platform_fs_remove_temp_checks_dir_name_and_kind() {
    conformance::remove_temp_checks_dir_name_and_kind(TempHome::new);
}

#[test]
fn platform_fs_remove_temp_treats_a_missing_parent_as_done() {
    conformance::remove_temp_treats_a_missing_parent_as_done(TempHome::new);
}

#[test]
fn platform_fs_remove_temp_in_the_home_root() {
    conformance::remove_temp_in_the_home_root(TempHome::new);
}

#[cfg(unix)]
#[test]
fn unix_fs_read_checks_the_prepare_observation() {
    conformance::read_checks_the_prepare_observation(TempHome::new);
}

#[cfg(unix)]
#[test]
fn unix_fs_confirm_checks_content_and_mode() {
    conformance::confirm_checks_content_and_mode(TempHome::new);
}

#[test]
fn platform_fs_symlink_takeover_and_restore() {
    conformance::symlink_takeover_and_restore(TempHome::new);
}

// On Windows, held parent handles block renaming the destination parent
// directly (ASM-08), so the Unix ASM-06 parent-swap scenario does not apply.
#[cfg(unix)]
#[test]
fn unix_fs_capture_checks_the_destination_parent() {
    conformance::capture_checks_the_destination_parent(TempHome::new);
}

#[cfg(unix)]
#[test]
fn unix_fs_passes_the_whole_suite() {
    conformance::run_all(TempHome::new);
}
