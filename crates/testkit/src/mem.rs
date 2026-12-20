//! In-memory filesystem with links, permissions, identities, and the
//! observation checks of SDS §6.3.
//!
//! `MemFs` implements all four filesystem ports. Every bound operation,
//! reads included, checks its `Observation` in `prepare`, again in
//! `execute`, and walks once more in `confirm`, failing with
//! `FsErrorKind::Stale` when the tree no longer matches. `confirm` checks
//! the identity and, for a regular file, the version (content and mode) of
//! the result. When the path no longer leads to the held parent, `confirm`
//! undoes the operation through the held directories and reports
//! `Applied::Undone` (§6.3 step 5, ASM-06). Walks never follow links: a
//! link among the parent directories fails with `FsErrorKind::LinkInPath`.
//!
//! The setup methods (`write_file`, `mkdir`, `symlink`, ...) change the
//! tree directly, like another program would, so tests can invalidate an
//! observation between two calls.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

#[cfg(windows)]
use std::path::PathBuf;

use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    Applied, BindProof, CaptureInfo, Content, DirEntry, EntryKind, EntryState, Executed, FileId,
    FileInspection, FsError, FsErrorKind, FsIdentity, FsLockAcquire, FsLockProbe, FsMutate,
    FsObserve, FsOp, HeldDir, InstanceToken, LocationKey, LockGuard, LockProbe, NewMode,
    Observation, OpOutcome, OsErrorInfo, OtherKind, PersistentId, Prepared, SecurityInfo, Sha256,
    SharedGuard, Source, StaleWhat, TreeEntry, TreeListing, Version, WorkDir, is_temp_name,
};

/// The device number of every `MemFs` identity.
const DEVICE: u64 = 1;
/// The inode of the home directory.
const HOME: u64 = 1;
/// The process ID used in temporary names.
const PID: u32 = 4242;

#[derive(Debug, Clone)]
enum NodeKind {
    File(Vec<u8>),
    Dir(BTreeMap<String, u64>),
    Symlink(String),
    Other(OtherKind),
}

#[derive(Debug, Clone)]
struct Node {
    kind: NodeKind,
    mode: u32,
    modified: u64,
    changed: u64,
}

impl Node {
    fn entry_kind(&self) -> EntryKind {
        match self.kind {
            NodeKind::File(_) => EntryKind::Regular,
            NodeKind::Dir(_) => EntryKind::Directory,
            NodeKind::Symlink(_) => EntryKind::Symlink,
            NodeKind::Other(kind) => EntryKind::Other(kind),
        }
    }

    fn size(&self) -> u64 {
        match &self.kind {
            NodeKind::File(data) => data.len() as u64,
            NodeKind::Symlink(target) => target.len() as u64,
            NodeKind::Dir(_) | NodeKind::Other(_) => 0,
        }
    }
}

/// The result of walking the parents of a path.
enum Walk {
    /// Every parent exists; `dir` is the last one (home for a top-level
    /// name).
    Found { parents: Vec<u64>, dir: u64 },
    /// A parent is missing, or exists but is not a directory.
    Partial {
        parents: Vec<u64>,
        blocker: Option<(HomePath, EntryKind)>,
    },
}

#[derive(Debug, Clone)]
struct Tree {
    nodes: BTreeMap<u64, Node>,
    next_id: u64,
    tick: u64,
    temp_seq: u64,
}

fn fs_err(kind: FsErrorKind, at: &HomePath) -> FsError {
    FsError::new(kind, at.clone())
}

fn stale(what: StaleWhat, at: &HomePath) -> FsError {
    fs_err(FsErrorKind::Stale(what), at)
}

fn os_err(at: &HomePath, code: i32, message: &str) -> FsError {
    fs_err(FsErrorKind::Io, at).with_os(OsErrorInfo {
        code,
        message: message.to_owned(),
    })
}

fn file_id(inode: u64) -> FileId {
    FileId::unix(DEVICE, inode)
}

fn inode_of(id: FileId) -> Option<u64> {
    let persistent = id.persistent();
    (id == file_id(persistent.file as u64)).then_some(persistent.file as u64)
}

