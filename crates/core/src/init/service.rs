//! Staging, moving in, merging the local settings, and withdrawal
//! (SDS §4.16).

use super::{InitializationRequest, InitializationResult, InitializationService};
use crate::diag::{Checked, Diagnostics};
use crate::ports::WriteLock;

pub(super) fn initialize(
    service: &InitializationService<'_>,
    lock: &WriteLock,
    req: &InitializationRequest,
    diags: &mut Diagnostics,
) -> Checked<InitializationResult> {
    let _ = (
        service.fs,
        service.host,
        service.sync,
        service.git,
        service.apply,
    );
    let _ = (lock, req, diags);
    todo!("§4.16 InitializationService::initialize")
}
