//! The executable's flow, one function per subcommand (SDS §9.3).
//!
//! clap prints `--help` and `--version` before [`run`] is called. Every
//! platform-specific piece is built in [`Env::collect`].

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::SystemTime;

use clap::CommandFactory;
use clap::error::ErrorKind;
use rosamta_core::apply::{ApplyOutcome, ApplyRequest, ApplyService};
use rosamta_core::config::schema::FileKind;
use rosamta_core::config::{ConfigLoader, ModuleDecl, builtin};
use rosamta_core::diag::{
    Checked, Diagnostic, Diagnostics, Origin, SourceLocation, Subject, codes,
};
use rosamta_core::host::HostContext;
use rosamta_core::init::{InitializationRequest, InitializationResult, InitializationService};
use rosamta_core::journal::TempJournal;
use rosamta_core::layout::Layout;
use rosamta_core::manage::{AddRequest, ManifestService, OperationResult};
use rosamta_core::path::HomePath;
use rosamta_core::ports::{NoSync, WriteLock};
use rosamta_core::query::QueryService;
use rosamta_core::resolve::ValueResolver;
use rosamta_core::state::StateStore;
use rosamta_core::template::{RenderLimits, SourceLoader, TemplateEngine};
use rosamta_platform::{DefaultFs, HomeInvalid, HostError, SystemGit};

use crate::args;
use crate::cli::{AddArgs, ChoicesArgs, Cli, Command, InitArgs, Query, Schema};
use crate::output::{self, ApplyView, Emitter, Paths, Payload, report_diagnostics};

pub(crate) fn run(cli: Cli) -> ExitCode {
    let emitter = Emitter {
        format: cli.format,
        command: command_name(&cli.command),
    };
    // §9.3 step 1: `schema` reads no file and collects no host information,
    // and argument errors are found before anything else.
    let command = cli.command;
    let patch = match &command {
        Command::Schema(kind) => return schema(&emitter, kind),
        Command::Modify(args) => match args::modify_patch(args) {
            Ok(patch) => Some(patch),
            Err(message) => return argument_error("modify", &message),
        },
        _ => None,
    };

    let mut diags = Diagnostics::new();
    let Some(env) = Env::collect(&mut diags) else {
        return emitter.finish(None, &diags, &Paths::new(PathBuf::new(), None), 1);
    };
    match command {
        Command::Init(args) => init(&env, &emitter, args, diags),
        Command::Diff(choices) => preview(&env, &emitter, &choices, true, diags),
        Command::Status(choices) => preview(&env, &emitter, &choices, false, diags),
        Command::Apply(choices) => apply(&env, &emitter, &choices, diags),
        Command::Query(query) => self::query(&env, &emitter, query, diags),
        Command::Add(args) => add(&env, &emitter, args, diags),
        Command::Modify(args) => {
            let patch = patch.unwrap_or_default();
            manage(&env, &emitter, diags, |service, lock, diags| {
                service.update(lock, &args.output, patch, diags)
            })
        }
        Command::Forget(args) => manage(&env, &emitter, diags, |service, lock, diags| {
            service.forget(lock, &args.output, diags)
        }),
        Command::List => list(&env, &emitter, diags),
        Command::Schema(_) => unreachable!("handled in step 1"),
    }
}

/// The `command` of the JSON document.
fn command_name(command: &Command) -> &'static str {
    match command {
        Command::Init(_) => "init",
        Command::Diff(_) => "diff",
        Command::Status(_) => "status",
        Command::Apply(_) => "apply",
        Command::Query(Query::Refs { .. }) => "query refs",
        Command::Query(Query::Output { .. }) => "query output",
        Command::Query(Query::Value { .. }) => "query value",
        Command::Add(_) => "add",
        Command::Modify(_) => "modify",
        Command::Forget(_) => "forget",
        Command::List => "list",
        Command::Schema(_) => "schema",
    }
}

/// An argument error found after parsing: text on standard error, exit
/// code 1, like the errors clap reports (§9.2).
fn argument_error(subcommand: &str, message: &str) -> ExitCode {
    let mut command = Cli::command();
    command.build();
    let error = match command.find_subcommand_mut(subcommand) {
        Some(sub) => sub.error(ErrorKind::ArgumentConflict, message),
        None => command.error(ErrorKind::ArgumentConflict, message),
    };
    let _ = error.print();
    ExitCode::from(1)
}

