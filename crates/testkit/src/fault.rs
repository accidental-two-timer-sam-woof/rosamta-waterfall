//! Decorator that wraps another adapter.

use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    BindProof, FsError, FsIdentity, FsLockAcquire, FsMutate, FsObserve, InstanceToken, LockGuard,
};

/// Decorator around another adapter. It forwards the inner adapter's
/// [`InstanceToken`], so a lock taken through the decorator binds to the
/// inner adapter and the reverse.
pub struct FaultFs<'a, T> {
    inner: &'a T,
}

impl<'a, T> FaultFs<'a, T> {
    pub fn new(inner: &'a T) -> Self {
        Self { inner }
    }
}

impl<T: FsIdentity> FsIdentity for FaultFs<'_, T> {
    fn instance(&self) -> &InstanceToken {
        self.inner.instance()
    }
}

impl<T: FsObserve> FsObserve for FaultFs<'_, T> {
    fn read_file(&self, at: &HomePath, max_bytes: u64) -> Result<Vec<u8>, FsError> {
        self.inner.read_file(at, max_bytes)
    }

    fn dir_exists(&self, at: &HomePath) -> bool {
        self.inner.dir_exists(at)
    }
}

impl<T: FsLockAcquire> FsLockAcquire for FaultFs<'_, T> {
    fn lock_exclusive(&self, state_dir: &HomePath) -> Result<Box<dyn LockGuard>, FsError> {
        self.inner.lock_exclusive(state_dir)
    }
}

impl<T: FsMutate> FsMutate for FaultFs<'_, T> {
    fn ensure_private_dir(&self, proof: &BindProof<'_>, at: &HomePath) -> Result<(), FsError> {
        self.inner.ensure_private_dir(proof, at)
    }

    fn write_atomic(
        &self,
        proof: &BindProof<'_>,
        at: &HomePath,
        data: &[u8],
    ) -> Result<(), FsError> {
        self.inner.write_atomic(proof, at, data)
    }

    fn raw_temp_name(&self, proof: &BindProof<'_>, at: &HomePath) -> HomePath {
        self.inner.raw_temp_name(proof, at)
    }
}
