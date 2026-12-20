//! Field value checks (SDS §5.5).

use super::{ElementKey, FieldType, FieldValue, KeyFormat, RawValue, Violation};
use crate::diag::Located;

pub(super) fn check(ty: &FieldType, raw: &Located<RawValue>) -> Result<FieldValue, Violation> {
    check_element(ty, raw, &mut Vec::new())
}

/// Checks `raw` against `ty`. `path` names the element inside the field
/// value, and is the `element` of any violation.
fn check_element(
    ty: &FieldType,
    raw: &Located<RawValue>,
    path: &mut Vec<ElementKey>,
) -> Result<FieldValue, Violation> {
    let fail = |path: &[ElementKey], condition: String| Violation {
        at: raw.at.clone(),
        element: path.to_vec(),
        condition,
    };
    let value = &raw.value;
    match ty {
        FieldType::String => match value {
            RawValue::String(s) if !s.is_empty() => Ok(FieldValue::String(s.clone())),
            _ => Err(fail(path, describe(ty))),
        },
        FieldType::Integer { min, max } => match value {
            RawValue::Integer(n) if min.is_none_or(|m| *n >= m) && max.is_none_or(|m| *n <= m) => {
                Ok(FieldValue::Integer(*n))
            }
            _ => Err(fail(path, describe(ty))),
        },
        FieldType::Decimal { min, max } => {
            let number = match value {
                RawValue::Float(f) => Some(*f),
                // An integer is a decimal with the same value.
                RawValue::Integer(n) => Some(*n as f64),
                _ => None,
            };
            match number {
                Some(f)
                    if f.is_finite()
                        && min.is_none_or(|m| f >= m)
                        && max.is_none_or(|m| f <= m) =>
                {
                    Ok(FieldValue::Decimal(f))
                }
                _ => Err(fail(path, describe(ty))),
            }
        }
        FieldType::Boolean => match value {
            RawValue::Boolean(b) => Ok(FieldValue::Boolean(*b)),
            _ => Err(fail(path, describe(ty))),
        },
        FieldType::Color => match value {
            // Colors are stored as bytes, so case never matters afterwards.
            RawValue::String(s) => parse_color(s)
                .map(FieldValue::Color)
                .ok_or_else(|| fail(path, describe(ty))),
            _ => Err(fail(path, describe(ty))),
        },
        FieldType::Enum { options } => match value {
            RawValue::String(s) if options.contains(s) => Ok(FieldValue::Enum(s.clone())),
            _ => Err(fail(path, describe(ty))),
        },
        FieldType::List {
            items,
            min_items,
            max_items,
        } => {
            let RawValue::Array(elements) = value else {
                return Err(fail(path, describe(ty)));
            };
            if min_items.is_some_and(|m| elements.len() < m)
                || max_items.is_some_and(|m| elements.len() > m)
            {
                return Err(fail(path, describe(ty)));
            }
            let mut out = Vec::with_capacity(elements.len());
            for (i, element) in elements.iter().enumerate() {
                path.push(ElementKey::Index(i));
                out.push(check_element(items, element, path)?);
                path.pop();
            }
            Ok(FieldValue::List(out))
        }
        FieldType::Map { keys, values } => {
            let RawValue::Table(table) = value else {
                return Err(fail(path, describe(ty)));
            };
            let mut out = std::collections::BTreeMap::new();
            for (key, element) in table {
                path.push(ElementKey::Key(key.clone()));
                if !key_matches(*keys, key) {
                    return Err(Violation {
                        at: element.at.clone(),
                        element: path.clone(),
                        condition: describe_key(*keys).to_owned(),
                    });
                }
                out.insert(key.clone(), check_element(values, element, path)?);
                path.pop();
            }
            Ok(FieldValue::Map(out))
        }
    }
}

/// `#` and six hexadecimal digits, in either case.
fn parse_color(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

fn key_matches(format: KeyFormat, key: &str) -> bool {
    match format {
        KeyFormat::Identifier => {
            let mut chars = key.chars();
            matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        }
        KeyFormat::Word => {
            !key.is_empty() && !key.chars().any(|c| c.is_whitespace() || c.is_control())
        }
    }
}

fn describe_key(format: KeyFormat) -> &'static str {
    match format {
        KeyFormat::Identifier => "a key that is an identifier ([A-Za-z_][A-Za-z0-9_]*)",
        KeyFormat::Word => "a non-empty key without whitespace or control characters",
    }
}

