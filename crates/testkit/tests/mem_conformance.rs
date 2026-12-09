//! Runs the `FsMutate` conformance suite against `MemFs`.

use rosamta_testkit::MemFs;
use rosamta_testkit::conformance;

#[test]
fn mem_fs_create_file_never_overwrites() {
    conformance::create_file_never_overwrites(MemFs::new);
}

#[test]
fn mem_fs_replace_file_checks_the_observation() {
    conformance::replace_file_checks_the_observation(MemFs::new);
}

#[test]
fn mem_fs_delete_file_checks_the_observation() {
    conformance::delete_file_checks_the_observation(MemFs::new);
}

#[test]
fn mem_fs_links_in_the_path_are_rejected() {
    conformance::links_in_the_path_are_rejected(MemFs::new);
}

#[test]
fn mem_fs_create_dir_and_remove_only_empty_dirs() {
    conformance::create_dir_and_remove_only_empty_dirs(MemFs::new);
}

#[test]
fn mem_fs_exclusive_and_shared_locks_exclude_each_other() {
    conformance::exclusive_and_shared_locks_exclude_each_other(MemFs::new);
}

#[test]
fn mem_fs_bind_rejects_a_lock_from_another_instance() {
    conformance::bind_rejects_a_lock_from_another_instance(MemFs::new);
}

#[test]
fn mem_fs_remove_temp_checks_dir_name_and_kind() {
    conformance::remove_temp_checks_dir_name_and_kind(MemFs::new);
}

#[test]
fn mem_fs_remove_temp_in_the_home_root() {
    conformance::remove_temp_in_the_home_root(MemFs::new);
}

#[test]
fn mem_fs_remove_temp_treats_a_missing_parent_as_done() {
    conformance::remove_temp_treats_a_missing_parent_as_done(MemFs::new);
}

#[test]
fn mem_fs_read_checks_the_prepare_observation() {
    conformance::read_checks_the_prepare_observation(MemFs::new);
}

#[test]
fn mem_fs_confirm_checks_content_and_mode() {
    conformance::confirm_checks_content_and_mode(MemFs::new);
}

#[test]
fn mem_fs_symlink_takeover_and_restore() {
    conformance::symlink_takeover_and_restore(MemFs::new);
}

#[test]
fn mem_fs_capture_checks_the_destination_parent() {
    conformance::capture_checks_the_destination_parent(MemFs::new);
}

#[test]
fn mem_fs_passes_the_whole_suite() {
    conformance::run_all(MemFs::new);
}
