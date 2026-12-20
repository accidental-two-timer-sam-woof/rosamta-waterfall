//! State file JSON and the load and commit procedures (SDS §4.11, §5.10).

use std::fmt::Write as _;

use serde_json::{Map, Value};

use super::{
    ComparisonMetadata, LoadedState, ManagedOutputRecord, StateFile, StateLoadResult, StateStore,
};
use crate::name::{OutputName, Permissions};
use crate::path::HomePath;
use crate::ports::{
    Applied, BoundFs, FsError, FsErrorKind, FsOp, NewMode, OpKind, PersistentId, Sha256, Source,
    StagedTemp, StaleWhat, SyncPoint,
};

/// The format this version writes and reads.
const FORMAT: u64 = 1;

/// Far above the ~150 KB of 500 records (§5.10); only guards against
/// reading an unrelated huge file into memory.
const MAX_STATE_BYTES: u64 = 64 << 20;

pub(super) fn to_bytes(file: &StateFile) -> Vec<u8> {
    let mut out = String::from("{\n  \"format\": 1,\n  \"outputs\": [");
    for (i, record) in file.records().enumerate() {
        out.push_str(if i == 0 { "\n" } else { ",\n" });
        write_record(&mut out, record);
    }
    if file.records.is_empty() {
        out.push_str("]\n}\n");
    } else {
        out.push_str("\n  ]\n}\n");
    }
    out.into_bytes()
}

fn write_record(out: &mut String, record: &ManagedOutputRecord) {
    let _ = write!(
        out,
        "    {{\n      \"name\": {},\n      \"target\": {},\n      \"parent\": {},\n      \
         \"observed\": {},\n      \"desired\": {}",
        json_string(record.output.as_str()),
        json_string(record.target.as_str()),
        persistent_id_json(&record.parent),
        metadata_json(&record.observed),
        metadata_json(&record.desired),
    );
    if record.forget_pending {
        out.push_str(",\n      \"forget_pending\": true");
    }
    out.push_str("\n    }");
}

fn json_string(text: &str) -> String {
    Value::String(text.to_owned()).to_string()
}

fn persistent_id_json(id: &PersistentId) -> String {
    match id.volume {
        Some(volume) => format!(
            "{{ \"volume\": \"{volume:016x}\", \"file_id\": \"{:016x}\" }}",
            id.file
        ),
        None => format!("{{ \"file_id\": \"{:016x}\" }}", id.file),
    }
}

fn metadata_json(meta: &ComparisonMetadata) -> String {
    let mode = match meta.mode {
        Some(mode) => json_string(&mode.to_string()),
        None => "null".to_owned(),
    };
    format!(
        "{{ \"sha256\": \"{}\", \"mode\": {mode} }}",
        meta.sha256.to_hex()
    )
}

pub(super) fn load(store: &StateStore<'_>) -> StateLoadResult {
    let path = store.path();
    let prepared = match store.fs.prepare_read(&path, MAX_STATE_BYTES) {
        Ok(prepared) => prepared,
        Err(err) if err.kind == FsErrorKind::NotFound => return load_missing(store, &path, err),
        Err(err) => return StateLoadResult::Unreadable(err),
    };
    store
        .sync
        .reach(SyncPoint::BeforeCapture, OpKind::StateLoad, Some(&path));
    let outcome = match prepared.execute().and_then(|executed| executed.confirm()) {
        Ok(outcome) => outcome,
        Err(err) => return StateLoadResult::Unreadable(err),
    };
    let Some(bytes) = outcome.content else {
        return StateLoadResult::Unreadable(FsError::new(FsErrorKind::Io, path));
    };
    match parse(&bytes) {
        Ok(file) => StateLoadResult::Loaded(LoadedState {
            file,
            observation: outcome.result,
        }),
        Err(Invalid::Newer(format)) => StateLoadResult::Newer { format },
        Err(Invalid::Corrupt { reason, line }) => StateLoadResult::Corrupt { reason, line },
    }
}