/// The condition a value must meet, for the violation message.
fn describe(ty: &FieldType) -> String {
    match ty {
        FieldType::String => "a non-empty string".to_owned(),
        FieldType::Integer { min, max } => format!("an integer{}", range(*min, *max)),
        FieldType::Decimal { min, max } => format!("a number{}", range(*min, *max)),
        FieldType::Boolean => "true or false".to_owned(),
        FieldType::Color => "a color written as # and six hexadecimal digits".to_owned(),
        FieldType::Enum { options } => {
            let quoted: Vec<String> = options.iter().map(|o| format!("{o:?}")).collect();
            format!("one of {}", quoted.join(", "))
        }
        FieldType::List {
            min_items,
            max_items,
            ..
        } => {
            let count = match (min_items, max_items) {
                (Some(a), Some(b)) if a == b => format!(" of exactly {a} items"),
                (Some(a), Some(b)) => format!(" of {a} to {b} items"),
                (Some(a), None) => format!(" of at least {a} items"),
                (None, Some(b)) => format!(" of at most {b} items"),
                (None, None) => String::new(),
            };
            format!("a list{count}")
        }
        FieldType::Map { keys, .. } => match keys {
            KeyFormat::Identifier => {
                "a table whose keys are identifiers ([A-Za-z_][A-Za-z0-9_]*)".to_owned()
            }
            KeyFormat::Word => {
                "a table whose keys are non-empty without whitespace or control characters"
                    .to_owned()
            }
        },
    }
}

