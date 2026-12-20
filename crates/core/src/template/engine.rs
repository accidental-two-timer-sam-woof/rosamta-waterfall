//! The MiniJinja environment, compilation, references, and rendering
//! (SDS §2.3, §4.5).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::ops::Range;

use minijinja::syntax::SyntaxConfig;
use minijinja::value::Value;
use minijinja::{AutoEscape, ErrorKind, UndefinedBehavior};

use super::functions::{FILTERS, FUNCTIONS, HOST_ATTRIBUTES, TESTS};
use super::{
    References, RenderLimits, TemplateMeta, TemplateText, TemplateValues, UnknownReference, hint,
    meta, scan,
};
use crate::config::{FieldValue, ModuleSet};
use crate::diag::{Checked, Diagnostic, Diagnostics, Origin, Reported, SourceLocation, codes};
use crate::name::{FieldName, FieldRef, ModuleName};

pub(super) const GLOBAL_NAMES: &[&str] = &["host", "rgb", "rgb_unit"];

/// The configured MiniJinja environment. Each compiled template gets a
/// copy holding only that template.
pub(super) struct Environment {
    limits: RenderLimits,
    base: minijinja::Environment<'static>,
}

impl Environment {
    pub(super) fn new(limits: RenderLimits) -> Self {
        let mut base = minijinja::Environment::empty();
        base.set_undefined_behavior(UndefinedBehavior::Strict);
        base.set_auto_escape_callback(|_| AutoEscape::None);
        // Building the default delimiters cannot fail.
        base.set_syntax(
            SyntaxConfig::builder()
                .keep_trailing_newline(true)
                .build()
                .unwrap_or_default(),
        );
        base.set_fuel(Some(limits.fuel));
        base.set_recursion_limit(limits.recursion_limit);
        // Every template another one loads goes to the loader, which
        // refuses it. The prefix keeps a template from finding itself in
        // the store.
        base.set_path_join_callback(|name, _parent| Cow::Owned(format!("{INCLUDE_PREFIX}{name}")));
        base.set_loader(|name| {
            let name = name.strip_prefix(INCLUDE_PREFIX).unwrap_or(name);
            Err::<Option<String>, _>(
                minijinja::Error::new(
                    ErrorKind::InvalidOperation,
                    format!(
                        "cannot load template {name:?}: templates cannot include, import, or extend other templates"
                    ),
                )
                .with_source(IncludeRejected),
            )
        });
        super::functions::register(&mut base);
        Self { limits, base }
    }
}

const INCLUDE_PREFIX: &str = "\0";

/// Marks the loader's error so that it maps to `template.include`.
#[derive(Debug)]
struct IncludeRejected;

impl fmt::Display for IncludeRejected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("include is not supported")
    }
}

impl std::error::Error for IncludeRejected {}

/// A compiled template with its metadata and references.
#[derive(Debug)]
pub(super) struct Compiled {
    meta: TemplateMeta,
    references: References,
    /// `None` only for the test builder.
    program: Option<Box<Program>>,
}

#[derive(Debug)]
struct Program {
    env: minijinja::Environment<'static>,
    name: String,
    origin: Origin,
    source: String,
    limits: RenderLimits,
    /// The result of `undeclared_variables(true)` without function names.
    paths: BTreeSet<String>,
    /// Where the template code is, for locating paths.
    code: Vec<Range<usize>>,
}

#[cfg(any(test, feature = "test-support"))]
pub(super) fn compiled_for_tests(meta: TemplateMeta, references: References) -> Compiled {
    Compiled {
        meta,
        references,
        program: None,
    }
}

