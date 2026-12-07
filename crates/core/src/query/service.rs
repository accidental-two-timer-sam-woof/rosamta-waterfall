//! Path matching and undetermined references for queries (SDS §4.9).

use super::{
    FindResult, OutputDescription, OutputKey, OutputListing, QueryService, RefQuery,
    ResolvedValueDescription,
};
use crate::diag::{Checked, Diagnostics};
use crate::name::FieldRef;

pub(super) fn list_outputs(
    query: &QueryService<'_>,
    diags: &mut Diagnostics,
) -> Vec<OutputListing> {
    let _ = (query.fs, query.host, query.layout, query.config);
    let _ = (query.local, query.values, query.sources, diags);
    todo!("§4.9 QueryService::list_outputs")
}

pub(super) fn find_outputs(
    query: &QueryService<'_>,
    q: &RefQuery,
    diags: &mut Diagnostics,
) -> Checked<FindResult> {
    let _ = (query, q, diags);
    todo!("§4.9 QueryService::find_outputs")
}

pub(super) fn describe_output(
    query: &QueryService<'_>,
    key: &OutputKey,
    diags: &mut Diagnostics,
) -> Checked<Vec<OutputDescription>> {
    let _ = (query, key, diags);
    todo!("§4.9 QueryService::describe_output")
}

pub(super) fn describe_value(
    query: &QueryService<'_>,
    field: &FieldRef,
    diags: &mut Diagnostics,
) -> Checked<ResolvedValueDescription> {
    let _ = (query, field, diags);
    todo!("§4.9 QueryService::describe_value")
}