impl Tree {
    fn new() -> Self {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            HOME,
            Node {
                kind: NodeKind::Dir(BTreeMap::new()),
                mode: 0o700,
                modified: 0,
                changed: 0,
            },
        );
        Self {
            nodes,
            next_id: HOME + 1,
            tick: 0,
            temp_seq: 0,
        }
    }

    fn node(&self, inode: u64) -> &Node {
        &self.nodes[&inode]
    }

    fn touch(&mut self, inode: u64, content: bool) {
        self.tick += 1;
        let tick = self.tick;
        if let Some(node) = self.nodes.get_mut(&inode) {
            node.changed = tick;
            if content {
                node.modified = tick;
            }
        }
    }

    fn alloc(&mut self, kind: NodeKind, mode: u32) -> u64 {
        self.tick += 1;
        let inode = self.next_id;
        self.next_id += 1;
        self.nodes.insert(
            inode,
            Node {
                kind,
                mode,
                modified: self.tick,
                changed: self.tick,
            },
        );
        inode
    }

    fn children(&self, dir: u64) -> Option<&BTreeMap<String, u64>> {
        match &self.nodes.get(&dir)?.kind {
            NodeKind::Dir(children) => Some(children),
            _ => None,
        }
    }

    fn child(&self, dir: u64, name: &str) -> Option<u64> {
        self.children(dir)?.get(name).copied()
    }

    fn link(&mut self, dir: u64, name: &str, inode: u64) {
        if let Some(Node {
            kind: NodeKind::Dir(children),
            ..
        }) = self.nodes.get_mut(&dir)
        {
            children.insert(name.to_owned(), inode);
        }
        self.touch(dir, true);
    }

    fn unlink(&mut self, dir: u64, name: &str) -> Option<u64> {
        let removed = match self.nodes.get_mut(&dir) {
            Some(Node {
                kind: NodeKind::Dir(children),
                ..
            }) => children.remove(name),
            _ => None,
        };
        if let Some(inode) = removed {
            self.touch(dir, true);
            if !self.is_linked(inode) {
                self.nodes.remove(&inode);
            }
        }
        removed
    }

    fn is_linked(&self, inode: u64) -> bool {
        self.nodes.values().any(|node| match &node.kind {
            NodeKind::Dir(children) => children.values().any(|&c| c == inode),
            _ => false,
        })
    }

    /// Walks the parents of `at` from home without following links.
    fn walk_parents(&self, at: &HomePath) -> Result<Walk, FsError> {
        let chain = at.ancestors_and_self();
        let mut parents = Vec::new();
        let mut dir = HOME;
        for prefix in &chain[..chain.len() - 1] {
            let Some(inode) = self.child(dir, prefix.file_name()) else {
                return Ok(Walk::Partial {
                    parents,
                    blocker: None,
                });
            };
            match &self.node(inode).kind {
                NodeKind::Dir(_) => {
                    parents.push(inode);
                    dir = inode;
                }
                NodeKind::Symlink(target) => {
                    return Err(fs_err(
                        FsErrorKind::LinkInPath {
                            component: prefix.clone(),
                            points_to: Some(target.clone()),
                        },
                        at,
                    ));
                }
                _ => {
                    return Ok(Walk::Partial {
                        parents,
                        blocker: Some((prefix.clone(), self.node(inode).entry_kind())),
                    });
                }
            }
        }
        Ok(Walk::Found { parents, dir })
    }

    /// The directory inode of `at` itself, walking every component.
    fn walk_dir(&self, at: &HomePath) -> Result<u64, FsError> {
        match self.walk_parents(at)? {
            Walk::Found { dir, .. } => match self.child(dir, at.file_name()) {
                None => Err(fs_err(FsErrorKind::NotFound, at)),
                Some(inode) => match &self.node(inode).kind {
                    NodeKind::Dir(_) => Ok(inode),
                    NodeKind::Symlink(target) => Err(fs_err(
                        FsErrorKind::LinkInPath {
                            component: at.clone(),
                            points_to: Some(target.clone()),
                        },
                        at,
                    )),
                    _ => Err(fs_err(
                        FsErrorKind::NotRegular(self.node(inode).entry_kind()),
                        at,
                    )),
                },
            },
            Walk::Partial { .. } => Err(fs_err(FsErrorKind::NotFound, at)),
        }
    }

    fn version(&self, inode: u64) -> Option<Version> {
        let node = self.node(inode);
        match &node.kind {
            NodeKind::File(data) => Some(Version {
                sha256: Sha256::digest(data),
                mode: Some(node.mode),
            }),
            _ => None,
        }
    }

    fn observe(&self, at: &HomePath) -> Result<Observation, FsError> {
        let (parents, entry) = match self.walk_parents(at)? {
            Walk::Partial { parents, blocker } => (parents, EntryState::Missing { blocker }),
            Walk::Found { parents, dir } => {
                let entry = match self.child(dir, at.file_name()) {
                    None => EntryState::Missing { blocker: None },
                    Some(inode) => EntryState::Present {
                        kind: self.node(inode).entry_kind(),
                        id: file_id(inode),
                        version: self.version(inode),
                    },
                };
                (parents, entry)
            }
        };
        Ok(Observation {
            at: at.clone(),
            parents: parents.into_iter().map(file_id).collect(),
            entry,
        })
    }

    /// Checks `expect` against the tree (§6.3 steps 1 and 2). Returns the
    /// parent directory and the target inode, if any.
    fn check(&self, expect: &Observation) -> Result<(u64, Option<u64>), FsError> {
        let at = &expect.at;
        let (parents, dir) = match self.walk_parents(at)? {
            Walk::Found { parents, dir } => (parents, dir),
            Walk::Partial { parents, .. } => {
                return Err(stale(
                    StaleWhat::Parent {
                        depth: parents.len(),
                    },
                    at,
                ));
            }
        };
        for depth in 0..parents.len().max(expect.parents.len()) {
            let actual = parents.get(depth).map(|&inode| file_id(inode));
            if actual != expect.parents.get(depth).copied() {
                return Err(stale(StaleWhat::Parent { depth }, at));
            }
        }
        let target = self.child(dir, at.file_name());
        match (&expect.entry, target) {
            (EntryState::Missing { .. }, None) => {}
            (EntryState::Missing { .. }, Some(_)) => return Err(stale(StaleWhat::Occupied, at)),
            (EntryState::Present { .. }, None) => return Err(stale(StaleWhat::Identity, at)),
            (EntryState::Present { kind, id, version }, Some(inode)) => {
                if self.node(inode).entry_kind() != *kind {
                    return Err(stale(StaleWhat::Kind, at));
                }
                if file_id(inode) != *id {
                    return Err(stale(StaleWhat::Identity, at));
                }
                if version.is_some() && self.version(inode) != *version {
                    return Err(stale(StaleWhat::Version, at));
                }
            }
        }
        Ok((dir, target))
    }

    fn read_source(&self, source: &Source<'_>, at: &HomePath) -> Result<Vec<u8>, FsError> {
        match source {
            Source::Bytes(bytes) => Ok(bytes.to_vec()),
            Source::Snapshot { copy } => {
                let (_, inode) = self.check(copy)?;
                match inode.map(|i| &self.node(i).kind) {
                    Some(NodeKind::File(data)) => Ok(data.clone()),
                    _ => Err(stale(StaleWhat::Kind, at)),
                }
            }
        }
    }

    fn mode_for(&self, mode: &NewMode, existing: Option<u64>) -> u32 {
        match mode {
            NewMode::Declared(mode) => *mode,
            // A link taken over gets the default mode, not the link's.
            NewMode::KeepExisting => existing
                .filter(|&inode| matches!(self.node(inode).kind, NodeKind::File(_)))
                .map_or(0o644, |inode| self.node(inode).mode),
            NewMode::Default => 0o644,
            NewMode::Restore(security) => security.mode().unwrap_or(0o644),
        }
    }

    /// Creates the missing directories of `at` with `mode`.
    fn mkdir_all(&mut self, at: &HomePath, mode: u32) -> Result<u64, FsError> {
        let mut dir = HOME;
        for prefix in at.ancestors_and_self() {
            match self.child(dir, prefix.file_name()) {
                Some(inode) => match &self.node(inode).kind {
                    NodeKind::Dir(_) => dir = inode,
                    NodeKind::Symlink(target) => {
                        return Err(fs_err(
                            FsErrorKind::LinkInPath {
                                component: prefix.clone(),
                                points_to: Some(target.clone()),
                            },
                            at,
                        ));
                    }
                    _ => return Err(fs_err(FsErrorKind::AlreadyExists, &prefix)),
                },
                None => {
                    let inode = self.alloc(NodeKind::Dir(BTreeMap::new()), mode);
                    self.link(dir, prefix.file_name(), inode);
                    dir = inode;
                }
            }
        }
        Ok(dir)
    }

    /// Every entry under `dir`, keyed by relative path.
    fn collect(&self, dir: u64, prefix: &str, out: &mut BTreeMap<String, u64>) {
        if let Some(children) = self.children(dir) {
            for (name, &inode) in children {
                let rel = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}/{name}")
                };
                out.insert(rel.clone(), inode);
                if matches!(self.node(inode).kind, NodeKind::Dir(_)) {
                    self.collect(inode, &rel, out);
                }
            }
        }
    }
}

/// Lock state shared with the guards.
#[derive(Default)]
struct LockState {
    writer: Cell<bool>,
    shared: Cell<usize>,
}

struct ExclusiveGuard(Rc<LockState>);

impl LockGuard for ExclusiveGuard {}

impl Drop for ExclusiveGuard {
    fn drop(&mut self) {
        self.0.writer.set(false);
    }
}

struct ReadGuard(Rc<LockState>);

impl SharedGuard for ReadGuard {}

impl Drop for ReadGuard {
    fn drop(&mut self) {
        self.0.shared.set(self.0.shared.get().saturating_sub(1));
    }
}

/// An in-memory home directory implementing every filesystem port.
pub struct MemFs {
    token: InstanceToken,
    tree: Rc<RefCell<Tree>>,
    lock: Rc<LockState>,
}

impl Default for MemFs {
    fn default() -> Self {
        Self::new()
    }
}

impl MemFs {
    /// An empty home directory.
    pub fn new() -> Self {
        Self {
            token: InstanceToken::new(),
            tree: Rc::new(RefCell::new(Tree::new())),
            lock: Rc::new(LockState::default()),
        }
    }

    fn path(text: &str) -> HomePath {
        HomePath::parse(text).unwrap_or_else(|e| panic!("{text:?}: {e}"))
    }

    fn put(&self, text: &str, kind: NodeKind, mode: u32) {
        let at = Self::path(text);
        let mut tree = self.tree.borrow_mut();
        let dir = match at.parent() {
            Some(parent) => tree
                .mkdir_all(&parent, 0o755)
                .unwrap_or_else(|e| panic!("{text:?}: {e}")),
            None => HOME,
        };
        if let Some(old) = tree.child(dir, at.file_name()) {
            let node = tree.nodes.get_mut(&old).unwrap_or_else(|| unreachable!());
            node.kind = kind;
            node.mode = mode;
            tree.touch(old, true);
        } else {
            let inode = tree.alloc(kind, mode);
            tree.link(dir, at.file_name(), inode);
        }
    }

    /// Creates or overwrites a regular file with mode `0644`, creating
    /// missing parents.
    pub fn write_file(&self, path: &str, bytes: &[u8]) {
        self.write_file_mode(path, bytes, 0o644);
    }

    pub fn write_file_mode(&self, path: &str, bytes: &[u8], mode: u32) {
        self.put(path, NodeKind::File(bytes.to_vec()), mode);
    }

    /// Creates a directory and its missing parents.
    pub fn mkdir(&self, path: &str) {
        let at = Self::path(path);
        self.tree
            .borrow_mut()
            .mkdir_all(&at, 0o755)
            .unwrap_or_else(|e| panic!("{path:?}: {e}"));
    }

    /// Creates a symbolic link at `path` pointing to `target`.
    pub fn symlink(&self, path: &str, target: &str) {
        self.put(path, NodeKind::Symlink(target.to_owned()), 0o777);
    }

    /// Creates a FIFO, device, socket, or reparse point.
    pub fn special(&self, path: &str, kind: OtherKind) {
        self.put(path, NodeKind::Other(kind), 0o644);
    }

