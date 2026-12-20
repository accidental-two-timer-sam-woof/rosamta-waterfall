//! Text results and diagnostics (SDS §9.4, §9.5).
//!
//! Text is for people and may change within a major version; programs use
//! `--format json`. One item per line with space-aligned columns, or one
//! block per result: the subject on the first line, then one property per
//! line. Paths in home are written `~/a/b`, as in the manifest.

use std::fmt::Write as _;

use rosamta_core::config::schema::{self, FileKind};
use rosamta_core::config::{
    FieldType, FieldValue, KeyFormat, ModuleDecl, RawValue, SourceSpec, TemplateRef,
};
use rosamta_core::diag::{Diagnostic, Origin, Severity, SourceLocation};
use rosamta_core::exec::ItemStatus;
use rosamta_core::init::InitializationResult;
use rosamta_core::plan::{ApplyPlan, Disposition};
use rosamta_core::ports::FileChange;
use rosamta_core::query::{
    FindResult, OutputDescription, OutputListing, OutputSummary, ResolvedValueDescription,
    TargetDisplay,
};
use rosamta_core::resolve::ValueSource;

use super::diff::FileDiff;
use super::{ApplyView, Paths, Payload};
use crate::term::Palette;

pub(crate) fn render(payload: &Payload<'_>, paths: &Paths, palette: Palette) -> String {
    match payload {
        Payload::Plan { plan, diff, .. } => plan_text(plan, *diff, palette),
        Payload::Apply(view) => apply_text(*view),
        Payload::List(listings) => blocks(listings.iter().map(|l| listing(l, paths))),
        Payload::Refs(found) => refs(found),
        Payload::Outputs(descriptions) => {
            blocks(descriptions.iter().map(|d| description(d, paths)))
        }
        Payload::Value(v) => value(v, paths),
        Payload::Operation(op) => {
            let head = if op.unchanged {
                format!("{}  unchanged", op.output)
            } else {
                op.output.to_string()
            };
            block(&head, &changes(&op.changes))
        }
        Payload::Init { result, apply } => init(result, *apply),
        Payload::Schema(kind) => schema_text(*kind),
        Payload::Builtin(modules) => builtin(modules),
    }
}

/// `error[code]: message`, then `-->` for the primary location, a `note`
/// for each related location, and the `hint`.
pub(crate) fn diagnostic(d: &Diagnostic, paths: &Paths, palette: Palette) -> String {
    let severity = match d.severity {
        Severity::Error => palette.error("error"),
        Severity::Warning => palette.warning("warning"),
    };
    let mut out = format!("{severity}[{}]: {}\n", d.code, d.message);
    if let Some(at) = &d.primary {
        let _ = writeln!(out, "  --> {}", location(at, paths));
    }
    for (at, note) in &d.related {
        let _ = writeln!(out, "   = note: {}: {note}", location(at, paths));
    }
    if let Some(hint) = &d.hint {
        let _ = writeln!(out, "   = hint: {hint}");
    }
    out
}

/// A location as `~/path:line:column`, `builtin:ghostty`,
/// `environment XDG_STATE_HOME`, or `argument --overwrite '~/x'`.
pub(crate) fn location(at: &SourceLocation, paths: &Paths) -> String {
    let mut out = match &at.origin {
        Origin::Source(rel) => paths.source_display(rel),
        Origin::Home(p) => p.to_string(),
        Origin::Builtin(name) => (*name).to_owned(),
        Origin::Environment(name) => format!("environment {name}"),
        Origin::Argument(arg) => format!("argument {arg}"),
    };
    if let Some(line) = at.line {
        let _ = write!(out, ":{line}");
        if let Some(column) = at.column {
            let _ = write!(out, ":{column}");
        }
    }
    out
}

