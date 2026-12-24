use rosamta_core::name::{
    FieldName, FieldRef, ModuleName, NameError, OutputName, Permissions, Tag,
};

#[test]
fn output_name_valid() {
    assert!("nvim-win1".parse::<OutputName>().is_ok());
    assert!("-nvim".parse::<OutputName>().is_err());
    assert!("_nvim".parse::<OutputName>().is_err());
    assert!("a這是一段測試".parse::<OutputName>().is_err());
}

#[test]
fn module_name_valid() {
    assert!("nvim_win1".parse::<ModuleName>().is_ok());
    assert!("2theme".parse::<ModuleName>().is_err());
    assert!("nvim-win1".parse::<ModuleName>().is_err());
    assert!("a這是一段測試".parse::<ModuleName>().is_err());
}

#[test]
fn field_name_valid() {
    assert!("foreground".parse::<FieldName>().is_ok());
    assert!("1color".parse::<FieldName>().is_err());
    assert!("font-size".parse::<FieldName>().is_err());
    assert!("a這是一段測試".parse::<FieldName>().is_err());
}

#[test]
fn tag_valid() {
    assert!("work-laptop".parse::<Tag>().is_ok());
    assert!("-linux".parse::<Tag>().is_ok());
    assert!("".parse::<Tag>().is_err());
    assert!("a這是一段測試".parse::<Tag>().is_err());
}

#[test]
fn field_ref_valid() {
    assert!("theme.foreground".parse::<FieldRef>().is_ok());
    assert!("theme".parse::<FieldRef>().is_err());
    assert!("theme.a.b".parse::<FieldRef>().is_err());
    assert!("theme.這是一段測試".parse::<FieldRef>().is_err());
}

#[test]
fn name_as_str_and_display() {
    assert_eq!(
        "nvim-win1"
            .parse::<OutputName>()
            .map(|n| n.as_str().to_owned())
            .ok()
            .as_deref(),
        Some("nvim-win1")
    );
    assert_eq!(
        "_theme"
            .parse::<ModuleName>()
            .map(|n| n.to_string())
            .ok()
            .as_deref(),
        Some("_theme")
    );
    assert_eq!(
        "theme.foreground"
            .parse::<FieldRef>()
            .map(|r| r.to_string())
            .ok()
            .as_deref(),
        Some("theme.foreground")
    );
}

#[test]
fn name_error_details() {
    assert_eq!(
        "a這是一段測試".parse::<OutputName>(),
        Err(NameError {
            kind: "output name",
            text: "a這是一段測試".to_owned(),
            expected: "[A-Za-z0-9][A-Za-z0-9_-]*",
        })
    );
    assert_eq!(
        "a這是一段測試".parse::<ModuleName>(),
        Err(NameError {
            kind: "module name",
            text: "a這是一段測試".to_owned(),
            expected: "[A-Za-z_][A-Za-z0-9_]*",
        })
    );
    assert_eq!(
        "a這是一段測試"
            .parse::<FieldRef>()
            .map_err(|e| e.to_string()),
        Err(r#"invalid field reference "a這是一段測試": expected <module>.<field>"#.to_owned())
    );
}

#[test]
fn permissions_valid_and_display() {
    assert_eq!(Permissions::new(0o644).map(Permissions::bits), Some(0o644));
    assert_eq!(Permissions::new(0o777).map(Permissions::bits), Some(0o777));
    assert_eq!(Permissions::new(0o1000), None);
    assert_eq!(
        Permissions::new(0o007).map(|p| p.to_string()).as_deref(),
        Some("0007")
    );
}
