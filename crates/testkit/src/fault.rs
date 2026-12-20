//! Decorator that wraps another adapter.

use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    BindProof, Content, DirEntry, FileId, FileInspection, FsError, FsIdentity, FsLockAcquire,
    FsLockProbe, FsMutate, FsObserve, FsOp, HeldDir, InstanceToken, LocationKey, LockGuard,
    LockProbe, PersistentId, Prepared, TreeListing,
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
    fn inspect(&self, at: &HomePath, content: Content) -> Result<FileInspection, FsError> {
        self.inner.inspect(at, content)
    }

    fn list_dir(&self, at: &HomePath) -> Result<Vec<DirEntry>, FsError> {
        self.inner.list_dir(at)
    }

    fn location_key(&self, at: &HomePath) -> Result<LocationKey, FsError> {
        self.inner.location_key(at)
    }

    fn case_sensitive(&self, dir: &HomePath) -> Result<bool, FsError> {
        self.inner.case_sensitive(dir)
    }

    fn home_id(&self) -> Result<FileId, FsError> {
        self.inner.home_id()
    }

    fn list_tree(&self, at: &HomePath) -> Result<TreeListing, FsError> {
        self.inner.list_tree(at)
    }

    fn prepare_read<'b>(
        &'b self,
        at: &HomePath,
        max_bytes: u64,
    ) -> Result<Box<dyn Prepared<'b> + 'b>, FsError> {
        self.inner.prepare_read(at, max_bytes)
    }
}

impl<T: FsLockProbe> FsLockProbe for FaultFs<'_, T> {
    fn probe(&self, state_dir: &HomePath) -> Result<LockProbe, FsError> {
        self.inner.probe(state_dir)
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

    fn hold_dir<'b>(
        &'b self,
        proof: &BindProof<'_>,
        expect: &rosamta_core::ports::Observation,
    ) -> Result<Box<dyn HeldDir + 'b>, FsError> {
        self.inner.hold_dir(proof, expect)
    }

    fn append_line(
        &self,
        proof: &BindProof<'_>,
        file: &HomePath,
        line: &str,
    ) -> Result<(), FsError> {
        self.inner.append_line(proof, file, line)
    }

    fn prepare<'b>(
        &'b self,
        proof: &'b BindProof<'_>,
        op: FsOp<'b>,
    ) -> Result<Box<dyn Prepared<'b> + 'b>, FsError> {
        self.inner.prepare(proof, op)
    }

    fn raw_temp_name(&self, proof: &BindProof<'_>, at: &HomePath) -> HomePath {
        self.inner.raw_temp_name(proof, at)
    }

    fn remove_temp(
        &self,
        proof: &BindProof<'_>,
        parent: Option<&HomePath>,
        dir_id: &PersistentId,
        name: &str,
    ) -> Result<(), FsError> {
        self.inner.remove_temp(proof, parent, dir_id, name)
    }
}
