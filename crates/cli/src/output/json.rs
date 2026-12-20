//! The JSON types of `--format json` and the conversion from core types
//! (SDS §9.6).
//!
//! MNT-003 constrains every key and enum string here within a major
//! version. Core types do not implement `Serialize`, so renaming a core
//! field never changes the JSON. Keys are snake_case; a field without a
//! value is `null`, never left out, so the key set does not depend on the
//! case. Paths are absolute with the platform separators.

use serde::Serialize;
use serde_json::Value;

use rosamta_core::apply::ApplyReport;
use rosamta_core::config::schema::{self, FileKind};
use rosamta_core::config::{FieldDecl, FieldValue, ModuleDecl, RawValue, SourceSpec, TemplateRef};
use rosamta_core::diag::{Diagnostic, Origin, Severity, SourceLocation, Subject};
use rosamta_core::exec::ItemStatus;
use rosamta_core::ports::FileChange;
use rosamta_core::query::{OutputSummary, TargetDisplay};
use rosamta_core::resolve::ValueSource;

use super::diff::FileDiff;
use super::{ApplyView, Paths, Payload};

/// Changes only with a major version.
const JSON_VERSION: u32 = 1;

#[derive(Debug, Serialize)]
struct Document<'a> {
    json_version: u32,
    command: &'a str,
    exit_code: u8,
    result: Option<ResultJson>,
}

/// The pretty-printed document for standard output, ending in a newline.
pub(crate) fn document(command: &str, exit_code: u8, result: Option<ResultJson>) -> String {
    let doc = Document {
        json_version: JSON_VERSION,
        command,
        exit_code,
        result,
    };
    let mut out = serde_json::to_string_pretty(&doc).unwrap_or_default();
    out.push('\n');
    out
}