/// Aligns columns with two spaces; the last column is not padded.
fn table(rows: &[Vec<String>]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|c| {
            rows.iter()
                .filter_map(|r| r.get(c))
                .map(|cell| cell.chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let mut out = String::new();
    for row in rows {
        let mut line = String::new();
        for (c, cell) in row.iter().enumerate() {
            if c > 0 {
                line.push_str("  ");
            }
            line.push_str(cell);
            if c + 1 < row.len() {
                let pad = widths[c] - cell.chars().count();
                line.extend(std::iter::repeat_n(' ', pad));
            }
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

/// The subject, then one indented, aligned property per line.
fn block(head: &str, props: &[(&str, String)]) -> String {
    let mut out = format!("{head}\n");
    let width = props.iter().map(|(k, _)| k.len()).max().unwrap_or(0);
    for (key, value) in props {
        let _ = writeln!(out, "  {key:width$}  {value}");
    }
    out
}

/// Blocks separated by blank lines.
fn blocks(items: impl Iterator<Item = String>) -> String {
    items.collect::<Vec<_>>().join("\n")
}

fn yes_no(b: bool) -> String {
    (if b { "yes" } else { "no" }).to_owned()
}

fn plan_text(plan: &ApplyPlan, with_diff: bool, palette: Palette) -> String {
    let mut out = String::new();
    if plan.strict_blocked() {
        let n = plan.drift_conflicts().count();
        let noun = if n == 1 { "conflict" } else { "conflicts" };
        let _ = writeln!(
            out,
            "strict mode: {n} drift {noun}, apply would not write anything"
        );
    }
    let rows: Vec<Vec<String>> = plan
        .items()
        .iter()
        // `status` lists only items that change something (FR-QRY-005).
        .filter(|item| with_diff || item.action != rosamta_core::plan::Action::Unchanged)
        .map(|item| {
            let handling = match item.disposition {
                Disposition::Retain(r) => format!("retain: {}", super::retain_text(r)),
                d => super::disposition(d).to_owned(),
            };
            // The permission change, and for `status` the drift mark.
            let mut notes: Vec<String> = super::mode_change(item)
                .map(|(from, to)| format!("mode {from} -> {to}"))
                .into_iter()
                .collect();
            if !with_diff && item.drift {
                notes.push("drift".to_owned());
            }
            vec![
                super::action(item.action).to_owned(),
                item.target.to_string(),
                item.output.to_string(),
                handling,
                notes.join("  "),
            ]
        })
        .collect();
    out.push_str(&table(&rows));
    if !with_diff {
        return out;
    }
    for item in plan.items() {
        let Some(diff) = super::item_diff(item) else {
            continue;
        };
        out.push('\n');
        match diff {
            FileDiff::Text(text) => out.push_str(&color_diff(&text, palette)),
            FileDiff::Binary(line) => {
                out.push_str(&line);
                out.push('\n');
            }
            FileDiff::Skipped(why) => {
                let _ = writeln!(out, "diff skipped ({}): {}", why.as_str(), item.target);
            }
        }
    }
    out
}

/// Colors the `+` and `-` lines of a hunk, not the `---` and `+++` header.
fn color_diff(text: &str, palette: Palette) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_header = true;
    for line in text.split_inclusive('\n') {
        if line.starts_with("@@") {
            in_header = false;
        }
        let (body, end) = match line.strip_suffix('\n') {
            Some(body) => (body, "\n"),
            None => (line, ""),
        };
        let painted = match body.as_bytes().first() {
            Some(b'+') if !in_header => palette.added(body),
            Some(b'-') if !in_header => palette.removed(body),
            _ => body.to_owned(),
        };
        out.push_str(&painted);
        out.push_str(end);
    }
    out
}

fn apply_text(view: ApplyView<'_>) -> String {
    let ApplyView::Report(report) = view else {
        // The diagnostics explain why nothing was applied.
        return String::new();
    };
    let rows: Vec<Vec<String>> = report
        .items
        .iter()
        .map(|item| {
            let mut row = vec![
                super::item_status(item.status).to_owned(),
                super::action(item.action).to_owned(),
                item.target.to_string(),
                item.output.to_string(),
            ];
            if let ItemStatus::Retained(r) = item.status {
                row.push(super::retain_text(r));
            } else if let Some(backup) = &item.backup {
                row.push(format!("backup: {backup}"));
            }
            row
        })
        .collect();
    let mut out = table(&rows);
    let statuses = [
        ItemStatus::Done,
        ItemStatus::Retained(rosamta_core::plan::RetainReason::DriftConflict),
        ItemStatus::Failed,
        ItemStatus::Reverted,
        ItemStatus::NotReverted,
        ItemStatus::NotRun,
    ];
    let counts: Vec<String> = statuses
        .iter()
        .map(|s| super::item_status(*s))
        .filter_map(|name| {
            let n = report
                .items
                .iter()
                .filter(|i| super::item_status(i.status) == name)
                .count();
            (n > 0).then(|| format!("{n} {name}"))
        })
        .collect();
    if counts.is_empty() {
        out.push_str("nothing to apply\n");
    } else {
        out.push_str(&counts.join(", "));
        out.push('\n');
    }
    out
}

fn target(t: &TargetDisplay) -> String {
    match t {
        TargetDisplay::Path(p) => p.to_string(),
        TargetDisplay::Unavailable(reason) => format!("unavailable: {reason}"),
    }
}

fn source(s: &SourceSpec, paths: &Paths) -> String {
    match s {
        SourceSpec::Template(TemplateRef::User(rel)) => {
            format!("template {}", paths.source_display(rel))
        }
        SourceSpec::Template(TemplateRef::Builtin(t)) => format!("template builtin:{}", t.name()),
        SourceSpec::Verbatim(rel) => format!("copy {}", paths.source_display(rel)),
    }
}

fn listing(l: &OutputListing, paths: &Paths) -> String {
    let enabled = if l.summary.enabled {
        "enabled"
    } else {
        "disabled"
    };
    let head = format!(
        "{}  {}  {enabled}",
        l.summary.name,
        super::listing_kind(l.kind)
    );
    let dash = || "-".to_owned();
    let mut props = vec![
        (
            "source",
            l.source.as_ref().map_or_else(dash, |s| source(s, paths)),
        ),
        ("target", target(&l.summary.target)),
        (
            "ownership",
            l.ownership
                .map_or_else(dash, |o| super::ownership(o).to_owned()),
        ),
        (
            "permissions",
            l.permissions.map_or_else(dash, |p| p.to_string()),
        ),
        ("takeover", l.takeover.map_or_else(dash, |t| t.to_string())),
    ];
    if l.enabled_by.is_empty() {
        props.push(("enabled by", dash()));
    }
    for at in &l.enabled_by {
        props.push(("enabled by", location(at, paths)));
    }
    block(&head, &props)
}

fn summary_props(s: &OutputSummary) -> Vec<(&'static str, String)> {
    vec![
        ("target", target(&s.target)),
        ("enabled", yes_no(s.enabled)),
    ]
}

fn refs(found: &FindResult) -> String {
    let found_blocks = found
        .outputs
        .iter()
        .map(|s| block(s.name.as_str(), &summary_props(s)));
    let undetermined = found
        .undetermined
        .iter()
        .map(|s| block(&format!("{}  undetermined", s.name), &summary_props(s)));
    blocks(found_blocks.chain(undetermined))
}

fn description(d: &OutputDescription, paths: &Paths) -> String {
    let mut props = summary_props(&d.summary);
    props.push(("source", source(&d.source, paths)));
    let list = |items: Vec<String>| {
        if items.is_empty() {
            "-".to_owned()
        } else {
            items.join(", ")
        }
    };
    props.push((
        "fields",
        list(
            d.references
                .fields
                .iter()
                .map(ToString::to_string)
                .collect(),
        ),
    ));
    props.push((
        "modules",
        list(
            d.references
                .whole_modules
                .iter()
                .map(ToString::to_string)
                .collect(),
        ),
    ));
    block(d.summary.name.as_str(), &props)
}

fn value_source(s: &ValueSource, paths: &Paths) -> String {
    let mut out = format!("{} {}", super::layer(s.layer), location(&s.at, paths));
    if let Some(rule) = &s.rule {
        let place = location(&rule.declared_at, paths);
        match &rule.id {
            Some(id) => {
                let _ = write!(out, " (rule {id} at {place})");
            }
            None => {
                let _ = write!(out, " (rule at {place})");
            }
        }
    }
    out
}

fn value(v: &ResolvedValueDescription, paths: &Paths) -> String {
    let mut props = vec![(
        "value",
        v.value
            .as_ref()
            .map_or_else(|| "-".to_owned(), |located| raw_value(&located.value)),
    )];
    props.push((
        "source",
        v.source
            .as_ref()
            .map_or_else(|| "-".to_owned(), |s| value_source(s, paths)),
    ));
    for s in &v.overridden {
        props.push(("overrides", value_source(s, paths)));
    }
    props.push(("declared at", location(&v.declared_at, paths)));
    block(&v.field.to_string(), &props)
}

fn changes(changes: &[FileChange]) -> Vec<(&'static str, String)> {
    changes
        .iter()
        .map(|c| (super::change_kind(c.kind), c.at.to_string()))
        .collect()
}

fn init(result: &InitializationResult, apply: Option<ApplyView<'_>>) -> String {
    let head = if result.source_created {
        format!("{}  created", result.source)
    } else {
        result.source.to_string()
    };
    let mut out = block(&head, &changes(&result.changes));
    if let Some(view) = apply {
        let text = apply_text(view);
        if !text.is_empty() {
            out.push('\n');
            out.push_str(&text);
        }
    }
    out
}

fn schema_text(kind: FileKind) -> String {
    let keys = schema::keys(kind).iter().map(|k| {
        block(
            k.key,
            &[
                ("type", k.toml_type.to_owned()),
                ("required", yes_no(k.required)),
                ("default", k.default.unwrap_or("-").to_owned()),
                ("description", k.description.to_owned()),
            ],
        )
    });
    let mut out = blocks(keys);
    out.push_str("\nExample:\n\n");
    out.push_str(schema::example(kind));
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn builtin(modules: &[&ModuleDecl]) -> String {
    let fields = modules.iter().flat_map(|m| {
        m.fields.values().map(move |f| {
            block(
                &format!("{}.{}", m.name, f.name),
                &[
                    ("type", field_type(&f.ty)),
                    ("required", yes_no(f.required)),
                    (
                        "range",
                        field_range(&f.ty).unwrap_or_else(|| "-".to_owned()),
                    ),
                    (
                        "default",
                        f.default
                            .as_ref()
                            .map_or_else(|| "-".to_owned(), field_value),
                    ),
                    (
                        "description",
                        f.description.clone().unwrap_or_else(|| "-".to_owned()),
                    ),
                ],
            )
        })
    });
    blocks(fields)
}

/// The type of a field (§5.5), such as `integer` or `list<color>`.
pub(crate) fn field_type(ty: &FieldType) -> String {
    match ty {
        FieldType::String => "string".to_owned(),
        FieldType::Integer { .. } => "integer".to_owned(),
        FieldType::Decimal { .. } => "decimal".to_owned(),
        FieldType::Boolean => "boolean".to_owned(),
        FieldType::Color => "color".to_owned(),
        FieldType::Enum { .. } => "enum".to_owned(),
        FieldType::List { items, .. } => format!("list<{}>", field_type(items)),
        FieldType::Map { values, .. } => format!("map<{}>", field_type(values)),
    }
}

fn bounds<T: std::fmt::Display>(min: Option<T>, max: Option<T>, unit: &str) -> Option<String> {
    match (min, max) {
        (Some(min), Some(max)) => Some(format!("{min} to {max}{unit}")),
        (Some(min), None) => Some(format!("at least {min}{unit}")),
        (None, Some(max)) => Some(format!("at most {max}{unit}")),
        (None, None) => None,
    }
}

/// The range or format of a field, or `None` when any value of the type is
/// accepted.
pub(crate) fn field_range(ty: &FieldType) -> Option<String> {
    match ty {
        FieldType::String | FieldType::Boolean => None,
        FieldType::Integer { min, max } => bounds(*min, *max, ""),
        FieldType::Decimal { min, max } => bounds(*min, *max, ""),
        FieldType::Color => Some("#rrggbb".to_owned()),
        FieldType::Enum { options } => Some(format!("one of: {}", options.join(", "))),
        FieldType::List {
            items,
            min_items,
            max_items,
        } => {
            let parts: Vec<String> = [
                bounds(*min_items, *max_items, " items"),
                field_range(items).map(|r| format!("each {r}")),
            ]
            .into_iter()
            .flatten()
            .collect();
            (!parts.is_empty()).then(|| parts.join("; "))
        }
        FieldType::Map { keys, values } => {
            let keys = match keys {
                KeyFormat::Identifier => "keys [A-Za-z_][A-Za-z0-9_]*",
                KeyFormat::Word => "keys [A-Za-z0-9_-]+",
            };
            Some(match field_range(values) {
                Some(r) => format!("{keys}; each {r}"),
                None => keys.to_owned(),
            })
        }
    }
}

/// A checked value written as in TOML; colors as `#rrggbb`.
pub(crate) fn field_value(v: &FieldValue) -> String {
    match v {
        FieldValue::String(s) | FieldValue::Enum(s) => quote(s),
        FieldValue::Integer(i) => i.to_string(),
        FieldValue::Decimal(f) => float(*f),
        FieldValue::Boolean(b) => b.to_string(),
        FieldValue::Color([r, g, b]) => format!("#{r:02x}{g:02x}{b:02x}"),
        FieldValue::List(items) => format!(
            "[{}]",
            items.iter().map(field_value).collect::<Vec<_>>().join(", ")
        ),
        FieldValue::Map(map) => format!(
            "{{ {} }}",
            map.iter()
                .map(|(k, v)| format!("{} = {}", quote(k), field_value(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// A value as written in TOML.
pub(crate) fn raw_value(v: &RawValue) -> String {
    match v {
        RawValue::String(s) => quote(s),
        RawValue::Integer(i) => i.to_string(),
        RawValue::Float(f) => float(*f),
        RawValue::Boolean(b) => b.to_string(),
        RawValue::Datetime(s) => s.clone(),
        RawValue::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(|i| raw_value(&i.value))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        RawValue::Table(table) => format!(
            "{{ {} }}",
            table
                .iter()
                .map(|(k, v)| format!("{} = {}", quote(k), raw_value(&v.value)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn float(f: f64) -> String {
    if f.is_nan() {
        "nan".to_owned()
    } else if f.is_infinite() {
        (if f > 0.0 { "inf" } else { "-inf" }).to_owned()
    } else if f.fract() == 0.0 && f.abs() < 1e16 {
        format!("{f:.1}")
    } else {
        f.to_string()
    }
}

/// A TOML basic string. Control characters are escaped, so a value never
/// puts control characters on the terminal (IF-009).
fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