/// The host, the filesystem adapter, and what the run reads from the
/// process once (§9.3 step 2).
struct Env {
    host: HostContext,
    fs: DefaultFs,
    /// For relative path arguments; `None` when it cannot be read.
    cwd: Option<PathBuf>,
    /// `started_at` of apply requests; core never reads the clock (§8.1).
    now: SystemTime,
}

impl Env {
    /// Everything platform-specific: the umask (read before any other
    /// thread exists), the host snapshot, and the filesystem adapter opened
    /// at home. A home that cannot be used is `host.home-invalid` (§6.1).
    fn collect(diags: &mut Diagnostics) -> Option<Self> {
        let umask = rosamta_platform::read_umask();
        let host = match rosamta_platform::collect_host_context() {
            Ok(host) => host,
            Err(HostError::Home(invalid)) => {
                home_invalid(&invalid, diags);
                return None;
            }
            Err(HostError::Hostname(error)) => {
                // There is no diagnostic code for this; it is an error of
                // the environment, reported like an internal error.
                let _ = std::io::Write::write_all(
                    &mut std::io::stderr(),
                    format!("error: cannot read the hostname: {error}\n").as_bytes(),
                );
                return None;
            }
        };
        let fs = match rosamta_platform::default_fs(&host.home, umask) {
            Ok(fs) => fs,
            Err(invalid) => {
                home_invalid(&invalid, diags);
                return None;
            }
        };
        Some(Self {
            host,
            fs,
            cwd: std::env::current_dir().ok(),
            now: SystemTime::now(),
        })
    }

    /// §9.3 step 3 for commands that write: the state directory, the lock,
    /// and stale batch cleanup. Returns the lock and the state directory.
    fn lock(&self, diags: &mut Diagnostics) -> Checked<(WriteLock, HomePath)> {
        let state = Layout::state_dir(&self.host, diags)?;
        let lock = WriteLock::acquire(&self.fs, &state, diags)?;
        match lock.bind(&self.fs) {
            Ok(bound) => TempJournal::clean_stale(&bound, &self.host, diags),
            Err(error) => {
                return Err(diags.error(Diagnostic::new(
                    codes::LOCK_FAILED,
                    format!("cannot use the write lock: {error}"),
                )));
            }
        }
        Ok((lock, state))
    }

    /// §9.3 step 3 for commands that do not write: only reports stale
    /// batch directories.
    fn report_stale(&self, diags: &mut Diagnostics) {
        TempJournal::report_stale(&self.fs, &self.fs, &self.host, diags);
    }

    /// The paths for the output. When `source` is unknown and a diagnostic
    /// points into the source directory, the layout is read again only to
    /// show those paths; its diagnostics are dropped, since the command
    /// already reported them.
    fn paths(&self, source: Option<HomePath>, diags: &Diagnostics) -> Paths {
        let mut paths = Paths::new(self.host.home.clone(), source);
        if !paths.has_source() && mentions_source(diags) {
            let mut ignored = Diagnostics::new();
            if let Ok((_, layout)) =
                ConfigLoader::new(&self.fs, &self.host).load_layout(&mut ignored)
            {
                paths.set_source(layout.source().clone());
            }
        }
        paths
    }

    fn absolute(&self, arg: &OsString) -> Result<PathBuf, &'static str> {
        args::absolute_path(arg, &self.host.home, self.cwd.as_deref())
    }
}

fn home_invalid(invalid: &HomeInvalid, diags: &mut Diagnostics) {
    diags.error(
        Diagnostic::new(codes::HOST_HOME_INVALID, invalid.to_string()).with_hint(
            "point HOME (USERPROFILE on Windows) at a directory you own that other accounts cannot write to",
        ),
    );
}

fn mentions_source(diags: &Diagnostics) -> bool {
    diags.iter().any(|d| {
        d.primary
            .iter()
            .chain(d.related.iter().map(|(at, _)| at))
            .any(|at| matches!(at.origin, Origin::Source(_)))
    })
}

