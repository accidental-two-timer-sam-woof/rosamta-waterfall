//! Output name derivation, copy path suffixing, and similar-name matching
//! (SDS §4.8, §5.4).

use crate::config::Manifest;
use crate::name::OutputName;
use crate::path::{HomePath, PathSyntaxError, SourceRelPath};

/// The last `-<n>` suffix tried for a taken output name or copy location
/// (§4.8, §5.4).
pub(super) const MAX_NAME_SUFFIX: u32 = 99;

/// Derives a base [`OutputName`] from a target's file name (§4.8 `add` step 3):
/// strips leading `.`, replaces characters outside `[A-Za-z0-9_-]` (and any
/// leading `_`) with `-`, collapses consecutive `-`, trims leading and trailing
/// `-`, and falls back to `"file"` when empty.
pub(super) fn derive_output_name(file_name: &str) -> OutputName {
    let trimmed = file_name.trim_start_matches('.');
    let mut out = String::with_capacity(trimmed.len());
    let mut prev_dash = false;

    for c in trimmed.chars() {
        let valid = if out.is_empty() {
            c.is_ascii_alphanumeric()
        } else {
            c.is_ascii_alphanumeric() || c == '_' || c == '-'
        };
        if valid && c != '-' {
            out.push(c);
            prev_dash = false;
        } else if !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }

    while out.ends_with('-') {
        out.pop();
    }

    let candidate = if out.is_empty() { "file" } else { &out };
    match candidate.parse::<OutputName>() {
        Ok(name) => name,
        Err(_) => unreachable!("derived output name is always valid: {candidate:?}"),
    }
}

/// Whether `name` is already used by an effective output (user or built-in) or
/// a removed built-in output (§4.8 `add` step 3).
pub(super) fn is_name_taken(manifest: &Manifest, name: &OutputName) -> bool {
    manifest.get(name).is_some()
        || manifest
            .removed_builtins()
            .any(|(removed, _)| removed == name)
}

/// Picks an unused output name derived from `base`, trying `base`, `base-2`,
/// ..., up to [`MAX_NAME_SUFFIX`]. Returns `None` if all of them are taken.
pub(super) fn allocate_derived_name(manifest: &Manifest, base: &OutputName) -> Option<OutputName> {
    if !is_name_taken(manifest, base) {
        return Some(base.clone());
    }
    for n in 2..=MAX_NAME_SUFFIX {
        let candidate_str = format!("{}-{n}", base.as_str());
        if let Ok(candidate) = candidate_str.parse::<OutputName>()
            && !is_name_taken(manifest, &candidate)
        {
            return Some(candidate);
        }
    }
    None
}

/// Inserts `-<attempt>` before the file extension for `attempt >= 2` (§5.4).
///
/// A leading dot (such as `.gitconfig`) is part of the stem, not an extension,
/// so `.gitconfig` becomes `.gitconfig-2`, while `init.lua` becomes
/// `init-2.lua` and `.env.local` becomes `.env-2.local`.
pub(super) fn suffixed_file_name(file_name: &str, attempt: u32) -> String {
    if attempt <= 1 {
        return file_name.to_owned();
    }
    match file_name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem}-{attempt}.{ext}"),
        _ => format!("{file_name}-{attempt}"),
    }
}

/// Builds the source-relative path `files/<target>` for a given attempt
/// (`1..=MAX_NAME_SUFFIX`), applying [`suffixed_file_name`] to the final component.
pub(super) fn copy_rel_path(
    target: &HomePath,
    attempt: u32,
) -> Result<SourceRelPath, PathSyntaxError> {
    let file_name = suffixed_file_name(target.file_name(), attempt);
    let rel = match target.parent() {
        Some(parent) => format!("files/{}/{file_name}", parent.as_str()),
        None => format!("files/{file_name}"),
    };
    SourceRelPath::parse(&rel)
}

/// Joins a [`SourceRelPath`] onto the source directory to form a [`HomePath`].
pub(super) fn source_to_home(source_dir: &HomePath, rel: &SourceRelPath) -> HomePath {
    let mut path = source_dir.clone();
    for comp in rel.components() {
        path = path.join_known(comp);
    }
    path
}

/// Returns candidate names close to `target` by Levenshtein distance, sorted
/// by distance then lexicographically.
pub(super) fn similar_names<'a>(
    target: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Vec<&'a str> {
    let max_dist = (target.chars().count() / 2).clamp(1, 3);
    let mut matches: Vec<(usize, &'a str)> = candidates
        .into_iter()
        .filter_map(|cand| {
            let dist = levenshtein(target, cand);
            (dist <= max_dist).then_some((dist, cand))
        })
        .collect();
    matches.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    matches.into_iter().map(|(_, cand)| cand).collect()
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0; b.len() + 1];
    for (i, &ca) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn derives_output_names_per_sds_4_8() {
        let cases = [
            (".gitconfig", "gitconfig"),
            ("init.lua", "init-lua"),
            ("..hidden", "hidden"),
            ("my_app.conf", "my_app-conf"),
            ("_vimrc", "vimrc"),
            ("a--b..c", "a-b-c"),
            ("a.b.", "a-b"),
            ("...", "file"),
            ("---", "file"),
            ("___", "file"),
            ("my config (1).toml", "my-config-1-toml"),
        ];
        for (input, expected) in cases {
            assert_eq!(derive_output_name(input).as_str(), expected, "{input:?}");
        }
    }

    #[test]
    fn suffixes_copy_file_names_before_extension() {
        assert_eq!(suffixed_file_name("init.lua", 1), "init.lua");
        assert_eq!(suffixed_file_name("init.lua", 2), "init-2.lua");
        assert_eq!(suffixed_file_name(".gitconfig", 2), ".gitconfig-2");
        assert_eq!(suffixed_file_name(".env.local", 3), ".env-3.local");
        assert_eq!(suffixed_file_name("Makefile", 2), "Makefile-2");
        assert_eq!(suffixed_file_name("archive.tar.gz", 2), "archive.tar-2.gz");
    }

    #[test]
    fn copy_rel_path_preserves_home_relative_structure() {
        let target = HomePath::parse(".config/nvim/init.lua").unwrap();
        assert_eq!(
            copy_rel_path(&target, 1).unwrap().as_str(),
            "files/.config/nvim/init.lua"
        );
        assert_eq!(
            copy_rel_path(&target, 2).unwrap().as_str(),
            "files/.config/nvim/init-2.lua"
        );

        let root_file = HomePath::parse(".gitconfig").unwrap();
        assert_eq!(
            copy_rel_path(&root_file, 1).unwrap().as_str(),
            "files/.gitconfig"
        );
        assert_eq!(
            copy_rel_path(&root_file, 2).unwrap().as_str(),
            "files/.gitconfig-2"
        );
    }

    #[test]
    fn similar_names_ranks_closest_candidates() {
        assert_eq!(
            similar_names("ghotty", ["ghostty", "alacritty", "gitconfig"]),
            ["ghostty"]
        );
        assert!(similar_names("zzzzzz", ["ghostty", "alacritty"]).is_empty());
    }
}
