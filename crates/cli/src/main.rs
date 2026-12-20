//! The `rosamta` executable (SDS §9).

mod args;
mod cli;
mod output;
mod run;
mod term;

use std::io::Write as _;
use std::panic::{self, AssertUnwindSafe, PanicHookInfo};
use std::process::ExitCode;

use clap::Parser;

use crate::cli::Cli;

fn main() -> ExitCode {
    panic::set_hook(Box::new(report_panic));
    // `try_parse` instead of `parse`: clap exits with 2 on argument errors,
    // which B-5 reserves for retained items (SDS §9.2).
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            let code = if error.use_stderr() { 1 } else { 0 };
            let _ = error.print();
            return ExitCode::from(code);
        }
    };
    // A panic is an internal error and exits with 1 (§9.7), not Rust's 101.
    // Each output and the state file are still a complete old or new
    // version; the next command that takes the lock cleans up (§6.5).
    panic::catch_unwind(AssertUnwindSafe(|| run::run(cli))).unwrap_or(ExitCode::from(1))
}

/// Says that this is a bug in rosamta, with the panic message and where it
/// happened (§9.5).
fn report_panic(info: &PanicHookInfo<'_>) {
    let message = info
        .payload()
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| info.payload().downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".to_owned());
    let mut text = format!("error: internal error in rosamta, this is a bug: {message}\n");
    if let Some(at) = info.location() {
        text.push_str(&format!(
            "  --> {}:{}:{}\n",
            at.file(),
            at.line(),
            at.column()
        ));
    }
    let _ = std::io::stderr().lock().write_all(text.as_bytes());
}