    /// Removes an entry and everything under it.
    pub fn remove(&self, path: &str) {
        let at = Self::path(path);
        let mut tree = self.tree.borrow_mut();
        if let Ok(Walk::Found { dir, .. }) = tree.walk_parents(&at) {
            tree.unlink(dir, at.file_name());
        }
    }

    /// Renames an entry, replacing whatever is at `to`.
    pub fn rename(&self, from: &str, to: &str) {
        let (from, to) = (Self::path(from), Self::path(to));
        let mut tree = self.tree.borrow_mut();
        let Ok(Walk::Found { dir: src, .. }) = tree.walk_parents(&from) else {
            panic!("{from}: missing parent");
        };
        let Ok(Walk::Found { dir: dst, .. }) = tree.walk_parents(&to) else {
            panic!("{to}: missing parent");
        };
        let inode = tree
            .child(src, from.file_name())
            .unwrap_or_else(|| panic!("{from}: missing"));
        tree.link(dst, to.file_name(), inode);
        if let Some(Node {
            kind: NodeKind::Dir(children),
            ..
        }) = tree.nodes.get_mut(&src)
        {
            children.remove(from.file_name());
        }
    }

    /// The bytes of a regular file, without following links.
    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        let tree = self.tree.borrow();
        let inode = Self::lookup(&tree, path)?;
        match &tree.node(inode).kind {
            NodeKind::File(data) => Some(data.clone()),
            _ => None,
        }
    }

    /// Changes the mode of an entry in place; its identity stays the same.
    pub fn chmod(&self, path: &str, mode: u32) {
        let mut tree = self.tree.borrow_mut();
        let inode = Self::lookup(&tree, path).unwrap_or_else(|| panic!("{path}: missing"));
        if let Some(node) = tree.nodes.get_mut(&inode) {
            node.mode = mode;
        }
        tree.touch(inode, false);
    }

    /// The target of a symbolic link, without following it.
    pub fn read_link(&self, path: &str) -> Option<String> {
        let tree = self.tree.borrow();
        let inode = Self::lookup(&tree, path)?;
        match &tree.node(inode).kind {
            NodeKind::Symlink(target) => Some(target.clone()),
            _ => None,
        }
    }

    /// The kind of an entry, without following links.
    pub fn kind(&self, path: &str) -> Option<EntryKind> {
        let tree = self.tree.borrow();
        Self::lookup(&tree, path).map(|inode| tree.node(inode).entry_kind())
    }

    pub fn mode(&self, path: &str) -> Option<u32> {
        let tree = self.tree.borrow();
        Self::lookup(&tree, path).map(|inode| tree.node(inode).mode)
    }

    /// The identity of an entry.
    pub fn file_id(&self, path: &str) -> Option<FileId> {
        let tree = self.tree.borrow();
        Self::lookup(&tree, path).map(file_id)
    }

    /// The identity of home itself, the `dir_id` of a temporary file
    /// directly in home.
    pub fn home_id(&self) -> PersistentId {
        file_id(HOME).persistent()
    }

    /// Simulates another process holding the exclusive lock.
    pub fn set_external_write_lock(&self, held: bool) {
        self.lock.writer.set(held);
    }

    fn lookup(tree: &Tree, path: &str) -> Option<u64> {
        let at = HomePath::parse(path).ok()?;
        match tree.walk_parents(&at).ok()? {
            Walk::Found { dir, .. } => tree.child(dir, at.file_name()),
            Walk::Partial { .. } => None,
        }
    }
}

impl FsIdentity for MemFs {
    fn instance(&self) -> &InstanceToken {
        &self.token
    }
}

/// What `confirm` checks after the operation.
enum Expect {
    /// The target is this inode and, for a regular file, still has this
    /// version: the SHA-256 of its content and its mode.
    Present {
        inode: u64,
        version: Option<Version>,
    },
    Missing,
}

/// One change made through a held directory, recorded so that `confirm`
/// can undo it through the same directories (§6.3 step 5, ASM-06).
#[derive(Debug)]
enum Change {
    /// `inode` was linked as `name` in `dir`.
    Linked { dir: u64, name: String, inode: u64 },
    /// `inode` was unlinked from `name` in `dir`; `node` is its state then.
    Unlinked {
        dir: u64,
        name: String,
        inode: u64,
        node: Node,
    },
    /// The mode of `inode` was `mode`.
    Mode { inode: u64, mode: u32 },
}

impl Tree {
    fn expect_present(&self, inode: u64) -> Expect {
        Expect::Present {
            inode,
            version: self.version(inode),
        }
    }

    /// Removes `name` from `dir` and keeps the node, even when nothing
    /// links it any more.
    fn detach(&mut self, dir: u64, name: &str) -> Option<u64> {
        let removed = match self.nodes.get_mut(&dir) {
            Some(Node {
                kind: NodeKind::Dir(children),
                ..
            }) => children.remove(name),
            _ => None,
        };
        if removed.is_some() {
            self.touch(dir, true);
        }
        removed
    }

    /// Drops `inode` when no directory links it any more.
    fn collect_garbage(&mut self, inode: u64) {
        if !self.is_linked(inode) {
            self.nodes.remove(&inode);
        }
    }

    fn link_logged(&mut self, dir: u64, name: &str, inode: u64, log: &mut Vec<Change>) {
        self.link(dir, name, inode);
        log.push(Change::Linked {
            dir,
            name: name.to_owned(),
            inode,
        });
    }

    fn detach_logged(&mut self, dir: u64, name: &str, log: &mut Vec<Change>) -> Option<u64> {
        let inode = self.child(dir, name)?;
        let node = self.node(inode).clone();
        self.detach(dir, name);
        log.push(Change::Unlinked {
            dir,
            name: name.to_owned(),
            inode,
            node,
        });
        Some(inode)
    }

    /// Undoes `changes` in reverse order through the directories they were
    /// made in, never through a path. Changes nothing and returns `false`
    /// when a step no longer applies, for example because another program
    /// replaced the entry the operation wrote.
    fn undo(&mut self, changes: &[Change]) -> bool {
        let mut tree = self.clone();
        for change in changes.iter().rev() {
            match change {
                Change::Linked { dir, name, inode } => {
                    if tree.child(*dir, name) != Some(*inode) {
                        return false;
                    }
                    tree.detach(*dir, name);
                }
                Change::Unlinked {
                    dir,
                    name,
                    inode,
                    node,
                } => {
                    if tree.children(*dir).is_none() || tree.child(*dir, name).is_some() {
                        return false;
                    }
                    tree.nodes.entry(*inode).or_insert_with(|| node.clone());
                    tree.link(*dir, name, *inode);
                }
                Change::Mode { inode, mode } => {
                    let Some(node) = tree.nodes.get_mut(inode) else {
                        return false;
                    };
                    node.mode = *mode;
                    tree.touch(*inode, false);
                }
            }
        }
        for change in changes {
            if let Change::Linked { inode, .. } = change
                && !tree.is_linked(*inode)
            {
                // A directory that gained entries since cannot be removed.
                if tree.children(*inode).is_some_and(|c| !c.is_empty()) {
                    return false;
                }
                tree.nodes.remove(inode);
            }
        }
        *self = tree;
        true
    }
}

struct Pending<'a> {
    tree: Rc<RefCell<Tree>>,
    op: PendingOp<'a>,
}

/// The destination of a `Capture` or `Backup` as `prepare` found it.
struct Dest<'a> {
    into: &'a HomePath,
    /// The parent directories of `into`, from home down.
    parents: Vec<u64>,
}

impl<'a> Dest<'a> {
    /// Walks the parents of `into` and requires the name to be free.
    fn find(tree: &Tree, into: &'a HomePath) -> Result<Self, FsError> {
        match tree.walk_parents(into)? {
            Walk::Found { parents, dir } => {
                if tree.child(dir, into.file_name()).is_some() {
                    return Err(fs_err(FsErrorKind::AlreadyExists, into));
                }
                Ok(Self { into, parents })
            }
            Walk::Partial { parents, .. } => Err(stale(
                StaleWhat::Parent {
                    depth: parents.len(),
                },
                into,
            )),
        }
    }

