//! The override layer rules (SDS §4.4).

use std::collections::BTreeMap;

use super::{Layer, Resolved, ResolvedValues, RuleId, ValueSource};
use crate::config::{Assignment, EffectiveConfig, FieldValue, LocalSettings, RawValue};
use crate::diag::{Diagnostic, Diagnostics, Located, SourceLocation, Subject, codes};
use crate::host::HostContext;
use crate::name::FieldRef;

/// One setting of a field in one layer.
struct Setting {
    value: Located<RawValue>,
    source: ValueSource,
    /// Where the key is written, listed when the field is set twice.
    key_at: SourceLocation,
}

pub(super) fn resolve(
    config: &EffectiveConfig,
    host: &HostContext,
    local: &LocalSettings,
    diags: &mut Diagnostics,
) -> ResolvedValues {
    // Every setting of every field, grouped by layer.
    let mut by_field: BTreeMap<FieldRef, BTreeMap<Layer, Vec<Setting>>> = BTreeMap::new();
    let mut add = |field: &FieldRef, layer: Layer, setting: Setting| {
        by_field
            .entry(field.clone())
            .or_default()
            .entry(layer)
            .or_default()
            .push(setting);
    };

    for module in config.modules.iter().filter(|m| m.builtin) {
        for decl in module.fields.values() {
            let Some(default) = &decl.default else {
                continue;
            };
            let field = FieldRef {
                module: module.name.clone(),
                field: decl.name.clone(),
            };
            let at = decl.declared_at.clone();
            let setting = Setting {
                value: Located::new(to_raw(default, &at), at.clone()),
                source: ValueSource {
                    layer: Layer::BuiltinDefault,
                    at: at.clone(),
                    rule: None,
                },
                key_at: at,
            };
            add(&field, Layer::BuiltinDefault, setting);
        }
    }

    let assigned = |a: &Assignment, layer: Layer, rule: Option<RuleId>| Setting {
        value: a.value.clone(),
        source: ValueSource {
            layer,
            at: a.value.at.clone(),
            rule,
        },
        key_at: a.key_at.clone(),
    };
    for a in &config.assignments {
        add(
            &a.field,
            Layer::UserModule,
            assigned(a, Layer::UserModule, None),
        );
    }
    for rule in config
        .profile
        .rules
        .iter()
        .filter(|r| r.matches(host, local))
    {
        let id = RuleId {
            id: rule.id.clone(),
            declared_at: rule.declared_at.clone(),
        };
        for a in &rule.values {
            add(
                &a.field,
                Layer::Profile,
                assigned(a, Layer::Profile, Some(id.clone())),
            );
        }
    }
    for a in &local.values {
        add(&a.field, Layer::Local, assigned(a, Layer::Local, None));
    }

    let mut out = ResolvedValues::default();
    for (field, layers) in by_field {
        let mut conflicted = false;
        for (layer, settings) in &layers {
            if settings.len() > 1 {
                conflicted = true;
                report_duplicate(&field, *layer, settings, diags);
            }
        }
        if conflicted {
            // No final value: preflight must not also report it as missing,
            // and queries must not present one (§4.4, §4.9).
            out.conflicted.insert(field);
            continue;
        }
        // Each layer now has exactly one setting; the highest wins.
        let mut sources = layers.into_values().rev().filter_map(|mut s| s.pop());
        let Some(winner) = sources.next() else {
            continue;
        };
        let overridden = sources.map(|s| s.source).collect();
        out.values.insert(
            field,
            Resolved {
                value: winner.value,
                source: winner.source,
                overridden,
            },
        );
    }
    out
}

/// FR-PRF-012: lists every place, in a fixed order so the report does not
/// depend on file or rule order (FR-PRF-011).
fn report_duplicate(field: &FieldRef, layer: Layer, settings: &[Setting], diags: &mut Diagnostics) {
    let mut places: Vec<&SourceLocation> = settings.iter().map(|s| &s.key_at).collect();
    places.sort();
    let mut d = Diagnostic::new(
        codes::VALUES_DUPLICATE,
        format!(
            "{field} is set {} times in the {} layer",
            settings.len(),
            layer_name(layer)
        ),
    )
    .with_subject(Subject::Field(field.clone()))
    .with_hint("keep one setting; values in the same layer do not override each other");
    if let Some((first, rest)) = places.split_first() {
        d = d.with_primary((*first).clone());
        for at in rest {
            d = d.with_related((*at).clone(), "also set here");
        }
    }
    diags.error(d);
}

