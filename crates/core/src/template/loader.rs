//! Reading template and verbatim sources (SDS §4.5).

use super::{
    LoadedSource, MAX_TEMPLATE_BYTES, MAX_VERBATIM_BYTES, References, SourceLoader, TemplateText,
};
use crate::config::{BuiltinTemplate, OutputDefinition, SourceSpec, TemplateRef};
use crate::diag::{Checked, Diagnostic, Diagnostics, Origin, SourceLocation, Subject, codes};
use crate::path::{HomePath, SourceRelPath};
use crate::ports::{FsErrorKind, Observation};

pub(super) fn load(
    loader: &SourceLoader<'_>,
    output: &OutputDefinition,
    budget_remaining: Option<u64>,
    diags: &mut Diagnostics,
) -> Checked<LoadedSource> {
    match &output.source.value {
        SourceSpec::Template(template) => {
            let text = template_text(loader, output, template, diags)?;
            loader
                .engine
                .compile(text, diags)
                .map(LoadedSource::Template)
        }
        SourceSpec::Verbatim(rel) => {
            let (bytes, observation) = read_verbatim(loader, output, rel, budget_remaining, diags)?;
            Ok(LoadedSource::Verbatim { bytes, observation })
        }
    }
}

pub(super) fn references(
    loader: &SourceLoader<'_>,
    output: &OutputDefinition,
    diags: &mut Diagnostics,
) -> Checked<References> {
    match &output.source.value {
        SourceSpec::Template(template) => {
            let text = template_text(loader, output, template, diags)?;
            let compiled = loader.engine.compile(text, diags)?;
            Ok(compiled.references().clone())
        }
        // A verbatim copy is not opened (04 A9).
        SourceSpec::Verbatim(_) => Ok(References::default()),
    }
}

/// `"builtin:<name>"`, the origin of a built-in template.
fn builtin_origin(template: BuiltinTemplate) -> &'static str {
    match template {
        BuiltinTemplate::Ghostty => "builtin:ghostty",
        BuiltinTemplate::Alacritty => "builtin:alacritty",
        BuiltinTemplate::PosixShell => "builtin:posix-shell",
        BuiltinTemplate::Powershell => "builtin:powershell",
    }
}

fn template_text(
    loader: &SourceLoader<'_>,
    output: &OutputDefinition,
    template: &TemplateRef,
    diags: &mut Diagnostics,
) -> Checked<TemplateText> {
    let rel = match template {
        TemplateRef::Builtin(builtin) => {
            return Ok(TemplateText {
                origin: Origin::Builtin(builtin_origin(*builtin)),
                text: builtin.text().to_owned(),
                observation: None,
            });
        }
        TemplateRef::User(rel) => rel,
    };
    let origin = Origin::Source(rel.clone());
    let (bytes, observation) = read(loader, output, rel, MAX_TEMPLATE_BYTES, diags)?;
    match String::from_utf8(bytes) {
        Ok(text) => Ok(TemplateText {
            origin,
            text,
            observation: Some(observation),
        }),
        Err(e) => {
            let valid = &e.as_bytes()[..e.utf8_error().valid_up_to()];
            let line = valid.iter().filter(|&&b| b == b'\n').count() + 1;
            let at = SourceLocation {
                origin,
                line: Some(u32::try_from(line).unwrap_or(u32::MAX)),
                column: None,
            };
            Err(diags.error(
                Diagnostic::new(codes::TEMPLATE_NOT_UTF8, "the template is not UTF-8 text")
                    .with_primary(at)
                    .with_related(output.source.at.clone(), "used here")
                    .with_subject(Subject::Output(output.name.clone()))
                    .with_hint(
                        "save the template as UTF-8, or use `copy` for a file that is not text",
                    ),
            ))
        }
    }
}

fn read_verbatim(
    loader: &SourceLoader<'_>,
    output: &OutputDefinition,
    rel: &SourceRelPath,
    budget_remaining: Option<u64>,
    diags: &mut Diagnostics,
) -> Checked<(Vec<u8>, Observation)> {
    let Some(remaining) = budget_remaining.filter(|&r| r < MAX_VERBATIM_BYTES) else {
        return read(loader, output, rel, MAX_VERBATIM_BYTES, diags);
    };
    let path = source_path(loader, output, rel, diags)?;
    match loader.fs.read_file(&path, remaining) {
        Ok(read) => Ok(read),
        Err(e) => match e.kind {
            FsErrorKind::TooLarge { size, .. } if size <= MAX_VERBATIM_BYTES => Err(diags.error(
                Diagnostic::new(
                    codes::PLAN_BUDGET_EXCEEDED,
                    format!(
                        "{rel} is {size} bytes, more than the {remaining} bytes left of the memory budget for one run"
                    ),
                )
                .with_primary(SourceLocation::new(Origin::Source(rel.clone())))
                .with_related(output.source.at.clone(), "used here")
                .with_subject(Subject::Output(output.name.clone()))
                .with_hint("apply fewer outputs at a time, or make the large files smaller"),
            )),
            FsErrorKind::TooLarge { size, .. } => {
                Err(report_too_large(output, rel, MAX_VERBATIM_BYTES, size, diags))
            }
            _ => Err(report_read_failed(output, rel, &e.to_string(), diags)),
        },
    }
}

/// Reads `rel` with `max_bytes` as the single-file limit.
fn read(
    loader: &SourceLoader<'_>,
    output: &OutputDefinition,
    rel: &SourceRelPath,
    max_bytes: u64,
    diags: &mut Diagnostics,
) -> Checked<(Vec<u8>, Observation)> {
    let path = source_path(loader, output, rel, diags)?;
    loader
        .fs
        .read_file(&path, max_bytes)
        .map_err(|e| match e.kind {
            FsErrorKind::TooLarge { limit, size } => {
                report_too_large(output, rel, limit, size, diags)
            }
            _ => report_read_failed(output, rel, &e.to_string(), diags),
        })
}

fn source_path(
    loader: &SourceLoader<'_>,
    output: &OutputDefinition,
    rel: &SourceRelPath,
    diags: &mut Diagnostics,
) -> Checked<HomePath> {
    loader
        .layout
        .source()
        .join(rel.as_str())
        .map_err(|reason| report_read_failed(output, rel, reason, diags))
}

fn report_too_large(
    output: &OutputDefinition,
    rel: &SourceRelPath,
    limit: u64,
    size: u64,
    diags: &mut Diagnostics,
) -> crate::diag::Reported {
    diags.error(
        Diagnostic::new(
            codes::TEMPLATE_READ_FAILED,
            format!("{rel} is {size} bytes, more than the {limit} byte limit"),
        )
        .with_primary(SourceLocation::new(Origin::Source(rel.clone())))
        .with_related(output.source.at.clone(), "used here")
        .with_subject(Subject::Output(output.name.clone()))
        .with_hint("rosamta does not manage files this large"),
    )
}

fn report_read_failed(
    output: &OutputDefinition,
    rel: &SourceRelPath,
    reason: &str,
    diags: &mut Diagnostics,
) -> crate::diag::Reported {
    diags.error(
        Diagnostic::new(
            codes::TEMPLATE_READ_FAILED,
            format!("cannot read {rel}: {reason}"),
        )
        .with_primary(SourceLocation::new(Origin::Source(rel.clone())))
        .with_related(output.source.at.clone(), "used here")
        .with_subject(Subject::Output(output.name.clone()))
        .with_hint(
            "check that the file exists in the source directory and is a regular file, not a link",
        ),
    )
}
