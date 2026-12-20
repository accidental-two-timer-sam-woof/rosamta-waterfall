//! Unit tests of `TomlEditor`. They port the pilot P4 cases (SDS §2.2) and
//! cover each editing rule of §5.3.
//!
//! Each edit test spells out the whole expected file by changing the
//! fixture, so any byte that moves outside the target lines fails it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::diag::{DiagCode, Diagnostics, Origin, Severity, SourceLocation, codes};
use crate::docedit::{EditValue, TomlEditor};

const MANIFEST: &str = "\
# rosamta manifest（pilot 用）
# 每個 [outputs.*] 宣告一個輸出

[source]
root = \"~/.local/share/rosamta\"   # 來源目錄

# 終端機配色
[outputs.alacritty-theme]
template = \"templates/alacritty.toml.j2\"
target = \"~/.config/alacritty/theme.toml\"
when = { os = [\"linux\", \"macos\"], tags = [\"desktop\"] }

# Neovim 配色，tab 縮排
[outputs.nvim-colors]
\ttemplate  =  \"templates/nvim.lua.j2\"\t# 行尾註解
\ttarget.linux = \"~/.config/nvim/colors/rosamta.lua\"
\ttarget.macos = \"~/.config/nvim/colors/rosamta.lua\"

[outputs.bashrc]
  copy = \"files/bashrc\"     # 兩格縮排
  target = \"~/.bashrc\"
  permissions = \"0644\"
";

const LOCAL: &str = "\
# 本機設定（不進版本控制）
host = \"laptop\"
tags = [\"desktop\", \"work\"]   # 套用 Profile 的標籤

[theme]
foreground = \"#d0d0d0\"  # 只在這台主機覆寫
";

fn crlf(text: &str) -> String {
    text.replace('\n', "\r\n")
}

fn origin() -> Origin {
    Origin::Builtin("test")
}

fn open(text: &str) -> TomlEditor {
    let mut diags = Diagnostics::new();
    match TomlEditor::parse(text, &origin(), &mut diags) {
        Ok(editor) => editor,
        Err(_) => panic!("fixture must parse: {:?}", diags.iter().collect::<Vec<_>>()),
    }
}

/// The location of the only diagnostic that parsing `text` reports.
fn rejected(text: &str, code: DiagCode) -> SourceLocation {
    let mut diags = Diagnostics::new();
    assert!(TomlEditor::parse(text, &origin(), &mut diags).is_err());
    let all: Vec<_> = diags.iter().collect();
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0].code, code);
    assert_eq!(all[0].severity, Severity::Error);
    all[0].primary.clone().expect("a location")
}

/// Replaces `old` in `text`, asserting it occurs exactly once.
fn edit(text: &str, old: &str, new: &str) -> String {
    assert_eq!(text.matches(old).count(), 1, "{old:?} must occur once");
    text.replacen(old, new, 1)
}

fn s(text: &str) -> EditValue {
    EditValue::String(text.to_owned())
}

fn strings(items: &[&str]) -> EditValue {
    EditValue::Array(items.iter().map(|item| s(item)).collect())
}

// ---- Round trips ----

#[test]
fn unmodified_documents_are_byte_identical() {
    let samples = [
        MANIFEST,
        LOCAL,
        "",
        "\n\n",
        "# only a comment",
        "a = 1",
        "a = 1   ",
        "[a]\nb = [\n  1,\n]",
        "[a]",
        "[a]\nb = 1\n\n\n# end\n",
        "a  =  [ 1,2 ,3 ]   # odd spacing\n[ b . c ]\nd='x'\n",
        "body = \"\"\"\nline one\nline two\n\"\"\"\n",
    ];
    for sample in samples {
        assert_eq!(open(sample).to_text(), sample);
        assert_eq!(open(&crlf(sample)).to_text(), crlf(sample));
        let with_bom = format!("\u{feff}{sample}");
        assert_eq!(open(&with_bom).to_text(), with_bom);
        let both = format!("\u{feff}{}", crlf(sample));
        assert_eq!(open(&both).to_text(), both);
    }
}

#[test]
fn crlf_file_edits_only_the_target_line() {
    let input = crlf(MANIFEST);
    let mut doc = open(&input);
    doc.set(&["outputs", "bashrc", "target"], s("~/.bashrc.d/main"));
    let expected = edit(&input, "\"~/.bashrc\"", "\"~/.bashrc.d/main\"");
    assert_eq!(doc.to_text(), expected);
    assert!(!doc.to_text().replace("\r\n", "").contains('\n'));
}

#[test]
fn crlf_file_gets_crlf_in_added_lines() {
    let input = crlf(MANIFEST);
    let mut doc = open(&input);
    doc.set(&["outputs", "tmux", "copy"], s("files/tmux.conf"));
    let expected = format!("{input}\r\n[outputs.tmux]\r\ncopy = \"files/tmux.conf\"\r\n");
    assert_eq!(doc.to_text(), expected);
}

#[test]
fn bom_is_kept_on_edit() {
    let input = format!("\u{feff}{LOCAL}");
    let mut doc = open(&input);
    doc.set(&["host"], s("desktop"));
    let expected = edit(&input, "\"laptop\"", "\"desktop\"");
    assert!(expected.starts_with('\u{feff}'));
    assert_eq!(doc.to_text(), expected);
}

#[test]
fn bom_and_crlf_are_both_restored() {
    let input = format!("\u{feff}{}", crlf(LOCAL));
    let mut doc = open(&input);
    doc.set(&["theme", "background"], s("#101010"));
    let expected = format!("{input}background = \"#101010\"\r\n");
    assert_eq!(doc.to_text(), expected);
}

#[test]
fn multiline_string_is_read_as_lf() {
    let text = "body = \"\"\"\nline one\nline two\n\"\"\"\n";
    let doc = open(&crlf(text));
    assert_eq!(doc.get(&["body"]), Some(s("line one\nline two\n")));
}

// ---- Parse errors ----

#[test]
fn mixed_line_endings_point_at_the_first_different_line() {
    // LF first, then a CRLF line.
    let at = rejected("a = 1\nb = 2\r\nc = 3\n", codes::CONFIG_MIXED_LINE_ENDINGS);
    assert_eq!((at.origin, at.line), (origin(), Some(2)));

    // CRLF first, then an LF line.
    let at = rejected(
        "a = 1\r\nb = 2\r\nc = 3\nd = 4\r\n",
        codes::CONFIG_MIXED_LINE_ENDINGS,
    );
    assert_eq!(at.line, Some(3));

    // The BOM does not matter.
    let at = rejected("\u{feff}a = 1\nb = 2\r\n", codes::CONFIG_MIXED_LINE_ENDINGS);
    assert_eq!(at.line, Some(2));
}

#[test]
fn mixed_line_endings_are_not_reported_as_syntax_errors() {
    let mut diags = Diagnostics::new();
    assert!(TomlEditor::parse("a = 1\nb = 2\r\n", &origin(), &mut diags).is_err());
    assert!(diags.contains(codes::CONFIG_MIXED_LINE_ENDINGS));
    assert!(!diags.contains(codes::CONFIG_SYNTAX));
}

#[test]
fn syntax_error_has_line_and_column() {
    let text = edit(MANIFEST, "permissions = \"0644\"", "permissions = \"0644");
    let at = rejected(&text, codes::CONFIG_SYNTAX);
    let line = text
        .lines()
        .position(|l| l.contains("permissions"))
        .unwrap()
        + 1;
    assert_eq!(at.line, Some(line as u32));
    assert!(at.column.is_some_and(|c| c > 1));
}

#[test]
fn syntax_error_position_matches_the_original_file() {
    // CRLF and a BOM must not move the position. Columns count characters.
    let text = "# 註解\r\nname = \"x\"\r\n名稱 = = 1\r\n";
    let lf = rejected(&text.replace("\r\n", "\n"), codes::CONFIG_SYNTAX);
    let with_crlf = rejected(text, codes::CONFIG_SYNTAX);
    let with_bom = rejected(&format!("\u{feff}{text}"), codes::CONFIG_SYNTAX);
    assert_eq!(lf.line, Some(3));
    assert_eq!(lf.column, Some(6));
    assert_eq!(with_crlf, lf);
    assert_eq!(with_bom, lf);
}

#[test]
fn duplicate_key_and_table_are_syntax_errors_with_lines() {
    let text = edit(
        MANIFEST,
        "  permissions = \"0644\"\n",
        "  permissions = \"0644\"\n  permissions = \"0600\"\n",
    );
    let at = rejected(&text, codes::CONFIG_SYNTAX);
    let line = text.lines().position(|l| l.contains("0600")).unwrap() + 1;
    assert_eq!(at.line, Some(line as u32));

    let text = format!("{MANIFEST}\n[source]\nroot = \"/tmp\"\n");
    let at = rejected(&text, codes::CONFIG_SYNTAX);
    let line = text.lines().count() - 1; // the second `[source]`
    assert_eq!(at.line, Some(line as u32));
}

// ---- get and has_table ----

#[test]
fn get_reads_every_value_kind() {
    let doc = open(
        "s = \"x\"\ni = 7\nf = 1.5\nb = true\na = [1, \"two\", [3]]\n\
         t = { k = 1, n = { z = false } }\nwhen = 1979-05-27\n\
         [outputs.nvim]\ntarget.linux = \"~/l\"\ntarget.macos = \"~/m\"\n",
    );
    assert_eq!(doc.get(&["s"]), Some(s("x")));
    assert_eq!(doc.get(&["i"]), Some(EditValue::Integer(7)));
    assert_eq!(doc.get(&["f"]), Some(EditValue::Float(1.5)));
    assert_eq!(doc.get(&["b"]), Some(EditValue::Bool(true)));
    assert_eq!(
        doc.get(&["a"]),
        Some(EditValue::Array(vec![
            EditValue::Integer(1),
            s("two"),
            EditValue::Array(vec![EditValue::Integer(3)]),
        ]))
    );
    assert_eq!(doc.get(&["t", "k"]), Some(EditValue::Integer(1)));
    assert_eq!(doc.get(&["t", "n", "z"]), Some(EditValue::Bool(false)));
    assert_eq!(
        doc.get(&["outputs", "nvim", "target", "linux"]),
        Some(s("~/l"))
    );
    assert_eq!(
        doc.get(&["outputs", "nvim", "target"]),
        Some(EditValue::InlineTable(vec![
            ("linux".to_owned(), s("~/l")),
            ("macos".to_owned(), s("~/m")),
        ]))
    );
    // A date has no `EditValue`.
    assert_eq!(doc.get(&["when"]), None);
}

#[test]
fn get_returns_none_for_what_is_not_there() {
    let doc = open(MANIFEST);
    assert_eq!(doc.get(&[]), None);
    assert_eq!(doc.get(&["nope"]), None);
    assert_eq!(doc.get(&["outputs", "nope", "copy"]), None);
    assert_eq!(doc.get(&["source", "root", "deeper"]), None);
    assert_eq!(doc.get(&["outputs", "bashrc", "target", "linux"]), None);
}

#[test]
fn get_reads_inside_inline_tables() {
    let doc = open(MANIFEST);
    assert_eq!(
        doc.get(&["outputs", "alacritty-theme", "when", "tags"]),
        Some(strings(&["desktop"]))
    );
}

#[test]
fn has_table_covers_headers_parents_dotted_and_inline_tables() {
    let doc = open(MANIFEST);
    assert!(doc.has_table(&["source"]));
    assert!(doc.has_table(&["outputs"])); // exists only as a parent
    assert!(doc.has_table(&["outputs", "nvim-colors"]));
    assert!(doc.has_table(&["outputs", "nvim-colors", "target"])); // dotted keys
    assert!(doc.has_table(&["outputs", "alacritty-theme", "when"])); // inline
    assert!(!doc.has_table(&["outputs", "bashrc", "target"])); // a string
    assert!(!doc.has_table(&["outputs", "gone"]));
    assert!(!doc.has_table(&["gone", "deeper"]));
}

// ---- set: replacing ----

#[test]
fn replacing_a_value_keeps_its_spacing_and_comment() {
    let mut doc = open(MANIFEST);
    doc.set(
        &["outputs", "nvim-colors", "template"],
        s("templates/nvim2.lua.j2"),
    );
    let expected = edit(
        MANIFEST,
        "\"templates/nvim.lua.j2\"",
        "\"templates/nvim2.lua.j2\"",
    );
    assert_eq!(doc.to_text(), expected);

    let mut doc = open(MANIFEST);
    doc.set(&["source", "root"], s("~/dotfiles"));
    let expected = edit(MANIFEST, "\"~/.local/share/rosamta\"", "\"~/dotfiles\"");
    assert_eq!(doc.to_text(), expected);
}

#[test]
fn replacing_with_another_kind_keeps_the_decor_too() {
    let mut doc = open(LOCAL);
    doc.set(&["tags"], strings(&["desktop", "work", "gpu"]));
    let expected = edit(
        LOCAL,
        "[\"desktop\", \"work\"]",
        "[\"desktop\", \"work\", \"gpu\"]",
    );
    assert_eq!(doc.to_text(), expected);

    let mut doc = open(LOCAL);
    doc.set(&["host"], EditValue::Integer(5));
    assert_eq!(doc.to_text(), edit(LOCAL, "\"laptop\"", "5"));
}

#[test]
fn replacing_a_dotted_key_changes_only_that_line() {
    let mut doc = open(MANIFEST);
    doc.set(
        &["outputs", "nvim-colors", "target", "linux"],
        s("~/.nvim/rosamta.lua"),
    );
    let expected = edit(
        MANIFEST,
        "\ttarget.linux = \"~/.config/nvim/colors/rosamta.lua\"",
        "\ttarget.linux = \"~/.nvim/rosamta.lua\"",
    );
    assert_eq!(doc.to_text(), expected);
}

// ---- set: inline tables ----

#[test]
fn editing_a_key_of_an_inline_table_keeps_it_inline() {
    let mut doc = open(MANIFEST);
    doc.set(
        &["outputs", "alacritty-theme", "when", "tags"],
        strings(&["desktop", "laptop"]),
    );
    let expected = edit(
        MANIFEST,
        "tags = [\"desktop\"] }",
        "tags = [\"desktop\", \"laptop\"] }",
    );
    assert_eq!(doc.to_text(), expected);
}

#[test]
fn adding_a_key_to_an_inline_table_keeps_it_inline() {
    let mut doc = open(MANIFEST);
    doc.set(
        &["outputs", "alacritty-theme", "when", "hosts"],
        strings(&["laptop"]),
    );
    let expected = edit(
        MANIFEST,
        "tags = [\"desktop\"] }",
        "tags = [\"desktop\"], hosts = [\"laptop\"] }",
    );
    assert_eq!(doc.to_text(), expected);
}

#[test]
fn adding_a_key_to_compact_and_empty_inline_tables() {
    let mut doc = open("a = {x=1}\nb = {}\nc = { y = 1 } # note\n");
    doc.set(&["a", "z"], EditValue::Integer(2));
    doc.set(&["b", "z"], EditValue::Integer(2));
    doc.set(&["c", "z"], EditValue::Bool(true));
    assert_eq!(
        doc.to_text(),
        "a = {x=1, z = 2}\nb = { z = 2 }\nc = { y = 1, z = true } # note\n"
    );
}

#[test]
fn missing_tables_below_an_inline_table_stay_inline() {
    let mut doc = open("a = { x = 1 }\n");
    doc.set(&["a", "b", "c"], EditValue::Integer(2));
    assert_eq!(doc.to_text(), "a = { x = 1, b = { c = 2 } }\n");
    assert!(!doc.has_table(&["b"]));
}

#[test]
fn setting_an_inline_table_value_writes_it_in_standard_form() {
    let mut doc = open("[a]\nx = 1\n");
    doc.set(
        &["a", "when"],
        EditValue::InlineTable(vec![
            ("os".to_owned(), strings(&["linux"])),
            ("hosts".to_owned(), strings(&[])),
        ]),
    );
    assert_eq!(
        doc.to_text(),
        "[a]\nx = 1\nwhen = { os = [\"linux\"], hosts = [] }\n"
    );
}

// ---- set: new keys ----

#[test]
fn new_key_copies_the_indentation_of_the_last_key() {
    let mut doc = open(MANIFEST);
    doc.set(&["outputs", "bashrc", "ownership"], s("user"));
    let expected = edit(
        MANIFEST,
        "  permissions = \"0644\"\n",
        "  permissions = \"0644\"\n  ownership = \"user\"\n",
    );
    assert_eq!(doc.to_text(), expected);

    // Tabs, and the last key is a dotted one.
    let mut doc = open(MANIFEST);
    doc.set(
        &["outputs", "nvim-colors", "takeover"],
        EditValue::Bool(true),
    );
    let expected = edit(
        MANIFEST,
        "\ttarget.macos = \"~/.config/nvim/colors/rosamta.lua\"\n",
        "\ttarget.macos = \"~/.config/nvim/colors/rosamta.lua\"\n\ttakeover = true\n",
    );
    assert_eq!(doc.to_text(), expected);

    // No indentation stays no indentation.
    let mut doc = open(MANIFEST);
    doc.set(&["outputs", "alacritty-theme", "mode"], s("0600"));
    let expected = edit(
        MANIFEST,
        "when = { os = [\"linux\", \"macos\"], tags = [\"desktop\"] }\n",
        "when = { os = [\"linux\", \"macos\"], tags = [\"desktop\"] }\nmode = \"0600\"\n",
    );
    assert_eq!(doc.to_text(), expected);
}

#[test]
fn indentation_ignores_comment_lines_above_the_last_key() {
    let text = "[a]\n  x = 1\n\n  # about y\n  y = 2\n";
    let mut doc = open(text);
    doc.set(&["a", "z"], EditValue::Integer(3));
    assert_eq!(doc.to_text(), format!("{text}  z = 3\n"));
}

#[test]
fn new_key_in_an_empty_table_has_no_indentation() {
    let mut doc = open("[a]\n\n[b]\n  x = 1\n");
    doc.set(&["a", "k"], EditValue::Integer(1));
    assert_eq!(doc.to_text(), "[a]\nk = 1\n\n[b]\n  x = 1\n");
}

#[test]
fn new_key_in_a_dotted_table_stays_dotted() {
    let mut doc = open(MANIFEST);
    doc.set(
        &["outputs", "nvim-colors", "target", "windows"],
        s("~/nvim.lua"),
    );
    let expected = edit(
        MANIFEST,
        "\ttarget.macos = \"~/.config/nvim/colors/rosamta.lua\"\n",
        "\ttarget.macos = \"~/.config/nvim/colors/rosamta.lua\"\n\ttarget.windows = \"~/nvim.lua\"\n",
    );
    assert_eq!(doc.to_text(), expected);
    assert_eq!(
        doc.get(&["outputs", "nvim-colors", "target", "windows"]),
        Some(s("~/nvim.lua"))
    );
}

#[test]
fn new_key_in_the_root_table_goes_before_the_first_header() {
    let mut doc = open("# top\nhost = \"a\"\n\n[theme]\nx = 1\n");
    doc.set(&["tags"], strings(&["work"]));
    assert_eq!(
        doc.to_text(),
        "# top\nhost = \"a\"\ntags = [\"work\"]\n\n[theme]\nx = 1\n"
    );
}

#[test]
fn new_key_after_a_last_line_without_newline() {
    let mut doc = open("[a]\n  x = 1");
    doc.set(&["a", "y"], EditValue::Integer(2));
    assert_eq!(doc.to_text(), "[a]\n  x = 1\n  y = 2\n");
}

// ---- set: new tables ----

#[test]
fn new_table_is_appended_after_one_blank_line() {
    let mut doc = open(MANIFEST);
    doc.set(&["outputs", "tmux", "copy"], s("files/tmux.conf"));
    doc.set(&["outputs", "tmux", "target"], s("~/.tmux.conf"));
    let expected = format!(
        "{MANIFEST}\n[outputs.tmux]\ncopy = \"files/tmux.conf\"\ntarget = \"~/.tmux.conf\"\n"
    );
    assert_eq!(doc.to_text(), expected);
    assert!(doc.has_table(&["outputs", "tmux"]));
}

#[test]
fn new_table_does_not_double_an_existing_blank_line() {
    let mut doc = open("[a]\nx = 1\n\n");
    doc.set(&["b", "y"], EditValue::Integer(2));
    assert_eq!(doc.to_text(), "[a]\nx = 1\n\n[b]\ny = 2\n");
}

#[test]
fn new_table_goes_after_comments_at_the_end_of_the_file() {
    let mut doc = open("[a]\nx = 1\n# the end\n");
    doc.set(&["b", "y"], EditValue::Integer(2));
    assert_eq!(doc.to_text(), "[a]\nx = 1\n# the end\n\n[b]\ny = 2\n");

    let mut doc = open("[a]\nx = 1\n# no newline");
    doc.set(&["b", "y"], EditValue::Integer(2));
    assert_eq!(doc.to_text(), "[a]\nx = 1\n# no newline\n\n[b]\ny = 2\n");
}

#[test]
fn new_table_after_a_last_line_without_newline() {
    let mut doc = open("[a]\nx = 1");
    doc.set(&["b", "y"], EditValue::Integer(2));
    assert_eq!(doc.to_text(), "[a]\nx = 1\n\n[b]\ny = 2\n");

    let mut doc = open("[a]");
    doc.set(&["b", "y"], EditValue::Integer(2));
    assert_eq!(doc.to_text(), "[a]\n\n[b]\ny = 2\n");
}

#[test]
fn new_table_in_an_empty_document_has_no_leading_blank_line() {
    let mut doc = open("");
    doc.set(&["a", "b", "c"], EditValue::Integer(1));
    assert_eq!(doc.to_text(), "[a.b]\nc = 1\n");

    let mut doc = open("# just a comment\n");
    doc.set(&["a", "x"], EditValue::Integer(1));
    assert_eq!(doc.to_text(), "# just a comment\n\n[a]\nx = 1\n");
}

#[test]
fn new_table_is_last_even_when_its_parent_is_in_the_middle() {
    let mut doc = open("[outputs.a]\nx = 1\n\n[other]\ny = 2\n");
    doc.set(&["outputs", "b", "x"], EditValue::Integer(3));
    assert_eq!(
        doc.to_text(),
        "[outputs.a]\nx = 1\n\n[other]\ny = 2\n\n[outputs.b]\nx = 3\n"
    );
}

#[test]
fn explicit_parent_table_is_not_repeated() {
    let mut doc = open("[outputs]\n\n[outputs.a]\nx = 1\n");
    doc.set(&["outputs", "b", "x"], EditValue::Integer(3));
    assert_eq!(
        doc.to_text(),
        "[outputs]\n\n[outputs.a]\nx = 1\n\n[outputs.b]\nx = 3\n"
    );
}

#[test]
fn a_table_that_only_exists_as_a_parent_gets_its_own_header() {
    let mut doc = open("[outputs.a.target]\nlinux = \"l\"\n");
    doc.set(&["outputs", "a", "copy"], s("files/a"));
    assert_eq!(
        doc.to_text(),
        "[outputs.a.target]\nlinux = \"l\"\n\n[outputs.a]\ncopy = \"files/a\"\n"
    );
    assert_eq!(doc.get(&["outputs", "a", "copy"]), Some(s("files/a")));
}

#[test]
fn a_missing_sub_table_is_created_at_the_end() {
    let mut doc = open(MANIFEST);
    doc.set(&["outputs", "bashrc", "when", "os"], strings(&["linux"]));
    let expected = format!("{MANIFEST}\n[outputs.bashrc.when]\nos = [\"linux\"]\n");
    assert_eq!(doc.to_text(), expected);
}

#[test]
fn missing_tables_below_a_dotted_table_stay_dotted() {
    let mut doc = open("[a]\nt.x = 1\n");
    doc.set(&["a", "t", "u", "y"], EditValue::Integer(2));
    assert_eq!(doc.to_text(), "[a]\nt.x = 1\nt.u.y = 2\n");
}

#[test]
fn set_through_a_value_that_is_not_a_table_changes_nothing() {
    let mut doc = open(MANIFEST);
    doc.set(&["outputs", "bashrc", "target", "linux"], s("~/x"));
    doc.set(&["source", "root", "deeper", "still"], s("~/x"));
    doc.set(&[], s("x"));
    assert_eq!(doc.to_text(), MANIFEST);
}

#[test]
fn set_then_get_returns_what_was_set() {
    let mut doc = open(MANIFEST);
    let value = EditValue::InlineTable(vec![
        ("os".to_owned(), strings(&["linux"])),
        ("n".to_owned(), EditValue::Float(2.5)),
    ]);
    doc.set(&["outputs", "new", "when"], value.clone());
    assert_eq!(doc.get(&["outputs", "new", "when"]), Some(value));
    // The result is valid TOML that reads back the same.
    let again = open(&doc.to_text());
    assert_eq!(again.to_text(), doc.to_text());
}

// ---- remove ----

#[test]
fn remove_deletes_only_that_line() {
    let mut doc = open(MANIFEST);
    assert!(doc.remove(&["outputs", "bashrc", "permissions"]));
    assert_eq!(
        doc.to_text(),
        edit(MANIFEST, "  permissions = \"0644\"\n", "")
    );
    assert!(!doc.remove(&["outputs", "bashrc", "permissions"]));
    assert!(!doc.remove(&["outputs", "gone", "permissions"]));
    assert!(!doc.remove(&[]));
}

#[test]
fn remove_one_dotted_key_keeps_the_others() {
    let mut doc = open(MANIFEST);
    assert!(doc.remove(&["outputs", "nvim-colors", "target", "linux"]));
    let expected = edit(
        MANIFEST,
        "\ttarget.linux = \"~/.config/nvim/colors/rosamta.lua\"\n",
        "",
    );
    assert_eq!(doc.to_text(), expected);
    assert!(doc.has_table(&["outputs", "nvim-colors", "target"]));
}

#[test]
fn remove_the_last_dotted_key_removes_the_empty_table() {
    let mut doc = open("[a]\n  t.x = 1\n  y = 2\n");
    assert!(doc.remove(&["a", "t", "x"]));
    assert_eq!(doc.to_text(), "[a]\n  y = 2\n");
    assert!(!doc.has_table(&["a", "t"]));
}

#[test]
fn remove_a_key_of_an_inline_table() {
    let mut doc = open(MANIFEST);
    assert!(doc.remove(&["outputs", "alacritty-theme", "when", "tags"]));
    let expected = edit(
        MANIFEST,
        "when = { os = [\"linux\", \"macos\"], tags = [\"desktop\"] }",
        "when = { os = [\"linux\", \"macos\"] }",
    );
    assert_eq!(doc.to_text(), expected);

    let mut doc = open(MANIFEST);
    assert!(doc.remove(&["outputs", "alacritty-theme", "when", "os"]));
    let expected = edit(
        MANIFEST,
        "when = { os = [\"linux\", \"macos\"], tags = [\"desktop\"] }",
        "when = { tags = [\"desktop\"] }",
    );
    assert_eq!(doc.to_text(), expected);
}

#[test]
fn remove_of_a_table_path_removes_the_table() {
    let mut doc = open("a = 1\n\n# about b\n[b]\nx = 1\n");
    assert!(doc.remove(&["b"]));
    assert_eq!(doc.to_text(), "a = 1\n");
}

// ---- remove_table ----

#[test]
fn remove_table_takes_the_comment_and_blank_line_above_it() {
    let mut doc = open(MANIFEST);
    assert!(doc.remove_table(&["outputs", "nvim-colors"]));
    let removed = "\n# Neovim 配色，tab 縮排\n[outputs.nvim-colors]\n\ttemplate  =  \"templates/nvim.lua.j2\"\t# 行尾註解\n\ttarget.linux = \"~/.config/nvim/colors/rosamta.lua\"\n\ttarget.macos = \"~/.config/nvim/colors/rosamta.lua\"\n";
    assert_eq!(doc.to_text(), edit(MANIFEST, removed, ""));
    assert!(!doc.has_table(&["outputs", "nvim-colors"]));
    assert!(doc.has_table(&["outputs", "bashrc"]));
}

#[test]
fn remove_table_works_with_crlf_and_bom() {
    let input = format!("\u{feff}{}", crlf(MANIFEST));
    let mut doc = open(&input);
    assert!(doc.remove_table(&["outputs", "alacritty-theme"]));
    let removed = "\n# 終端機配色\n[outputs.alacritty-theme]\ntemplate = \"templates/alacritty.toml.j2\"\ntarget = \"~/.config/alacritty/theme.toml\"\nwhen = { os = [\"linux\", \"macos\"], tags = [\"desktop\"] }\n";
    assert_eq!(doc.to_text(), edit(&input, &crlf(removed), ""));
}

#[test]
fn remove_table_keeps_a_comment_that_is_not_right_above_it() {
    let text = "[a]\nx = 1\n\n# about the file\n\n[b]\ny = 2\n\n[c]\nz = 3\n";
    let mut doc = open(text);
    assert!(doc.remove_table(&["b"]));
    assert_eq!(
        doc.to_text(),
        "[a]\nx = 1\n\n# about the file\n\n[c]\nz = 3\n"
    );
}

#[test]
fn remove_the_first_table_keeps_the_file_header_comment() {
    let text = "# manifest of my laptop\n\n# the shell\n[outputs.a]\nx = 1\n\n# the editor\n[outputs.b]\ny = 2\n";
    let mut doc = open(text);
    assert!(doc.remove_table(&["outputs", "a"]));
    assert_eq!(
        doc.to_text(),
        "# manifest of my laptop\n\n# the editor\n[outputs.b]\ny = 2\n"
    );
}

#[test]
fn remove_the_only_table_keeps_the_file_header_comment() {
    let mut doc = open("# manifest\n\n# the shell\n[outputs.a]\nx = 1\n");
    assert!(doc.remove_table(&["outputs", "a"]));
    assert_eq!(doc.to_text(), "# manifest\n");
    // The parent that only existed for the table is gone too.
    assert!(!doc.has_table(&["outputs"]));
}

#[test]
fn remove_the_last_table_keeps_what_follows_it() {
    let text = "[a]\nx = 1\n\n# the end of b\n[b]\ny = 2\n\n# footer\n";
    let mut doc = open(text);
    assert!(doc.remove_table(&["b"]));
    assert_eq!(doc.to_text(), "[a]\nx = 1\n\n# footer\n");
}

#[test]
fn remove_table_removes_its_sub_tables() {
    let text = "[a]\nx = 1\n\n# b\n[outputs.b]\ny = 2\n\n[outputs.b.sub]\nz = 3\n\n# c\n[outputs.c]\nw = 4\n";
    let mut doc = open(text);
    assert!(doc.remove_table(&["outputs", "b"]));
    assert_eq!(doc.to_text(), "[a]\nx = 1\n\n# c\n[outputs.c]\nw = 4\n");
    assert!(doc.has_table(&["outputs", "c"]));
}

#[test]
fn remove_table_works_on_a_table_with_an_indented_header() {
    let text = "[a]\nx = 1\n\n# b\n  [b]\n  y = 2\n";
    let mut doc = open(text);
    assert!(doc.remove_table(&["b"]));
    assert_eq!(doc.to_text(), "[a]\nx = 1\n");
}

#[test]
fn remove_table_works_on_dotted_and_inline_tables() {
    let mut doc = open(MANIFEST);
    assert!(doc.remove_table(&["outputs", "nvim-colors", "target"]));
    let expected = edit(
        MANIFEST,
        "\ttarget.linux = \"~/.config/nvim/colors/rosamta.lua\"\n\ttarget.macos = \"~/.config/nvim/colors/rosamta.lua\"\n",
        "",
    );
    assert_eq!(doc.to_text(), expected);

    let mut doc = open(MANIFEST);
    assert!(doc.remove_table(&["outputs", "alacritty-theme", "when"]));
    let expected = edit(
        MANIFEST,
        "when = { os = [\"linux\", \"macos\"], tags = [\"desktop\"] }\n",
        "",
    );
    assert_eq!(doc.to_text(), expected);
}

#[test]
fn remove_table_returns_false_for_what_is_not_a_table() {
    let mut doc = open(MANIFEST);
    assert!(!doc.remove_table(&["outputs", "gone"]));
    assert!(!doc.remove_table(&["outputs", "bashrc", "copy"]));
    assert!(!doc.remove_table(&[]));
    assert_eq!(doc.to_text(), MANIFEST);
}

#[test]
fn add_then_remove_table_gets_back_the_original_text() {
    let mut doc = open(MANIFEST);
    doc.set(&["outputs", "tmux", "copy"], s("files/tmux.conf"));
    assert!(doc.remove_table(&["outputs", "tmux"]));
    assert_eq!(doc.to_text(), MANIFEST);
}

#[test]
fn local_tag_edit_changes_only_the_tag_line() {
    let mut doc = open(LOCAL);
    doc.set(&["tags"], strings(&["desktop"]));
    assert_eq!(
        doc.to_text(),
        edit(LOCAL, "[\"desktop\", \"work\"]", "[\"desktop\"]")
    );
}

#[test]
fn editing_a_clone_leaves_the_original_alone() {
    let doc = open(MANIFEST);
    let mut copy = doc.clone();
    copy.set(&["source", "root"], s("x"));
    assert_eq!(doc.to_text(), MANIFEST);
    assert_ne!(copy.to_text(), MANIFEST);
}
