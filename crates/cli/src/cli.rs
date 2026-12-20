//! Argument definitions and help text (SDS §9.1, §9.2, §9.9).

use std::ffi::OsString;

use clap::{ArgGroup, Args, ColorChoice, Parser, Subcommand, ValueEnum};
use rosamta_core::config::RawValue;
use rosamta_core::host::Platform;
use rosamta_core::name::{FieldRef, ModuleName, OutputName, Permissions, Tag};
use rosamta_core::path::{RawPath, SourceRelPath};
use rosamta_core::query::RefQuery;

use crate::args::{parse_permissions, parse_ref_query, parse_set, parse_source_rel, parse_target};

/// `after_long_help` for subcommands that only succeed or fail (SDS §9.7).
macro_rules! help {
    ($($example:literal),+ $(,)?) => {
        concat!(
            "Exit status:\n",
            "  0  The command completed, or help was displayed\n",
            "  1  The command failed or the arguments are invalid\n",
            "\nExamples:\n",
            $("  ", $example, "\n"),+
        )
    };
}

/// `after_long_help` for `apply` and `init`, which can retain items (SDS §9.7).
macro_rules! apply_help {
    ($($example:literal),+ $(,)?) => {
        concat!(
            "Exit status:\n",
            "  0  Every planned change was applied, or help was displayed\n",
            "  1  The command failed, or every planned change was retained\n",
            "  2  Some planned changes were applied and others were retained\n",
            "\nExamples:\n",
            $("  ", $example, "\n"),+
        )
    };
}

#[derive(Debug, Parser)]
#[command(
    name = "rosamta",
    version,
    about = "Manage dotfiles from one source across hosts",
    color = ColorChoice::Never,
    propagate_version = true,
    after_long_help = help!("rosamta status", "rosamta help apply"),
)]
pub(crate) struct Cli {
    /// Output format for results and diagnostics.
    #[arg(long, global = true, value_enum, default_value_t = Format::Text)]
    pub format: Format,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Format {
    Text,
    Json,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Set up a source directory and local settings.
    #[command(after_long_help = apply_help!(
        "rosamta init",
        "rosamta init https://example.com/me/dotfiles.git --tag work",
        "rosamta init git@example.com:me/dotfiles.git --set git.email=me@example.com --no-apply",
    ))]
    Init(InitArgs),

    /// Preview the changes with a content diff.
    #[command(after_long_help = help!("rosamta diff", "rosamta diff --strict --format json"))]
    Diff(ChoicesArgs),

    /// Summarize pending changes and drift.
    #[command(after_long_help = help!("rosamta status", "rosamta status --accept-all"))]
    Status(ChoicesArgs),

    /// Apply the deployment plan.
    #[command(after_long_help = apply_help!(
        "rosamta apply",
        "rosamta apply --overwrite ~/.gitconfig",
        "rosamta apply --strict",
    ))]
    Apply(ChoicesArgs),

    /// Find references, describe an output, or explain a field value.
    #[command(subcommand)]
    Query(Query),

    /// Add an existing file to the manifest.
    #[command(after_long_help = help!(
        "rosamta add ~/.gitconfig",
        "rosamta add ~/.config/nvim/init.lua --name nvim-init",
    ))]
    Add(AddArgs),

    /// Change the properties of a managed output.
    #[command(after_long_help = help!(
        "rosamta modify gitconfig --template gitconfig.j2",
        "rosamta modify nvim-init --target windows='${LOCALAPPDATA}/nvim/init.lua'",
        "rosamta modify gitconfig --reset permissions",
    ))]
    Modify(ModifyArgs),

    /// Stop managing an output and keep its target file.
    #[command(after_long_help = help!("rosamta forget gitconfig"))]
    Forget(ForgetArgs),

    /// List the declared outputs and whether they are enabled.
    #[command(after_long_help = help!("rosamta list", "rosamta list --format json"))]
    List,

    /// Describe a configuration file format or the built-in modules.
    #[command(subcommand)]
    Schema(Schema),
}

/// How to handle drift and modified obsolete targets (SDS §4.12).
#[derive(Debug, Args)]
pub(crate) struct ChoicesArgs {
    /// Block applying when any managed target has drifted.
    #[arg(long)]
    pub strict: bool,

