//! `ResolvedValues` builder for tests (feature `test-support`).

use super::{Resolved, ResolvedValues, ValueSource};
use crate::config::RawValue;
use crate::diag::Located;
use crate::name::FieldRef;

/// Builds [`ResolvedValues`] without running `ValueResolver`.
#[derive(Debug, Default)]
pub struct ResolvedValuesBuilder {
    values: ResolvedValues,
}

impl ResolvedValuesBuilder {
    /// Sets `field` to `value` from `source`, with the lower-layer settings
    /// in `overridden` (highest first).
    pub fn value(
        mut self,
        field: FieldRef,
        value: Located<RawValue>,
        source: ValueSource,
        overridden: Vec<ValueSource>,
    ) -> Self {
        self.values.values.insert(
            field,
            Resolved {
                value,
                source,
                overridden,
            },
        );
        self
    }

    /// Marks `field` as set twice in one layer.
    pub fn conflicted(mut self, field: FieldRef) -> Self {
        self.values.conflicted.insert(field);
        self
    }

    pub fn build(self) -> ResolvedValues {
        self.values
    }
}

impl ResolvedValues {
    pub fn builder() -> ResolvedValuesBuilder {
        ResolvedValuesBuilder::default()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::diag::{Origin, SourceLocation};
    use crate::resolve::Layer;

    #[test]
    fn resolved_values_builder_keeps_sources_and_conflicts() {
        let at = SourceLocation::at(Origin::Builtin("builtin:test"), 3, 1);
        let field: FieldRef = "theme.foreground".parse().unwrap();
        let other: FieldRef = "theme.background".parse().unwrap();
        let source = |layer| ValueSource {
            layer,
            at: at.clone(),
            rule: None,
        };
        let values = ResolvedValues::builder()
            .value(
                field.clone(),
                Located::new(RawValue::String("#ffffff".into()), at.clone()),
                source(Layer::Local),
                vec![source(Layer::BuiltinDefault)],
            )
            .conflicted(other.clone())
            .build();
        let resolved = values.get(&field).unwrap();
        assert_eq!(resolved.source().layer, Layer::Local);
        assert_eq!(resolved.overridden().len(), 1);
        assert!(values.is_conflicted(&other));
        assert!(!values.is_conflicted(&field));
    }
}