/// `prepare_read` found nothing: observe the location so the first commit
/// can create the file there. Something that appeared in between is
/// reported as the original error rather than loaded without the sync
/// point.
fn load_missing(store: &StateStore<'_>, path: &HomePath, err: FsError) -> StateLoadResult {
    match store.fs.inspect(path, crate::ports::Content::Discard) {
        Ok(inspection) if inspection.observation.kind().is_none() => {
            StateLoadResult::Loaded(LoadedState {
                file: StateFile::default(),
                observation: inspection.observation,
            })
        }
        Ok(_) => StateLoadResult::Unreadable(err),
        Err(err) => StateLoadResult::Unreadable(err),
    }
}

pub(super) fn commit(
    store: &StateStore<'_>,
    bound: &BoundFs<'_>,
    base: &LoadedState,
    new: &StateFile,
    temp: StagedTemp,
) -> Result<LoadedState, FsError> {
    let path = store.path();
    let bytes = new.to_bytes();
    let expect = &base.observation;
    let content = Source::Bytes(&bytes);
    let mode = NewMode::Declared(0o600);
    let op = if expect.kind().is_none() {
        FsOp::CreateFile {
            expect,
            content,
            mode,
            temp: &temp,
        }
    } else {
        FsOp::ReplaceFile {
            expect,
            content,
            mode,
            temp: &temp,
        }
    };
    let prepared = bound.prepare(op)?;
    store
        .sync
        .reach(SyncPoint::BeforeOperation, OpKind::StateCommit, Some(&path));
    let executed = prepared.execute()?;
    store
        .sync
        .reach(SyncPoint::AfterOperation, OpKind::StateCommit, Some(&path));
    let outcome = executed.confirm()?;
    if outcome.written.map(|v| v.sha256) != Some(Sha256::digest(&bytes)) {
        return Err(
            FsError::new(FsErrorKind::Stale(StaleWhat::UnexpectedResult), path)
                .with_applied(Applied::Yes),
        );
    }
    Ok(LoadedState {
        file: new.clone(),
        observation: outcome.result,
    })
}

/// Why a state file was not loaded.
#[derive(Debug, PartialEq)]
enum Invalid {
    Newer(u64),
    Corrupt { reason: String, line: Option<u32> },
}

fn corrupt(reason: impl Into<String>) -> Invalid {
    Invalid::Corrupt {
        reason: reason.into(),
        line: None,
    }
}

/// §5.10 load rules. The format is checked before anything else, so a file
/// from a newer version is never reported as corrupt for fields this
/// version does not know.
fn parse(bytes: &[u8]) -> Result<StateFile, Invalid> {
    let value: Value = serde_json::from_slice(bytes).map_err(|e| Invalid::Corrupt {
        reason: e.to_string(),
        line: u32::try_from(e.line()).ok().filter(|&line| line > 0),
    })?;
    let Value::Object(top) = value else {
        return Err(corrupt("the top level is not an object"));
    };
    let format = match top.get("format") {
        None => return Err(corrupt("missing \"format\"")),
        Some(v) => v
            .as_u64()
            .ok_or_else(|| corrupt("\"format\" is not a non-negative integer"))?,
    };
    if format > FORMAT {
        return Err(Invalid::Newer(format));
    }
    if format != FORMAT {
        return Err(corrupt(format!("unsupported format {format}")));
    }
    only_keys(&top, "the top level", &["format", "outputs"], &[])?;
    let Some(Value::Array(outputs)) = top.get("outputs") else {
        return Err(corrupt("\"outputs\" is missing or not an array"));
    };
    let mut file = StateFile::default();
    for (i, output) in outputs.iter().enumerate() {
        let record =
            parse_record(output).map_err(|reason| corrupt(format!("outputs[{i}]: {reason}")))?;
        if file.get(&record.target).is_some() {
            return Err(corrupt(format!(
                "outputs[{i}]: target {:?} appears twice",
                record.target.as_str()
            )));
        }
        file.put(record);
    }
    Ok(file)
}

fn only_keys(
    object: &Map<String, Value>,
    what: &str,
    required: &[&str],
    optional: &[&str],
) -> Result<(), Invalid> {
    check_keys(object, required, optional).map_err(|reason| corrupt(format!("{what}: {reason}")))
}