    /// Replace the drifted target at PATH. May be repeated.
    #[arg(long, value_name = "PATH")]
    pub overwrite: Vec<OsString>,

    /// Replace every drifted target.
    #[arg(long, conflicts_with = "accept_all")]
    pub overwrite_all: bool,

    /// Keep the drift at PATH. May be repeated.
    #[arg(long, value_name = "PATH")]
    pub accept: Vec<OsString>,

    /// Keep the drift in every target.
    #[arg(long)]
    pub accept_all: bool,

    /// Allow deleting the modified obsolete target at PATH. May be repeated.
    #[arg(long, value_name = "PATH")]
    pub delete_modified: Vec<OsString>,

    /// Allow deleting every modified obsolete target.
    #[arg(long)]
    pub delete_modified_all: bool,
}

/// The handling options only apply with a repository, which `init` applies.
#[derive(Debug, Args)]
#[command(group = ArgGroup::new("apply_choices")
    .multiple(true)
    .requires("repo")
    .args([
        "strict",
        "overwrite",
        "overwrite_all",
        "accept",
        "accept_all",
        "delete_modified",
        "delete_modified_all",
    ]))]
pub(crate) struct InitArgs {
    /// HTTPS or SSH URL of the source repository.
    #[arg(value_name = "REPO")]
    pub repo: Option<String>,

    /// Use DIRECTORY as the source directory.
    #[arg(long, value_name = "DIRECTORY")]
    pub source: Option<OsString>,

    /// Add a local tag. May be repeated.
    #[arg(long, value_name = "TAG")]
    pub tag: Vec<Tag>,

    /// Set a local field value. VALUE is TOML when it parses as one, such as
    /// 14 or true; otherwise it is text. May be repeated.
    #[arg(long, value_name = "MODULE.FIELD=VALUE", value_parser = parse_set)]
    pub set: Vec<(FieldRef, RawValue)>,

    /// Clone the repository without applying it.
    #[arg(long, requires = "repo", conflicts_with = "apply_choices")]
    pub no_apply: bool,

    #[command(flatten)]
    pub choices: ChoicesArgs,
}

#[derive(Debug, Args)]
pub(crate) struct AddArgs {
    /// Path of the file to manage.
    #[arg(value_name = "FILE")]
    pub file: OsString,

    /// Use NAME instead of the generated output name.
    #[arg(long, value_name = "NAME")]
    pub name: Option<OutputName>,
}

#[derive(Debug, Args)]
#[command(group = ArgGroup::new("properties")
    .required(true)
    .multiple(true)
    .args(["template", "copy", "target", "ownership", "permissions", "takeover", "reset"]))]
pub(crate) struct ModifyArgs {
    /// Name of the output in the manifest.
    #[arg(value_name = "OUTPUT")]
    pub output: OutputName,

    /// Render the template at PATH, relative to the source directory.
    #[arg(long, value_name = "PATH", conflicts_with = "copy", value_parser = parse_source_rel)]
    pub template: Option<SourceRelPath>,

    /// Copy the file at PATH, relative to the source directory.
    #[arg(long, value_name = "PATH", value_parser = parse_source_rel)]
    pub copy: Option<SourceRelPath>,

    /// Set the target, or the target on one platform (linux, macos, windows).
    /// May be repeated.
    #[arg(long, value_name = "[PLATFORM=]PATH", value_parser = parse_target)]
    pub target: Vec<(Option<Platform>, RawPath)>,

    /// Set the ownership policy.
    #[arg(long, value_enum)]
    pub ownership: Option<Ownership>,

    /// Set the Unix permissions, for example 0600.
    #[arg(long, value_name = "MODE", value_parser = parse_permissions)]
    pub permissions: Option<Permissions>,

    /// Allow or forbid taking over an existing file.
    #[arg(long, value_name = "BOOL")]
    pub takeover: Option<bool>,

    /// Restore a property to its default. May be repeated.
    #[arg(long, value_enum, value_name = "PROPERTY")]
    pub reset: Vec<Property>,
}