    /// Fails unless the parents of `into` are still the ones `prepare`
    /// found.
    fn check(&self, tree: &Tree) -> Result<(), FsError> {
        let now = match tree.walk_parents(self.into)? {
            Walk::Found { parents, .. } | Walk::Partial { parents, .. } => parents,
        };
        match self.parents.iter().zip(&now).position(|(a, b)| a != b) {
            None if now.len() == self.parents.len() => Ok(()),
            depth => Err(stale(
                StaleWhat::Parent {
                    depth: depth.unwrap_or_else(|| now.len().min(self.parents.len())),
                },
                self.into,
            )),
        }
    }
}

enum PendingOp<'a> {
    Fs(FsOp<'a>),
    /// The observation `prepare_read` made, checked again in `execute`.
    Read {
        expect: Observation,
        max_bytes: u64,
    },
    /// A `Capture` or `Backup`, with the destination `prepare` found.
    Capture {
        op: FsOp<'a>,
        dest: Dest<'a>,
    },
}

/// What step 3 did, and what `confirm` needs to check and undo it.
struct Effect {
    at: HomePath,
    /// The parent chain the result must still be under.
    parents: Vec<FileId>,
    expect: Expect,
    outcome: OpOutcome,
    /// Empty for a read, which changes nothing.
    changes: Vec<Change>,
}

impl Effect {
    fn new(expect: &Observation, after: Expect, changes: Vec<Change>) -> Self {
        Self {
            at: expect.at.clone(),
            parents: expect.parents.clone(),
            expect: after,
            outcome: OpOutcome::new(expect.clone()),
            changes,
        }
    }

    fn applied(&self) -> Applied {
        if self.changes.is_empty() {
            Applied::No
        } else {
            Applied::Yes
        }
    }
}

struct Done {
    tree: Rc<RefCell<Tree>>,
    effect: Effect,
}

impl<'a> Prepared<'a> for Pending<'a> {
    fn execute(self: Box<Self>) -> Result<Box<dyn Executed + 'a>, FsError> {
        let Pending { tree, op } = *self;
        let effect = {
            let mut guard = tree.borrow_mut();
            match op {
                PendingOp::Read { expect, max_bytes } => read(&guard, &expect, max_bytes)?,
                PendingOp::Fs(op) => execute_op(&mut guard, op)?,
                PendingOp::Capture { op, dest } => {
                    dest.check(&guard)?;
                    execute_op(&mut guard, op)?
                }
            }
        };
        Ok(Box::new(Done { tree, effect }))
    }
}

impl Executed for Done {
    fn confirm(self: Box<Self>) -> Result<OpOutcome, FsError> {
        let Done { tree, effect } = *self;
        let mut tree = tree.borrow_mut();
        let still_held = |now: &Observation| {
            now.parents.len() >= effect.parents.len()
                && now.parents[..effect.parents.len()] == effect.parents[..]
        };
        let now = match tree.observe(&effect.at) {
            Ok(now) if still_held(&now) => now,
            // The path no longer leads to the held directory: undo through
            // the held directories (§6.3 step 5, ASM-06).
            _ => {
                let applied = match effect.applied() {
                    Applied::Yes if tree.undo(&effect.changes) => Applied::Undone,
                    applied => applied,
                };
                return Err(stale(StaleWhat::PathMoved, &effect.at).with_applied(applied));
            }
        };
        let ok = match &effect.expect {
            Expect::Present { inode, version } => {
                now.id() == Some(file_id(*inode))
                    && (version.is_none() || now.version() == *version)
            }
            Expect::Missing => now.kind().is_none(),
        };
        if !ok {
            // Not the expected result: leave it alone (§6.3 step 5).
            return Err(
                stale(StaleWhat::UnexpectedResult, &effect.at).with_applied(effect.applied())
            );
        }
        let mut outcome = effect.outcome;
        outcome.result = now;
        Ok(outcome)
    }
}

fn same_dir(temp: &HomePath, target: &HomePath) -> bool {
    temp.parent() == target.parent()
}

/// Step 3 of `prepare_read`, after checking its observation again.
fn read(tree: &Tree, expect: &Observation, max_bytes: u64) -> Result<Effect, FsError> {
    let at = &expect.at;
    let (_, inode) = tree.check(expect)?;
    let inode = inode.ok_or_else(|| fs_err(FsErrorKind::NotFound, at))?;
    let NodeKind::File(data) = &tree.node(inode).kind else {
        return Err(fs_err(
            FsErrorKind::NotRegular(tree.node(inode).entry_kind()),
            at,
        ));
    };
    let size = data.len() as u64;
    if size > max_bytes {
        return Err(fs_err(
            FsErrorKind::TooLarge {
                limit: max_bytes,
                size,
            },
            at,
        ));
    }
    let after = Expect::Present {
        inode,
        version: expect.version(),
    };
    let mut effect = Effect::new(expect, after, Vec::new());
    effect.outcome.content = Some(data.clone());
    Ok(effect)
}