fn preview(
    env: &Env,
    emitter: &Emitter,
    choices: &ChoicesArgs,
    diff: bool,
    mut diags: Diagnostics,
) -> ExitCode {
    env.report_stale(&mut diags);
    let plan =
        args::choices(choices, &env.host, env.cwd.as_deref(), &mut diags).and_then(|choices| {
            let req = ApplyRequest {
                choices,
                diff,
                started_at: env.now,
            };
            ApplyService::new(&env.fs, &env.host, &NoSync).preview(&req, &mut diags)
        });
    let payload = plan.as_ref().ok().map(|plan| Payload::Plan {
        plan,
        strict: choices.strict,
        diff,
    });
    // Drift conflicts and a blocked strict mode still exit 0 (§9.7).
    let code = output::exit_code(&diags);
    emitter.finish(payload, &diags, &env.paths(None, &diags), code)
}

fn apply(env: &Env, emitter: &Emitter, choices: &ChoicesArgs, mut diags: Diagnostics) -> ExitCode {
    let Ok((lock, _)) = env.lock(&mut diags) else {
        return emitter.finish(None, &diags, &env.paths(None, &diags), 1);
    };
    let report =
        args::choices(choices, &env.host, env.cwd.as_deref(), &mut diags).and_then(|choices| {
            let req = ApplyRequest {
                choices,
                diff: false,
                started_at: env.now,
            };
            ApplyService::new(&env.fs, &env.host, &NoSync).apply(&lock, &req, &mut diags)
        });
    if let Ok(report) = &report {
        report_diagnostics(report, &mut diags);
    }
    let view = match &report {
        Ok(report) => ApplyView::report(report),
        Err(_) => ApplyView::Rejected(ApplyOutcome::rejected(&diags)),
    };
    let code = view.outcome().exit_code();
    emitter.finish(
        Some(Payload::Apply(view)),
        &diags,
        &env.paths(None, &diags),
        code,
    )
}

fn init(env: &Env, emitter: &Emitter, args: InitArgs, mut diags: Diagnostics) -> ExitCode {
    let fail = |diags: &Diagnostics| emitter.finish(None, diags, &env.paths(None, diags), 1);
    let Ok((lock, state)) = env.lock(&mut diags) else {
        return fail(&diags);
    };
    let Ok(source) = init_source(env, args.source.as_ref(), &mut diags) else {
        return fail(&diags);
    };
    let Ok(apply_req) = init_apply_request(env, &args, &mut diags) else {
        return fail(&diags);
    };

    let hooks = state.join("git-hooks").unwrap_or(state);
    if args.repo.is_some() && empty_hooks_dir(env, &lock, &hooks, &mut diags).is_err() {
        return fail(&diags);
    }
    let git_source = source.clone().or_else(|| default_source(env));
    let git = SystemGit::new(
        &env.host,
        env.paths(None, &diags).absolute_path(&hooks),
        git_source.as_deref(),
    );

    let req = InitializationRequest {
        repo: args.repo,
        source,
        tags: args.tag,
        values: args.set,
        apply: apply_req,
    };
    let apply_service = ApplyService::new(&env.fs, &env.host, &NoSync);
    let service = InitializationService::new(&env.fs, &env.host, &NoSync, &git, &apply_service);
    let result = service.initialize(&lock, &req, &mut diags);
    let Ok(result) = &result else {
        return fail(&diags);
    };
    finish_init(env, emitter, result, req.apply.is_some(), diags)
}

fn init_source(
    env: &Env,
    source: Option<&OsString>,
    diags: &mut Diagnostics,
) -> Checked<Option<PathBuf>> {
    source
        .map(|arg| {
            env.absolute(arg).map_err(|reason| {
                diags.error(
                    Diagnostic::new(
                        codes::INIT_LAYOUT,
                        format!(
                            "cannot resolve --source {}: {reason}",
                            arg.to_string_lossy()
                        ),
                    )
                    .with_primary(SourceLocation::new(args::argument_origin("--source", arg))),
                )
            })
        })
        .transpose()
}

fn init_apply_request(
    env: &Env,
    args: &InitArgs,
    diags: &mut Diagnostics,
) -> Checked<Option<ApplyRequest>> {
    // Without a repository nothing is applied, and clap rejects the
    // handling options then (§9.2).
    if args.repo.is_none() || args.no_apply {
        return Ok(None);
    }
    let choices = args::choices(&args.choices, &env.host, env.cwd.as_deref(), diags)?;
    Ok(Some(ApplyRequest {
        choices,
        diff: false,
        started_at: env.now,
    }))
}