/// One line of JSON Lines for standard error, without the newline.
pub(crate) fn diagnostic(d: &Diagnostic, paths: &Paths) -> String {
    serde_json::to_string(&diagnostic_json(d, paths)).unwrap_or_default()
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum ResultJson {
    Plan(PlanJson),
    Apply(ApplyJson),
    List(ListJson),
    Refs(RefsJson),
    Outputs(OutputsJson),
    Value(ValueJson),
    Operation(OperationJson),
    Init(InitJson),
    Schema(SchemaJson),
    Builtin(BuiltinJson),
}

pub(crate) fn result(payload: &Payload<'_>, paths: &Paths) -> ResultJson {
    match payload {
        Payload::Plan { plan, strict, diff } => ResultJson::Plan(PlanJson {
            strict: *strict,
            blocked: plan.strict_blocked(),
            items: plan
                .items()
                .iter()
                .map(|item| plan_item(item, *diff, paths))
                .collect(),
        }),
        Payload::Apply(view) => ResultJson::Apply(apply(*view, paths)),
        Payload::List(listings) => ResultJson::List(ListJson {
            outputs: listings
                .iter()
                .map(|l| ListingJson {
                    name: l.summary.name.to_string(),
                    kind: super::listing_kind(l.kind),
                    enabled: l.summary.enabled,
                    enabled_by: l.enabled_by.iter().map(|at| location(at, paths)).collect(),
                    target: target(&l.summary.target, paths),
                    source: l.source.as_ref().map(|s| source(s, paths)),
                    ownership: l.ownership.map(super::ownership),
                    permissions: l.permissions.map(|p| p.to_string()),
                    takeover: l.takeover,
                })
                .collect(),
        }),
        Payload::Refs(found) => ResultJson::Refs(RefsJson {
            outputs: found.outputs.iter().map(|s| summary(s, paths)).collect(),
            undetermined: found
                .undetermined
                .iter()
                .map(|s| summary(s, paths))
                .collect(),
        }),
        Payload::Outputs(descriptions) => ResultJson::Outputs(OutputsJson {
            outputs: descriptions
                .iter()
                .map(|d| DescriptionJson {
                    name: d.summary.name.to_string(),
                    target: target(&d.summary.target, paths),
                    enabled: d.summary.enabled,
                    source: source(&d.source, paths),
                    references: ReferencesJson {
                        fields: d
                            .references
                            .fields
                            .iter()
                            .map(ToString::to_string)
                            .collect(),
                        modules: d
                            .references
                            .whole_modules
                            .iter()
                            .map(ToString::to_string)
                            .collect(),
                    },
                })
                .collect(),
        }),
        Payload::Value(v) => ResultJson::Value(ValueJson {
            field: v.field.to_string(),
            declared_at: location(&v.declared_at, paths),
            value: v.value.as_ref().map(|located| raw_value(&located.value)),
            source: v.source.as_ref().map(|s| value_source(s, paths)),
            overridden: v
                .overridden
                .iter()
                .map(|s| value_source(s, paths))
                .collect(),
        }),
        Payload::Operation(op) => ResultJson::Operation(OperationJson {
            output: op.output.to_string(),
            changes: changes(&op.changes, paths),
            unchanged: op.unchanged,
        }),
        Payload::Init {
            result,
            apply: view,
        } => ResultJson::Init(InitJson {
            source: paths.absolute(&result.source),
            source_created: result.source_created,
            changes: changes(&result.changes, paths),
            apply: view.map(|v| apply(v, paths)),
        }),
        Payload::Schema(kind) => ResultJson::Schema(schema_json(*kind)),
        Payload::Builtin(modules) => ResultJson::Builtin(BuiltinJson {
            kind: "builtin",
            modules: modules.iter().map(|m| module(m)).collect(),
        }),
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct PlanJson {
    strict: bool,
    blocked: bool,
    items: Vec<PlanItemJson>,
}

#[derive(Debug, Serialize)]
struct PlanItemJson {
    output: String,
    target: String,
    origin: &'static str,
    action: &'static str,
    disposition: &'static str,
    reason: Option<&'static str>,
    entry_kind: Option<&'static str>,
    drift: bool,
    mode: Option<ModeJson>,
    /// Only for `diff`.
    #[serde(flatten)]
    diff: Option<DiffJson>,
}

#[derive(Debug, Serialize)]
struct ModeJson {
    from: String,
    to: String,
}

#[derive(Debug, Serialize)]
struct DiffJson {
    diff: Option<String>,
    binary: bool,
    diff_skipped: Option<&'static str>,
}

fn plan_item(item: &rosamta_core::plan::PlanItem, with_diff: bool, paths: &Paths) -> PlanItemJson {
    use rosamta_core::plan::{Disposition, ItemOrigin};

    let reason = match item.disposition {
        Disposition::Retain(r) => Some(r),
        _ => None,
    };
    let diff = with_diff.then(|| match super::item_diff(item) {
        None => DiffJson {
            diff: None,
            binary: false,
            diff_skipped: None,
        },
        Some(FileDiff::Text(text)) => DiffJson {
            diff: Some(text),
            binary: false,
            diff_skipped: None,
        },
        Some(FileDiff::Binary(_)) => DiffJson {
            diff: None,
            binary: true,
            diff_skipped: None,
        },
        Some(FileDiff::Skipped(why)) => DiffJson {
            diff: None,
            binary: false,
            diff_skipped: Some(why.as_str()),
        },
    });
    PlanItemJson {
        output: item.output.to_string(),
        target: paths.absolute(&item.target),
        origin: match item.origin {
            ItemOrigin::Enabled { .. } => "enabled",
            ItemOrigin::Cleanup => "cleanup",
        },
        action: super::action(item.action),
        disposition: super::disposition(item.disposition),
        reason: reason.map(super::retain_reason),
        entry_kind: reason.and_then(super::retained_kind).map(super::entry_kind),
        drift: item.drift,
        mode: super::mode_change(item).map(|(from, to)| ModeJson { from, to }),
        diff,
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct ApplyJson {
    batch: Option<String>,
    outcome: &'static str,
    items: Vec<ApplyItemJson>,
    failure: Option<FailureJson>,
    recovery: Option<RecoveryJson>,
}

#[derive(Debug, Serialize)]
struct ApplyItemJson {
    output: String,
    target: String,
    action: &'static str,
    status: &'static str,
    reason: Option<&'static str>,
    entry_kind: Option<&'static str>,
    backup: Option<String>,
}

#[derive(Debug, Serialize)]
struct FailureJson {
    code: &'static str,
    /// The index into `items`; `null` for the state file.
    item: Option<usize>,
    path: String,
    message: String,
    os_error: Option<OsErrorJson>,
}

#[derive(Debug, Serialize)]
struct OsErrorJson {
    code: i32,
    message: String,
}

#[derive(Debug, Serialize)]
struct RecoveryJson {
    state: &'static str,
    failures: Vec<RecoveryFailureJson>,
}

#[derive(Debug, Serialize)]
struct RecoveryFailureJson {
    path: String,
    reason: &'static str,
    backup: Option<String>,
}

fn apply(view: ApplyView<'_>, paths: &Paths) -> ApplyJson {
    let outcome = view.outcome().as_json_tag();
    let ApplyView::Report(report, _) = view else {
        return ApplyJson {
            batch: None,
            outcome,
            items: Vec::new(),
            failure: None,
            recovery: None,
        };
    };
    ApplyJson {
        batch: report.batch.as_ref().map(|b| b.as_str().to_owned()),
        outcome,
        items: report
            .items
            .iter()
            .map(|item| {
                let reason = match item.status {
                    ItemStatus::Retained(r) => Some(r),
                    _ => None,
                };
                ApplyItemJson {
                    output: item.output.to_string(),
                    target: paths.absolute(&item.target),
                    action: super::action(item.action),
                    status: super::item_status(item.status),
                    reason: reason.map(super::retain_reason),
                    entry_kind: reason.and_then(super::retained_kind).map(super::entry_kind),
                    backup: item.backup.as_ref().map(|b| paths.absolute(b)),
                }
            })
            .collect(),
        failure: report.failure.as_ref().map(|f| FailureJson {
            code: f.kind.code().as_str(),
            item: f.item,
            path: paths.absolute(&f.at),
            message: failure_message(report, f),
            os_error: match &f.kind {
                rosamta_core::exec::ExecErrorKind::Fs(e) => e.os.as_ref().map(|os| OsErrorJson {
                    code: os.code,
                    message: os.message.clone(),
                }),
                _ => None,
            },
        }),
        recovery: report.recovery.as_ref().map(|r| RecoveryJson {
            state: super::state_recovery(&r.state),
            failures: r
                .failures
                .iter()
                .map(|f| RecoveryFailureJson {
                    path: paths.absolute(&f.at),
                    reason: f.reason.code().as_str(),
                    backup: f.backup.as_ref().map(|b| paths.absolute(b)),
                })
                .collect(),
        }),
    }
}

/// The message of the diagnostic §9.5 makes from the failure.
fn failure_message(report: &ApplyReport, failure: &rosamta_core::exec::ExecError) -> String {
    let only_failure = ApplyReport {
        batch: None,
        items: report.items.clone(),
        failure: Some(failure.clone()),
        recovery: None,
    };
    let mut diags = rosamta_core::diag::Diagnostics::new();
    super::report_diagnostics(&only_failure, &mut diags);
    diags
        .iter()
        .next()
        .map(|d| d.message.clone())
        .unwrap_or_default()
}

#[derive(Debug, Serialize)]
pub(crate) struct ListJson {
    outputs: Vec<ListingJson>,
}

#[derive(Debug, Serialize)]
struct ListingJson {
    name: String,
    kind: &'static str,
    enabled: bool,
    enabled_by: Vec<LocationJson>,
    target: TargetJson,
    source: Option<SourceJson>,
    ownership: Option<&'static str>,
    permissions: Option<String>,
    takeover: Option<bool>,
}

/// `{"path": …}` or `{"unavailable": <reason>}`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum TargetJson {
    Path(String),
    Unavailable(String),
}

fn target(t: &TargetDisplay, paths: &Paths) -> TargetJson {
    match t {
        TargetDisplay::Path(p) => TargetJson::Path(paths.absolute(p)),
        TargetDisplay::Unavailable(reason) => TargetJson::Unavailable(reason.clone()),
    }
}

/// `{"template": …}`, `{"builtin_template": <name>}`, or `{"copy": …}`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum SourceJson {
    Template(String),
    BuiltinTemplate(&'static str),
    Copy(String),
}

fn source(s: &SourceSpec, paths: &Paths) -> SourceJson {
    match s {
        SourceSpec::Template(TemplateRef::User(rel)) => {
            SourceJson::Template(paths.source_absolute(rel))
        }
        SourceSpec::Template(TemplateRef::Builtin(t)) => SourceJson::BuiltinTemplate(t.name()),
        SourceSpec::Verbatim(rel) => SourceJson::Copy(paths.source_absolute(rel)),
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct RefsJson {
    outputs: Vec<SummaryJson>,
    undetermined: Vec<SummaryJson>,
}

#[derive(Debug, Serialize)]
struct SummaryJson {
    name: String,
    target: TargetJson,
    enabled: bool,
}

fn summary(s: &OutputSummary, paths: &Paths) -> SummaryJson {
    SummaryJson {
        name: s.name.to_string(),
        target: target(&s.target, paths),
        enabled: s.enabled,
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct OutputsJson {
    outputs: Vec<DescriptionJson>,
}

#[derive(Debug, Serialize)]
struct DescriptionJson {
    name: String,
    target: TargetJson,
    enabled: bool,
    source: SourceJson,
    references: ReferencesJson,
}

#[derive(Debug, Serialize)]
struct ReferencesJson {
    /// Such as `theme.foreground`.
    fields: Vec<String>,
    /// Modules referenced as a whole.
    modules: Vec<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ValueJson {
    field: String,
    declared_at: LocationJson,
    value: Option<Value>,
    source: Option<ValueSourceJson>,
    overridden: Vec<ValueSourceJson>,
}

#[derive(Debug, Serialize)]
struct ValueSourceJson {
    layer: &'static str,
    location: LocationJson,
    rule: Option<RuleJson>,
}

#[derive(Debug, Serialize)]
struct RuleJson {
    /// Stays when rules are inserted before it.
    id: Option<String>,
    /// Only a position; changes with edits.
    declared_at: LocationJson,
}

fn value_source(s: &ValueSource, paths: &Paths) -> ValueSourceJson {
    ValueSourceJson {
        layer: super::layer(s.layer),
        location: location(&s.at, paths),
        rule: s.rule.as_ref().map(|r| RuleJson {
            id: r.id.clone(),
            declared_at: location(&r.declared_at, paths),
        }),
    }
}

/// A `RawValue` as the matching JSON type; date-times are strings.
pub(crate) fn raw_value(v: &RawValue) -> Value {
    match v {
        RawValue::String(s) | RawValue::Datetime(s) => Value::String(s.clone()),
        RawValue::Integer(i) => Value::from(*i),
        RawValue::Float(f) => float(*f),
        RawValue::Boolean(b) => Value::Bool(*b),
        RawValue::Array(items) => Value::Array(items.iter().map(|i| raw_value(&i.value)).collect()),
        RawValue::Table(table) => Value::Object(
            table
                .iter()
                .map(|(k, v)| (k.clone(), raw_value(&v.value)))
                .collect(),
        ),
    }
}

/// JSON has no infinity or NaN; those are written as TOML spells them.
fn float(f: f64) -> Value {
    serde_json::Number::from_f64(f).map_or_else(
        || {
            Value::String(
                if f.is_nan() {
                    "nan"
                } else if f > 0.0 {
                    "inf"
                } else {
                    "-inf"
                }
                .to_owned(),
            )
        },
        Value::Number,
    )
}

fn field_value(v: &FieldValue) -> Value {
    match v {
        FieldValue::String(s) | FieldValue::Enum(s) => Value::String(s.clone()),
        FieldValue::Integer(i) => Value::from(*i),
        FieldValue::Decimal(f) => float(*f),
        FieldValue::Boolean(b) => Value::Bool(*b),
        FieldValue::Color(_) => Value::String(super::text::field_value(v)),
        FieldValue::List(items) => Value::Array(items.iter().map(field_value).collect()),
        FieldValue::Map(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), field_value(v)))
                .collect(),
        ),
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct OperationJson {
    output: String,
    changes: Vec<ChangeJson>,
    unchanged: bool,
}

#[derive(Debug, Serialize)]
struct ChangeJson {
    path: String,
    kind: &'static str,
}

fn changes(changes: &[FileChange], paths: &Paths) -> Vec<ChangeJson> {
    changes
        .iter()
        .map(|c| ChangeJson {
            path: paths.absolute(&c.at),
            kind: super::change_kind(c.kind),
        })
        .collect()
}

#[derive(Debug, Serialize)]
pub(crate) struct InitJson {
    source: String,
    source_created: bool,
    changes: Vec<ChangeJson>,
    /// Same as the `apply` result; `null` without an apply.
    apply: Option<ApplyJson>,
}

#[derive(Debug, Serialize)]
pub(crate) struct SchemaJson {
    kind: &'static str,
    keys: Vec<KeyJson>,
    example: &'static str,
}

#[derive(Debug, Serialize)]
struct KeyJson {
    key: &'static str,
    #[serde(rename = "type")]
    toml_type: &'static str,
    required: bool,
    default: Option<&'static str>,
    description: &'static str,
}

fn schema_json(kind: FileKind) -> SchemaJson {
    SchemaJson {
        kind: super::file_kind(kind),
        keys: schema::keys(kind)
            .iter()
            .map(|k| KeyJson {
                key: k.key,
                toml_type: k.toml_type,
                required: k.required,
                default: k.default,
                description: k.description,
            })
            .collect(),
        example: schema::example(kind),
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct BuiltinJson {
    kind: &'static str,
    modules: Vec<ModuleJson>,
}

#[derive(Debug, Serialize)]
struct ModuleJson {
    name: String,
    fields: Vec<FieldJson>,
}

#[derive(Debug, Serialize)]
struct FieldJson {
    name: String,
    #[serde(rename = "type")]
    field_type: String,
    required: bool,
    range: Option<String>,
    default: Option<Value>,
    description: Option<String>,
}

fn module(m: &ModuleDecl) -> ModuleJson {
    ModuleJson {
        name: m.name.to_string(),
        fields: m.fields.values().map(field).collect(),
    }
}

fn field(f: &FieldDecl) -> FieldJson {
    FieldJson {
        name: f.name.to_string(),
        field_type: super::text::field_type(&f.ty),
        required: f.required,
        range: super::text::field_range(&f.ty),
        default: f.default.as_ref().map(field_value),
        description: f.description.clone(),
    }
}

#[derive(Debug, Serialize)]
struct DiagnosticJson {
    severity: &'static str,
    code: &'static str,
    message: String,
    location: Option<LocationJson>,
    related: Vec<RelatedJson>,
    subjects: Vec<SubjectJson>,
    hint: Option<String>,
}

#[derive(Debug, Serialize)]
struct RelatedJson {
    location: LocationJson,
    message: String,
}

/// `{"kind": "output" | "module" | "field" | "path", "value": …}`; a path
/// is absolute.
#[derive(Debug, Serialize)]
struct SubjectJson {
    kind: &'static str,
    value: String,
}

fn diagnostic_json(d: &Diagnostic, paths: &Paths) -> DiagnosticJson {
    DiagnosticJson {
        severity: match d.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        },
        code: d.code.as_str(),
        message: d.message.clone(),
        location: d.primary.as_ref().map(|at| location(at, paths)),
        related: d
            .related
            .iter()
            .map(|(at, note)| RelatedJson {
                location: location(at, paths),
                message: note.clone(),
            })
            .collect(),
        subjects: d
            .subjects
            .iter()
            .map(|s| match s {
                Subject::Output(n) => SubjectJson {
                    kind: "output",
                    value: n.to_string(),
                },
                Subject::Module(m) => SubjectJson {
                    kind: "module",
                    value: m.to_string(),
                },
                Subject::Field(f) => SubjectJson {
                    kind: "field",
                    value: f.to_string(),
                },
                Subject::Path(p) => SubjectJson {
                    kind: "path",
                    value: paths.absolute(p),
                },
            })
            .collect(),
        hint: d.hint.clone(),
    }
}

/// `origin` is `source`, `home`, `builtin`, `environment`, or `argument`.
/// Files have a `path`; the others have a `name`: the resource such as
/// `builtin:ghostty`, the variable, or the option and its text.
#[derive(Debug, Serialize)]
struct LocationJson {
    origin: &'static str,
    path: Option<String>,
    name: Option<String>,
    line: Option<u32>,
    column: Option<u32>,
}

fn location(at: &SourceLocation, paths: &Paths) -> LocationJson {
    let (origin, path, name) = match &at.origin {
        Origin::Source(rel) => ("source", Some(paths.source_absolute(rel)), None),
        Origin::Home(p) => ("home", Some(paths.absolute(p)), None),
        Origin::Builtin(n) => ("builtin", None, Some((*n).to_owned())),
        Origin::Environment(n) => ("environment", None, Some(n.clone())),
        Origin::Argument(a) => ("argument", None, Some(a.clone())),
    };
    LocationJson {
        origin,
        path,
        name,
        line: at.line,
        column: at.column,
    }
}

/// Snapshots of every result kind, kept as the MNT-003 baseline (§9.6).
/// Set `ROSAMTA_BLESS=1` to rewrite them after an intended change; any
/// other change to a key or an enum string is a compatibility break.
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::path::PathBuf;

    use rosamta_core::apply::ApplyOutcome;

    use super::*;
    use crate::output::fixtures;

    fn fixture_path(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/json")
            .join(format!("{name}.json"))
    }

    /// Writes paths as on Linux, so one snapshot serves every platform.
    fn normalize(value: &mut Value, home: &str) {
        match value {
            Value::String(s) => {
                if let Some(rest) = s.strip_prefix(home) {
                    *s = format!("/home/u{}", rest.replace('\\', "/"));
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|v| normalize(v, home)),
            Value::Object(map) => map.values_mut().for_each(|v| normalize(v, home)),
            _ => {}
        }
    }

    fn check(name: &str, json: &str) {
        let mut actual: Value = serde_json::from_str(json).unwrap();
        normalize(&mut actual, &fixtures::home().to_string_lossy());
        check_keys(&actual);
        let path = fixture_path(name);
        if std::env::var_os("ROSAMTA_BLESS").is_some() {
            let mut text = serde_json::to_string_pretty(&actual).unwrap();
            text.push('\n');
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            return;
        }
        let expected: Value = serde_json::from_str(
            &std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("{}: {e}; run with ROSAMTA_BLESS=1", path.display())),
        )
        .unwrap();
        assert_eq!(actual, expected, "{name} differs from {}", path.display());
    }

    /// Keys are snake_case.
    fn check_keys(value: &Value) {
        match value {
            Value::Array(items) => items.iter().for_each(check_keys),
            Value::Object(map) => {
                for (key, v) in map {
                    assert!(
                        key.chars()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
                        "{key}"
                    );
                    check_keys(v);
                }
            }
            _ => {}
        }
    }

    fn doc(command: &str, exit_code: u8, payload: &Payload<'_>) -> String {
        let out = document(
            command,
            exit_code,
            Some(result(payload, &fixtures::paths())),
        );
        assert!(out.ends_with("}\n"));
        out
    }

    #[test]
    fn plan_snapshots() {
        let plan = fixtures::plan(true);
        let diff = Payload::Plan {
            plan: &plan,
            strict: true,
            diff: true,
        };
        check("diff", &doc("diff", 0, &diff));
        let plan = fixtures::plan(false);
        let status = Payload::Plan {
            plan: &plan,
            strict: false,
            diff: false,
        };
        check("status", &doc("status", 0, &status));
    }

    #[test]
    fn apply_snapshots() {
        let report = fixtures::partial_report();
        check(
            "apply-partial",
            &doc(
                "apply",
                2,
                &Payload::Apply(ApplyView::Report(&report, ApplyOutcome::Partial)),
            ),
        );
        let report = fixtures::failed_report(false);
        check(
            "apply-rollback-failed",
            &doc(
                "apply",
                1,
                &Payload::Apply(ApplyView::Report(&report, ApplyOutcome::RollbackFailed)),
            ),
        );
        let rejected = ApplyView::Rejected(ApplyOutcome::StrictBlocked);
        check(
            "apply-strict-blocked",
            &doc("apply", 1, &Payload::Apply(rejected)),
        );
    }

    #[test]
    fn query_and_list_snapshots() {
        let listings = fixtures::listings();
        check("list", &doc("list", 0, &Payload::List(&listings)));
        let found = fixtures::find_result();
        check("query-refs", &doc("query refs", 1, &Payload::Refs(&found)));
        let descriptions = fixtures::descriptions();
        check(
            "query-output",
            &doc("query output", 0, &Payload::Outputs(&descriptions)),
        );
        let value = fixtures::value();
        check(
            "query-value",
            &doc("query value", 0, &Payload::Value(&value)),
        );
    }

    #[test]
    fn manage_and_init_snapshots() {
        let op = fixtures::operation();
        check("add", &doc("add", 0, &Payload::Operation(&op)));
        let init = fixtures::init_result();
        let report = init.apply.clone().unwrap();
        check(
            "init",
            &doc(
                "init",
                2,
                &Payload::Init {
                    result: &init,
                    apply: Some(ApplyView::Report(&report, ApplyOutcome::Partial)),
                },
            ),
        );
    }

    #[test]
    fn documents_without_a_result_keep_the_result_key() {
        let mut diags = rosamta_core::diag::Diagnostics::new();
        diags.error(fixtures::collision());
        check("no-result", &document("diff", 1, None));
        let line = diagnostic(diags.iter().next().unwrap(), &fixtures::paths());
        assert!(!line.contains('\n'));
        check("diagnostic", &line);
    }

    #[test]
    fn schema_results_have_the_documented_keys() {
        fn keys(v: &Value) -> Vec<&str> {
            let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
            keys.sort_unstable();
            keys
        }
        let paths = fixtures::paths();
        let doc: Value = serde_json::from_str(&document(
            "schema",
            0,
            Some(result(&Payload::Schema(FileKind::Manifest), &paths)),
        ))
        .unwrap();
        let result = &doc["result"];
        assert_eq!(keys(result), ["example", "keys", "kind"]);
        assert_eq!(result["kind"], "manifest");
        assert_eq!(
            keys(&result["keys"][0]),
            ["default", "description", "key", "required", "type"]
        );

        let decl = rosamta_core::config::builtin::modules()
            .iter()
            .next()
            .unwrap();
        let doc: Value = serde_json::from_str(&document(
            "schema",
            0,
            Some(super::result(&Payload::Builtin(vec![decl]), &paths)),
        ))
        .unwrap();
        let result = &doc["result"];
        assert_eq!(keys(result), ["kind", "modules"]);
        assert_eq!(keys(&result["modules"][0]), ["fields", "name"]);
        assert_eq!(
            keys(&result["modules"][0]["fields"][0]),
            [
                "default",
                "description",
                "name",
                "range",
                "required",
                "type"
            ]
        );
    }

    #[test]
    fn non_finite_floats_are_strings() {
        assert_eq!(raw_value(&RawValue::Float(f64::INFINITY)), "inf");
        assert_eq!(raw_value(&RawValue::Float(f64::NAN)), "nan");
        assert_eq!(raw_value(&RawValue::Float(0.5)), 0.5);
        assert_eq!(field_value(&FieldValue::Color([255, 0, 16])), "#ff0010");
    }
}
