//! Output names, copy names, write order, and the three forget steps
//! (SDS §4.8).

use super::{AddRequest, ManifestService, OperationResult, OutputPropertyPatch};
use crate::diag::{Checked, Diagnostics};
use crate::name::OutputName;
use crate::ports::WriteLock;

pub(super) fn add(
    service: &ManifestService<'_>,
    lock: &WriteLock,
    req: AddRequest,
    diags: &mut Diagnostics,
) -> Checked<OperationResult> {
    let _ = (service.fs, service.host, service.layout, service.state);
    let _ = (service.sync, lock, req, diags);
    todo!("§4.8 ManifestService::add")
}

pub(super) fn update(
    service: &ManifestService<'_>,
    lock: &WriteLock,
    name: &OutputName,
    patch: OutputPropertyPatch,
    diags: &mut Diagnostics,
) -> Checked<OperationResult> {
    let _ = (service, lock, name, patch, diags);
    todo!("§4.8 ManifestService::update")
}

pub(super) fn forget(
    service: &ManifestService<'_>,
    lock: &WriteLock,
    name: &OutputName,
    diags: &mut Diagnostics,
) -> Checked<OperationResult> {
    let _ = (service, lock, name, diags);
    todo!("§4.8 ManifestService::forget")
}