fn finish_init(
    env: &Env,
    emitter: &Emitter,
    result: &InitializationResult,
    apply_requested: bool,
    mut diags: Diagnostics,
) -> ExitCode {
    if let Some(report) = &result.apply {
        report_diagnostics(report, &mut diags);
    }
    let view = match &result.apply {
        Some(report) => Some(ApplyView::report(report)),
        // The first apply returned `Err`; its errors are in `diags`.
        None if apply_requested => Some(ApplyView::Rejected(ApplyOutcome::rejected(&diags))),
        None => None,
    };
    let code = match view {
        Some(view) => view.outcome().exit_code(),
        None => output::exit_code(&diags),
    };
    let paths = env.paths(Some(result.source.clone()), &diags);
    emitter.finish(
        Some(Payload::Init {
            result,
            apply: view,
        }),
        &diags,
        &paths,
        code,
    )
}

/// Creates `<state>/git-hooks`, the empty private directory git uses as
/// `core.hooksPath` (§4.16).
fn empty_hooks_dir(
    env: &Env,
    lock: &WriteLock,
    at: &HomePath,
    diags: &mut Diagnostics,
) -> Checked<()> {
    let created = lock
        .bind(&env.fs)
        .and_then(|bound| bound.ensure_private_dir(at));
    created.map_err(|error| {
        diags.error(
            Diagnostic::new(
                codes::INIT_WRITE_FAILED,
                format!("cannot create the empty hooks directory {at}: {error}"),
            )
            .with_subject(Subject::Path(at.clone())),
        )
    })
}

/// The source directory from the local settings or the default, only to
/// keep git from running a `git` found inside it.
fn default_source(env: &Env) -> Option<PathBuf> {
    let mut ignored = Diagnostics::new();
    let (_, layout) = ConfigLoader::new(&env.fs, &env.host)
        .load_layout(&mut ignored)
        .ok()?;
    Some(Paths::new(env.host.home.clone(), None).absolute_path(layout.source()))
}

fn add(env: &Env, emitter: &Emitter, args: AddArgs, mut diags: Diagnostics) -> ExitCode {
    let target = match env.absolute(&args.file) {
        Ok(target) => target,
        Err(reason) => {
            diags.error(
                Diagnostic::new(
                    codes::MANAGE_NOT_IN_HOME,
                    format!("cannot resolve {}: {reason}", args.file.to_string_lossy()),
                )
                .with_primary(SourceLocation::new(args::argument_origin(
                    "add", &args.file,
                ))),
            );
            return emitter.finish(None, &diags, &env.paths(None, &diags), 1);
        }
    };
    let req = AddRequest {
        target,
        name: args.name,
    };
    manage(env, emitter, diags, |service, lock, diags| {
        service.add(lock, req, diags)
    })
}

