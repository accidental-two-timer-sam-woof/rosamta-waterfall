//! Converts arguments into core requests (SDS §9.2).

use rosamta_core::name::{FieldRef, NameError};
use rosamta_core::query::RefQuery;

/// `query refs`: a field when the text has a `.`, otherwise a module.
pub(crate) fn parse_ref_query(text: &str) -> Result<RefQuery, NameError> {
    if text.contains('.') {
        text.parse::<FieldRef>().map(RefQuery::Field)
    } else {
        text.parse().map(RefQuery::Module)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ref_query_is_a_field_only_with_a_dot() {
        assert!(matches!(parse_ref_query("git"), Ok(RefQuery::Module(_))));
        assert!(matches!(
            parse_ref_query("git.email"),
            Ok(RefQuery::Field(_))
        ));
        assert!(parse_ref_query("1git").is_err());
        assert!(parse_ref_query("git.1email").is_err());
    }
}
