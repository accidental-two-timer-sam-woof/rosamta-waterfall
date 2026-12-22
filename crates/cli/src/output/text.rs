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
    let ApplyView::Report(report, _) = view else {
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use rosamta_core::diag::Diagnostics;

    use super::*;
    use crate::output::fixtures;

    fn text(payload: &Payload<'_>) -> String {
        render(payload, &fixtures::paths(), Palette::PLAIN)
    }

    #[test]
    fn status_lists_changes_with_drift_marks() {
        let plan = fixtures::plan(false);
        assert_eq!(
            text(&Payload::Plan {
                plan: &plan,
                strict: false,
                diff: false
            }),
            "\
delete  ~/.config/old/rc          old-rc      proceed
create  ~/.config/ghostty/config  ghostty     proceed
update  ~/.gitconfig              gitconfig   retain: drift-conflict       drift
update  ~/.ssh/config             ssh-config  proceed                      mode 0644 -> 0600
update  ~/.zshrc                  zshrc       retain: unmanaged (symlink)
"
        );
    }

    #[test]
    fn diff_lists_every_item_then_the_content_differences() {
        let plan = fixtures::plan(true);
        let out = text(&Payload::Plan {
            plan: &plan,
            strict: true,
            diff: true,
        });
        assert!(out.starts_with(
            "strict mode: 1 drift conflict, apply would not write anything\n\
             delete     ~/.config/old/rc          old-rc      proceed\n"
        ));
        assert!(out.contains("unchanged  ~/.config/nvim/init.lua"));
        assert!(out.contains(
            "\n--- /dev/null\n+++ b/.config/ghostty/config\n@@ -0,0 +1,2 @@\n\
             +background = #1a1b26\n+foreground = #c0caf5\n"
        ));
        assert!(out.contains("\n--- a/.config/old/rc\n+++ /dev/null\n@@ -1 +0,0 @@\n-old\n"));
        // A retained item also shows what overwriting would write.
        assert!(out.contains("--- a/.gitconfig\n+++ b/.gitconfig\n"));
        // A link has no current content to compare.
        assert!(out.contains("--- /dev/null\n+++ b/.zshrc\n"));
        // Only the mode changes: no content difference.
        assert!(!out.contains("a/.ssh/config"));
    }

    #[test]
    fn diff_lines_are_colored_only_in_hunks() {
        let colored = color_diff("--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b\n", Palette::COLOR);
        assert!(colored.starts_with("--- a/x\n+++ b/x\n@@ -1 +1 @@\n"));
        assert!(colored.contains("\x1b[31m-a\x1b[0m\n\x1b[32m+b\x1b[0m\n"));
    }

    #[test]
    fn apply_lists_results_and_counts() {
        let report = fixtures::partial_report();
        assert_eq!(
            text(&Payload::Apply(ApplyView::Report(&report, rosamta_core::apply::ApplyOutcome::Partial))),
            "\
done      delete  ~/.config/old/rc          old-rc
done      create  ~/.config/ghostty/config  ghostty
retained  update  ~/.gitconfig              gitconfig  drift-conflict
done      update  ~/.zshrc                  zshrc      backup: ~/.local/state/rosamta/backups/20261110T020304Z/.zshrc
3 done, 1 retained
"
        );
        let rejected = ApplyView::Rejected(rosamta_core::apply::ApplyOutcome::PreflightFailed);
        assert_eq!(text(&Payload::Apply(rejected)), "");
    }

    #[test]
    fn diagnostics_show_location_notes_and_hint() {
        let out = diagnostic(&fixtures::collision(), &fixtures::paths(), Palette::PLAIN);
        assert_eq!(
            out,
            "\
error[preflight.collision]: outputs \"nvim\" and \"nvim-work\" have the same target ~/.config/nvim/init.lua
  --> ~/.local/share/rosamta/manifest.toml:12:1
   = note: ~/.local/share/rosamta/manifest.toml:20:1: target of \"nvim-work\"
   = hint: change the target of one output, or enable only one of them on this host
"
        );
        let colored = diagnostic(&fixtures::collision(), &fixtures::paths(), Palette::COLOR);
        assert!(colored.starts_with("\x1b[1;31merror\x1b[0m[preflight.collision]"));
    }

    #[test]
    fn locations_name_their_origin() {
        let paths = fixtures::paths();
        let at = |origin| location(&SourceLocation::new(origin), &paths);
        assert_eq!(at(Origin::Builtin("builtin:ghostty")), "builtin:ghostty");
        assert_eq!(
            at(Origin::Environment("XDG_STATE_HOME".into())),
            "environment XDG_STATE_HOME"
        );
        assert_eq!(
            at(Origin::Argument("--overwrite '~/x'".into())),
            "argument --overwrite '~/x'"
        );
        let no_source = Paths::new(fixtures::home(), None);
        let rel = rosamta_core::path::SourceRelPath::parse("manifest.toml").unwrap();
        assert_eq!(
            location(&SourceLocation::at(Origin::Source(rel), 3, 2), &no_source),
            "manifest.toml:3:2"
        );
    }

    #[test]
    fn execution_errors_become_diagnostics() {
        let mut diags = Diagnostics::new();
        super::super::report_diagnostics(&fixtures::failed_report(true), &mut diags);
        let out: String = diags
            .iter()
            .map(|d| diagnostic(d, &fixtures::paths(), Palette::PLAIN))
            .collect();
        assert_eq!(
            out,
            "\
error[exec.write-failed]: cannot update ~/.ssh/config for output \"ssh-config\": ~/.ssh/config: permission denied (Permission denied)
  --> ~/.ssh/config
   = note: ~/.ssh/config: every output and the state file were restored to how they were before apply
"
        );

        let mut diags = Diagnostics::new();
        super::super::report_diagnostics(&fixtures::failed_report(false), &mut diags);
        let codes: Vec<_> = diags.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, ["exec.write-failed", "recovery.changed"]);
        let restore = diags.iter().nth(1).unwrap();
        assert!(
            restore
                .message
                .contains("backed up at ~/.local/state/rosamta/backups/20261110T020304Z/.zshrc")
        );
        assert!(diags.iter().next().unwrap().related.is_empty());
    }

    #[test]
    fn result_blocks_list_one_property_per_line() {
        let listings = fixtures::listings();
        assert_eq!(
            text(&Payload::List(&listings)),
            "\
ghostty  builtin-overridden  enabled
  source       template builtin:ghostty
  target       ~/.config/ghostty/config
  ownership    full
  permissions  -
  takeover     false
  enabled by   ~/.local/share/rosamta/profile.toml:3:1

nvim  user  disabled
  source       copy ~/.local/share/rosamta/files/init.lua
  target       unavailable: no target for windows
  ownership    create-only
  permissions  0600
  takeover     true
  enabled by   -

alacritty  builtin-removed  disabled
  source       -
  target       ~/.config/alacritty/alacritty.toml
  ownership    -
  permissions  -
  takeover     -
  enabled by   -
"
        );
        let value = fixtures::value();
        assert_eq!(
            text(&Payload::Value(&value)),
            "\
git.email
  value        [\"me@example.com\", { \"work\" = \"me@work.example\" }]
  source       local ~/.config/rosamta/local.toml:4:9
  overrides    profile ~/.local/share/rosamta/profile.toml:7:9 (rule work at ~/.local/share/rosamta/profile.toml:5:1)
  declared at  ~/.local/share/rosamta/modules/git.toml:2:1
"
        );
        let op = fixtures::operation();
        assert_eq!(
            text(&Payload::Operation(&op)),
            "\
gitconfig
  created   ~/.local/share/rosamta/files/gitconfig
  modified  ~/.local/share/rosamta/manifest.toml
"
        );
        let init = fixtures::init_result();
        let report = fixtures::partial_report();
        let out = text(&Payload::Init {
            result: &init,
            apply: Some(ApplyView::Report(
                &report,
                rosamta_core::apply::ApplyOutcome::Partial,
            )),
        });
        assert!(out.starts_with(
            "~/.local/share/rosamta  created\n  created  ~/.config/rosamta/local.toml\n\ndone "
        ));
        let rejected = text(&Payload::Init {
            result: &init,
            apply: Some(ApplyView::Rejected(
                rosamta_core::apply::ApplyOutcome::PreflightFailed,
            )),
        });
        assert_eq!(
            rejected,
            "~/.local/share/rosamta  created\n  created  ~/.config/rosamta/local.toml\n"
        );
        let found = fixtures::find_result();
        assert_eq!(
            text(&Payload::Refs(&found)),
            "\
gitconfig
  target   ~/.gitconfig
  enabled  yes

nvim  undetermined
  target   ~/.config/nvim/init.lua
  enabled  no
"
        );
        let descriptions = fixtures::descriptions();
        assert!(text(&Payload::Outputs(&descriptions)).contains(
            "  source   template ~/.local/share/rosamta/templates/gitconfig.j2\n  \
             fields   git.email\n  modules  theme\n"
        ));
    }

    #[test]
    fn values_never_print_control_characters() {
        assert_eq!(
            raw_value(&RawValue::String("a\x1b[0m\n".into())),
            "\"a\\u001B[0m\\n\""
        );
        assert_eq!(raw_value(&RawValue::Float(2.0)), "2.0");
        assert_eq!(
            field_value(&FieldValue::Color([0x1a, 0x1b, 0x26])),
            "#1a1b26"
        );
    }

    #[test]
    fn field_types_describe_their_ranges() {
        let list = FieldType::List {
            items: Box::new(FieldType::Integer {
                min: Some(0),
                max: Some(255),
            }),
            min_items: Some(16),
            max_items: Some(16),
        };
        assert_eq!(field_type(&list), "list<integer>");
        assert_eq!(
            field_range(&list).as_deref(),
            Some("16 to 16 items; each 0 to 255")
        );
        let options = FieldType::Enum {
            options: vec!["block".into(), "bar".into()],
        };
        assert_eq!(field_range(&options).as_deref(), Some("one of: block, bar"));
        assert_eq!(field_range(&FieldType::String), None);
    }
}