/// §6.3 step 3, after checking `expect` again.
fn execute_op(tree: &mut Tree, op: FsOp<'_>) -> Result<Effect, FsError> {
    let mut changes = Vec::new();
    match op {
        FsOp::CreateFile {
            expect,
            content,
            mode,
            temp,
        }
        | FsOp::ReplaceFile {
            expect,
            content,
            mode,
            temp,
        } => {
            let at = &expect.at;
            if !same_dir(temp.at(), at) {
                return Err(os_err(at, 18, "temporary file is in another directory"));
            }
            let (dir, existing) = tree.check(expect)?;
            // A link can be taken over: Backup (hard link), then
            // ReplaceFile (§4.14). Other kinds are never replaced.
            if let Some(inode) = existing
                && !matches!(
                    tree.node(inode).kind,
                    NodeKind::File(_) | NodeKind::Symlink(_)
                )
            {
                return Err(fs_err(
                    FsErrorKind::NotRegular(tree.node(inode).entry_kind()),
                    at,
                ));
            }
            let bytes = tree.read_source(&content, at)?;
            let mode = tree.mode_for(&mode, existing);
            let written = Version {
                sha256: Sha256::digest(&bytes),
                mode: Some(mode),
            };
            let inode = tree.alloc(NodeKind::File(bytes), mode);
            let old = tree.detach_logged(dir, at.file_name(), &mut changes);
            tree.link_logged(dir, at.file_name(), inode, &mut changes);
            if let Some(old) = old {
                tree.collect_garbage(old);
            }
            let mut effect = Effect::new(expect, tree.expect_present(inode), changes);
            effect.outcome.written = Some(written);
            Ok(effect)
        }
        FsOp::DeleteFile { expect, temp } => {
            let at = &expect.at;
            if !same_dir(temp.at(), at) {
                return Err(os_err(at, 18, "temporary file is in another directory"));
            }
            let (dir, existing) = tree.check(expect)?;
            match existing.map(|inode| tree.node(inode).entry_kind()) {
                Some(EntryKind::Regular | EntryKind::Symlink) => {}
                Some(kind) => return Err(fs_err(FsErrorKind::NotRegular(kind), at)),
                None => return Err(fs_err(FsErrorKind::NotFound, at)),
            }
            if let Some(old) = tree.detach_logged(dir, at.file_name(), &mut changes) {
                tree.collect_garbage(old);
            }
            Ok(Effect::new(expect, Expect::Missing, changes))
        }
        FsOp::SetMode { expect, mode } => {
            let at = &expect.at;
            let (_, existing) = tree.check(expect)?;
            let inode = existing.ok_or_else(|| fs_err(FsErrorKind::NotFound, at))?;
            if let Some(node) = tree.nodes.get_mut(&inode) {
                changes.push(Change::Mode {
                    inode,
                    mode: node.mode,
                });
                node.mode = mode;
            }
            tree.touch(inode, false);
            Ok(Effect::new(expect, tree.expect_present(inode), changes))
        }
        FsOp::CreateDir { expect, private } => {
            let at = &expect.at;
            let (dir, existing) = tree.check(expect)?;
            if existing.is_some() {
                return Err(fs_err(FsErrorKind::AlreadyExists, at));
            }
            let mode = if private { 0o700 } else { 0o755 };
            let inode = tree.alloc(NodeKind::Dir(BTreeMap::new()), mode);
            tree.link_logged(dir, at.file_name(), inode, &mut changes);
            Ok(Effect::new(expect, tree.expect_present(inode), changes))
        }
        FsOp::RemoveDir { expect } => {
            let at = &expect.at;
            let (dir, existing) = tree.check(expect)?;
            let inode = existing.ok_or_else(|| fs_err(FsErrorKind::NotFound, at))?;
            match tree.children(inode) {
                None => {
                    return Err(fs_err(
                        FsErrorKind::NotRegular(tree.node(inode).entry_kind()),
                        at,
                    ));
                }
                Some(children) if !children.is_empty() => {
                    return Err(os_err(at, 39, "directory not empty"));
                }
                Some(_) => {}
            }
            tree.detach_logged(dir, at.file_name(), &mut changes);
            tree.collect_garbage(inode);
            Ok(Effect::new(expect, Expect::Missing, changes))
        }
        FsOp::Capture { expect, into } => capture(tree, expect, into, true, 0o600),
        FsOp::Backup { expect, into, copy } => {
            let (_, existing) = tree.check(expect)?;
            let inode = existing.ok_or_else(|| fs_err(FsErrorKind::NotFound, &expect.at))?;
            let is_link = matches!(tree.node(inode).kind, NodeKind::Symlink(_));
            if copy && !is_link {
                let mode = tree.node(inode).mode;
                capture(tree, expect, into, true, mode)
            } else {
                capture(tree, expect, into, false, 0)
            }
        }
        FsOp::RestoreLink { backup, expect } => {
            let at = &expect.at;
            let (dir, _) = tree.check(expect)?;
            let (backup_dir, backup_inode) = tree.check(backup)?;
            let inode = backup_inode.ok_or_else(|| fs_err(FsErrorKind::NotFound, &backup.at))?;
            tree.detach_logged(backup_dir, backup.at.file_name(), &mut changes);
            let old = tree.detach_logged(dir, at.file_name(), &mut changes);
            tree.link_logged(dir, at.file_name(), inode, &mut changes);
            if let Some(old) = old {
                tree.collect_garbage(old);
            }
            Ok(Effect::new(expect, tree.expect_present(inode), changes))
        }
        FsOp::MoveDir { expect, to } => {
            let (src, existing) = tree.check(expect)?;
            let inode = existing.ok_or_else(|| fs_err(FsErrorKind::NotFound, &expect.at))?;
            if tree.children(inode).is_none() {
                return Err(fs_err(
                    FsErrorKind::NotRegular(tree.node(inode).entry_kind()),
                    &expect.at,
                ));
            }
            let (dst, occupied) = match tree.check(to) {
                Err(FsError {
                    kind: FsErrorKind::Stale(StaleWhat::Occupied),
                    ..
                }) => return Err(fs_err(FsErrorKind::AlreadyExists, &to.at)),
                other => other?,
            };
            if occupied.is_some() {
                return Err(fs_err(FsErrorKind::AlreadyExists, &to.at));
            }
            tree.detach_logged(src, expect.at.file_name(), &mut changes);
            tree.link_logged(dst, to.at.file_name(), inode, &mut changes);
            Ok(Effect::new(to, tree.expect_present(inode), changes))
        }
        FsOp::RemoveTree { expect, listing } => {
            let at = &expect.at;
            let (dir, existing) = tree.check(expect)?;
            let root = existing.ok_or_else(|| fs_err(FsErrorKind::NotFound, at))?;
            let mut current = BTreeMap::new();
            tree.collect(root, "", &mut current);
            let mut order: Vec<&String> = listing.entries.keys().collect();
            order.sort_by_key(|rel| std::cmp::Reverse(rel.matches('/').count()));
            for rel in order {
                let entry = &listing.entries[rel];
                let Some(&inode) = current.get(rel) else {
                    continue;
                };
                if file_id(inode) != entry.id || tree.node(inode).entry_kind() != entry.kind {
                    continue;
                }
                if tree.children(inode).is_some_and(|c| !c.is_empty()) {
                    continue;
                }
                let (parent_rel, name) = match rel.rsplit_once('/') {
                    Some((p, n)) => (Some(p), n),
                    None => (None, rel.as_str()),
                };
                let parent = match parent_rel {
                    Some(p) => current.get(p).copied().unwrap_or(root),
                    None => root,
                };
                tree.detach_logged(parent, name, &mut changes);
                tree.collect_garbage(inode);
            }
            let mut left = BTreeMap::new();
            tree.collect(root, "", &mut left);
            let after = if left.is_empty() {
                tree.detach_logged(dir, at.file_name(), &mut changes);
                tree.collect_garbage(root);
                Expect::Missing
            } else {
                tree.expect_present(root)
            };
            let mut effect = Effect::new(expect, after, changes);
            effect.outcome.kept = left.keys().cloned().collect();
            Ok(effect)
        }
    }
}

/// Copies (or hard-links, when `copy_content` is false) `expect` to a new
/// name `into` that must not exist.
fn capture(
    tree: &mut Tree,
    expect: &Observation,
    into: &HomePath,
    copy_content: bool,
    mode: u32,
) -> Result<Effect, FsError> {
    let (_, existing) = tree.check(expect)?;
    let inode = existing.ok_or_else(|| fs_err(FsErrorKind::NotFound, &expect.at))?;
    let source = tree.node(inode).clone();
    if copy_content && !matches!(source.kind, NodeKind::File(_)) {
        return Err(fs_err(
            FsErrorKind::NotRegular(source.entry_kind()),
            &expect.at,
        ));
    }
    let dest_dir = match tree.walk_parents(into)? {
        Walk::Found { dir, .. } => dir,
        Walk::Partial { parents, .. } => {
            return Err(stale(
                StaleWhat::Parent {
                    depth: parents.len(),
                },
                into,
            ));
        }
    };
    if tree.child(dest_dir, into.file_name()).is_some() {
        return Err(fs_err(FsErrorKind::AlreadyExists, into));
    }
    let new_inode = if copy_content {
        tree.alloc(source.kind.clone(), mode)
    } else {
        inode
    };
    let mut changes = Vec::new();
    tree.link_logged(dest_dir, into.file_name(), new_inode, &mut changes);
    let copy = tree.observe(into)?;
    let sha256 = match &source.kind {
        NodeKind::File(data) => Sha256::digest(data),
        NodeKind::Symlink(target) => Sha256::digest(target.as_bytes()),
        _ => Sha256::digest(&[]),
    };
    let mut effect = Effect::new(&copy, tree.expect_present(new_inode), changes);
    effect.outcome = OpOutcome::new(expect.clone());
    effect.outcome.captured = Some(CaptureInfo {
        copy,
        sha256,
        security: SecurityInfo::unix_mode(source.mode),
        linked: !copy_content,
    });
    Ok(effect)
}

impl FsObserve for MemFs {
    fn inspect(&self, at: &HomePath, content: Content) -> Result<FileInspection, FsError> {
        let tree = self.tree.borrow();
        let observation = tree.observe(at)?;
        let kept = match (content, observation.id().and_then(inode_of)) {
            (Content::Keep { max_bytes }, Some(inode)) => match &tree.node(inode).kind {
                NodeKind::File(data) => {
                    let size = data.len() as u64;
                    if size > max_bytes {
                        return Err(fs_err(
                            FsErrorKind::TooLarge {
                                limit: max_bytes,
                                size,
                            },
                            at,
                        ));
                    }
                    Some(data.clone())
                }
                _ => None,
            },
            _ => None,
        };
        Ok(FileInspection {
            observation,
            content: kept,
        })
    }

    fn list_dir(&self, at: &HomePath) -> Result<Vec<DirEntry>, FsError> {
        let tree = self.tree.borrow();
        let dir = tree.walk_dir(at)?;
        Ok(tree
            .children(dir)
            .into_iter()
            .flatten()
            .map(|(name, &inode)| DirEntry {
                name: name.clone(),
                kind: tree.node(inode).entry_kind(),
            })
            .collect())
    }

    fn location_key(&self, at: &HomePath) -> Result<LocationKey, FsError> {
        let tree = self.tree.borrow();
        let observation = tree.observe(at)?;
        let mut existing = observation.parents.clone();
        let mut missing: Vec<String> = at
            .components()
            .skip(existing.len())
            .map(str::to_owned)
            .collect();
        if let Some(id) = observation.id() {
            existing.push(id);
            missing.clear();
        }
        Ok(LocationKey::new(existing, missing))
    }

