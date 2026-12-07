//! The override layer rules (SDS §4.4).

use super::ResolvedValues;
use crate::config::{EffectiveConfig, LocalSettings};
use crate::diag::Diagnostics;
use crate::host::HostContext;

pub(super) fn resolve(
    config: &EffectiveConfig,
    host: &HostContext,
    local: &LocalSettings,
    diags: &mut Diagnostics,
) -> ResolvedValues {
    let _ = (config, host, local, diags);
    todo!("§4.4 ValueResolver::resolve")
}