fn range<T: std::fmt::Display>(min: Option<T>, max: Option<T>) -> String {
    match (min, max) {
        (Some(a), Some(b)) => format!(" from {a} to {b}"),
        (Some(a), None) => format!(" of at least {a}"),
        (None, Some(b)) => format!(" of at most {b}"),
        (None, None) => String::new(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::diag::{Origin, SourceLocation};

    fn at(line: u32) -> SourceLocation {
        SourceLocation::at(Origin::Builtin("builtin:test"), line, 1)
    }

    fn raw(value: RawValue) -> Located<RawValue> {
        Located::new(value, at(1))
    }

    fn s(text: &str) -> RawValue {
        RawValue::String(text.to_owned())
    }

    fn check(ty: &FieldType, value: RawValue) -> Result<FieldValue, Violation> {
        ty.check(&raw(value))
    }

    fn condition(ty: &FieldType, value: RawValue) -> String {
        check(ty, value).unwrap_err().condition
    }

    fn int(min: Option<i64>, max: Option<i64>) -> FieldType {
        FieldType::Integer { min, max }
    }

    fn dec(min: Option<f64>, max: Option<f64>) -> FieldType {
        FieldType::Decimal { min, max }
    }

    fn list(items: FieldType, min_items: Option<usize>, max_items: Option<usize>) -> FieldType {
        FieldType::List {
            items: Box::new(items),
            min_items,
            max_items,
        }
    }

    fn map(keys: KeyFormat, values: FieldType) -> FieldType {
        FieldType::Map {
            keys,
            values: Box::new(values),
        }
    }

    fn array(values: Vec<RawValue>) -> RawValue {
        RawValue::Array(
            values
                .into_iter()
                .enumerate()
                .map(|(i, v)| Located::new(v, at(10 + i as u32)))
                .collect(),
        )
    }

    fn table(entries: Vec<(&str, RawValue)>) -> RawValue {
        RawValue::Table(
            entries
                .into_iter()
                .enumerate()
                .map(|(i, (k, v))| (k.to_owned(), Located::new(v, at(20 + i as u32))))
                .collect::<BTreeMap<_, _>>(),
        )
    }

    #[test]
    fn strings_must_not_be_empty() {
        assert_eq!(
            check(&FieldType::String, s("x")),
            Ok(FieldValue::String("x".into()))
        );
        assert_eq!(
            check(&FieldType::String, s(" ")),
            Ok(FieldValue::String(" ".into()))
        );
        for bad in [s(""), RawValue::Integer(1), RawValue::Boolean(true)] {
            assert_eq!(condition(&FieldType::String, bad), "a non-empty string");
        }
    }

    #[test]
    fn integers_check_type_and_inclusive_range() {
        let ty = int(Some(1), Some(72));
        assert_eq!(check(&ty, RawValue::Integer(1)), Ok(FieldValue::Integer(1)));
        assert_eq!(
            check(&ty, RawValue::Integer(72)),
            Ok(FieldValue::Integer(72))
        );
        for bad in [
            RawValue::Integer(0),
            RawValue::Integer(73),
            RawValue::Float(3.0),
            s("3"),
            RawValue::Boolean(true),
        ] {
            assert_eq!(condition(&ty, bad), "an integer from 1 to 72");
        }
        assert_eq!(
            check(&int(None, None), RawValue::Integer(i64::MIN)),
            Ok(FieldValue::Integer(i64::MIN))
        );
        assert_eq!(
            condition(&int(Some(5), None), RawValue::Integer(4)),
            "an integer of at least 5"
        );
        assert_eq!(
            condition(&int(None, Some(5)), RawValue::Integer(6)),
            "an integer of at most 5"
        );
        assert_eq!(condition(&int(None, None), s("x")), "an integer");
    }

    #[test]
    fn decimals_accept_integers_and_reject_nan_and_inf() {
        let ty = dec(Some(0.5), Some(2.0));
        assert_eq!(
            check(&ty, RawValue::Float(1.25)),
            Ok(FieldValue::Decimal(1.25))
        );
        assert_eq!(
            check(&ty, RawValue::Integer(1)),
            Ok(FieldValue::Decimal(1.0))
        );
        assert_eq!(
            check(&ty, RawValue::Float(0.5)),
            Ok(FieldValue::Decimal(0.5))
        );
        assert_eq!(
            check(&ty, RawValue::Integer(2)),
            Ok(FieldValue::Decimal(2.0))
        );
        for bad in [
            RawValue::Float(0.49),
            RawValue::Float(2.01),
            RawValue::Integer(3),
            RawValue::Float(f64::NAN),
            RawValue::Float(f64::INFINITY),
            RawValue::Float(f64::NEG_INFINITY),
            s("1.0"),
        ] {
            assert_eq!(condition(&ty, bad), "a number from 0.5 to 2");
        }
        let open = dec(None, None);
        assert_eq!(condition(&open, RawValue::Float(f64::NAN)), "a number");
        assert_eq!(condition(&open, RawValue::Float(f64::INFINITY)), "a number");
        assert_eq!(
            check(&open, RawValue::Float(-1e300)),
            Ok(FieldValue::Decimal(-1e300))
        );
    }

    #[test]
    fn booleans_accept_only_booleans() {
        assert_eq!(
            check(&FieldType::Boolean, RawValue::Boolean(false)),
            Ok(FieldValue::Boolean(false))
        );
        for bad in [RawValue::Integer(1), s("true")] {
            assert_eq!(condition(&FieldType::Boolean, bad), "true or false");
        }
    }

    #[test]
    fn colors_are_six_hex_digits_in_either_case() {
        let upper = check(&FieldType::Color, s("#FF8000")).unwrap();
        let lower = check(&FieldType::Color, s("#ff8000")).unwrap();
        assert_eq!(upper, FieldValue::Color([0xff, 0x80, 0x00]));
        assert_eq!(upper, lower);
        assert_eq!(
            check(&FieldType::Color, s("#aBcDeF")),
            Ok(FieldValue::Color([0xab, 0xcd, 0xef]))
        );
        for bad in [
            s(""),
            s("#"),
            s("ff8000"),
            s("#ff800"),
            s("#ff80000"),
            s("#ff80g0"),
            s("#fff"),
            s(" #ff8000"),
            s("#ff8000 "),
            s("#ff80é0"),
            RawValue::Integer(0xff8000),
        ] {
            assert_eq!(
                condition(&FieldType::Color, bad),
                "a color written as # and six hexadecimal digits"
            );
        }
    }

    #[test]
    fn enums_must_be_one_of_the_options() {
        let ty = FieldType::Enum {
            options: vec!["plain".into(), "powerline".into()],
        };
        assert_eq!(check(&ty, s("plain")), Ok(FieldValue::Enum("plain".into())));
        for bad in [s("Plain"), s(""), s("fancy"), RawValue::Integer(1)] {
            assert_eq!(condition(&ty, bad), "one of \"plain\", \"powerline\"");
        }
    }

    #[test]
    fn datetimes_and_tables_are_not_scalars() {
        let when = RawValue::Datetime("1979-05-27".into());
        for ty in [
            FieldType::String,
            int(None, None),
            dec(None, None),
            FieldType::Boolean,
            FieldType::Color,
        ] {
            assert!(check(&ty, when.clone()).is_err());
            assert!(check(&ty, table(vec![])).is_err());
            assert!(check(&ty, array(vec![])).is_err());
        }
    }

    #[test]
    fn lists_check_length_and_every_element() {
        let ty = list(int(Some(0), Some(9)), Some(1), Some(3));
        assert_eq!(
            check(&ty, array(vec![RawValue::Integer(1), RawValue::Integer(2)])),
            Ok(FieldValue::List(vec![
                FieldValue::Integer(1),
                FieldValue::Integer(2)
            ]))
        );
        assert_eq!(condition(&ty, array(vec![])), "a list of 1 to 3 items");
        assert_eq!(
            condition(&ty, array(vec![RawValue::Integer(1); 4])),
            "a list of 1 to 3 items"
        );
        assert_eq!(
            condition(&ty, RawValue::Integer(1)),
            "a list of 1 to 3 items"
        );

        // The violation names the element and points at its line.
        let bad = array(vec![
            RawValue::Integer(1),
            RawValue::Integer(2),
            RawValue::Integer(10),
        ]);
        let v = check(&ty, bad).unwrap_err();
        assert_eq!(v.element, [ElementKey::Index(2)]);
        assert_eq!(v.at, at(12));
        assert_eq!(v.condition, "an integer from 0 to 9");

        assert_eq!(
            check(&list(FieldType::Boolean, None, None), array(vec![])),
            Ok(FieldValue::List(vec![]))
        );
        assert_eq!(
            condition(&list(FieldType::Boolean, Some(2), None), array(vec![])),
            "a list of at least 2 items"
        );
        assert_eq!(
            condition(
                &list(FieldType::Boolean, None, Some(1)),
                array(vec![RawValue::Boolean(true); 2])
            ),
            "a list of at most 1 items"
        );
        assert_eq!(
            condition(&list(FieldType::Boolean, Some(2), Some(2)), array(vec![])),
            "a list of exactly 2 items"
        );
    }

    #[test]
    fn list_location_is_the_list_itself_when_the_length_is_wrong() {
        let ty = list(FieldType::Boolean, Some(2), None);
        let value = Located::new(array(vec![RawValue::Boolean(true)]), at(5));
        let v = ty.check(&value).unwrap_err();
        assert_eq!(v.at, at(5));
        assert!(v.element.is_empty());
    }

    #[test]
    fn colors_in_lists_are_normalized_and_nested_paths_are_reported() {
        let ty = list(list(FieldType::Color, None, None), None, None);
        let ok = array(vec![array(vec![s("#FFFFFF")]), array(vec![])]);
        assert_eq!(
            check(&ty, ok),
            Ok(FieldValue::List(vec![
                FieldValue::List(vec![FieldValue::Color([255, 255, 255])]),
                FieldValue::List(vec![]),
            ]))
        );
        let bad = array(vec![array(vec![s("#ffffff")]), array(vec![s("red")])]);
        let v = check(&ty, bad).unwrap_err();
        assert_eq!(v.element, [ElementKey::Index(1), ElementKey::Index(0)]);
    }

    #[test]
    fn map_keys_follow_their_format() {
        let ids = map(KeyFormat::Identifier, FieldType::String);
        let words = map(KeyFormat::Word, FieldType::String);
        for key in ["EDITOR", "_x", "a1_B"] {
            assert!(check(&ids, table(vec![(key, s("v"))])).is_ok(), "{key}");
        }
        for key in ["1a", "a-b", "a b", "", "é", "a.b"] {
            let v = check(&ids, table(vec![(key, s("v"))])).unwrap_err();
            assert_eq!(v.element, [ElementKey::Key(key.to_owned())], "{key:?}");
            assert_eq!(
                v.condition,
                "a key that is an identifier ([A-Za-z_][A-Za-z0-9_]*)"
            );
        }
        for key in ["a-b", "1a", "é", "a.b", "x/y"] {
            assert!(check(&words, table(vec![(key, s("v"))])).is_ok(), "{key}");
        }
        for key in ["", "a b", "a\tb", "a\u{7}b", "\u{3000}x"] {
            let v = check(&words, table(vec![(key, s("v"))])).unwrap_err();
            assert_eq!(
                v.condition, "a non-empty key without whitespace or control characters",
                "{key:?}"
            );
        }
    }

    #[test]
    fn map_values_are_checked_and_reported_by_key() {
        let ty = map(KeyFormat::Identifier, int(Some(1), None));
        assert_eq!(
            check(
                &ty,
                table(vec![
                    ("a", RawValue::Integer(1)),
                    ("b", RawValue::Integer(2))
                ])
            ),
            Ok(FieldValue::Map(
                [
                    ("a".to_owned(), FieldValue::Integer(1)),
                    ("b".to_owned(), FieldValue::Integer(2))
                ]
                .into()
            ))
        );
        assert_eq!(
            check(&ty, table(vec![])),
            Ok(FieldValue::Map(BTreeMap::new()))
        );
        let v = check(
            &ty,
            table(vec![
                ("a", RawValue::Integer(1)),
                ("EDITOR", RawValue::Integer(0)),
            ]),
        )
        .unwrap_err();
        assert_eq!(v.element, [ElementKey::Key("EDITOR".into())]);
        assert_eq!(v.at, at(21));
        assert_eq!(v.condition, "an integer of at least 1");
        assert_eq!(
            condition(&ty, array(vec![])),
            "a table whose keys are identifiers ([A-Za-z_][A-Za-z0-9_]*)"
        );
    }

    #[test]
    fn map_of_lists_reports_the_full_element_path() {
        let ty = map(KeyFormat::Word, list(FieldType::Boolean, None, None));
        let value = table(vec![(
            "keys",
            array(vec![RawValue::Boolean(true), RawValue::Integer(0)]),
        )]);
        let v = check(&ty, value).unwrap_err();
        assert_eq!(
            v.element,
            [ElementKey::Key("keys".into()), ElementKey::Index(1)]
        );
        assert_eq!(v.at, at(11));
    }
}
