//! State file JSON and the load and commit procedures (SDS §4.11, §5.10).

use super::{LoadedState, StateFile, StateLoadResult, StateStore};
use crate::ports::{BoundFs, FsError, StagedTemp};

pub(super) fn to_bytes(file: &StateFile) -> Vec<u8> {
    let _ = file;
    todo!("§5.10 state JSON")
}

pub(super) fn load(store: &StateStore<'_>) -> StateLoadResult {
    let _ = (store.fs, store.sync);
    todo!("§4.11 StateStore::load")
}

pub(super) fn commit(
    store: &StateStore<'_>,
    bound: &BoundFs<'_>,
    base: &LoadedState,
    new: &StateFile,
    temp: StagedTemp,
) -> Result<LoadedState, FsError> {
    let _ = (store, bound, base, new, temp);
    todo!("§4.11 StateStore::commit")
}
