//! Fix hints that name similar names (USE-003, SDS §4.5).

/// Names within this edit distance count as similar.
const MAX_DISTANCE: usize = 2;

/// Levenshtein distance over characters.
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

/// "did you mean" with the candidates within [`MAX_DISTANCE`] of `name`,
/// closest first; without any, `otherwise` followed by every candidate.
/// `None` when there are no candidates at all.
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
    fn edit_distance_counts_insertions_deletions_and_substitutions() {
        assert_eq!(edit_distance("forground", "foreground"), 1);
        assert_eq!(edit_distance("theme", "theme"), 0);
        assert_eq!(edit_distance("", "abc"), 3);
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(edit_distance("é", "e"), 1);
    }

    #[test]
    fn similar_names_or_the_whole_list() {
        let fields = ["foreground", "background", "cursor"];
        assert_eq!(
            similar("forground", fields, "fields").as_deref(),
            Some("did you mean foreground?")
        );
        assert_eq!(
            similar("colour", fields, "the fields are").as_deref(),
            Some("the fields are: background, cursor, foreground")
        );
        assert_eq!(similar("x", [], "none"), None);
    }
}