fn layer_name(layer: Layer) -> &'static str {
    match layer {
        Layer::BuiltinDefault => "built-in default",
        Layer::UserModule => "user module",
        Layer::Profile => "profile",
        Layer::Local => "local settings",
    }
}

/// A built-in default as a configuration value, so that every layer has
/// the same type. Colors use the `#rrggbb` form they were written in.
fn to_raw(value: &FieldValue, at: &SourceLocation) -> RawValue {
    let located = |v: &FieldValue| Located::new(to_raw(v, at), at.clone());
    match value {
        FieldValue::String(s) | FieldValue::Enum(s) => RawValue::String(s.clone()),
        FieldValue::Integer(i) => RawValue::Integer(*i),
        FieldValue::Decimal(d) => RawValue::Float(*d),
        FieldValue::Boolean(b) => RawValue::Boolean(*b),
        FieldValue::Color([r, g, b]) => RawValue::String(format!("#{r:02x}{g:02x}{b:02x}")),
        FieldValue::List(items) => RawValue::Array(items.iter().map(located).collect()),
        FieldValue::Map(map) => {
            RawValue::Table(map.iter().map(|(k, v)| (k.clone(), located(v))).collect())
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use super::*;
    use crate::config::{FieldDecl, FieldType, ModuleDecl, ProfileRule};
    use crate::diag::Origin;
    use crate::host::Platform;
    use crate::path::SourceRelPath;
    use crate::resolve::ValueResolver;

    fn host() -> HostContext {
        HostContext::new(
            Platform::Linux,
            "box".into(),
            PathBuf::from("/home/u"),
            Vec::new(),
        )
    }

    fn file(name: &str, line: u32) -> SourceLocation {
        SourceLocation::at(Origin::Source(SourceRelPath::parse(name).unwrap()), line, 1)
    }

    fn assign(field: &str, value: i64, at: SourceLocation) -> Assignment {
        Assignment {
            field: field.parse().unwrap(),
            value: Located::new(RawValue::Integer(value), at.clone()),
            key_at: at,
        }
    }

    fn builtin_font() -> ModuleDecl {
        let at = SourceLocation::new(Origin::Builtin("builtin:modules"));
        let size = FieldDecl {
            name: "size".parse().unwrap(),
            ty: FieldType::Decimal {
                min: None,
                max: None,
            },
            required: true,
            description: None,
            default: Some(FieldValue::Decimal(12.0)),
            declared_at: at.clone(),
        };
        ModuleDecl {
            name: "font".parse().unwrap(),
            builtin: true,
            version: Some(1),
            fields: [(size.name.clone(), size)].into(),
            declared_at: at,
        }
    }

    fn rule(
        index: usize,
        id: Option<&str>,
        os: Option<Platform>,
        values: Vec<Assignment>,
    ) -> ProfileRule {
        ProfileRule {
            id: id.map(str::to_owned),
            index,
            os,
            hostname: None,
            tags: BTreeSet::new(),
            enable: Vec::new(),
            values,
            declared_at: file("profile.toml", index as u32 * 10 + 1),
        }
    }

    fn local(values: Vec<Assignment>) -> LocalSettings {
        LocalSettings {
            source: None,
            tags: BTreeSet::new(),
            values,
            file: None,
        }
    }

    fn size() -> FieldRef {
        "font.size".parse().unwrap()
    }

    #[test]
    fn builtin_default_is_layer_one() {
        let config = EffectiveConfig::builder().module(builtin_font()).build();
        let mut diags = Diagnostics::new();
        let values = ValueResolver::resolve(&config, &host(), &local(vec![]), &mut diags);
        let r = values.get(&size()).unwrap();
        assert_eq!(r.source().layer, Layer::BuiltinDefault);
        assert_eq!(r.value().value, RawValue::Float(12.0));
        assert!(r.overridden().is_empty());
        assert!(diags.is_empty());
    }

    #[test]
    fn highest_layer_wins_and_lower_layers_are_listed_highest_first() {
        let config = EffectiveConfig::builder()
            .module(builtin_font())
            .assignment(assign("font.size", 13, file("modules/a.toml", 2)))
            .rule(rule(
                0,
                Some("work"),
                None,
                vec![assign("font.size", 14, file("profile.toml", 3))],
            ))
            .build();
        let local = local(vec![assign("font.size", 15, file("local.toml", 1))]);
        let mut diags = Diagnostics::new();
        let values = ValueResolver::resolve(&config, &host(), &local, &mut diags);
        let r = values.get(&size()).unwrap();
        assert_eq!(r.value().value, RawValue::Integer(15));
        assert_eq!(r.source().layer, Layer::Local);
        let layers: Vec<Layer> = r.overridden().iter().map(|s| s.layer).collect();
        assert_eq!(
            layers,
            [Layer::Profile, Layer::UserModule, Layer::BuiltinDefault]
        );
        assert_eq!(
            r.overridden()[0].rule.as_ref().unwrap().id.as_deref(),
            Some("work")
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn rules_that_do_not_match_are_ignored() {
        let config = EffectiveConfig::builder()
            .rule(rule(
                0,
                None,
                Some(Platform::Windows),
                vec![assign("font.size", 14, file("profile.toml", 3))],
            ))
            .build();
        let mut diags = Diagnostics::new();
        let values = ValueResolver::resolve(&config, &host(), &local(vec![]), &mut diags);
        assert!(values.get(&size()).is_none());
        assert!(diags.is_empty());
    }

    #[test]
    fn same_layer_duplicates_are_errors_and_give_no_value() {
        for config in [
            EffectiveConfig::builder()
                .assignment(assign("font.size", 13, file("modules/a.toml", 2)))
                .assignment(assign("font.size", 14, file("modules/b.toml", 5)))
                .build(),
            EffectiveConfig::builder()
                .rule(rule(
                    0,
                    None,
                    None,
                    vec![assign("font.size", 13, file("profile.toml", 3))],
                ))
                .rule(rule(
                    1,
                    None,
                    Some(Platform::Linux),
                    vec![assign("font.size", 14, file("profile.toml", 13))],
                ))
                .build(),
        ] {
            let mut diags = Diagnostics::new();
            let values = ValueResolver::resolve(&config, &host(), &local(vec![]), &mut diags);
            assert!(values.get(&size()).is_none());
            assert!(values.is_conflicted(&size()));
            let d = diags.iter().next().unwrap();
            assert_eq!(d.code, codes::VALUES_DUPLICATE);
            assert!(d.primary.is_some());
            assert_eq!(d.related.len(), 1);
        }
    }

    #[test]
    fn a_duplicate_below_the_winner_still_blocks_the_value() {
        let config = EffectiveConfig::builder()
            .assignment(assign("font.size", 13, file("modules/a.toml", 2)))
            .assignment(assign("font.size", 14, file("modules/b.toml", 5)))
            .build();
        let local = local(vec![assign("font.size", 15, file("local.toml", 1))]);
        let mut diags = Diagnostics::new();
        let values = ValueResolver::resolve(&config, &host(), &local, &mut diags);
        assert!(values.is_conflicted(&size()));
        assert!(diags.has_errors());
    }

    #[test]
    fn result_does_not_depend_on_order() {
        let a = assign("font.size", 13, file("modules/a.toml", 2));
        let b = assign("font.size", 14, file("modules/b.toml", 5));
        let run = |first: &Assignment, second: &Assignment| {
            let config = EffectiveConfig::builder()
                .assignment(first.clone())
                .assignment(second.clone())
                .build();
            let mut diags = Diagnostics::new();
            let values = ValueResolver::resolve(&config, &host(), &local(vec![]), &mut diags);
            (values, diags.iter().cloned().collect::<Vec<_>>())
        };
        assert_eq!(run(&a, &b), run(&b, &a));
    }

    #[test]
    fn colors_and_lists_become_raw_values() {
        let at = SourceLocation::new(Origin::Builtin("builtin:modules"));
        let value = FieldValue::List(vec![FieldValue::Color([0xcd, 0, 0x0e])]);
        match to_raw(&value, &at) {
            RawValue::Array(items) => {
                assert_eq!(items[0].value, RawValue::String("#cd000e".into()));
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}
