//! Configuration files and their data types (SDS §4.2, §4.3, C1, C2).
//!
//! This file is frozen: it holds the public types and signatures. The
//! bodies live in `loader.rs`, `profile.rs`, `value.rs`, `schema.rs`, and
//! `builtin.rs`.

pub mod builtin;
mod dup_scan;
mod loader;
mod local;
mod manifest;
mod module;
mod parse;
mod profile;
mod profile_loader;
pub mod schema;
#[cfg(any(test, feature = "test-support"))]
mod testing;
mod value;

use std::collections::{BTreeMap, BTreeSet};

use crate::diag::{Checked, Diagnostics, Located, Origin, SourceLocation};
use crate::host::{HostContext, Platform};
use crate::layout::Layout;
use crate::name::{FieldName, FieldRef, ModuleName, OutputName, Permissions, Tag};
use crate::path::{HomePath, RawPath, SourceRelPath};
use crate::ports::{FsObserve, Observation};

pub use builtin::BuiltinTemplate;
#[cfg(any(test, feature = "test-support"))]
pub use testing::EffectiveConfigBuilder;

/// Everything read from the source directory, merged with the built-in
/// declarations.
#[derive(Debug, Clone)]
pub struct EffectiveConfig {
    pub manifest: Manifest,
    pub modules: ModuleSet,
    pub profile: Profile,
    /// Override layer 2: `[values.*]` in `modules/`.
    pub assignments: Vec<Assignment>,
    pub manifest_file: Option<LoadedFile>,
    /// Files that could not be read completely.
    broken: BTreeSet<Origin>,
    /// Outputs left out of the manifest because of errors.
    declared_with_errors: BTreeSet<OutputName>,
}

impl EffectiveConfig {
    pub fn is_complete(&self) -> bool {
        self.broken.is_empty()
    }

    /// Also true for outputs that errors kept out of the manifest, to avoid
    /// a follow-on "no such output" warning.
    pub fn is_declared(&self, name: &OutputName) -> bool {
        self.manifest.get(name).is_some()
            || self.manifest.removed_builtins.contains_key(name)
            || self.declared_with_errors.contains(name)
    }
}

/// A file read through `FsObserve`, kept so that management and
/// initialization can check its version when they replace it (§6.3).
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedFile {
    pub origin: Origin,
    pub text: String,
    pub observation: Observation,
}

#[derive(Debug, Clone, Default)]
pub struct Manifest {
    /// The effective outputs after merging built-in declarations and
    /// overrides.
    outputs: BTreeMap<OutputName, OutputDefinition>,
    /// Built-in outputs with `removed = true` (§5.13).
    removed_builtins: BTreeMap<OutputName, SourceLocation>,
    /// Outputs that errors kept out of `outputs`, with the platforms whose
    /// merged `target` was valid; invalid platforms are `None` (§4.3).
    broken_targets: BTreeMap<OutputName, PlatformTargets>,
}

impl Manifest {
    pub fn get(&self, name: &OutputName) -> Option<&OutputDefinition> {
        self.outputs.get(name)
    }

    /// Sorted by name.
    pub fn outputs(&self) -> impl Iterator<Item = &OutputDefinition> {
        self.outputs.values()
    }

    pub fn removed_builtins(&self) -> impl Iterator<Item = (&OutputName, &SourceLocation)> {
        self.removed_builtins.iter()
    }

