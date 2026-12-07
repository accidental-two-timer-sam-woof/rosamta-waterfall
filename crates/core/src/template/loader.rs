//! Reading template and verbatim sources (SDS §4.5).

use super::{LoadedSource, References, SourceLoader};
use crate::config::OutputDefinition;
use crate::diag::{Checked, Diagnostics};

pub(super) fn load(
    loader: &SourceLoader<'_>,
    output: &OutputDefinition,
    budget_remaining: Option<u64>,
    diags: &mut Diagnostics,
) -> Checked<LoadedSource> {
    let _ = (loader.fs, loader.layout, loader.engine);
    let _ = (output, budget_remaining, diags);
    todo!("§4.5 SourceLoader::load")
}

pub(super) fn references(
    loader: &SourceLoader<'_>,
    output: &OutputDefinition,
    diags: &mut Diagnostics,
) -> Checked<References> {
    let _ = (loader, output, diags);
    todo!("§4.5 SourceLoader::references")
}