pub(super) fn compile(
    env: &Environment,
    text: TemplateText,
    diags: &mut Diagnostics,
) -> Checked<Compiled> {
    let TemplateText { origin, text, .. } = text;
    let meta = meta::parse(&text, &origin, diags);
    let scanned = scan::scan(&text);
    let name = origin_name(&origin);
    let mut menv = env.base.clone();
    if let Err(err) = menv.add_template_owned(name.clone(), text.clone()) {
        return Err(report_syntax(&origin, &text, &scanned, &err, diags));
    }
    let meta = meta?;
    let paths: BTreeSet<String> = match menv.get_template(&name) {
        Ok(t) => t
            .undeclared_variables(true)
            .into_iter()
            .filter(|p| !FUNCTIONS.contains(&first_segment(p)))
            .collect(),
        Err(err) => return Err(report_syntax(&origin, &text, &scanned, &err, diags)),
    };
    let references = references_of(&paths);
    Ok(Compiled {
        meta,
        references,
        program: Some(Box::new(Program {
            env: menv,
            name,
            origin,
            source: text,
            limits: env.limits,
            paths,
            code: scanned.code,
        })),
    })
}

fn origin_name(origin: &Origin) -> String {
    match origin {
        Origin::Source(p) => p.to_string(),
        Origin::Home(p) => p.to_string(),
        Origin::Builtin(name) => (*name).to_owned(),
        Origin::Environment(name) | Origin::Argument(name) => name.clone(),
    }
}

fn first_segment(path: &str) -> &str {
    path.split('.').next().unwrap_or(path)
}

/// The module and field of a path; deeper parts are not split further.
fn module_and_field(path: &str) -> (&str, Option<&str>) {
    let mut parts = path.split('.');
    let module = parts.next().unwrap_or(path);
    (module, parts.next())
}

/// §2.3: without global names, the first segment is the module; a second
/// segment makes a field reference, otherwise the whole module.
fn references_of(paths: &BTreeSet<String>) -> References {
    let mut refs = References::default();
    for path in paths {
        let (module, field) = module_and_field(path);
        if GLOBAL_NAMES.contains(&module) {
            continue;
        }
        let Ok(module) = module.parse::<ModuleName>() else {
            continue;
        };
        match field.map(str::parse::<FieldName>) {
            Some(Ok(field)) => {
                refs.fields.insert(FieldRef { module, field });
            }
            _ => {
                refs.whole_modules.insert(module);
            }
        }
    }
    refs
}

pub(super) fn meta(compiled: &Compiled) -> &TemplateMeta {
    &compiled.meta
}

pub(super) fn references(compiled: &Compiled) -> &References {
    &compiled.references
}

pub(super) fn unknown_references(
    compiled: &Compiled,
    modules: &ModuleSet,
) -> Vec<UnknownReference> {
    let mut unknown = BTreeSet::new();
    let mut check = |module: &str, field: Option<&str>| {
        let known = if module == "host" {
            field.is_none_or(|f| HOST_ATTRIBUTES.contains(&f))
        } else {
            module
                .parse::<ModuleName>()
                .ok()
                .and_then(|m| modules.get(&m))
                .is_some_and(|decl| {
                    field.is_none_or(|f| decl.fields.keys().any(|name| name.as_str() == f))
                })
        };
        if !known {
            unknown.insert(match field {
                Some(f) => format!("{module}.{f}"),
                None => module.to_owned(),
            });
        }
    };
    match &compiled.program {
        Some(p) => {
            for path in &p.paths {
                let (module, field) = module_and_field(path);
                check(module, field);
            }
        }
        None => {
            for f in &compiled.references.fields {
                check(f.module.as_str(), Some(f.field.as_str()));
            }
            for m in &compiled.references.whole_modules {
                check(m.as_str(), None);
            }
        }
    }
    unknown
        .into_iter()
        .map(|path| {
            let at = compiled
                .program
                .as_ref()
                .map_or_else(Vec::new, |p| p.locate(&path));
            UnknownReference { path, at }
        })
        .collect()
}

impl Program {
    /// Each place `path` is written in the template code.
    fn locate(&self, path: &str) -> Vec<SourceLocation> {
        let source = self.source.as_str();
        scan::find_path(source, &self.code, path)
            .into_iter()
            .map(|offset| {
                let (line, column) = scan::line_column(source, offset);
                SourceLocation::at(self.origin.clone(), line, column)
            })
            .collect()
    }
}