    /// Only for the target checks (§4.6, §4.12), so that one preflight
    /// still reports collisions with an output that has other errors
    /// (USE-004). Not for planning or queries.
    pub fn broken_targets(&self) -> impl Iterator<Item = (&OutputName, &PlatformTargets)> {
        self.broken_targets.iter()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutputDefinition {
    pub name: OutputName,
    pub kind: OutputKind,
    /// The `[outputs.x]` or `[builtin.x]` header; `Origin::Builtin` for a
    /// built-in output that is not overridden.
    pub declared_at: SourceLocation,
    pub source: Located<SourceSpec>,
    pub targets: PlatformTargets,
    pub ownership: Located<Ownership>,
    pub permissions: Option<Located<Permissions>>,
    pub takeover: Located<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputKind {
    Builtin,
    BuiltinOverridden,
    User,
}

/// A template or a verbatim copy; exactly one of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceSpec {
    Template(TemplateRef),
    Verbatim(SourceRelPath),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplateRef {
    Builtin(BuiltinTemplate),
    User(SourceRelPath),
}

/// FR-MAN-012, FR-MAN-013
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ownership {
    Full,
    CreateOnly,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlatformTargets {
    linux: Option<Located<RawPath>>,
    macos: Option<Located<RawPath>>,
    windows: Option<Located<RawPath>>,
}

impl PlatformTargets {
    pub fn new(
        linux: Option<Located<RawPath>>,
        macos: Option<Located<RawPath>>,
        windows: Option<Located<RawPath>>,
    ) -> Self {
        Self {
            linux,
            macos,
            windows,
        }
    }

    pub fn get(&self, platform: Platform) -> Option<&Located<RawPath>> {
        match platform {
            Platform::Linux => self.linux.as_ref(),
            Platform::Macos => self.macos.as_ref(),
            Platform::Windows => self.windows.as_ref(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ModuleSet {
    modules: BTreeMap<ModuleName, ModuleDecl>,
}

impl ModuleSet {
    pub fn new(modules: impl IntoIterator<Item = ModuleDecl>) -> Self {
        Self {
            modules: modules.into_iter().map(|m| (m.name.clone(), m)).collect(),
        }
    }

    pub fn get(&self, name: &ModuleName) -> Option<&ModuleDecl> {
        self.modules.get(name)
    }

    pub fn field(&self, r: &FieldRef) -> Option<&FieldDecl> {
        self.modules.get(&r.module)?.fields.get(&r.field)
    }

    pub fn iter(&self) -> impl Iterator<Item = &ModuleDecl> {
        self.modules.values()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModuleDecl {
    pub name: ModuleName,
    pub builtin: bool,
    /// FR-TPL-004
    pub version: Option<u32>,
    pub fields: BTreeMap<FieldName, FieldDecl>,
    pub declared_at: SourceLocation,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldDecl {
    pub name: FieldName,
    pub ty: FieldType,
    pub required: bool,
    pub description: Option<String>,
    /// Only built-in modules have defaults (§5.6).
    pub default: Option<FieldValue>,
    pub declared_at: SourceLocation,
}

/// A field type (§5.5). `List` items and `Map` values are field types too.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldType {
    String,
    Integer {
        min: Option<i64>,
        max: Option<i64>,
    },
    Decimal {
        min: Option<f64>,
        max: Option<f64>,
    },
    Boolean,
    Color,
    Enum {
        options: Vec<String>,
    },
    List {
        items: Box<FieldType>,
        min_items: Option<usize>,
        max_items: Option<usize>,
    },
    Map {
        keys: KeyFormat,
        values: Box<FieldType>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyFormat {
    Identifier,
    Word,
}

impl FieldType {
    /// The §5.5 checks and normalization, such as lowercasing colors.
    pub fn check(&self, raw: &Located<RawValue>) -> Result<FieldValue, Violation> {
        value::check(self, raw)
    }
}

/// A value from a configuration file, not yet checked against a field
/// declaration. Holds no `toml_edit` types.
#[derive(Debug, Clone, PartialEq)]
pub enum RawValue {
    String(String),
    Integer(i64),
    Float(f64),
    Boolean(bool),
    Datetime(String),
    Array(Vec<Located<RawValue>>),
    Table(BTreeMap<String, Located<RawValue>>),
}

/// A value that passed [`FieldType::check`].
#[derive(Debug, Clone, PartialEq)]
pub enum FieldValue {
    String(String),
    Integer(i64),
    Decimal(f64),
    Boolean(bool),
    Color([u8; 3]),
    Enum(String),
    List(Vec<FieldValue>),
    Map(BTreeMap<String, FieldValue>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Violation {
    /// The offending value; for a list element or map value, that element.
    pub at: SourceLocation,
    /// The path to the element, such as `ansi[3]` or `env.EDITOR`.
    pub element: Vec<ElementKey>,
    /// The broken condition, such as "an integer from 1 to 72".
    pub condition: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ElementKey {
    Index(usize),
    Key(String),
}

/// One `module.field = value` setting.
#[derive(Debug, Clone, PartialEq)]
pub struct Assignment {
    pub field: FieldRef,
    /// Located at the value's line (FR-PLN-008).
    pub value: Located<RawValue>,
    /// The key's line, listed for duplicates (FR-PRF-012).
    pub key_at: SourceLocation,
}

/// `profile.toml`; empty when the file does not exist.
#[derive(Debug, Clone, Default)]
pub struct Profile {
    pub rules: Vec<ProfileRule>,
}

#[derive(Debug, Clone)]
pub struct ProfileRule {
    /// The user's rule name (§5.7), unique within the file.
    pub id: Option<String>,
    /// The position in the file, for display only (FR-PRF-011).
    pub index: usize,
    pub os: Option<Platform>,
    pub hostname: Option<String>,
    pub tags: BTreeSet<Tag>,
    pub enable: Vec<Located<OutputName>>,
    /// Override layer 3.
    pub values: Vec<Assignment>,
    /// The `[[rules]]` line.
    pub declared_at: SourceLocation,
}

impl ProfileRule {
    /// The same `os`, the same `hostname` ignoring ASCII case, and every
    /// tag among the local tags. Missing conditions do not restrict.
    pub fn matches(&self, host: &HostContext, local: &LocalSettings) -> bool {
        profile::matches(self, host, local)
    }
}

impl Profile {
    /// Every enabled output and the rules that enable it. Names not in the
    /// manifest are included; preflight warns about them.
    pub fn enabled(&self, host: &HostContext, local: &LocalSettings) -> EnabledOutputs {
        profile::enabled(self, host, local)
    }
}

/// Enabled outputs and the indexes of the rules that enable each.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnabledOutputs {
    by_output: BTreeMap<OutputName, Vec<usize>>,
}

impl EnabledOutputs {
    pub fn new(by_output: BTreeMap<OutputName, Vec<usize>>) -> Self {
        Self { by_output }
    }

    pub fn contains(&self, name: &OutputName) -> bool {
        self.by_output.contains_key(name)
    }

    /// The indexes of the rules that enable `name`.
    pub fn rules(&self, name: &OutputName) -> &[usize] {
        self.by_output.get(name).map_or(&[], Vec::as_slice)
    }

    /// Sorted by name.
    pub fn iter(&self) -> impl Iterator<Item = (&OutputName, &[usize])> {
        self.by_output.iter().map(|(n, r)| (n, r.as_slice()))
    }
}

/// `local.toml` (§5.8).
#[derive(Debug, Clone, Default)]
pub struct LocalSettings {
    pub source: Option<Located<RawPath>>,
    pub tags: BTreeSet<Tag>,
    /// Override layer 4.
    pub values: Vec<Assignment>,
    /// `None` when the file does not exist.
    pub file: Option<LoadedFile>,
}

/// Reads the local settings, the manifest, the profile, and user modules.
pub struct ConfigLoader<'a> {
    fs: &'a dyn FsObserve,
    host: &'a HostContext,
}

impl<'a> ConfigLoader<'a> {
    pub fn new(fs: &'a dyn FsObserve, host: &'a HostContext) -> Self {
        Self { fs, host }
    }

    /// Reads `<config>/local.toml`; empty settings when it does not exist.
    pub fn load_local(
        &self,
        config_dir: &HomePath,
        diags: &mut Diagnostics,
    ) -> Checked<LocalSettings> {
        loader::load_local(self, config_dir, diags)
    }

    /// Calls `Layout::config_dir`, `load_local`, and `Layout::resolve` in
    /// that order.
    pub fn load_layout(&self, diags: &mut Diagnostics) -> Checked<(LocalSettings, Layout)> {
        loader::load_layout(self, diags)
    }

    /// Reads the source directory. Always returns a result; the parts with
    /// errors are left out and recorded in `diags`.
    pub fn load(&self, layout: &Layout, diags: &mut Diagnostics) -> EffectiveConfig {
        loader::load(self, layout, diags)
    }
}

/// Parses manifest text without the filesystem. `ManifestService` uses it
/// to check edited text before writing.
pub fn parse_manifest(text: &str, origin: &Origin, diags: &mut Diagnostics) -> Checked<Manifest> {
    loader::parse_manifest(text, origin, diags)
}
