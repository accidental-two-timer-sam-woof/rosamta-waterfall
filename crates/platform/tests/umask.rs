//! `read_umask` sets the umask and restores it. It runs in its own test
//! binary, with one test, because it changes process-wide state.

#![cfg(unix)]

use rustix::fs::Mode;

#[test]
fn read_umask_returns_and_keeps_the_process_umask() {
    rustix::process::umask(Mode::from_raw_mode(0o027));
    assert_eq!(rosamta_platform::read_umask(), 0o027);
    assert_eq!(rosamta_platform::read_umask(), 0o027);
}