    fn case_sensitive(&self, dir: &HomePath) -> Result<bool, FsError> {
        self.tree.borrow().walk_dir(dir).map(|_| true)
    }

    fn home_id(&self) -> Result<FileId, FsError> {
        Ok(file_id(HOME))
    }

    fn list_tree(&self, at: &HomePath) -> Result<TreeListing, FsError> {
        let tree = self.tree.borrow();
        let root = tree.walk_dir(at)?;
        let mut found = BTreeMap::new();
        tree.collect(root, "", &mut found);
        // One tick is one whole second: Windows `SystemTime` keeps only
        // 100 ns units, so nanosecond ticks would collapse together.
        let time = |tick: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(tick);
        let entries = found
            .into_iter()
            .map(|(rel, inode)| {
                let node = tree.node(inode);
                let entry = TreeEntry {
                    kind: node.entry_kind(),
                    id: file_id(inode),
                    size: node.size(),
                    modified: time(node.modified),
                    changed: time(node.changed),
                };
                (rel, entry)
            })
            .collect();
        Ok(TreeListing {
            root: tree.observe(at)?,
            entries,
        })
    }

    fn prepare_read<'a>(
        &'a self,
        at: &HomePath,
        max_bytes: u64,
    ) -> Result<Box<dyn Prepared<'a> + 'a>, FsError> {
        let observation = self.tree.borrow().observe(at)?;
        match observation.kind() {
            Some(EntryKind::Regular) => {}
            Some(kind) => return Err(fs_err(FsErrorKind::NotRegular(kind), at)),
            None => return Err(fs_err(FsErrorKind::NotFound, at)),
        }
        Ok(Box::new(Pending {
            tree: Rc::clone(&self.tree),
            op: PendingOp::Read {
                expect: observation,
                max_bytes,
            },
        }))
    }
}

impl FsLockProbe for MemFs {
    fn probe(&self, state_dir: &HomePath) -> Result<LockProbe, FsError> {
        let lock_file = state_dir
            .join("lock")
            .map_err(|_| fs_err(FsErrorKind::Io, state_dir))?;
        if self.kind(lock_file.as_str()).is_none() {
            return Ok(LockProbe::Absent);
        }
        if self.lock.writer.get() {
            return Ok(LockProbe::HeldByWriter);
        }
        self.lock.shared.set(self.lock.shared.get() + 1);
        Ok(LockProbe::Free(Box::new(ReadGuard(Rc::clone(&self.lock)))))
    }
}

impl FsLockAcquire for MemFs {
    fn lock_exclusive(&self, state_dir: &HomePath) -> Result<Box<dyn LockGuard>, FsError> {
        if self.lock.writer.get() || self.lock.shared.get() > 0 {
            return Err(fs_err(FsErrorKind::Locked, state_dir));
        }
        let mut tree = self.tree.borrow_mut();
        let dir = tree.mkdir_all(state_dir, 0o700)?;
        if tree.child(dir, "lock").is_none() {
            let inode = tree.alloc(NodeKind::File(Vec::new()), 0o600);
            tree.link(dir, "lock", inode);
        }
        self.lock.writer.set(true);
        Ok(Box::new(ExclusiveGuard(Rc::clone(&self.lock))))
    }
}

/// A directory held by `hold_dir`.
struct Held {
    tree: Rc<RefCell<Tree>>,
    at: HomePath,
    inode: u64,
    #[cfg(windows)]
    path: PathBuf,
}

impl HeldDir for Held {
    fn at(&self) -> &HomePath {
        &self.at
    }

    /// `MemFs` has no real directory to hand to git.
    fn work_dir(&self) -> WorkDir<'_> {
        #[cfg(windows)]
        {
            WorkDir::Path(&self.path)
        }
        #[cfg(not(windows))]
        {
            panic!("MemFs holds no file descriptor for {}", self.at)
        }
    }

    fn recheck(&self) -> Result<(), FsError> {
        let tree = self.tree.borrow();
        match tree.walk_dir(&self.at) {
            Ok(inode) if inode == self.inode => Ok(()),
            Ok(_) | Err(_) => Err(stale(StaleWhat::PathMoved, &self.at)),
        }
    }
}

impl FsMutate for MemFs {
    fn ensure_private_dir(&self, _proof: &BindProof<'_>, at: &HomePath) -> Result<(), FsError> {
        self.tree.borrow_mut().mkdir_all(at, 0o700).map(|_| ())
    }

    fn hold_dir<'a>(
        &'a self,
        _proof: &BindProof<'_>,
        expect: &Observation,
    ) -> Result<Box<dyn HeldDir + 'a>, FsError> {
        let tree = self.tree.borrow();
        let (_, inode) = tree.check(expect)?;
        let inode = inode.ok_or_else(|| fs_err(FsErrorKind::NotFound, &expect.at))?;
        if tree.children(inode).is_none() {
            return Err(fs_err(
                FsErrorKind::NotRegular(tree.node(inode).entry_kind()),
                &expect.at,
            ));
        }
        Ok(Box::new(Held {
            tree: Rc::clone(&self.tree),
            at: expect.at.clone(),
            inode,
            #[cfg(windows)]
            path: PathBuf::from(expect.at.as_str()),
        }))
    }

    fn append_line(
        &self,
        _proof: &BindProof<'_>,
        file: &HomePath,
        line: &str,
    ) -> Result<(), FsError> {
        let mut tree = self.tree.borrow_mut();
        let Walk::Found { dir, .. } = tree.walk_parents(file)? else {
            return Err(fs_err(FsErrorKind::NotFound, file));
        };
        let inode = match tree.child(dir, file.file_name()) {
            Some(inode) => inode,
            None => {
                let inode = tree.alloc(NodeKind::File(Vec::new()), 0o600);
                tree.link(dir, file.file_name(), inode);
                inode
            }
        };
        match tree.nodes.get_mut(&inode).map(|n| &mut n.kind) {
            Some(NodeKind::File(data)) => {
                data.extend_from_slice(line.as_bytes());
                data.push(b'\n');
            }
            _ => {
                let kind = tree.node(inode).entry_kind();
                return Err(fs_err(FsErrorKind::NotRegular(kind), file));
            }
        }
        tree.touch(inode, true);
        Ok(())
    }

    fn prepare<'a>(
        &'a self,
        _proof: &'a BindProof<'_>,
        op: FsOp<'a>,
    ) -> Result<Box<dyn Prepared<'a> + 'a>, FsError> {
        {
            let tree = self.tree.borrow();
            match &op {
                FsOp::RestoreLink { backup, expect } => {
                    tree.check(backup)?;
                    tree.check(expect)?;
                }
                FsOp::MoveDir { expect, to } => {
                    tree.check(expect)?;
                    match tree.check(to) {
                        Err(FsError {
                            kind: FsErrorKind::Stale(StaleWhat::Occupied),
                            ..
                        }) => return Err(fs_err(FsErrorKind::AlreadyExists, &to.at)),
                        other => {
                            other?;
                        }
                    }
                }
                FsOp::CreateFile { expect, .. }
                | FsOp::ReplaceFile { expect, .. }
                | FsOp::DeleteFile { expect, .. }
                | FsOp::SetMode { expect, .. }
                | FsOp::CreateDir { expect, .. }
                | FsOp::RemoveDir { expect }
                | FsOp::RemoveTree { expect, .. } => {
                    tree.check(expect)?;
                }
                FsOp::Capture { expect, into } | FsOp::Backup { expect, into, .. } => {
                    tree.check(expect)?;
                    let dest = Dest::find(&tree, into)?;
                    drop(tree);
                    return Ok(Box::new(Pending {
                        tree: Rc::clone(&self.tree),
                        op: PendingOp::Capture { op, dest },
                    }));
                }
            }
        }
        Ok(Box::new(Pending {
            tree: Rc::clone(&self.tree),
            op: PendingOp::Fs(op),
        }))
    }

    fn raw_temp_name(&self, _proof: &BindProof<'_>, at: &HomePath) -> HomePath {
        let mut tree = self.tree.borrow_mut();
        tree.temp_seq += 1;
        let name = format!(".{}.rosamta-tmp.{PID}.{}", at.file_name(), tree.temp_seq);
        match at.parent() {
            Some(parent) => parent.join(&name),
            None => HomePath::parse(&name),
        }
        .unwrap_or_else(|e| panic!("{name:?}: {e}"))
    }

    fn remove_temp(
        &self,
        _proof: &BindProof<'_>,
        parent: Option<&HomePath>,
        dir_id: &PersistentId,
        name: &str,
    ) -> Result<(), FsError> {
        let joined = match parent {
            Some(parent) => parent.join(name),
            None => HomePath::parse(name),
        };
        let at = match joined {
            Ok(at) if is_temp_name(name) => at,
            _ => {
                return Err(fs_err(
                    FsErrorKind::NotTempName,
                    &temp_error_at(parent, name),
                ));
            }
        };
        let mut tree = self.tree.borrow_mut();
        let depth = parent.map_or(0, HomePath::depth);
        let parent_stale = || stale(StaleWhat::Parent { depth }, parent.unwrap_or(&at));
        let dir = match parent {
            None => HOME,
            // A missing parent or ancestor means the temporary file is gone
            // too (§4.10), for example after rollback removed a directory.
            // An ancestor that exists but is not a directory is not missing:
            // the OS reports `ENOTDIR`, not `ENOENT`.
            Some(parent) => match tree.walk_parents(parent)? {
                Walk::Found { dir, .. } if tree.child(dir, parent.file_name()).is_none() => {
                    return Ok(());
                }
                Walk::Found { .. } => tree.walk_dir(parent)?,
                Walk::Partial { blocker: None, .. } => return Ok(()),
                Walk::Partial {
                    blocker: Some((blocker, kind)),
                    ..
                } => return Err(fs_err(FsErrorKind::NotRegular(kind), &blocker)),
            },
        };
        if file_id(dir).persistent() != *dir_id {
            return Err(parent_stale());
        }
        match tree
            .child(dir, name)
            .map(|inode| tree.node(inode).entry_kind())
        {
            None => Ok(()),
            Some(EntryKind::Regular) => {
                tree.unlink(dir, name);
                Ok(())
            }
            Some(kind) => Err(fs_err(FsErrorKind::NotRegular(kind), &at)),
        }
    }
}

