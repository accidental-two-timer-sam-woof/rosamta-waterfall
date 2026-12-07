//! Profile rule matching (SDS §4.2, FR-PRF-007). The AND and OR rules live
//! only here; `ValueResolver`, `Planner`, and `QueryService` call them.

use super::{EnabledOutputs, LocalSettings, Profile, ProfileRule};
use crate::host::HostContext;

pub(super) fn matches(rule: &ProfileRule, host: &HostContext, local: &LocalSettings) -> bool {
    let _ = (rule, host, local);
    todo!("§4.2 ProfileRule::matches")
}

pub(super) fn enabled(
    profile: &Profile,
    host: &HostContext,
    local: &LocalSettings,
) -> EnabledOutputs {
    let _ = (profile, host, local);
    todo!("§4.2 Profile::enabled")
}
