//! The four override layers and where each value came from (SDS §4.4, C2).

mod resolver;
#[cfg(any(test, feature = "test-support"))]
mod testing;

use std::collections::{BTreeMap, BTreeSet};

use crate::config::{EffectiveConfig, LocalSettings, RawValue};
use crate::diag::{Diagnostics, Located, SourceLocation};
use crate::host::HostContext;
use crate::name::FieldRef;

#[cfg(any(test, feature = "test-support"))]
pub use testing::ResolvedValuesBuilder;

pub struct ValueResolver;

impl ValueResolver {
    pub fn resolve(
        config: &EffectiveConfig,
        host: &HostContext,
        local: &LocalSettings,
        diags: &mut Diagnostics,
    ) -> ResolvedValues {
        resolver::resolve(config, host, local, diags)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    BuiltinDefault = 1,
    UserModule = 2,
    Profile = 3,
    Local = 4,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ValueSource {
    pub layer: Layer,
    /// `Origin::Builtin` for built-in defaults.
    pub at: SourceLocation,
    /// The rule, for the profile layer.
    pub rule: Option<RuleId>,
}

/// Identifies a profile rule. `id` is the user's name and does not change
/// when rules are inserted before it; `declared_at` is only a position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleId {
    pub id: Option<String>,
    pub declared_at: SourceLocation,
}

/// A value and its source. Only `ValueResolver` builds one.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    value: Located<RawValue>,
    source: ValueSource,
    /// Lower-layer settings that a higher layer replaced, highest first.
    overridden: Vec<ValueSource>,
}

impl Resolved {
    pub fn value(&self) -> &Located<RawValue> {
        &self.value
    }

    pub fn source(&self) -> &ValueSource {
        &self.source
    }

    pub fn overridden(&self) -> &[ValueSource] {
        &self.overridden
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResolvedValues {
    values: BTreeMap<FieldRef, Resolved>,
    /// Fields set twice in the same layer.
    conflicted: BTreeSet<FieldRef>,
}

impl ResolvedValues {
    pub fn get(&self, field: &FieldRef) -> Option<&Resolved> {
        self.values.get(field)
    }

    pub fn is_conflicted(&self, field: &FieldRef) -> bool {
        self.conflicted.contains(field)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&FieldRef, &Resolved)> {
        self.values.iter()
    }
}
