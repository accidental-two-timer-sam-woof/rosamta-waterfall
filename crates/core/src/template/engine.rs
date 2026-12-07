//! The MiniJinja environment, compilation, references, and rendering
//! (SDS §2.3, §4.5).

use super::{
    References, RenderLimits, TemplateMeta, TemplateText, TemplateValues, UnknownReference,
};
use crate::config::ModuleSet;
use crate::diag::{Checked, Diagnostics};

pub(super) const GLOBAL_NAMES: &[&str] = &["host", "rgb", "rgb_unit"];

/// The configured MiniJinja environment.
pub(super) struct Environment {
    limits: RenderLimits,
}

impl Environment {
    pub(super) fn new(limits: RenderLimits) -> Self {
        Self { limits }
    }
}

/// A compiled template with its metadata and references.
#[derive(Debug)]
pub(super) struct Compiled {
    meta: TemplateMeta,
    references: References,
}

#[cfg(any(test, feature = "test-support"))]
pub(super) fn compiled_for_tests(meta: TemplateMeta, references: References) -> Compiled {
    Compiled { meta, references }
}

pub(super) fn compile(
    env: &Environment,
    text: TemplateText,
    diags: &mut Diagnostics,
) -> Checked<Compiled> {
    let _ = (env.limits, text, diags);
    todo!("§4.5 TemplateEngine::compile")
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
    let _ = (compiled, modules);
    todo!("§4.5 CompiledTemplate::unknown_references")
}

pub(super) fn render(
    compiled: &Compiled,
    values: &TemplateValues,
    diags: &mut Diagnostics,
) -> Checked<Vec<u8>> {
    let _ = (compiled, values, diags);
    todo!("§4.5 CompiledTemplate::render")
}
