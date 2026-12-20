//! Templates and verbatim sources (SDS §4.5). MiniJinja appears only in
//! this module.

#[cfg(test)]
mod builtin_tests;
mod engine;
mod functions;
mod hint;
mod loader;
mod meta;
mod scan;
#[cfg(any(test, feature = "test-support"))]
mod testing;

use std::collections::{BTreeMap, BTreeSet};

use crate::config::{FieldValue, ModuleSet, OutputDefinition};
use crate::diag::{Checked, Diagnostics, Located, Origin, SourceLocation};
use crate::host::Platform;
use crate::layout::Layout;
use crate::name::{FieldName, FieldRef, ModuleName, Tag};
use crate::ports::{FsObserve, Observation};

/// The size limit for templates read with `FsObserve::read_file`.
pub const MAX_TEMPLATE_BYTES: u64 = 4 * 1024 * 1024;
/// The size limit for verbatim sources.
pub const MAX_VERBATIM_BYTES: u64 = 16 * 1024 * 1024;

/// The MiniJinja environment.
pub struct TemplateEngine {
    env: engine::Environment,
}

/// Resource limits for rendering (§2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderLimits {
    /// Instructions per render.
    pub fuel: u64,
    /// Depth of macro calls and nested blocks.
    pub recursion_limit: usize,
    /// Bytes of output per render.
    pub max_output_bytes: u64,
}

impl Default for RenderLimits {
    fn default() -> Self {
        Self {
            fuel: 10_000_000,
            recursion_limit: 100,
            max_output_bytes: 16 * 1024 * 1024,
        }
    }
}

impl TemplateEngine {
    pub fn new(limits: RenderLimits) -> Self {
        Self {
            env: engine::Environment::new(limits),
        }
    }

    pub fn compile(
        &self,
        text: TemplateText,
        diags: &mut Diagnostics,
    ) -> Checked<CompiledTemplate> {
        engine::compile(&self.env, text, diags).map(|inner| CompiledTemplate { inner })
    }

    /// The global names of a template: `host` and the registered functions
    /// (§5.5 restricts module names against them).
    pub fn global_names() -> &'static [&'static str] {
        engine::GLOBAL_NAMES
    }
}

/// Template text and where it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct TemplateText {
    pub origin: Origin,
    pub text: String,
    pub observation: Option<Observation>,
}

/// Metadata, references, and the compiled template.
#[derive(Debug)]
pub struct CompiledTemplate {
    inner: engine::Compiled,
}

impl CompiledTemplate {
    pub fn meta(&self) -> &TemplateMeta {
        engine::meta(&self.inner)
    }

    pub fn references(&self) -> &References {
        engine::references(&self.inner)
    }

    /// References to modules, fields, or `host` attributes that `modules`
    /// does not have, with their lines (USE-003).
    pub fn unknown_references(&self, modules: &ModuleSet) -> Vec<UnknownReference> {
        engine::unknown_references(&self.inner, modules)
    }

    pub fn render(&self, values: &TemplateValues, diags: &mut Diagnostics) -> Checked<Vec<u8>> {
        engine::render(&self.inner, values, diags)
    }
}

/// Template metadata (§5.9).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TemplateMeta {
    /// C1 `targetProgram`
    pub program: Option<String>,
    /// C1 `targetFormatVersion`
    pub format_version: Option<String>,
    pub requires: BTreeMap<ModuleName, Located<Vec<u32>>>,
}

/// The static references of a template (§2.3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct References {
    /// References such as `theme.foreground`.
    pub fields: BTreeSet<FieldRef>,
    /// References to a module name alone.
    pub whole_modules: BTreeSet<ModuleName>,
}

impl References {
    /// A field of the module, or the whole module.
    pub fn mentions_module(&self, m: &ModuleName) -> bool {
        self.whole_modules.contains(m) || self.fields.iter().any(|f| f.module == *m)
    }

    /// The field, or its whole module.
    pub fn mentions_field(&self, f: &FieldRef) -> bool {
        self.fields.contains(f) || self.whole_modules.contains(&f.module)
    }
}

/// A reference that the module set does not declare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownReference {
    /// The dotted path as written, such as `theme.forground`.
    pub path: String,
    /// Each place the path appears in the template; empty when none was
    /// found and only the template is known.
    pub at: Vec<SourceLocation>,
}

/// The values a template sees: every declared field of every module, `None`
/// for optional fields with no value, and the host attributes.
///
/// The constructor is `pub(crate)`; only `PreflightChecker::check_inputs`
/// calls it (§11.3).
#[derive(Debug, Clone, PartialEq)]
pub struct TemplateValues {
    modules: BTreeMap<ModuleName, BTreeMap<FieldName, Option<FieldValue>>>,
    host: HostValues,
}

/// `host.os`, `host.hostname`, and `host.tags`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostValues {
    pub os: Platform,
    pub hostname: String,
    pub tags: BTreeSet<Tag>,
}

impl TemplateValues {
    #[allow(dead_code, reason = "PreflightChecker::check_inputs will call it")]
    pub(crate) fn new(
        modules: BTreeMap<ModuleName, BTreeMap<FieldName, Option<FieldValue>>>,
        host: HostValues,
    ) -> Self {
        Self { modules, host }
    }

    /// The value of a field; `Some(None)` for an optional field with no
    /// value, `None` when the field is not declared.
    pub fn get(&self, field: &FieldRef) -> Option<Option<&FieldValue>> {
        self.modules
            .get(&field.module)?
            .get(&field.field)
            .map(Option::as_ref)
    }

    pub fn modules(
        &self,
    ) -> impl Iterator<Item = (&ModuleName, &BTreeMap<FieldName, Option<FieldValue>>)> {
        self.modules.iter()
    }

    pub fn host(&self) -> &HostValues {
        &self.host
    }
}

/// Reads and compiles templates and reads verbatim sources from the source
/// directory.
pub struct SourceLoader<'a> {
    fs: &'a dyn FsObserve,
    layout: &'a Layout,
    engine: &'a TemplateEngine,
}

impl<'a> SourceLoader<'a> {
    pub fn new(fs: &'a dyn FsObserve, layout: &'a Layout, engine: &'a TemplateEngine) -> Self {
        Self { fs, layout, engine }
    }

    /// Reads and compiles a template, or reads a verbatim source.
    /// `budget_remaining` is what is left of the batch memory budget and
    /// limits only verbatim sources; pass `None` when no batch budget
    /// applies (§4.5).
    pub fn load(
        &self,
        output: &OutputDefinition,
        budget_remaining: Option<u64>,
        diags: &mut Diagnostics,
    ) -> Checked<LoadedSource> {
        loader::load(self, output, budget_remaining, diags)
    }

    /// Only the references. A verbatim copy does not open its source (04
    /// A9) and has empty references.
    pub fn references(
        &self,
        output: &OutputDefinition,
        diags: &mut Diagnostics,
    ) -> Checked<References> {
        loader::references(self, output, diags)
    }
}

#[derive(Debug)]
pub enum LoadedSource {
    Template(CompiledTemplate),
    Verbatim {
        bytes: Vec<u8>,
        observation: Observation,
    },
}