/// Requires every key in `required`, allows those in `optional`, and
/// rejects any other.
fn check_keys(
    object: &Map<String, Value>,
    required: &[&str],
    optional: &[&str],
) -> Result<(), String> {
    if let Some(missing) = required.iter().find(|key| !object.contains_key(**key)) {
        return Err(format!("missing \"{missing}\""));
    }
    if let Some(unknown) = object
        .keys()
        .find(|key| !required.contains(&key.as_str()) && !optional.contains(&key.as_str()))
    {
        return Err(format!("unknown field \"{unknown}\""));
    }
    Ok(())
}

fn parse_record(value: &Value) -> Result<ManagedOutputRecord, String> {
    let Value::Object(object) = value else {
        return Err("not an object".to_owned());
    };
    check_keys(
        object,
        &["name", "target", "parent", "observed", "desired"],
        &["forget_pending"],
    )?;
    let output: OutputName = string_field(object, "name")?
        .parse()
        .map_err(|e| format!("\"name\": {e}"))?;
    let target =
        HomePath::parse(string_field(object, "target")?).map_err(|e| format!("\"target\": {e}"))?;
    let parent = parse_persistent_id(&object["parent"]).map_err(|e| format!("\"parent\": {e}"))?;
    let observed = parse_metadata(&object["observed"]).map_err(|e| format!("\"observed\": {e}"))?;
    let desired = parse_metadata(&object["desired"]).map_err(|e| format!("\"desired\": {e}"))?;
    let forget_pending = match object.get("forget_pending") {
        None => false,
        Some(Value::Bool(flag)) => *flag,
        Some(_) => return Err("\"forget_pending\" is not a boolean".to_owned()),
    };
    Ok(ManagedOutputRecord {
        output,
        target,
        parent,
        observed,
        desired,
        forget_pending,
    })
}

fn string_field<'v>(object: &'v Map<String, Value>, key: &str) -> Result<&'v str, String> {
    object[key]
        .as_str()
        .ok_or_else(|| format!("\"{key}\" is not a string"))
}

fn parse_persistent_id(value: &Value) -> Result<PersistentId, String> {
    let Value::Object(object) = value else {
        return Err("not an object".to_owned());
    };
    check_keys(object, &["file_id"], &["volume"])?;
    let file = hex_field(object, "file_id", 32)?;
    let volume = match object.get("volume") {
        None => None,
        Some(_) => Some(hex_field(object, "volume", 16)? as u64),
    };
    Ok(PersistentId { volume, file })
}

/// A hexadecimal string of 1 to `max_digits` digits.
fn hex_field(object: &Map<String, Value>, key: &str, max_digits: usize) -> Result<u128, String> {
    let text = string_field(object, key)?;
    if text.is_empty() || text.len() > max_digits || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("\"{key}\" is not a hexadecimal number"));
    }
    u128::from_str_radix(text, 16).map_err(|e| format!("\"{key}\": {e}"))
}

fn parse_metadata(value: &Value) -> Result<ComparisonMetadata, String> {
    let Value::Object(object) = value else {
        return Err("not an object".to_owned());
    };
    check_keys(object, &["sha256", "mode"], &[])?;
    let sha256 = parse_sha256(string_field(object, "sha256")?)
        .ok_or_else(|| "\"sha256\" is not 64 hexadecimal digits".to_owned())?;
    let mode = match &object["mode"] {
        Value::Null => None,
        Value::String(text) => {
            Some(parse_mode(text).ok_or_else(|| format!("\"mode\" {text:?} is not 000 to 777"))?)
        }
        _ => return Err("\"mode\" is not a string or null".to_owned()),
    };
    Ok(ComparisonMetadata { sha256, mode })
}

fn parse_sha256(text: &str) -> Option<Sha256> {
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0u8; 32];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(Sha256::from_bytes(bytes))
}

