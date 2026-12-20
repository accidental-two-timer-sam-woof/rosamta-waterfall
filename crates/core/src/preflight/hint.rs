//! Fix hints with similar names (edit distance <= 2, SDS §4.6, §5.5).

/// Maximum Levenshtein distance for a candidate to count as similar.
const MAX_DISTANCE: usize = 2;

/// Levenshtein edit distance over Unicode scalar values.
pub(super) fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let substitution = diagonal + usize::from(ca != cb);
            diagonal = row[j + 1];
            row[j + 1] = substitution.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[b.len()]
}

/// Formats a "did you mean ..." hint from candidates within [`MAX_DISTANCE`] of
/// `name`, closest first. When none are close, lists all candidates with
/// `otherwise` as a prefix. Returns `None` if there are no candidates.
pub(super) fn similar<'a>(
    name: &str,
    candidates: impl IntoIterator<Item = &'a str>,
    otherwise: &str,
) -> Option<String> {
    let mut all: Vec<&str> = candidates.into_iter().collect();
    all.sort_unstable();
    all.dedup();
    if all.is_empty() {
        return None;
    }
    let mut close: Vec<(usize, &str)> = all
        .iter()
        .map(|&c| (edit_distance(name, c), c))
        .filter(|&(d, c)| d <= MAX_DISTANCE && c != name)
        .collect();
    close.sort_unstable();
    Some(if close.is_empty() {
        format!("{otherwise}: {}", all.join(", "))
    } else {
        let names: Vec<&str> = close.into_iter().map(|(_, c)| c).collect();
        format!("did you mean {}?", names.join(" or "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_distance_measures_single_and_multi_edits() {
        assert_eq!(edit_distance("forground", "foreground"), 1);
        assert_eq!(edit_distance("thme", "theme"), 1);
        assert_eq!(edit_distance("themex", "theme"), 1);
        assert_eq!(edit_distance("tme", "theme"), 2);
        assert_eq!(edit_distance("xyz", "theme"), 5);
        assert_eq!(edit_distance("theme", "theme"), 0);
    }

    #[test]
    fn similar_returns_closest_matches_or_full_list() {
        let candidates = ["background", "cursor", "foreground"];
        assert_eq!(
            similar("forground", candidates, "available fields are").as_deref(),
            Some("did you mean foreground?")
        );
        assert_eq!(
            similar("zzz", candidates, "available fields are").as_deref(),
            Some("available fields are: background, cursor, foreground")
        );
        assert_eq!(similar("x", [], "available fields are"), None);
    }
}