/// Where to report a name that is not a temporary name: the name under
/// `parent` when it is one valid component, otherwise `parent`, or a
/// sanitized copy of the name directly in home.
fn temp_error_at(parent: Option<&HomePath>, name: &str) -> HomePath {
    let joined = match parent {
        Some(parent) => parent.join(name),
        None => HomePath::parse(name),
    };
    if let Ok(at) = joined
        && at.depth() == parent.map_or(0, HomePath::depth) + 1
    {
        return at;
    }
    if let Some(parent) = parent {
        return parent.clone();
    }
    let sanitized: String = name
        .chars()
        .map(|c| if c == '/' || c == '\\' { '_' } else { c })
        .collect();
    HomePath::parse(&sanitized)
        .or_else(|_| HomePath::parse(&format!("_{sanitized}")))
        .unwrap_or_else(|_| unreachable!("a non-empty component without separators"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(text: &str) -> HomePath {
        HomePath::parse(text).unwrap()
    }

    #[test]
    fn observations_report_parents_blockers_and_links() {
        let fs = MemFs::new();
        fs.write_file(".config/app/init.lua", b"x");
        fs.write_file("file", b"y");
        fs.symlink("link", ".config");

        let obs = fs
            .inspect(&p(".config/app/init.lua"), Content::Discard)
            .unwrap();
        assert_eq!(obs.observation.parents.len(), 2);
        assert_eq!(obs.observation.kind(), Some(EntryKind::Regular));
        assert_eq!(
            obs.observation.version().map(|v| v.sha256),
            Some(Sha256::digest(b"x"))
        );

        let missing = fs.inspect(&p(".config/new/x"), Content::Discard).unwrap();
        assert_eq!(missing.observation.parents.len(), 1);
        assert_eq!(missing.observation.kind(), None);

        let blocked = fs.inspect(&p("file/x"), Content::Discard).unwrap();
        assert_eq!(
            blocked.observation.entry,
            EntryState::Missing {
                blocker: Some((p("file"), EntryKind::Regular))
            }
        );

        let err = fs.inspect(&p("link/app"), Content::Discard).unwrap_err();
        assert!(
            matches!(err.kind, FsErrorKind::LinkInPath { ref component, .. } if *component == p("link"))
        );
        let link = fs.inspect(&p("link"), Content::Discard).unwrap();
        assert_eq!(link.observation.kind(), Some(EntryKind::Symlink));
    }

    #[test]
    fn bound_operations_check_observations_at_each_step() {
        use rosamta_core::diag::Diagnostics;
        use rosamta_core::ports::{StagedTemp, WriteLock};

        let fs = MemFs::new();
        fs.write_file(".config/app.conf", b"old");
        let lock =
            WriteLock::acquire(&fs, &p(".local/state/rosamta"), &mut Diagnostics::new()).unwrap();
        let bound = lock.bind(&fs).unwrap();
        let target = p(".config/app.conf");
        let temp = StagedTemp::for_tests(bound.raw_temp_name(&target));
        let seen = fs.inspect(&target, Content::Discard).unwrap().observation;

        // Changed between prepare and execute: execute fails, nothing written.
        let prepared = bound
            .prepare(FsOp::ReplaceFile {
                expect: &seen,
                content: Source::Bytes(b"new"),
                mode: NewMode::KeepExisting,
                temp: &temp,
            })
            .unwrap();
        fs.write_file(".config/app.conf", b"edited");
        let err = prepared.execute().err().unwrap();
        assert_eq!(err.kind, FsErrorKind::Stale(StaleWhat::Version));
        assert_eq!(fs.read(".config/app.conf").unwrap(), b"edited");

        // The parent moved between execute and confirm.
        let seen = fs.inspect(&target, Content::Discard).unwrap().observation;
        let executed = bound
            .prepare(FsOp::ReplaceFile {
                expect: &seen,
                content: Source::Bytes(b"new"),
                mode: NewMode::KeepExisting,
                temp: &temp,
            })
            .unwrap()
            .execute()
            .unwrap();
        fs.rename(".config", ".config-moved");
        fs.mkdir(".config");
        fs.write_file(".config/app.conf", b"decoy");
        let err = executed.confirm().unwrap_err();
        assert_eq!(err.kind, FsErrorKind::Stale(StaleWhat::PathMoved));
        // Undone through the held directory: the moved directory has the
        // content from before the operation, and the decoy is untouched.
        assert_eq!(err.applied, Applied::Undone);
        assert_eq!(fs.read(".config-moved/app.conf").unwrap(), b"edited");
        assert_eq!(
            fs.file_id(".config-moved/app.conf"),
            seen.id(),
            "the original file is back, not a copy"
        );
        assert_eq!(fs.read(".config/app.conf").unwrap(), b"decoy");
    }

    /// Runs `op` built from the observation of `at`, moves `.config` away
    /// between `execute` and `confirm`, and returns the error.
    fn move_parent_before_confirm(
        fs: &MemFs,
        at: &str,
        op: impl for<'a> FnOnce(&'a Observation, &'a rosamta_core::ports::StagedTemp) -> FsOp<'a>,
    ) -> FsError {
        use rosamta_core::diag::Diagnostics;
        use rosamta_core::ports::{StagedTemp, WriteLock};

        let lock =
            WriteLock::acquire(fs, &p(".local/state/rosamta"), &mut Diagnostics::new()).unwrap();
        let bound = lock.bind(fs).unwrap();
        let temp = StagedTemp::for_tests(bound.raw_temp_name(&p(at)));
        let seen = fs.inspect(&p(at), Content::Discard).unwrap().observation;
        let executed = bound.prepare(op(&seen, &temp)).unwrap().execute().unwrap();
        fs.rename(".config", ".config-moved");
        fs.mkdir(".config");
        executed.confirm().unwrap_err()
    }

    #[test]
    fn confirm_undoes_each_operation_when_the_parent_moved() {
        let undone = |err: FsError| {
            assert_eq!(err.kind, FsErrorKind::Stale(StaleWhat::PathMoved));
            assert_eq!(err.applied, Applied::Undone);
        };

        let fs = MemFs::new();
        fs.mkdir(".config");
        undone(move_parent_before_confirm(
            &fs,
            ".config/new",
            |expect, temp| FsOp::CreateFile {
                expect,
                content: Source::Bytes(b"x"),
                mode: NewMode::Default,
                temp,
            },
        ));
        assert_eq!(fs.kind(".config-moved/new"), None);

        let fs = MemFs::new();
        fs.write_file(".config/old", b"keep");
        let id = fs.file_id(".config/old");
        undone(move_parent_before_confirm(
            &fs,
            ".config/old",
            |expect, temp| FsOp::DeleteFile { expect, temp },
        ));
        assert_eq!(fs.read(".config-moved/old").unwrap(), b"keep");
        assert_eq!(fs.file_id(".config-moved/old"), id);

        let fs = MemFs::new();
        fs.write_file_mode(".config/m", b"m", 0o644);
        undone(move_parent_before_confirm(&fs, ".config/m", |expect, _| {
            FsOp::SetMode {
                expect,
                mode: 0o600,
            }
        }));
        assert_eq!(fs.mode(".config-moved/m"), Some(0o644));

        let fs = MemFs::new();
        fs.mkdir(".config");
        undone(move_parent_before_confirm(&fs, ".config/d", |expect, _| {
            FsOp::CreateDir {
                expect,
                private: true,
            }
        }));
        assert_eq!(fs.kind(".config-moved/d"), None);

        let fs = MemFs::new();
        fs.mkdir(".config/d");
        undone(move_parent_before_confirm(&fs, ".config/d", |expect, _| {
            FsOp::RemoveDir { expect }
        }));
        assert_eq!(fs.kind(".config-moved/d"), Some(EntryKind::Directory));
    }

    #[test]
    fn capture_is_undone_when_the_parent_moved() {
        use rosamta_core::diag::Diagnostics;
        use rosamta_core::ports::WriteLock;

        let fs = MemFs::new();
        fs.write_file(".config/src", b"s");
        let lock =
            WriteLock::acquire(&fs, &p(".local/state/rosamta"), &mut Diagnostics::new()).unwrap();
        let bound = lock.bind(&fs).unwrap();
        let seen = fs.inspect(&p(".config/src"), Content::Discard).unwrap();
        let into = p(".config/src.bak");
        let executed = bound
            .prepare(FsOp::Capture {
                expect: &seen.observation,
                into: &into,
            })
            .unwrap()
            .execute()
            .unwrap();
        assert_eq!(fs.read(".config/src.bak").unwrap(), b"s");
        fs.rename(".config", ".config-moved");
        fs.mkdir(".config");
        let err = executed.confirm().unwrap_err();
        assert_eq!(err.kind, FsErrorKind::Stale(StaleWhat::PathMoved));
        assert_eq!(err.applied, Applied::Undone);
        assert_eq!(fs.kind(".config-moved/src.bak"), None);
        assert_eq!(fs.read(".config-moved/src").unwrap(), b"s");
    }

    #[test]
    fn restore_link_is_undone_when_the_parent_moved() {
        use rosamta_core::diag::Diagnostics;
        use rosamta_core::ports::WriteLock;

        let fs = MemFs::new();
        fs.symlink(".config/app.conf", "../dotfiles/app.conf");
        fs.mkdir("backup");
        fs.rename(".config/app.conf", "backup/app.conf");
        fs.write_file(".config/app.conf", b"managed");
        let lock =
            WriteLock::acquire(&fs, &p(".local/state/rosamta"), &mut Diagnostics::new()).unwrap();
        let bound = lock.bind(&fs).unwrap();
        let backup = fs.inspect(&p("backup/app.conf"), Content::Discard).unwrap();
        let file = fs
            .inspect(&p(".config/app.conf"), Content::Discard)
            .unwrap();
        let executed = bound
            .prepare(FsOp::RestoreLink {
                backup: &backup.observation,
                expect: &file.observation,
            })
            .unwrap()
            .execute()
            .unwrap();
        assert_eq!(
            fs.read_link(".config/app.conf").as_deref(),
            Some("../dotfiles/app.conf")
        );
        fs.rename(".config", ".config-moved");
        fs.mkdir(".config");
        let err = executed.confirm().unwrap_err();
        assert_eq!(err.kind, FsErrorKind::Stale(StaleWhat::PathMoved));
        assert_eq!(err.applied, Applied::Undone);
        assert_eq!(fs.read(".config-moved/app.conf").unwrap(), b"managed");
        assert_eq!(fs.file_id(".config-moved/app.conf"), file.observation.id());
        assert_eq!(
            fs.read_link("backup/app.conf").as_deref(),
            Some("../dotfiles/app.conf")
        );
    }

    #[test]
    fn undo_leaves_an_entry_changed_after_the_operation() {
        use rosamta_core::diag::Diagnostics;
        use rosamta_core::ports::{StagedTemp, WriteLock};

        let fs = MemFs::new();
        fs.write_file(".config/app.conf", b"old");
        let lock =
            WriteLock::acquire(&fs, &p(".local/state/rosamta"), &mut Diagnostics::new()).unwrap();
        let bound = lock.bind(&fs).unwrap();
        let target = p(".config/app.conf");
        let temp = StagedTemp::for_tests(bound.raw_temp_name(&target));
        let seen = fs.inspect(&target, Content::Discard).unwrap().observation;
        let executed = bound
            .prepare(FsOp::ReplaceFile {
                expect: &seen,
                content: Source::Bytes(b"new"),
                mode: NewMode::KeepExisting,
                temp: &temp,
            })
            .unwrap()
            .execute()
            .unwrap();
        fs.rename(".config", ".config-moved");
        fs.remove(".config-moved/app.conf");
        fs.write_file(".config-moved/app.conf", b"theirs");
        let err = executed.confirm().unwrap_err();
        assert_eq!(err.kind, FsErrorKind::Stale(StaleWhat::PathMoved));
        assert_eq!(err.applied, Applied::Yes);
        assert_eq!(fs.read(".config-moved/app.conf").unwrap(), b"theirs");
    }

    #[test]
    fn read_detects_a_file_replaced_after_prepare() {
        let fs = MemFs::new();
        fs.write_file("a", b"same");
        let prepared = fs.prepare_read(&p("a"), 64).unwrap();
        fs.remove("a");
        fs.write_file("a", b"same");
        let err = prepared.execute().err().unwrap();
        assert_eq!(err.kind, FsErrorKind::Stale(StaleWhat::Identity));
    }

    #[test]
    fn replace_file_refuses_special_files() {
        use rosamta_core::diag::Diagnostics;
        use rosamta_core::ports::{StagedTemp, WriteLock};

        let fs = MemFs::new();
        fs.special("fifo", OtherKind::Fifo);
        let lock =
            WriteLock::acquire(&fs, &p(".local/state/rosamta"), &mut Diagnostics::new()).unwrap();
        let bound = lock.bind(&fs).unwrap();
        let temp = StagedTemp::for_tests(bound.raw_temp_name(&p("fifo")));
        let seen = fs
            .inspect(&p("fifo"), Content::Discard)
            .unwrap()
            .observation;
        let err = bound
            .prepare(FsOp::ReplaceFile {
                expect: &seen,
                content: Source::Bytes(b"x"),
                mode: NewMode::Default,
                temp: &temp,
            })
            .unwrap()
            .execute()
            .err()
            .unwrap();
        assert_eq!(
            err.kind,
            FsErrorKind::NotRegular(EntryKind::Other(OtherKind::Fifo))
        );
        assert_eq!(fs.kind("fifo"), Some(EntryKind::Other(OtherKind::Fifo)));
    }

    #[test]
    fn identities_are_monotonic_and_tree_listing_sees_changes() {
        let fs = MemFs::new();
        fs.write_file("d/a", b"1");
        fs.write_file("d/b", b"2");
        let a = fs.file_id("d/a").unwrap().persistent().file;
        let b = fs.file_id("d/b").unwrap().persistent().file;
        assert!(b > a);

        let before = fs.list_tree(&p("d")).unwrap();
        fs.write_file("d/a", b"3");
        let after = fs.list_tree(&p("d")).unwrap();
        assert_eq!(before.differences(&after), ["a"]);
        assert_eq!(fs.read_file(&p("d/b"), 10).unwrap().0, b"2".to_vec());
    }
}