pub(super) fn render(
    compiled: &Compiled,
    values: &TemplateValues,
    diags: &mut Diagnostics,
) -> Checked<Vec<u8>> {
    let Some(program) = &compiled.program else {
        return Err(diags.error(Diagnostic::new(
            codes::TEMPLATE_RENDER,
            "this template was built for tests and cannot be rendered",
        )));
    };
    let template = match program.env.get_template(&program.name) {
        Ok(t) => t,
        Err(err) => return Err(report_render(program, values, &err, false, diags)),
    };
    let mut out = LimitedWriter::new(program.limits.max_output_bytes);
    match template.render_captured_to(context(values), &mut out) {
        Ok(_) => Ok(out.buf),
        Err(err) => Err(report_render(program, values, &err, out.exceeded, diags)),
    }
}

/// One variable per module, holding its fields, and `host`.
fn context(values: &TemplateValues) -> Value {
    let mut ctx: BTreeMap<String, Value> = values
        .modules
        .iter()
        .map(|(module, fields)| {
            let fields: BTreeMap<String, Value> = fields
                .iter()
                .map(|(name, value)| {
                    (
                        name.as_str().to_owned(),
                        value.as_ref().map_or_else(|| Value::from(()), to_value),
                    )
                })
                .collect();
            (module.as_str().to_owned(), Value::from(fields))
        })
        .collect();
    let host = &values.host;
    let mut host_map = BTreeMap::new();
    host_map.insert("os".to_owned(), Value::from(host.os.as_str()));
    host_map.insert("hostname".to_owned(), Value::from(host.hostname.as_str()));
    host_map.insert(
        "tags".to_owned(),
        host.tags.iter().map(|t| Value::from(t.as_str())).collect(),
    );
    ctx.insert("host".to_owned(), Value::from(host_map));
    Value::from(ctx)
}

fn to_value(value: &FieldValue) -> Value {
    match value {
        FieldValue::String(s) | FieldValue::Enum(s) => Value::from(s.as_str()),
        FieldValue::Integer(n) => Value::from(*n),
        FieldValue::Decimal(n) => Value::from(*n),
        FieldValue::Boolean(b) => Value::from(*b),
        FieldValue::Color([r, g, b]) => Value::from(format!("#{r:02x}{g:02x}{b:02x}")),
        FieldValue::List(items) => items.iter().map(to_value).collect(),
        FieldValue::Map(map) => Value::from(
            map.iter()
                .map(|(k, v)| (k.clone(), to_value(v)))
                .collect::<BTreeMap<String, Value>>(),
        ),
    }
}

/// Collects the output and fails as soon as it would exceed `limit`.
struct LimitedWriter {
    buf: Vec<u8>,
    limit: u64,
    exceeded: bool,
}

impl LimitedWriter {
    fn new(limit: u64) -> Self {
        Self {
            buf: Vec::new(),
            limit,
            exceeded: false,
        }
    }
}

impl io::Write for LimitedWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let total = (self.buf.len() as u64).saturating_add(data.len() as u64);
        if total > self.limit {
            self.exceeded = true;
            return Err(io::Error::other("the output limit is reached"));
        }
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The location of a MiniJinja error in the template. Columns need
/// MiniJinja's `debug` feature, so only the line is known.
fn error_location(origin: &Origin, err: &minijinja::Error) -> SourceLocation {
    SourceLocation {
        origin: origin.clone(),
        line: err.line().map(scan::to_u32),
        column: None,
    }
}

fn error_message(err: &minijinja::Error) -> String {
    match err.detail() {
        Some(detail) => format!("{}: {detail}", err.kind()),
        None => err.kind().to_string(),
    }
}

