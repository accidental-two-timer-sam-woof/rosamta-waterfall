//! `LoadedSource` and `TemplateValues` builders for tests (feature
//! `test-support`).

use std::collections::BTreeMap;

use super::{
    CompiledTemplate, HostValues, LoadedSource, References, TemplateMeta, TemplateValues, engine,
};
use crate::config::FieldValue;
use crate::name::{FieldName, ModuleName};
use crate::ports::Observation;

impl TemplateValues {
    /// Values that did not go through `PreflightChecker::check_inputs`.
    pub fn for_tests(
        modules: BTreeMap<ModuleName, BTreeMap<FieldName, Option<FieldValue>>>,
        host: HostValues,
    ) -> Self {
        Self::new(modules, host)
    }
}

impl LoadedSource {
    /// A compiled template with the given metadata and references. It
    /// cannot be rendered.
    pub fn template_for_tests(meta: TemplateMeta, references: References) -> Self {
        Self::Template(CompiledTemplate {
            inner: engine::compiled_for_tests(meta, references),
        })
    }

    pub fn verbatim_for_tests(bytes: Vec<u8>, observation: Observation) -> Self {
        Self::Verbatim { bytes, observation }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::name::FieldRef;
    use crate::path::HomePath;

    #[test]
    fn loaded_source_builders_expose_meta_and_references() {
        let field: FieldRef = "theme.foreground".parse().unwrap();
        let mut references = References::default();
        references.fields.insert(field.clone());
        let source = LoadedSource::template_for_tests(TemplateMeta::default(), references);
        let LoadedSource::Template(compiled) = &source else {
            panic!("expected a template");
        };
        assert!(compiled.references().mentions_field(&field));
        assert!(compiled.references().mentions_module(&field.module));
        assert_eq!(compiled.meta(), &TemplateMeta::default());

        let at = HomePath::parse(".local/share/rosamta/files/x").unwrap();
        let verbatim = LoadedSource::verbatim_for_tests(
            b"x".to_vec(),
            Observation::missing_for_tests(at, vec![]),
        );
        assert!(matches!(verbatim, LoadedSource::Verbatim { ref bytes, .. } if bytes == b"x"));
    }
}
