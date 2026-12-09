//! `EffectiveConfig` builder for tests (feature `test-support`).

use std::collections::BTreeSet;

use super::{
    Assignment, EffectiveConfig, LoadedFile, Manifest, ModuleDecl, ModuleSet, OutputDefinition,
    PlatformTargets, Profile, ProfileRule,
};
use crate::diag::{Origin, SourceLocation};
use crate::name::OutputName;

/// Builds an [`EffectiveConfig`] without reading files.
#[derive(Debug, Default)]
pub struct EffectiveConfigBuilder {
    manifest: Manifest,
    modules: Vec<ModuleDecl>,
    profile: Profile,
    assignments: Vec<Assignment>,
    manifest_file: Option<LoadedFile>,
    broken: BTreeSet<Origin>,
    declared_with_errors: BTreeSet<OutputName>,
}

impl EffectiveConfigBuilder {
    pub fn output(mut self, def: OutputDefinition) -> Self {
        self.manifest.outputs.insert(def.name.clone(), def);
        self
    }

    pub fn removed_builtin(mut self, name: OutputName, at: SourceLocation) -> Self {
        self.manifest.removed_builtins.insert(name, at);
        self
    }

    pub fn module(mut self, decl: ModuleDecl) -> Self {
        self.modules.push(decl);
        self
    }

    pub fn rule(mut self, rule: ProfileRule) -> Self {
        self.profile.rules.push(rule);
        self
    }

    pub fn assignment(mut self, a: Assignment) -> Self {
        self.assignments.push(a);
        self
    }

    pub fn manifest_file(mut self, file: LoadedFile) -> Self {
        self.manifest_file = Some(file);
        self
    }

    /// Marks a file as not completely read, so `is_complete` is false.
    pub fn broken(mut self, origin: Origin) -> Self {
        self.broken.insert(origin);
        self
    }

    /// An output that errors kept out of the manifest. `origin` is the file
    /// with those errors, so `is_complete` is false (§4.3).
    pub fn declared_with_errors(mut self, name: OutputName, origin: Origin) -> Self {
        self.declared_with_errors.insert(name);
        self.broken.insert(origin);
        self
    }

    /// An output that errors kept out of the manifest, with the platforms
    /// whose `target` was valid. Like `declared_with_errors`, `origin` is
    /// the file with those errors.
    pub fn broken_target(
        mut self,
        name: OutputName,
        targets: PlatformTargets,
        origin: Origin,
    ) -> Self {
        self.manifest.broken_targets.insert(name.clone(), targets);
        self.declared_with_errors(name, origin)
    }

    pub fn build(self) -> EffectiveConfig {
        EffectiveConfig {
            manifest: self.manifest,
            modules: ModuleSet::new(self.modules),
            profile: self.profile,
            assignments: self.assignments,
            manifest_file: self.manifest_file,
            broken: self.broken,
            declared_with_errors: self.declared_with_errors,
        }
    }
}

impl EffectiveConfig {
    pub fn builder() -> EffectiveConfigBuilder {
        EffectiveConfigBuilder::default()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::config::{OutputKind, Ownership, PlatformTargets, SourceSpec};
    use crate::diag::Located;
    use crate::path::SourceRelPath;

    #[test]
    fn effective_config_builder_builds_complete_and_broken_configs() {
        let at = SourceLocation::new(Origin::Builtin("builtin:test"));
        let name: OutputName = "gitconfig".parse().unwrap();
        let def = OutputDefinition {
            name: name.clone(),
            kind: OutputKind::User,
            declared_at: at.clone(),
            source: Located::new(
                SourceSpec::Verbatim(SourceRelPath::parse("files/gitconfig").unwrap()),
                at.clone(),
            ),
            targets: PlatformTargets::default(),
            ownership: Located::new(Ownership::Full, at.clone()),
            permissions: None,
            takeover: Located::new(false, at.clone()),
        };
        let config = EffectiveConfig::builder().output(def).build();
        assert!(config.is_complete());
        assert!(config.is_declared(&name));
        assert_eq!(config.manifest.outputs().count(), 1);

        let hidden: OutputName = "broken".parse().unwrap();
        let config = EffectiveConfig::builder()
            .declared_with_errors(hidden.clone(), Origin::Builtin("builtin:test"))
            .build();
        assert!(!config.is_complete());
        assert!(config.is_declared(&hidden));
        assert!(config.manifest.get(&hidden).is_none());
        assert_eq!(config.manifest.broken_targets().count(), 0);
    }

    #[test]
    fn broken_target_keeps_the_target_out_of_the_outputs() {
        let name: OutputName = "app".parse().unwrap();
        // The loader leaves out outputs with no usable target on any
        // platform (§4.3). Use a real target once `RawPath::parse` exists.
        let targets = PlatformTargets::default();
        let config = EffectiveConfig::builder()
            .broken_target(
                name.clone(),
                targets.clone(),
                Origin::Builtin("builtin:test"),
            )
            .build();
        assert!(!config.is_complete());
        assert!(config.is_declared(&name));
        assert!(config.manifest.get(&name).is_none());
        assert_eq!(config.manifest.outputs().count(), 0);
        let kept: Vec<_> = config.manifest.broken_targets().collect();
        assert_eq!(kept, vec![(&name, &targets)]);
    }
}