/// Three octal digits, or four with a leading zero as written by
/// `Permissions`' `Display`.
fn parse_mode(text: &str) -> Option<Permissions> {
    let digits = match text.len() {
        3 => text,
        4 => text.strip_prefix('0')?,
        _ => return None,
    };
    if !digits.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
        return None;
    }
    Permissions::new(u16::from_str_radix(digits, 8).ok()?)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn record(target: &str, forget_pending: bool) -> ManagedOutputRecord {
        let meta = |content: &[u8], mode: Option<u16>| ComparisonMetadata {
            sha256: Sha256::digest(content),
            mode: mode.and_then(Permissions::new),
        };
        ManagedOutputRecord {
            output: "ssh-config".parse().unwrap(),
            target: HomePath::parse(target).unwrap(),
            parent: PersistentId {
                volume: None,
                file: 0x2f1,
            },
            observed: meta(b"a", Some(0o600)),
            desired: meta(b"b", None),
            forget_pending,
        }
    }

    fn text(file: &StateFile) -> String {
        String::from_utf8(file.to_bytes()).unwrap()
    }

    fn corrupt_reason(json: &str) -> String {
        match parse(json.as_bytes()) {
            Err(Invalid::Corrupt { reason, .. }) => reason,
            other => panic!("expected corrupt, got {other:?}"),
        }
    }

    const SHA_A: &str = "ca978112ca1bbdcafac231b39a23dc4da786eff8146d14b2b8e6c8b4a9c9e0f5";

    fn one_output(fields: &str) -> String {
        format!(r#"{{"format": 1, "outputs": [{{{fields}}}]}}"#)
    }

    fn valid_fields() -> String {
        format!(
            concat!(
                r#""name": "x", "target": ".x", "parent": {{"file_id": "2f1"}}, "#,
                r#""observed": {{"sha256": "{sha}", "mode": "0644"}}, "#,
                r#""desired": {{"sha256": "{sha}", "mode": null}}"#,
            ),
            sha = SHA_A
        )
    }

    #[test]
    fn empty_state_has_a_fixed_form() {
        assert_eq!(
            text(&StateFile::default()),
            "{\n  \"format\": 1,\n  \"outputs\": []\n}\n"
        );
        assert_eq!(
            parse(StateFile::default().to_bytes().as_slice()),
            Ok(StateFile::default())
        );
    }

    #[test]
    fn records_are_written_sorted_by_target_and_read_back() {
        let a = StateFile::from_records([record(".zshrc", false), record(".a/b", true)]);
        let b = StateFile::from_records([record(".a/b", true), record(".zshrc", false)]);
        assert_eq!(a.to_bytes(), b.to_bytes());
        let out = text(&a);
        assert!(
            out.find(".a/b").unwrap() < out.find(".zshrc").unwrap(),
            "{out}"
        );
        assert!(
            out.contains(r#""parent": { "file_id": "00000000000002f1" }"#),
            "{out}"
        );
        assert!(out.contains(r#""mode": "0600""#), "{out}");
        assert!(out.contains(r#""mode": null"#), "{out}");
        assert_eq!(out.matches("forget_pending").count(), 1, "{out}");
        assert_eq!(parse(&a.to_bytes()), Ok(a));
    }

    #[test]
    fn windows_identities_keep_the_volume() {
        let mut r = record(".x", false);
        r.parent = PersistentId {
            volume: Some(0xabcd),
            file: u128::MAX,
        };
        let file = StateFile::from_records([r]);
        assert!(text(&file).contains(&format!("\"file_id\": \"{:x}\"", u128::MAX)));
        assert_eq!(parse(&file.to_bytes()), Ok(file));
    }

    #[test]
    fn names_and_paths_are_json_escaped() {
        let mut r = record(".config/a \"quoted\" name", false);
        r.output = "a_b".parse().unwrap();
        let file = StateFile::from_records([r]);
        assert!(text(&file).contains(r#"".config/a \"quoted\" name""#));
        assert_eq!(parse(&file.to_bytes()), Ok(file));
    }

    #[test]
    fn a_valid_minimal_file_parses() {
        let file = parse(one_output(&valid_fields()).as_bytes()).unwrap();
        let r = file.get(&HomePath::parse(".x").unwrap()).unwrap();
        assert_eq!(r.observed.mode.map(Permissions::bits), Some(0o644));
        assert_eq!(r.desired.mode, None);
        assert!(!r.forget_pending);
        assert_eq!(r.parent.file, 0x2f1);
    }

    #[test]
    fn newer_formats_are_reported_apart_from_corruption() {
        assert_eq!(
            parse(br#"{"format": 2, "records": "whatever"}"#),
            Err(Invalid::Newer(2))
        );
        assert!(corrupt_reason(r#"{"format": 0, "outputs": []}"#).contains("format 0"));
        assert!(corrupt_reason(r#"{"outputs": []}"#).contains("format"));
        assert!(corrupt_reason(r#"{"format": "1", "outputs": []}"#).contains("format"));
    }

    #[test]
    fn syntax_errors_carry_the_line() {
        match parse(b"{\n  \"format\": 1,\n  \"outputs\": [\n") {
            Err(Invalid::Corrupt { line, .. }) => assert_eq!(line, Some(4)),
            other => panic!("{other:?}"),
        }
        assert!(matches!(parse(b"\xff"), Err(Invalid::Corrupt { .. })));
    }

    #[test]
    fn missing_unknown_and_duplicate_fields_are_corrupt() {
        assert!(corrupt_reason(r#"{"format": 1}"#).contains("outputs"));
        assert!(corrupt_reason(r#"{"format": 1, "outputs": [], "x": 1}"#).contains("\"x\""));
        let without_desired = one_output(&valid_fields().replace(
            &format!(r#", "desired": {{"sha256": "{SHA_A}", "mode": null}}"#),
            "",
        ));
        assert!(corrupt_reason(&without_desired).contains("desired"));
        let extra = one_output(&format!(r#"{}, "extra": 1"#, valid_fields()));
        assert!(corrupt_reason(&extra).contains("extra"));
        let twice = format!(
            r#"{{"format": 1, "outputs": [{{{0}}}, {{{0}}}]}}"#,
            valid_fields()
        );
        assert!(corrupt_reason(&twice).contains("twice"));
        let no_mode = one_output(&valid_fields().replace(r#", "mode": null"#, ""));
        assert!(corrupt_reason(&no_mode).contains("mode"));
    }

    #[test]
    fn hexadecimal_and_mode_values_are_checked() {
        let cases = [
            (r#"{"file_id": "2f1"}"#, r#"{"file_id": "xyz"}"#),
            (r#"{"file_id": "2f1"}"#, r#"{"file_id": "+2f1"}"#),
            (r#"{"file_id": "2f1"}"#, r#"{"file_id": ""}"#),
            (r#"{"file_id": "2f1"}"#, r#"{"file_id": 753}"#),
            (
                r#"{"file_id": "2f1"}"#,
                r#"{"file_id": "2f1", "volume": "g"}"#,
            ),
            (SHA_A, &SHA_A[1..]),
            (SHA_A, &SHA_A.replace('a', "z")),
            (r#""mode": "0644""#, r#""mode": "0800""#),
            (r#""mode": "0644""#, r#""mode": "1777""#),
            (r#""mode": "0644""#, r#""mode": "64""#),
            (r#""mode": "0644""#, r#""mode": 420"#),
            ("\"name\": \"x\"", "\"name\": \"-x\""),
            ("\"target\": \".x\"", "\"target\": \"/etc/x\""),
        ];
        for (good, bad) in cases {
            let fields = valid_fields().replacen(good, bad, 1);
            assert_ne!(fields, valid_fields(), "{bad}");
            corrupt_reason(&one_output(&fields));
        }
        let three = valid_fields().replace(r#""mode": "0644""#, r#""mode": "755""#);
        let file = parse(one_output(&three).as_bytes()).unwrap();
        let r = file.records().next().unwrap();
        assert_eq!(r.observed.mode.map(Permissions::bits), Some(0o755));
        let forget = one_output(&format!(r#"{}, "forget_pending": "yes""#, valid_fields()));
        corrupt_reason(&forget);
    }
}