fn report_syntax(
    origin: &Origin,
    source: &str,
    scanned: &scan::Scan,
    err: &minijinja::Error,
    diags: &mut Diagnostics,
) -> Reported {
    let mut at = error_location(origin, err);
    // MiniJinja reports a string that never ends at the end of the file
    // (§2.3); point at its opening quote instead.
    if let Some(quote) = scanned.unterminated_string
        && err.kind() == ErrorKind::SyntaxError
        && err.line().is_some_and(|l| l >= scan::last_line(source))
    {
        let (line, column) = scan::line_column(source, quote);
        at = SourceLocation::at(origin.clone(), line, column);
        let d = Diagnostic::new(
            codes::TEMPLATE_SYNTAX,
            "syntax error: a string is never closed",
        )
        .with_primary(at)
        .with_hint("close the string with the same quote it starts with");
        return diags.error(d);
    }
    if err.kind() == ErrorKind::SyntaxError
        && err.detail().is_some_and(|d| d.contains("end of input"))
        && let Some((block, tag)) = unclosed_block(source, &scanned.code)
    {
        let (line, column) = scan::line_column(source, tag);
        let d = Diagnostic::new(
            codes::TEMPLATE_SYNTAX,
            format!("syntax error: this {{% {block} %}} is never closed"),
        )
        .with_primary(SourceLocation::at(origin.clone(), line, column))
        .with_hint(format!(
            "add the {{% end{block} %}} that closes this {{% {block} %}}"
        ));
        return diags.error(d);
    }
    let d = Diagnostic::new(codes::TEMPLATE_SYNTAX, error_message(err))
        .with_primary(at)
        .with_hint(syntax_hint(err.detail().unwrap_or_default()));
    diags.error(d)
}

/// Blocks that need an end tag.
const BLOCKS: &[&str] = &[
    "if", "for", "macro", "set", "filter", "call", "with", "block", "raw",
];

/// Fixed hints by the kind of syntax error.
fn syntax_hint(detail: &str) -> String {
    if detail.contains("end of comment") {
        return "close the comment with #}".to_owned();
    }
    if detail.contains("end of input") {
        return "close every {{ with }}, every {% with %}, and every block with its end tag"
            .to_owned();
    }
    if detail.contains("unknown statement") {
        return "the statements are if, for, set, macro, call, filter, with, and raw".to_owned();
    }
    "check the template syntax on this line".to_owned()
}

/// The innermost block that is never closed, and where its `{%` is.
/// MiniJinja reports such a block at the line of the last token and does
/// not name it.
fn unclosed_block(source: &str, code: &[Range<usize>]) -> Option<(&'static str, usize)> {
    let mut open = Vec::new();
    for range in code {
        let Some(start) = range.start.checked_sub(2) else {
            continue;
        };
        if source.get(start..range.start) != Some("{%") {
            continue;
        }
        let tag = &source[range.clone()];
        let word = tag
            .trim_start_matches(['-', '+'])
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .find(|w| !w.is_empty())
            .unwrap_or_default();
        if let Some(block) = BLOCKS.iter().find(|b| **b == word) {
            // `{% set x = 1 %}` has no end tag; only `{% set x %}` does.
            if *block != "set" || !tag.contains('=') {
                open.push((*block, start));
            }
        } else if let Some(block) = word.strip_prefix("end")
            && let Some(pos) = open.iter().rposition(|(b, _)| *b == block)
        {
            open.truncate(pos);
        }
    }
    open.pop()
}

fn report_render(
    program: &Program,
    values: &TemplateValues,
    err: &minijinja::Error,
    exceeded: bool,
    diags: &mut Diagnostics,
) -> Reported {
    let at = error_location(&program.origin, err);
    let limits = program.limits;
    let d = if exceeded {
        // MiniJinja replaces the error of a failed write, so the line is
        // not known.
        Diagnostic::new(
            codes::TEMPLATE_OUTPUT_TOO_LARGE,
            format!(
                "the rendered output is larger than {} bytes",
                limits.max_output_bytes
            ),
        )
        .with_primary(SourceLocation::new(program.origin.clone()))
        .with_hint("check for a loop that writes more than intended")
    } else if err.kind() == ErrorKind::OutOfFuel {
        Diagnostic::new(
            codes::TEMPLATE_FUEL_EXHAUSTED,
            format!(
                "rendering stopped after {} instructions; a loop probably does not end",
                limits.fuel
            ),
        )
        .with_primary(at)
        .with_hint("check the loop or recursive macro at this line")
    } else if is_include(err) {
        Diagnostic::new(codes::TEMPLATE_INCLUDE, error_message(err))
            .with_primary(at)
            .with_hint(
                "include, import, from, and extends are not supported; write the shared content in this template, using {% macro %} to repeat it",
            )
    } else {
        let (message, hint) = render_message(program, values, err, &at);
        Diagnostic::new(codes::TEMPLATE_RENDER, message)
            .with_primary(at)
            .with_hint(hint)
    };
    diags.error(d)
}

