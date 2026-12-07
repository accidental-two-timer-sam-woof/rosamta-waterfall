use clap::Parser;

/// Manage dotfiles from one source across hosts.
#[derive(Parser)]
#[command(name = "rosamta", version)]
struct Cli {}

fn main() {
    Cli::parse();
}
