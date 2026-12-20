//! The `rosamta` executable (SDS §9).

mod args;
mod cli;
#[allow(dead_code, reason = "run wires it in the next commit")]
mod output;
mod run;
#[allow(dead_code, reason = "run wires it in the next commit")]
mod term;

use std::process::ExitCode;

use clap::Parser;

use crate::cli::Cli;

fn main() -> ExitCode {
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
    run::run(cli)
}