fn is_include(err: &minijinja::Error) -> bool {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(e) = source {
        if e.is::<IncludeRejected>() {
            return true;
        }
        source = e.source();
    }
    false
}

fn render_message(
    program: &Program,
    values: &TemplateValues,
    err: &minijinja::Error,
    at: &SourceLocation,
) -> (String, String) {
    let message = error_message(err);
    let detail = err.detail().unwrap_or_default();
    let unknown_name = |prefix: &str| {
        detail
            .strip_prefix(prefix)
            .and_then(|d| d.strip_suffix(" is unknown"))
            .unwrap_or_default()
            .to_owned()
    };
    let listed = |name: &str, names: &[&str], what: &str| {
        hint::similar(name, names.iter().copied(), what).unwrap_or_default()
    };
    match err.kind() {
        ErrorKind::UndefinedError => match undefined_on_line(program, values, at.line) {
            Some(path) => {
                let hint = undefined_hint(values, &path);
                (format!("{message}: `{path}` is not declared"), hint)
            }
            None => (
                message,
                "check the spelling of the names on this line".to_owned(),
            ),
        },
        ErrorKind::UnknownFilter => {
            let name = unknown_name("filter ");
            (message, listed(&name, FILTERS, "the filters are"))
        }
        ErrorKind::UnknownTest => {
            let name = unknown_name("test ");
            (message, listed(&name, TESTS, "the tests are"))
        }
        ErrorKind::UnknownFunction => {
            let name = unknown_name("");
            (message, listed(&name, FUNCTIONS, "the functions are"))
        }
        ErrorKind::UnknownMethod => (
            message,
            format!(
                "methods are not available; use a filter: {}",
                FILTERS.join(", ")
            ),
        ),
        _ if detail.contains("recursion limit") => (
            message,
            "a macro probably calls itself without end".to_owned(),
        ),
        _ => (
            message,
            "check the values and filters used on this line".to_owned(),
        ),
    }
}

/// A referenced path that `values` does not have and that is written on
/// `line`.
fn undefined_on_line(
    program: &Program,
    values: &TemplateValues,
    line: Option<u32>,
) -> Option<String> {
    let line = line?;
    program
        .paths
        .iter()
        .map(|p| {
            let (module, field) = module_and_field(p);
            match field {
                Some(f) => format!("{module}.{f}"),
                None => module.to_owned(),
            }
        })
        .filter(|p| !is_defined(values, p))
        .find(|p| program.locate(p).iter().any(|at| at.line == Some(line)))
}

fn is_defined(values: &TemplateValues, path: &str) -> bool {
    let (module, field) = module_and_field(path);
    if module == "host" {
        return field.is_none_or(|f| HOST_ATTRIBUTES.contains(&f));
    }
    values
        .modules
        .iter()
        .find(|(m, _)| m.as_str() == module)
        .is_some_and(|(_, fields)| field.is_none_or(|f| fields.keys().any(|k| k.as_str() == f)))
}

fn undefined_hint(values: &TemplateValues, path: &str) -> String {
    let (module, field) = module_and_field(path);
    let fallback = || "check the spelling of the names on this line".to_owned();
    if module == "host" {
        let field = field.unwrap_or_default();
        return hint::similar(field, HOST_ATTRIBUTES.iter().copied(), "host has")
            .unwrap_or_else(fallback);
    }
    match values.modules.iter().find(|(m, _)| m.as_str() == module) {
        Some((m, fields)) => hint::similar(
            field.unwrap_or_default(),
            fields.keys().map(FieldName::as_str),
            &format!("the fields of {m} are"),
        )
        .unwrap_or_else(|| format!("module {m} has no fields")),
        None => hint::similar(
            module,
            values
                .modules
                .keys()
                .map(ModuleName::as_str)
                .chain(GLOBAL_NAMES.iter().copied()),
            "the modules are",
        )
        .unwrap_or_else(fallback),
    }
}

#[cfg(test)]
mod tests;