#[derive(Debug, Args)]
pub(crate) struct ForgetArgs {
    /// Name of the output in the manifest.
    #[arg(value_name = "OUTPUT")]
    pub output: OutputName,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Ownership {
    Full,
    CreateOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub(crate) enum Property {
    Source,
    Target,
    #[value(name = "target.linux")]
    TargetLinux,
    #[value(name = "target.macos")]
    TargetMacos,
    #[value(name = "target.windows")]
    TargetWindows,
    Ownership,
    Permissions,
    Takeover,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Query {
    /// Find the outputs that reference a module or a field.
    #[command(after_long_help = help!("rosamta query refs git", "rosamta query refs git.email"))]
    Refs {
        /// Module name, or MODULE.FIELD for one field.
        #[arg(value_name = "MODULE[.FIELD]", value_parser = parse_ref_query)]
        reference: RefQuery,
    },

    /// Describe an output by name or by target path.
    #[command(after_long_help = help!(
        "rosamta query output gitconfig",
        "rosamta query output ~/.gitconfig",
    ))]
    Output {
        /// Output name, or a target path. Write ./NAME for a file named like an output.
        #[arg(value_name = "NAME_OR_PATH")]
        key: OsString,
    },

    /// Show the resolved value of a field and where it came from.
    #[command(after_long_help = help!("rosamta query value git.email"))]
    Value {
        /// The field to look up.
        #[arg(value_name = "MODULE.FIELD")]
        field: FieldRef,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum Schema {
    /// Describe manifest.toml.
    #[command(after_long_help = help!("rosamta schema manifest"))]
    Manifest,

    /// Describe a module declaration.
    #[command(after_long_help = help!("rosamta schema module"))]
    Module,

    /// Describe a profile declaration.
    #[command(after_long_help = help!("rosamta schema profile"))]
    Profile,

    /// Describe local.toml.
    #[command(after_long_help = help!("rosamta schema local"))]
    Local,

    /// Describe the fields of the built-in modules.
    #[command(after_long_help = help!("rosamta schema builtin", "rosamta schema builtin git"))]
    Builtin {
        /// Describe only this module.
        #[arg(value_name = "MODULE")]
        module: Option<ModuleName>,
    },
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;
    use clap::error::ErrorKind;

    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("rosamta").chain(args.iter().copied()))
    }

    #[test]
    fn command_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn format_is_accepted_before_and_after_the_subcommand() {
        for args in [
            &["--format", "json", "list"][..],
            &["list", "--format", "json"],
        ] {
            assert!(matches!(parse(args), Ok(cli) if cli.format == Format::Json));
        }
    }

    #[test]
    fn overwrite_all_conflicts_with_accept_all() {
        let error = parse(&["apply", "--overwrite-all", "--accept-all"]).err();
        assert_eq!(error.map(|e| e.kind()), Some(ErrorKind::ArgumentConflict));
    }

    #[test]
    fn init_without_repo_rejects_apply_options() {
        for args in [&["init", "--no-apply"][..], &["init", "--strict"]] {
            assert!(parse(args).is_err(), "{args:?}");
        }
        assert!(parse(&["init", "https://example.com/d.git", "--strict"]).is_ok());
        assert!(
            parse(&[
                "init",
                "https://example.com/d.git",
                "--no-apply",
                "--strict"
            ])
            .is_err()
        );
    }

    #[test]
    fn modify_needs_a_property_and_one_source_kind() {
        assert!(parse(&["modify", "gitconfig"]).is_err());
        assert!(parse(&["modify", "gitconfig", "--template", "a", "--copy", "b"]).is_err());
        assert!(parse(&["modify", "gitconfig", "--reset", "target.linux"]).is_ok());
        assert!(parse(&["modify", "gitconfig", "--takeover", "yes"]).is_err());
    }

    #[test]
    fn every_subcommand_has_exit_status_and_examples() {
        fn check(command: &clap::Command) {
            if command.has_subcommands() {
                for sub in command.get_subcommands().filter(|s| s.get_name() != "help") {
                    check(sub);
                }
                return;
            }
            let help = command
                .get_after_long_help()
                .map(ToString::to_string)
                .unwrap_or_default();
            let name = command.get_name();
            assert!(help.contains("Exit status:"), "{name}");
            assert!(help.contains("Examples:"), "{name}");
        }
        check(&Cli::command());
    }
}