/// `add`, `modify`, and `forget`: only the layout is loaded, since errors
/// in other configuration files do not affect them (§4.8).
fn manage(
    env: &Env,
    emitter: &Emitter,
    mut diags: Diagnostics,
    op: impl FnOnce(&ManifestService<'_>, &WriteLock, &mut Diagnostics) -> Checked<OperationResult>,
) -> ExitCode {
    let fail =
        |diags: &Diagnostics, source| emitter.finish(None, diags, &env.paths(source, diags), 1);
    let Ok((lock, _)) = env.lock(&mut diags) else {
        return fail(&diags, None);
    };
    let Ok((_, layout)) = ConfigLoader::new(&env.fs, &env.host).load_layout(&mut diags) else {
        return fail(&diags, None);
    };
    let state = StateStore::new(&env.fs, &layout, &NoSync);
    let service = ManifestService::new(&env.fs, &env.host, &layout, &state, &NoSync);
    let result = op(&service, &lock, &mut diags);
    let code = output::exit_code(&diags);
    let paths = env.paths(Some(layout.source().clone()), &diags);
    emitter.finish(
        result.as_ref().ok().map(Payload::Operation),
        &diags,
        &paths,
        code,
    )
}

/// Builds a `QueryService` and runs `f` with it (§9.3 step 4). Stops after
/// loading when the configuration is incomplete, since a query on it could
/// look like a complete answer (§4.9). Returns the source directory when
/// the layout was read.
fn with_query<R>(
    env: &Env,
    diags: &mut Diagnostics,
    f: impl FnOnce(&QueryService<'_>, &mut Diagnostics) -> R,
) -> (Option<R>, Option<HomePath>) {
    env.report_stale(diags);
    let loader = ConfigLoader::new(&env.fs, &env.host);
    let Ok((local, layout)) = loader.load_layout(diags) else {
        return (None, None);
    };
    let source = Some(layout.source().clone());
    let config = loader.load(&layout, diags);
    if !config.is_complete() {
        return (None, source);
    }
    let values = ValueResolver::resolve(&config, &env.host, &local, diags);
    let engine = TemplateEngine::new(RenderLimits::default());
    let sources = SourceLoader::new(&env.fs, &layout, &engine);
    let service = QueryService::new(
        &env.fs, &env.host, &layout, &config, &local, &values, &sources,
    );
    (Some(f(&service, diags)), source)
}

fn list(env: &Env, emitter: &Emitter, mut diags: Diagnostics) -> ExitCode {
    let (listings, source) = with_query(env, &mut diags, |s, d| s.list_outputs(d));
    let code = output::exit_code(&diags);
    emitter.finish(
        listings.as_deref().map(Payload::List),
        &diags,
        &env.paths(source, &diags),
        code,
    )
}

fn query(env: &Env, emitter: &Emitter, query: Query, mut diags: Diagnostics) -> ExitCode {
    let finish = |payload, diags: &Diagnostics, source| {
        let code = output::exit_code(diags);
        emitter.finish(payload, diags, &env.paths(source, diags), code)
    };
    match query {
        Query::Refs { reference } => {
            let (found, source) = with_query(env, &mut diags, |s, d| s.find_outputs(&reference, d));
            let found = found.and_then(Result::ok);
            finish(found.as_ref().map(Payload::Refs), &diags, source)
        }
        Query::Output { key } => {
            let Ok(key) = args::output_key(&key, &env.host, env.cwd.as_deref(), &mut diags) else {
                return finish(None, &diags, None);
            };
            let (found, source) = with_query(env, &mut diags, |s, d| s.describe_output(&key, d));
            let found = found.and_then(Result::ok);
            finish(found.as_deref().map(Payload::Outputs), &diags, source)
        }
        Query::Value { field } => {
            let (found, source) = with_query(env, &mut diags, |s, d| s.describe_value(&field, d));
            let found = found.and_then(Result::ok);
            finish(found.as_ref().map(Payload::Value), &diags, source)
        }
    }
}

/// `schema`: compiled-in data only, no files and no host (§9.9).
fn schema(emitter: &Emitter, kind: &Schema) -> ExitCode {
    let paths = Paths::new(PathBuf::new(), None);
    let mut diags = Diagnostics::new();
    let file = |kind| emitter.finish(Some(Payload::Schema(kind)), &Diagnostics::new(), &paths, 0);
    match kind {
        Schema::Manifest => file(FileKind::Manifest),
        Schema::Module => file(FileKind::Module),
        Schema::Profile => file(FileKind::Profile),
        Schema::Local => file(FileKind::Local),
        Schema::Builtin { module } => {
            let modules = builtin_modules(module.as_ref(), &mut diags);
            let code = output::exit_code(&diags);
            emitter.finish(modules.map(Payload::Builtin), &diags, &paths, code)
        }
    }
}

/// Every built-in module, or the one asked for; an unknown name is
/// `query.unknown-module` with the built-in names.
fn builtin_modules(
    module: Option<&rosamta_core::name::ModuleName>,
    diags: &mut Diagnostics,
) -> Option<Vec<&'static ModuleDecl>> {
    let set = builtin::modules();
    let Some(name) = module else {
        return Some(set.iter().collect());
    };
    if let Some(decl) = set.get(name) {
        return Some(vec![decl]);
    }
    let known: Vec<String> = set.iter().map(|m| m.name.to_string()).collect();
    diags.error(
        Diagnostic::new(
            codes::QUERY_UNKNOWN_MODULE,
            format!("no built-in module named {name}"),
        )
        .with_subject(Subject::Module(name.clone()))
        .with_hint(format!("built-in modules: {}", known.join(", "))),
    );
    None
}
