//! The executable's flow, one function per subcommand (SDS §9.3).
//!
//! clap prints `--help` and `--version` before [`run`] is called.

use std::process::ExitCode;

use crate::cli::{
    AddArgs, ChoicesArgs, Cli, Command, ForgetArgs, Format, InitArgs, ModifyArgs, Query, Schema,
};

pub(crate) fn run(cli: Cli) -> ExitCode {
    let format = cli.format;
    match cli.command {
        Command::Init(args) => init(format, args),
        Command::Diff(choices) => preview(format, choices, true),
        Command::Status(choices) => preview(format, choices, false),
        Command::Apply(choices) => apply(format, choices),
        Command::Query(query) => self::query(format, query),
        Command::Add(args) => add(format, args),
        Command::Modify(args) => modify(format, args),
        Command::Forget(args) => forget(format, args),
        Command::List => list(format),
        Command::Schema(kind) => schema(format, kind),
    }
}

fn init(format: Format, args: InitArgs) -> ExitCode {
    let _ = (format, args);
    todo!("§9.3 init: InitializationService::initialize")
}

fn preview(format: Format, choices: ChoicesArgs, diff: bool) -> ExitCode {
    let _ = (format, choices, diff);
    todo!("§9.3 diff/status: ApplyService::preview")
}

fn apply(format: Format, choices: ChoicesArgs) -> ExitCode {
    let _ = (format, choices);
    todo!("§9.3 apply: ApplyService::apply")
}

fn query(format: Format, query: Query) -> ExitCode {
    let _ = (format, query);
    todo!("§9.3 query: QueryService")
}

fn add(format: Format, args: AddArgs) -> ExitCode {
    let _ = (format, args);
    todo!("§9.3 add: ManifestService::add")
}

fn modify(format: Format, args: ModifyArgs) -> ExitCode {
    let _ = (format, args);
    todo!("§9.3 modify: ManifestService::update")
}

fn forget(format: Format, args: ForgetArgs) -> ExitCode {
    let _ = (format, args);
    todo!("§9.3 forget: ManifestService::forget")
}

fn list(format: Format) -> ExitCode {
    let _ = format;
    todo!("§9.3 list: QueryService::list_outputs")
}

fn schema(format: Format, kind: Schema) -> ExitCode {
    let _ = (format, kind);
    todo!("§9.9 schema: config::schema and config::builtin")
}
