# AI 設計審查的完整輸出

兩個審查者執行 [prompt.md](prompt.md) 的完整紀錄，依時間順序列出。審查者的文字輸出一字未改；工具呼叫列出參數；工具結果是 commit `6972bed` 中的 repo 檔案內容，只保留第一行與行數。本機路徑已遮蔽：repo 根目錄記為 `<repo>`，使用者家目錄記為 `~`。

## 審查者 A：`claude-opus-5-5`

> session init：model `claude-opus-5-5`，tools `Glob`、`Grep`、`Read`

### 審查者輸出

I'll start by reading the design docs and the code layout.

- 呼叫 `Glob`：`{"pattern":"{docs/05-detailed-design/**,crates/core/src/**,crates/platform/src/**}"}`
  - 結果：crates/core/src/apply/mod.rs …（共 73 行）
- 呼叫 `Grep`：`{"pattern":"^#{1,4} ","path":"docs/05-detailed-design/detailed-design.md","output_mode":"content"}`
  - 結果：1:# 詳細設計 …（共 101 行）
- 呼叫 `Read`：`{"file_path":"<repo>/docs/05-detailed-design/detailed-design.md","offset":157,"limit":240}`
  - 結果：157	## 3. 套件結構 …（共 240 行）
- 呼叫 `Read`：`{"file_path":"<repo>/docs/05-detailed-design/detailed-design.md","offset":3371,"limit":145}`
  - 結果：3371	## 10. 設計模式的使用 …（共 145 行）
### 審查者輸出

Now the code: ports first, since most DIP/LSP questions sit there.

- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/ports/mod.rs"}`
  - 結果：1	//! Layer 0 filesystem and git ports (SDS §4.10, §4.16, C9). …（共 256 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/lib.rs"}`
  - 結果：1	//! Platform-independent domain logic and the Layer 0 ports (SDS §2.1). …（共 141 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/ports/lock.rs"}`
  - 結果：1	//! The write lock and the capability tokens derived from it (SDS §4.10, §6.7). …（共 150 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/ports/op.rs"}`
  - 結果：1	//! Bound operations and their results (SDS §4.10, §6.3). …（共 175 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/ports/error.rs"}`
  - 結果：1	//! Filesystem errors (SDS §4.10). …（共 141 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/ports/observe.rs"}`
  - 結果：1	//! File identities, observations, and location keys (SDS §4.10, §6.2, §6.3). …（共 301 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/ports/git.rs"}`
  - 結果：1	//! The git port used by initialization (SDS §4.16). …（共 36 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/ports/temp.rs"}`
  - 結果：1	//! Temporary file names recorded in a journal (SDS §4.13). …（共 31 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/ports/sync.rs"}`
  - 結果：1	//! Synchronization points, the test seam of SDS §8.2. …（共 63 行）
- 呼叫 `Grep`：`{"pattern":"fn work_dir|impl.*HeldDir|impl.*GitClient|WorkDir","output_mode":"content","-A":6}`
  - 結果：crates/core/src/ports/mod.rs:42:pub use op::{CaptureInfo, FsOp, NewMode, OpOutcome, SecurityInfo, Source, WorkDir}; …（共 75 行）
### 審查者輸出

Confirmed: `MemFs`'s `HeldDir::work_dir` panics on Unix. Next, the platform crate and the other ports files.

- 呼叫 `Read`：`{"file_path":"<repo>/crates/platform/src/lib.rs"}`
  - 結果：1	//! Unix and Windows adapters for the `rosamta-core` ports (SDS C9). …（共 4 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/platform/src/git.rs"}`
  - 結果：1	//! Hardened `git` subprocess plans (SDS C8). …（共 283 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/ports/repo_url.rs"}`
  - 結果：1	//! Validated remote repository URLs (SDS C8, IF-012). …（共 186 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/ports/testing.rs"}`
  - 結果：1	//! Observation builders for tests (feature `test-support`). …（共 56 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/host.rs"}`
  - 結果：1	//! Host information and checks on the home directory (SDS §4.1, §6.1, C2). …（共 155 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/layout.rs"}`
  - 結果：1	//! The directories rosamta uses (SDS §4.3, §5.1, §5.2, C2 `layout`). …（共 262 行）
- 呼叫 `Grep`：`{"pattern":"^(pub |impl|    pub fn|use )","path":"crates/core/src/path.rs","output_mode":"content"}`
  - 結果：3:use std::fmt; …（共 35 行）
- 呼叫 `Grep`：`{"pattern":"^(pub |impl|    pub fn|use )","path":"crates/core/src/diag.rs","output_mode":"content"}`
  - 結果：7:use crate::name::{FieldRef, ModuleName, OutputName}; …（共 34 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/diag.rs","offset":60,"limit":160}`
  - 結果：60	/// A value and where it was written. …（共 160 行）
### 審查者輸出

Now the Layer 2/3 services.

- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/apply/service.rs"}`
  - 結果：1	//! The fixed order of loading, resolving, checking, planning, and running …（共 40 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/exec/executor.rs"}`
  - 結果：1	//! The per-item operations and the six steps of §6.6 (SDS §4.14). …（共 25 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/exec/outcome.rs"}`
  - 結果：1	//! Apply outcomes and their exit codes (SRS B-5). …（共 103 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/exec/mod.rs"}`
  - 結果：1	//! Running an approved plan (SDS §4.14, §6.6, C3). …（共 148 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/apply/mod.rs"}`
  - 結果：1	//! Preview, status, and apply (SDS §4.15, C6). …（共 79 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/recovery/mod.rs"}`
  - 結果：1	//! Rollback snapshots, rollback, and stale batch cleanup (SDS §4.13, §6.5, …（共 180 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/journal/mod.rs"}`
  - 結果：1	//! Temporary file registration (SDS §4.13, §6.5). `TempJournal` is the only …（共 39 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/state/mod.rs"}`
  - 結果：1	//! The state file: format, loading, and commits (SDS §4.11, §5.10, C3). …（共 127 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/manage/mod.rs"}`
  - 結果：1	//! Adding, modifying, and forgetting outputs (SDS §4.8, §5.13). Never …（共 111 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/init/mod.rs"}`
  - 結果：1	//! Initialization (SDS §4.16, C6 S6). The first apply runs only through …（共 75 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/query/mod.rs"}`
  - 結果：1	//! Read-only queries (SDS §4.9). Holds only `FsObserve`, so it cannot write …（共 155 行）
- 呼叫 `Glob`：`{"pattern":"crates/*/tests/**/*.rs"}`
  - 結果：crates/core/tests/architecture.rs …（共 3 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/plan/mod.rs"}`
  - 結果：1	//! Plans and the §5.11 decisions (SDS §4.12, C3). Preview, status, and …（共 284 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/tests/architecture.rs"}`
  - 結果：1	//! Checks the module rules of `rosamta-core` (SDS §3.2, §11.3): …（共 644 行）
<details><summary>思考摘要</summary>

I've reviewed the ports, lock, exec, apply, init, manage, query, plan modules and the architecture test, and have a few candidate issues. I'm now checking the remaining Layer 1 modules and the Mermaid diagrams.



</details>

- 呼叫 `Grep`：`{"pattern":"^(pub (struct|enum|trait|fn|type)|    pub fn|impl|use crate)","path":"crates/core/src","glob":"{config,template,resolve,preflight,docedit}/mod.rs","output_mode":"content"}`
  - 結果：crates/core/src/config/mod.rs:17:use crate::diag::{Checked, Diagnostics, Located, Origin, SourceLocation}; …（共 146 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/tests/review_capabilities.rs"}`
  - 結果：1	//! Checks that the filesystem ports limit what each kind of caller can do …（共 251 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/config/mod.rs","offset":24,"limit":400}`
  - 結果：24	pub use builtin::BuiltinTemplate; …（共 390 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/preflight/mod.rs"}`
  - 結果：1	//! Whole-batch checks before writing (SDS §4.6). Checks only; never writes …（共 61 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/template/mod.rs","offset":20,"limit":240}`
  - 結果：20	/// The size limit for verbatim sources. …（共 220 行）
- 呼叫 `Read`：`{"file_path":"<repo>/docs/05-detailed-design/sds/01-architecture.mmd"}`
  - 結果：1	flowchart TB …（共 57 行）
- 呼叫 `Read`：`{"file_path":"<repo>/docs/05-detailed-design/sds/02-component-overview.mmd"}`
  - 結果：1	classDiagram …（共 184 行）
- 呼叫 `Grep`：`{"pattern":"fn read_file|fn work_dir|fn instance|panic!|unimplemented!|todo!","path":"crates/testkit/src","output_mode":"content"}`
  - 結果：crates/testkit/src/conformance.rs:114:    HomePath::parse(text).unwrap_or_else(|e| panic!("{text:?}: {e}")) …（共 55 行）
- 呼叫 `Grep`：`{"pattern":"content:|content =|OpOutcome::new|OpOutcome \\{","path":"crates/testkit/src","output_mode":"content"}`
  - 結果：crates/testkit/src/conformance.rs:140:        content: Source::Bytes(bytes), …（共 20 行）
- 呼叫 `Grep`：`{"pattern":"struct Held\\b|path: PathBuf|path:","path":"crates/testkit/src/mem.rs","output_mode":"content","-A":3,"head_limit":30}`
  - 結果：24:use std::path::PathBuf; …（共 32 行）
- 呼叫 `Read`：`{"file_path":"<repo>/crates/core/src/init/service.rs"}`
  - 結果：1	//! Staging, moving in, merging the local settings, and withdrawal …（共 24 行）
### 審查者輸出

I've finished reading and checked my claims against the code. Last, I'm confirming what `MemFs`'s `Held` stores as its path, then I'll write up the findings.

- 呼叫 `Grep`：`{"pattern":"Held \\{|struct Held","path":"crates/testkit/src/mem.rs","output_mode":"content","-A":8}`
  - 結果：1360:struct Held { …（共 27 行）
### 審查者輸出

我只讀了檔案，沒有修改任何檔案。共列出 12 項，依重要性排序；B-01 到 B-03 最需要先處理。

---

**B-01**
1. **元素**：`ports::OpOutcome`（`crates/core/src/ports/op.rs:132`）與 `FsObserve::read_file` 的預設實作（`crates/core/src/ports/mod.rs:118-121`）
2. **原則**：LSP
3. **影響**：「`prepare_read` 確認後一定帶回內容」這個後置條件不在型別上，`content`、`written`、`captured`、`kept` 全是 `Option`。目前 `MemFs` 和 `RecordingFs` 都是先 `OpOutcome::new(obs)`，再手動補上 `content`（`mem.rs:950`、`recording.rs:188`）。只要某個 adapter 漏補，仍能編譯，也能通過 trait 檢查，`read_file` 卻會因 `unwrap_or_default()` 回傳 `Ok((vec![], obs))`。`ConfigLoader` 會把它當成空的 manifest，使用者輸出全部變成待清理的舊輸出，未修改的目標會被規劃刪除。`captured` 缺值時，`RecoveryManager` 也只能自己編一個錯誤。
4. **具體修改**：讀取與寫入的結果分開定型：
   ```rust
   fn prepare_read<'a>(&'a self, at: &HomePath, max: u64)
       -> Result<Box<dyn PreparedRead<'a> + 'a>, FsError>;
   pub trait ExecutedRead { fn confirm(self: Box<Self>) -> Result<ReadOutcome, FsError>; }
   pub struct ReadOutcome { pub content: Vec<u8>, pub observation: Observation }
   pub enum OpOutcome {
       Changed { result: Observation },
       Written { result: Observation, written: Version },
       Captured { result: Observation, info: CaptureInfo },
       TreeRemoved { result: Observation, kept: Vec<String> },
   }
   ```
5. **回歸測試**：`read_file_errors_when_adapter_omits_content`（core `ports` 單元測試）。stub adapter 的 `confirm` 只回傳 `OpOutcome::new(obs)`，斷言 `read_file` 回傳 `Err`，而不是 `Ok` 加空內容。改成型別化之後，這個 stub 根本無法編譯，就改由 testkit conformance 斷言「寫入 `b"abc"` 後讀回剛好是 `b"abc"`」。
6. **信心**：high

**B-02**
1. **元素**：`HeldDir::work_dir`（`crates/core/src/ports/mod.rs:212`）、`WorkDir`（`crates/core/src/ports/op.rs:166-174`）、`GitClient::clone_into`（`crates/core/src/ports/git.rs:12`）
2. **原則**：LSP（同時牽涉 DIP）
3. **影響**：
   - `MemFs` 的 `HeldDir::work_dir` 在 Unix 上直接 `panic!`（`crates/testkit/src/mem.rs:1381`）。
   - 在 Windows 上它回傳 `PathBuf::from(".local/...")`（`mem.rs:1418`），這是相對於程序工作目錄的真實路徑。如果這時接的是真正的 git，clone 會寫進測試執行時的當前目錄。
   - `InitializationService` 分別注入 `fs` 和 `git`，兩者卻必須來自同一個平台實作，型別上看不出這個隱性配對。
   - core 的 port 依賴 `#[cfg]` 的 `BorrowedFd` 與 `Path`，抽象反過來依賴了平台細節，違反 §3.1「core 在三平台編譯出同一份邏輯」。
4. **具體修改**：
   - 改成 `fn work_dir(&self) -> Option<WorkDir<'_>>`。沒有真實目錄的實作回傳 `None`。
   - `GitError` 新增 `NoWorkDir`；平台的 `GitClient` 拿到 `None` 時回傳 `Err(GitError::NoWorkDir)`，不啟動子程序。
   - `MemFs` 在所有平台都回傳 `None`。
5. **回歸測試**：`memfs_held_dir_has_no_work_dir_on_any_platform`（testkit），斷言 `held.work_dir().is_none()`。另加平台測試 `clone_into_rejects_virtual_held_dir`：用回傳 `None` 的 stub `HeldDir` 呼叫，斷言得到 `Err(GitError::NoWorkDir)`。
6. **信心**：high

**B-03**
1. **元素**：唯讀檢查的清單（`crates/core/tests/architecture.rs:152-153` 的 `READ_ONLY`、`WRITE_CAPABILITIES`）
2. **原則**：ISP
3. **影響**：§3.2 規定唯讀 module 不得取得寫入能力，測試卻只禁止 `FsMutate` 與 `FsLockAcquire` 這兩個名稱。真正能寫入的能力是 `BoundFs`（`prepare`、`append_line`、`ensure_private_dir`），另外還有 `WriteLock`（可以 `bind`）、`HeldDir`、`TempJournal`、`RecoveryManager`，以及 `StateStore::commit`。即使 `Planner::plan` 或 `QueryService` 改收 `&BoundFs<'_>`，所有測試照樣通過，FR-PLN-004 與 FR-QRY-006 就只剩 review 能把關。
4. **具體修改**：`WRITE_CAPABILITIES` 擴充為 `["FsMutate","FsLockAcquire","BoundFs","BindProof","WriteLock","HeldDir","TempJournal","RecoveryManager","Executor"]`，並在唯讀 module 禁止呼叫 `.commit(` 與 `.bind(`。
5. **回歸測試**：`read_only_check_flags_bound_fs`（architecture.rs 的自我測試，做法同現有的 `cfg_predicates_are_evaluated_structurally`）。把 `fn f(b: &crate::ports::BoundFs<'_>) {}` 當作 `plan` 的原始碼送進檢查器，斷言會回報違規。
6. **信心**：high

**B-04**（我不同意 D8 與 §10.1 Decorator 中「轉交 `InstanceToken`」的決定）
1. **元素**：`InstanceToken`、`FsIdentity`、全域 `NEXT_INSTANCE_ID`（`crates/core/src/ports/mod.rs:47-84`）、`WriteLock::bind`（`crates/core/src/ports/lock.rs:83`），以及「建構時存 `fs`、每次呼叫另收 `&WriteLock`」的服務：`ApplyService`（`apply/mod.rs:29`）、`Executor`（`exec/mod.rs:42`）、`StateStore`（`state/mod.rs:96-121`）、`ManifestService`、`InitializationService`
2. **原則**：coupling
3. **影響**：
   - 觀測用的 adapter 和寫入用的 adapter 是兩個獨立參數，只靠執行期的 ID 比對來綁在一起。
   - decorator 轉交內層的 token，等於宣告「FaultFs 和 inner 是同一個實例」。現有測試 `fault_fs_decorated_lock_binds_to_inner_adapter`（`review_capabilities.rs:150`）明確斷言：透過 FaultFs 取得的鎖可以 bind 到 inner。只要測試不小心把 inner 傳給服務，故障注入就被無聲繞過，測試仍然是綠的。
   - `StateStore` 用 `self.fs` 載入 base，卻用另一個 `bound` 提交，兩者是否為同一個 adapter 沒有任何檢查。兩個 `MemFs` 的 inode 都從 1 開始，FileId 碰撞會讓錯誤的配對看起來成立。
   - 全域計數器本身也和 §10.3「不用全域狀態」不一致。
4. **具體修改**：
   ```rust
   pub trait FsWrite: FsMutate + FsLockAcquire {}   // blanket impl
   pub struct WriteLock<'fs> { fs: &'fs dyn FsWrite, state_dir: HomePath, _guard: Box<dyn LockGuard>, _local: PhantomData<*const ()> }
   impl<'fs> WriteLock<'fs> {
       pub fn acquire(fs: &'fs dyn FsWrite, state_dir: &HomePath, d: &mut Diagnostics) -> Checked<Self>;
       pub fn bind(&self) -> BoundFs<'_>;            // 不再接收 fs，也不會失敗
   }
   ```
   - 刪除 `InstanceToken`、`FsIdentity`、`FsErrorKind::ForeignLock`。
   - 服務改成建構時只收 `&dyn FsObserve`，寫入方法改收 `&BoundFs<'_>`。例如 `ApplyService::apply(&self, bound: &BoundFs<'_>, ...)`、`ApplyUseCase::apply_with_layout(&self, bound: &BoundFs<'_>, ...)`、`Executor::execute(&self, bound: &BoundFs<'_>, ...)`。
   - `StateStore` 寫入時，比對用的觀測一律來自 `bound.observe()`。
5. **回歸測試**：`writes_through_lock_go_through_the_locking_adapter`，取代上面那個測試。用設定成讓 `append_line` 失敗的 FaultFs 取得鎖，`lock.bind().append_line(..)` 必須回傳 `Err`，而且 `inner.mutating_calls()` 裡沒有 `append_line`。
6. **信心**：medium（這是設計取捨上的不同意見）

**B-05**
1. **元素**：`ApplyOutcome::rejected`（`crates/core/src/exec/outcome.rs:61-67`），以及 `ApplyService::apply` 與 `ApplyUseCase::apply_with_layout` 回傳的 `Checked<ApplyReport>`
2. **原則**：coupling（以診斷內容傳遞控制資訊）
3. **影響**：`Err(Reported)` 抹掉了失敗的原因，`StrictBlocked` 與 `PreflightFailed` 是事後掃描整袋 `Diagnostics` 找 `APPLY_STRICT_CONFLICT` 推出來的。這兩個 JSON tag 依 MNT-003 是腳本會依賴的契約。
   - 初始化時，`init` 自己的錯誤和套用的錯誤在同一個袋子裡。
   - 在 `apply` 內部，`load_layout` 或讀取失敗也都被歸成 `PreflightFailed`。
   - 只要錯誤代碼改名或改級別，exit 分類就會無聲改變。
4. **具體修改**：
   ```rust
   pub enum ApplyRejected { Preflight(Reported), StrictBlocked(Reported) }
   impl ApplyRejected { pub fn outcome(&self) -> ApplyOutcome }
   fn apply(&self, ...) -> Result<ApplyReport, ApplyRejected>;   // apply_with_layout 同樣修改
   ```
   刪除 `ApplyOutcome::rejected`。
5. **回歸測試**：`rejection_outcome_ignores_unrelated_diagnostics`。先在 `Diagnostics` 預放一筆 `APPLY_STRICT_CONFLICT`，再用另一筆錯誤建立 `ApplyRejected::Preflight(r)`，斷言 `.outcome() == PreflightFailed`。
6. **信心**：medium

**B-06**
1. **元素**：`ApprovedPlan::new(ApplyPlan)`（`crates/core/src/exec/mod.rs:26`）、`PreflightChecker::check_targets` 與 `check_plan` 回傳 `Checked<()>`（`crates/core/src/preflight/mod.rs:44-59`）、`PlanInput.targets: &TargetSet`（`crates/core/src/plan/mod.rs:95`）
2. **原則**：information hiding（§10.2「以型別表示前置條件」並沒有真正做到）
3. **影響**：§10.2 說 `ApprovedPlan` 保證計畫通過了預檢與模式檢查，但任何 `ApplyPlan` 都能包成 `ApprovedPlan`。架構測試只檢查誰呼叫 `new`，不檢查之前有沒有呼叫 `check_plan`。現在 `service.rs` 中 `apply` 與 `apply_with_layout` 是兩條路徑，任一條漏掉 `check_targets` 或 `check_plan` 仍可編譯，目標碰撞就會被寫入。
4. **具體修改**：
   - 在 `plan` 新增 `pub struct CheckedTargets<'a>(&'a TargetSet)` 與 `pub struct CheckedPlan(ApplyPlan)`，建構函式為 `pub(crate)`，加入 `RESTRICTED_CONSTRUCTORS`，只允許 `preflight` 呼叫。
   - `check_targets(ctx, t: &'t TargetSet, d) -> Checked<CheckedTargets<'t>>`。
   - `check_plan(ctx, plan: ApplyPlan, d) -> Checked<CheckedPlan>`。
   - `PlanInput.targets: CheckedTargets<'a>`。
   - `ApprovedPlan::new(p: CheckedPlan) -> Result<ApprovedPlan, StrictBlocked>`，由它自己做嚴格模式檢查，正好接上 B-05。
5. **回歸測試**：`approved_plan_rejects_strict_blocked_plan`。用 `PlanItemBuilder` 建立 `strict = true` 且含一筆 `DriftConflict` 的計畫，斷言 `ApprovedPlan::new` 回傳 `Err(StrictBlocked)`。
6. **信心**：medium

**B-07**（我不同意 §11.3 以名稱掃描限制呼叫者的做法）
1. **元素**：`BoundFs::raw_temp_name` 與 `BoundFs::remove_temp` 都是 `pub`（`crates/core/src/ports/lock.rs:134-148`）
2. **原則**：information hiding
3. **影響**：「只有 `journal` 與 `recovery` 能呼叫」只靠 `RESTRICTED_METHODS` 掃描，而這個掃描只看 core 的 `src/`。執行檔本來就持有 `BoundFs`（它要呼叫 `clean_stale`），可以不經 journal，刪掉 home 裡任何符合暫存檔名稱的檔案。外部 crate 拿不到 `BindProof`，所以 `BoundFs` 是外部唯一的入口。只要把這兩個方法改成 `pub(crate)`，Rust 就能在 crate 邊界直接擋住，不需要再靠掃描。
4. **具體修改**：`BoundFs` 上這兩個方法改為 `pub(crate)`。testkit conformance 要用的版本，比照 `StagedTemp::for_tests`，另開 `#[cfg(feature = "test-support")] pub fn remove_temp_for_conformance(...)`。
5. **回歸測試**：在 `lib.rs` 加 `compile_fail,E0624` 的 doctest `bound_fs_remove_temp_is_crate_private`，從外部 crate 呼叫 `bound.remove_temp(None, &id, ".x.rosamta-tmp.1")` 必須無法編譯。
6. **信心**：high

**B-08**
1. **元素**：`PlanItem` 全部為公開的獨立欄位（`crates/core/src/plan/mod.rs:164-253`）
2. **原則**：information hiding
3. **影響**：`action`、`disposition`、`origin`、`desired`、`record` 可以組出不合法的狀態，例如 `Create` 配 `desired: None`、`Takeover` 配 `ItemOrigin::Cleanup`、`Delete` 配 `RecordChange::Put`。core 禁用 `unwrap` 與 `expect`，所以 `Executor`、`check_plan` 與 CLI 都要各自處理這些「不可能」的組合。§5.11 的判定於是外洩到 `Planner` 以外，和 §11.1「每條規則只寫在一處」相衝突。
4. **具體修改**：
   ```rust
   pub enum PlannedOp {
       Write { kind: WriteKind /* Create|Update */, desired: DesiredContent, takeover: bool, choice: Option<Choice> },
       Delete { choice: Option<Choice> },
       RecordOnly, Unchanged, Retain(RetainReason),
   }
   ```
   `PlanItem` 的欄位改為私有，提供 `op()`；`action()` 與 `disposition()` 改成從 `op` 推導，供顯示與 JSON 使用。
5. **回歸測試**：`plan_item_builder_rejects_takeover_on_cleanup`，斷言 `PlanItemBuilder` 對「Cleanup + Takeover」回傳錯誤。另加 `every_write_item_has_desired_content`，逐項檢查 §5.11 的判定表。
6. **信心**：medium

**B-09**
1. **元素**：`ApplyUseCase` 定義在 `apply`，以及 `pub use crate::exec::{ApplyOutcome, ApplyReport}`（`crates/core/src/apply/mod.rs:13-27`）。`InitializationResult.apply: Option<ApplyReport>`（`crates/core/src/init/mod.rs:73`）
2. **原則**：DIP
3. **影響**：§11.2 與圖上標示的「DIP」只做到可替換。介面屬於實作者的 module，`init` 仍然在編譯期依賴 `apply`。更大的問題是重新匯出讓 `init` 間接依賴 `exec`、`recovery`、`plan`：`ApplyReport` 內含 `ItemResult`、`Action`、`ExecError`、`FsError`、`RecoveryReport`。§3.2 的表格沒有列出這些依賴，架構測試以文字路徑比對也看不到。`exec` 或 `recovery` 的報告型別一改，`init` 與 CLI 的初始化輸出就跟著受影響。
4. **具體修改**：
   - 把 `ApplyUseCase`、`ApplyRequest`、`ApplyReport` 及其子型別移到第 2 層的新 module `report`，或把 `ApplyUseCase` 改由 `init` 擁有。
   - §3.2 表格如實列出 `init` 依賴 `report`。
   - 架構測試把 `pub use crate::X::…` 視為匯出者對 X 的依賴，並傳遞給使用者。
5. **回歸測試**：`reexports_count_as_dependencies`（architecture.rs）。解析 `apply` 的 `pub use crate::exec`，斷言 `init` 的有效依賴集合包含 `exec`，並且必須出現在 §3.2 表格的允許清單中，否則失敗。
6. **信心**：medium

**B-10**
1. **元素**：`rosamta_platform::git::{build_clone_plan, GitCommandSpec, GitClonePlan, EnvNameCase}`（`crates/platform/src/git.rs:24-39, 126-165`）
2. **原則**：information hiding
3. **影響**：
   - `cwd: String` 是以路徑表示的工作目錄。§4.16 要求 Unix 以 `WorkDir::Fd` 做 `fchdir`，避免路徑被替換（ASM-22）。照這份 plan 實作 `GitClient`，最自然的寫法就是 `current_dir(path)`，正好是設計要防的競爭。
   - `inherited_env: &BTreeMap<String, String>` 的值是 `String`。`HostContext` 的環境變數是私有的，只能依名稱查詢，`GitClient` 拿不到完整清單，只能再呼叫一次 `std::env::vars()`。這會形成第二份快照，違反 04 §2「整次執行使用同一份」；遇到非 UTF-8 的變數時，`vars()` 還會直接 panic。
   - 這些內部型別全都是 `pub`，和 §3.3「平台 crate 對外只提供 `default_fs()`」不一致。
4. **具體修改**：
   - core 新增 `HostContext::env_vars(&self) -> impl Iterator<Item = (&OsStr, &OsStr)>`。
   - platform 改成 `pub fn default_git(host: &HostContext) -> impl GitClient`。
   - `build_clone_plan(url: &RepoUrl, env: &HostContext, hooks: &Path) -> GitClonePlan` 改為 `pub(crate)`。
   - `GitCommandSpec` 移除 `cwd`（工作目錄在啟動時由 `HeldDir::work_dir()` 提供），環境變數改為 `Vec<(OsString, OsString)>`，大小寫規則依 `host.platform` 決定。
5. **回歸測試**：`clone_plan_env_comes_from_host_snapshot`（platform）。`HostContext` 內放一個值為非 UTF-8 的 `HOME` 和一個 `GIT_DIR`，斷言 plan 原樣保留該 `OsString`、沒有 `GIT_DIR`，而且建 plan 時不讀取程序本身的環境變數。
6. **信心**：medium

**B-11**（我不同意 A3）
1. **元素**：`RecoveryManager::clean_stale` 與 `RecoveryManager::report_stale`（`crates/core/src/recovery/mod.rs:82-97`）
2. **原則**：SRP
3. **影響**：A3 的理由是「拆開後快照格式會變成公開介面」。但在 Rust 裡，資訊隱藏的單位是 module，不是型別：`recovery::snapshot` 可以只用 `pub(super)` 提供給同一個 module 內的兩個檔案，對外仍是私有。目前這兩個函式從不使用批次實例，生命週期也不同：D6 正是因為初始化要在 `Layout` 之前清理，才把它改成接收 `HostContext`。唯讀子指令為了呼叫 `report_stale`，也得引用一個實例方法會寫入的型別。
4. **具體修改**：新增 `recovery/stale.rs`，內容為 `pub struct StaleBatches;`，提供 `clean(bound: &BoundFs<'_>, host, d)` 與 `report(fs: &dyn FsObserve, probe: &dyn FsLockProbe, host, d)`。快照格式移到 `recovery/snapshot.rs`，所有項目為 `pub(super)`。
5. **回歸測試**：`snapshot_format_is_private_to_recovery`（architecture.rs），斷言 `recovery/snapshot.rs` 沒有 `pub` 項目，且 `recovery/` 以外沒有任何路徑包含 `snapshot`。
6. **信心**：low

**B-12**
1. **元素**：`ports::sync::OpKind`（`crates/core/src/ports/sync.rs:32-62`）
2. **原則**：OCP
3. **影響**：第 0 層列舉了第 3 層的用例（`ManifestWrite`、`LocalWrite`、`SourceClone`、`SourceWithdraw`），新增一個寫入的子指令就要修改 `ports`。另外，呼叫端是手動傳入 `OpKind`，它和實際的 `FsOp` 沒有編譯期關聯。若傳成 `(BeforeOperation, Create)` 但實際執行的是 Replace，04 §5 針對 Replace 注入的情境就不會觸發，測試會假性通過。
4. **具體修改**：新增 `impl FsOp<'_> { pub fn sync_kind(&self) -> OpKind }`，讓目標操作的 kind 由 op 推導。用例層級的標籤改成在各服務 module 定義的 `pub struct OpLabel(&'static str)`，`reach` 接收 `(SyncPoint, OpKind, Option<OpLabel>, Option<&HomePath>)`。
5. **回歸測試**：`sync_kind_matches_op`（`ports` 單元測試），對每個 `FsOp` 變體斷言 `sync_kind()` 對應到正確的 `OpKind`，例如 `ReplaceFile` 對應 `Replace`。
6. **信心**：low

---

### 圖與程式不一致的地方（不另編號）
`02-component-overview.mmd` 已經和程式不同步。這不是設計原則問題，但會誤導 review：

- `instance()` 被畫在 `FsLockAcquire` 與 `FsMutate` 上，沒有畫出 `FsIdentity`。
- `Layout::new(host, source, diags)` 與程式的 `Layout::new(source, config, state)` 加 `Layout::resolve` 不符。
- `FsMutate` 少了 `remove_temp`。
- `SourceLoader::load` 少了 `budget_remaining` 參數。


---

> 結束：success，50 輪，418 秒，費用 USD 2.63


## 審查者 B：`gpt-6.2-sol`

> session：01a2544f-64fd-7cc3-abbd-1ffcb2c1af3f

### 審查者輸出

我會先核對 `6972bed` 的設計文件、圖表與 Rust 介面，並用 `technical-writing` 技能整理審查結果。全程只讀取檔案。

- 執行 `/bin/zsh -lc "cat ~/.agents/skills/technical-writing/SKILL.md && rg -n '"'^#{1,6} '"' docs/05-detailed-design/detailed-design.md"`（exit 0）
  - 結果：--- …（共 208 行）
- 執行 `/bin/zsh -lc "git status --short --branch && git rev-parse --short HEAD && git rev-parse --show-toplevel && rg --files -g 'AGENTS.md' -g 'Cargo.toml' -g '*.rs' -g '*.mmd' -g 'detailed-design.md'"`（exit 0）
  - 結果：## HEAD (no branch) …（共 103 行）
- 執行 `/bin/zsh -lc "sed -n '185,226p;3371,3514p' docs/05-detailed-design/detailed-design.md && cat docs/05-detailed-design/sds/{01-architecture,02-component-overview}.mmd"`（exit 0）
  - 結果：### 3.2 core 的 module …（共 426 行）
- 執行 `/bin/zsh -lc 'wc -l crates/core/src/*.rs crates/core/src/*/*.rs crates/platform/src/*.rs && cat crates/core/tests/{architecture,review_capabilities}.rs'`（exit 0）
  - 結果：     377 crates/core/src/diag.rs …（共 953 行）
- 執行 `/bin/zsh -lc "sed -n '3467,3514p' docs/05-detailed-design/detailed-design.md && cat docs/05-detailed-design/sds/01-architecture.mmd && tail -105 docs/05-detailed-design/sds/02-component-overview.mmd"`（exit 0）
  - 結果：### 11.3 檢查方式 …（共 210 行）
- 執行 `/bin/zsh -lc 'for f in crates/core/src/ports/{mod,lock,git,observe,op,temp,sync}.rs crates/platform/src/{lib,git}.rs; do nl -ba "$f"; done'`（exit 0）
  - 結果：     1	//! Layer 0 filesystem and git ports (SDS §4.10, §4.16, C9). …（共 1291 行）
- 執行 `/bin/zsh -lc "nl -ba crates/core/src/ports/mod.rs | sed -n '80,295p'; nl -ba crates/core/src/ports/lock.rs; nl -ba crates/core/src/ports/git.rs"`（exit 0）
  - 結果：    80	/// Exposes the adapter's [`InstanceToken`]. Decorators forward the inner …（共 361 行）
- 執行 `/bin/zsh -lc 'for f in crates/core/src/{apply,init,manage,query,preflight,plan,exec,state,journal,recovery,template,config}/*.rs; do case $f in *testing.rs) continue;; esac; rg -n '"'"'^(use crate|pub.* (struct|enum|trait|fn|type)|    pub.* (fn|[a-z_]+:))'"' \""'$f" | sed "s|''^|$f:|"; done'`（exit 0）
  - 結果：crates/core/src/apply/mod.rs:7:use crate::diag::{Checked, Diagnostics}; …（共 555 行）
- 執行 `/bin/zsh -lc "nl -ba crates/core/src/plan/mod.rs | sed -n '1,400p'; nl -ba crates/core/src/preflight/mod.rs; nl -ba crates/core/src/query/mod.rs"`（exit 0）
  - 結果：     1	//! Plans and the §5.11 decisions (SDS §4.12, C3). Preview, status, and …（共 498 行）
- 執行 `/bin/zsh -lc "rg -n 'apply_with_layout|WorkDir|HeldDir|git 的|clone_into|OpOutcome|prepare_read|append_line|SnapshotId|cleanup|BoundFs|RuleId' docs/05-detailed-design/detailed-design.md | head -125; rg --files --hidden -g AGENTS.md -g '"'!**/.git/**'"'; ls -a .."`（exit 0）
  - 結果：74:git 的另外兩個選項：git2 須連結 libgit2，SSH 與 HTTPS 再分別依賴 libssh2 與 OpenSSL，難以在三平台都做成單一執行檔；gix 是純 Rust 實作，但 SSH 傳輸同樣要呼叫外部的 `ssh`。兩者都沒有比直接呼叫 `git` 更少依賴，因此不採用。 …（共 97 行）
- 執行 `/bin/zsh -lc 'nl -ba crates/core/src/apply/mod.rs; nl -ba crates/core/src/exec/mod.rs; nl -ba crates/core/src/init/mod.rs; nl -ba crates/core/src/state/mod.rs; nl -ba crates/core/src/journal/mod.rs; nl -ba crates/core/src/recovery/mod.rs | head -170'`（exit 0）
  - 結果：     1	//! Preview, status, and apply (SDS §4.15, C6). …（共 634 行）
- 執行 `/bin/zsh -lc "nl -ba crates/core/src/ports/observe.rs | sed -n '1,440p'; head -175 docs/05-detailed-design/sds/02-component-overview.mmd"`（exit 0）
  - 結果：     1	//! File identities, observations, and location keys (SDS §4.10, §6.2, §6.3). …（共 476 行）
- 執行 `/bin/zsh -lc "nl -ba crates/core/src/preflight/mod.rs; nl -ba crates/core/src/plan/mod.rs | sed -n '1,315p'"`（exit 0）
  - 結果：     1	//! Whole-batch checks before writing (SDS §4.6). Checks only; never writes …（共 344 行）
- 執行 `/bin/zsh -lc "sed -n '1946,2007p;2100,2114p' docs/05-detailed-design/detailed-design.md; nl -ba crates/core/src/layout.rs | sed -n '1,170p'; nl -ba crates/core/src/apply/service.rs"`（exit 0）
  - 結果：### 4.15 ApplyService …（共 287 行）
### 審查者輸出

目前有兩個介面缺口值得優先追查。初始化傳給首次套用的 `Layout` 沒有攜帶剛合併的本機設定，而檔案系統的讀取與寫入共用同一種完成結果。我會接著核對文件的保證與既有測試，確認哪些問題已處理。

- 執行 `/bin/zsh -lc "sed -n '1175,1325p;1410,1495p;1815,1833p' docs/05-detailed-design/detailed-design.md; rg -n 'fn (prepare_read|hold_dir|work_dir|prepare)|impl.*(Prepared|Executed|HeldDir)|content:' crates/testkit/src/{mem,fault,recording}.rs | head -100"`（exit 0）
  - 結果：### 4.10 檔案系統 trait、鎖定與同步點 …（共 284 行）
- 執行 `/bin/zsh -lc "git log -12 --oneline; cat crates/core/src/lib.rs; sed -n '50,164p' crates/core/src/plan/mod.rs; sed -n '1,165p' crates/core/src/query/mod.rs; rg -n 'pub (fn|struct|enum|trait)|pub .*:' crates/core/src/{host,path,diag,resolve/mod,docedit/mod}.rs"`（exit 0）
  - 結果：6972bed fix(testkit): check Capture and Backup destination parents in prepare …（共 523 行）
- 執行 `/bin/zsh -lc "nl -ba crates/core/src/config/builtin.rs; nl -ba crates/core/src/config/mod.rs | sed -n '26,70p;300,375p'; nl -ba crates/core/src/host.rs | head -125; nl -ba crates/core/src/ports/error.rs | head -160; nl -ba crates/core/src/recovery/mod.rs | sed -n '100,134p'"`（exit 0）
  - 結果：     1	//! Built-in modules, outputs, and templates compiled into the executable …（共 487 行）
- 執行 `/bin/zsh -lc "rg -n 'schema|BuiltinTemplate|built.?in|profile.*(index|規則)|PlanBudget' docs/05-detailed-design/detailed-design.md | rg 'schema|BuiltinTemplate|索引|PlanBudget' | head -55; rg -n 'use crate::' crates/core/src | cut -d/ -f2-5 | sort -u | head -20; sed -n '2910,2945p' docs/05-detailed-design/detailed-design.md; sed -n '1360,1415p' crates/testkit/src/mem.rs; sed -n '1,105p' crates/core/src/manage/mod.rs"`（exit 0）
  - 結果：437:pub enum TemplateRef { Builtin(BuiltinTemplate), User(SourceRelPath) } …（共 244 行）
- 執行 `/bin/zsh -lc "sed -n '1350,1410p;1920,1945p' docs/05-detailed-design/detailed-design.md; sed -n '1,90p' crates/core/src/ports/testing.rs; sed -n '1,110p' crates/core/tests/architecture.rs; sed -n '75,102p;154,174p' crates/core/src/plan/mod.rs; sed -n '370,411p' crates/core/src/config/mod.rs"`（exit 0）
  - 結果：    RemoveTree   { expect: &'a Observation, listing: &'a TreeListing }, // 只用於初始化的暫存目錄；只刪除清單中、身分相符的項目 …（共 344 行）
- 執行 `/bin/zsh -lc "sed -n '2738,2774p;1025,1095p;1570,1598p' docs/05-detailed-design/detailed-design.md; rg -n 'Applied::Yes|applied' docs/05-detailed-design/detailed-design.md | tail -20; rg -n '"'^pub enum|''^pub struct|''^pub fn'"' crates/core/src/{config/schema,exec/outcome}.rs"`（exit 0）
  - 結果：pub struct OutputPropertyPatch { …（共 146 行）
- 執行 `/bin/zsh -lc "rg -n 'class (SourceLoader|ApplyUseCase|WriteLock|FsObserve|GitClient)|InitializationService ..> ApplyUseCase|PLAT --' docs/05-detailed-design/sds/*.mmd; rg -n 'pub fn (load|commit|new|hold_dir|stage|finish)|pub struct (LoadedState|PlanBudget|ApplyReport)|pub fn (build_clone_plan|record)' crates/core/src/{template/mod,ports/lock,state/mod,recovery/mod,journal/mod,apply/mod,plan/mod}.rs crates/platform/src/git.rs; git status --short"`（exit 0）
  - 結果：docs/05-detailed-design/sds/02-component-overview.mmd:7:    class ApplyUseCase { …（共 26 行）
- 執行 `/bin/zsh -lc "sed -n '663,686p;2165,2184p' docs/05-detailed-design/detailed-design.md; nl -ba crates/core/src/layout.rs | sed -n '180,246p'; sed -n '210,242p' crates/core/src/template/mod.rs; cat crates/core/Cargo.toml"`（exit 0）
  - 結果：3. 保留正式解析器回報的重複位置與第一處宣告（可重解析第二處前的有效前綴補足）。以補充掃描加入其他已確認的位置，去除重複的診斷位置。宣告重複時繼續掃描至檔尾，不因單一名稱已重複而停止。每個重複名稱回報一次 `config.duplicate`，位置含第一次及其後每一處宣告，按原檔順序列出。可辨識的其他 TOML 語法 …（共 163 行）
- 執行 `/bin/zsh -lc "git rev-parse --short HEAD && git status --porcelain=v1; rg -n 'confirmed|status|source' crates/core/src/exec/outcome.rs | head -20; sed -n '580,628p' docs/05-detailed-design/detailed-design.md"`（exit 0）
  - 結果：6972bed …（共 51 行）
### 審查者輸出

在 `6972bed` 找到 14 項設計問題，依對資料完整性、首次套用和跨平台替換的影響排序。以下均為唯讀審查結果。回歸測試是建議新增的 Rust 單元測試，尚未執行，工作樹維持乾淨。

### B-01 `Applied::Yes` 缺少安全回復所需的資料

- **元素** `Applied`、`FsError`、`Executor`、`RecoveryManager::record`。`crates/core/src/ports/error.rs:11`、`crates/core/src/exec/mod.rs:64`、`crates/core/src/recovery/mod.rs:68`
- **原則** LSP
- **影響** §4.10 允許 adapter 在寫入已生效時回傳 `Err`，但 §4.14 只在操作成功後記錄 `Done`。若 adapter 已取代檔案，之後的確認才失敗，`Applied::Yes` 只告知有副作用。Executor 缺少可安全辨認本批寫入的結果，可能漏掉回復，或無法判斷檔案是否已被其他程式改過。§11.2 要求 `applied` 正確，仍不足以讓呼叫端處理所有合約允許的結果。
- **具體變更** 讓寫入的 `execute`、`confirm` 回傳 `MutationFailure`，區分 `NoEffect(FsError)`、`Undone(FsError)`、`Applied { error, effect: AppliedEffect }` 與 `Unverified { error, at }`。`AppliedEffect` 攜帶 adapter 在操作中取得的結果身分與版本。Executor 在回復前登記已知效果，無法確認者列入未回復的項目。
- **回歸測試** `confirm_error_after_replace_rolls_back_the_replacement`。用假 adapter 完成取代後回傳帶效果的確認錯誤，斷言原內容恢復，後續項目未執行。
- **信心** 高

### B-02 `Layout` 的重疊檢查與實際檔案系統語意不一致

- **元素** `Layout::new`、`overlaps`、`LocationKey::relation`。`crates/core/src/layout.rs:91`、`crates/core/src/layout.rs:216`、`crates/core/src/ports/observe.rs:289`
- **原則** information hiding
- **影響** D11 把欄位設為私有，但公開建構函式只按字串比較路徑元件。§5.2 要求把大小寫和別名算進去。在不區分大小寫的目錄中，來源 `Dotfiles` 與狀態目錄 `dotfiles/state` 可以通過 `Layout::new`，使狀態檔或回復資料落進來源工作樹。
- **具體變更** 讓所有公開的 `Layout` 建構入口透過唯讀的 `LocationLookup::location_key` 驗證三個目錄，並使用 `LocationKey::relation`。在 §3.2 明列 `layout → ports`，並更新類別圖的 `Layout` 建構介面。
- **回歸測試** `layout_rejects_case_insensitive_reserved_overlap`。用假 `LocationLookup` 模擬不區分大小寫的目錄，斷言上述路徑組合回報 `layout.overlap`。
- **信心** 高

### B-03 `WriteLock::bind` 只核對 adapter，未核對狀態目錄

- **元素** `WriteLock::bind`、`Executor::execute`。`crates/core/src/ports/lock.rs:42`、`crates/core/src/ports/lock.rs:81`、`crates/core/src/exec/mod.rs:64`
- **原則** information hiding
- **影響** D8 解決了跨 adapter 誤綁，但同一 adapter 上，為狀態目錄 A 取得的鎖仍能綁定成功，再交由使用狀態目錄 B 的服務寫入。另一個程序可以同時持有 B 的鎖，使狀態提交與 journal 清理失去原本的互斥保證。
- **具體變更** 將寫入入口改為 `WriteLock::bind_for(&self, fs: &dyn FsMutate, state_dir: &HomePath) -> Result<BoundFs<'_>, FsError>`，同時驗證 adapter 與狀態目錄。讓 `BoundFs` 攜帶已驗證的狀態目錄，`TempJournal::open` 從它取得目錄。
- **回歸測試** `bind_rejects_another_state_directory_on_the_same_adapter`。用同一假 adapter 取得 A 的鎖，再以 B 綁定，斷言回傳目錄不符的錯誤，且沒有後續寫入呼叫。
- **信心** 高

### B-04 首次套用的介面遺漏剛合併的本機設定

- **元素** `ApplyUseCase::apply_with_layout`、`InitializationRequest`、`LocalSettings`。`crates/core/src/apply/mod.rs:15`、`crates/core/src/init/mod.rs:52`、`crates/core/src/config/mod.rs:364`
- **原則** coupling
- **影響** D9 採用 `apply_with_layout` 以避免重讀 `local.toml`。但 `Layout` 只提供路徑，`ValueResolver` 與 Profile 判定仍需要 `LocalSettings`。依 §4.15 與 §4.16 的流程，首次套用可能忽略 `init` 剛合併的 tags 與值，選錯輸出或渲染出不同內容。
- **具體變更** 改為 `ApplyUseCase::apply_with_config(&self, lock: &WriteLock, config: &PreparedLocalConfig, req: &ApplyRequest, diags: &mut Diagnostics) -> Checked<ApplyReport>`。由 `config` 定義欄位私有的 `PreparedLocalConfig`，把同一份 `LocalSettings` 與其產生的 `Layout` 一起交給一般套用和首次套用。同步更新類別圖。
- **回歸測試** `init_passes_merged_local_settings_to_first_apply`。以記錄型 `ApplyUseCase` 接收首次套用，斷言它收到原有 tags、新增 tag 與覆寫後的欄位值，且寫入後未重讀 `local.toml`。
- **信心** 高

### B-05 Git port 要求檔案系統 adapter 提供原生工作目錄

- **元素** `GitClient::clone_into`、`HeldDir::work_dir`、`WorkDir`。`crates/core/src/ports/git.rs:8`、`crates/core/src/ports/mod.rs:207`、`crates/core/src/ports/op.rs:166`
- **原則** DIP
- **影響** §10.1 與 §11.2 把 Git 視為可替換的 adapter，但 `HeldDir` 要求所有檔案系統實作提供 Unix fd 或 Windows 實體路徑。只要能持有並重新核對目錄的測試 adapter，仍得假裝有原生工作目錄或拒絕這個方法。架構圖的依賴箭頭指向 core，介面形狀卻由 subprocess 的需求決定。
- **具體變更** 讓 core 的 `HeldDir` 提供 `at`、`recheck` 與不透明的目錄識別。由 composition root 成對組裝檔案系統和 `GitClient`，把識別到 fd 或實體路徑的對應留在 platform。無法配對時回傳明確的 `GitError::UnsupportedDestination`。
- **回歸測試** `clone_accepts_a_virtual_held_directory_with_fake_git`。用沒有 OS 目錄資源的 `HeldDir` 與假 `GitClient` 執行初始化，斷言 clone 和後續目錄核對都完成。
- **信心** 高

### B-06 `HeldDir` 的生命週期未綁定寫入證明

- **元素** `FsMutate::hold_dir`、`BoundFs::hold_dir`。`crates/core/src/ports/mod.rs:146`、`crates/core/src/ports/lock.rs:120`
- **原則** information hiding
- **影響** D8 宣稱寫入受鎖保護。`FsMutate::hold_dir` 回傳值只借用 adapter，未借用 `BindProof`，而 `GitClient::clone_into` 接收的正是這個可供寫入的目錄能力。直接使用 port 的呼叫端可以在證明失效後仍持有該能力。`BoundFs::hold_dir` 也把這項生命週期保證留給包裝層的實作。
- **具體變更** 改為 `FsMutate::hold_dir<'a>(&'a self, proof: &'a BindProof<'_>, expect: &Observation) -> Result<Box<dyn HeldDir + 'a>, FsError>`，並讓 `BoundFs::hold_dir` 的回傳值借用該次 `&self`，與 `prepare` 一致。
- **回歸測試** `held_clone_directory_cannot_outlive_write_lock`。用單元測試編譯一段先釋放證明、再把目錄交給 `clone_into` 的最小 fixture，斷言編譯器因借用尚未結束而拒絕。
- **信心** 高

### B-07 `StagedTemp` 可在 journal 結束後繼續使用

- **元素** `TempJournal::stage`、`TempJournal::finish`、`StagedTemp`。`crates/core/src/journal/mod.rs:26`、`crates/core/src/ports/temp.rs:5`
- **原則** information hiding
- **影響** D10 限制了簽發位置，但 `StagedTemp` 只保存路徑。呼叫端可以先 `stage`、再 `finish` 移除 journal，之後仍把同一個值交給 `FsOp::ReplaceFile`。此時若程序中止，新建的暫存檔已沒有登記可供清理。
- **具體變更** 讓 `stage` 回傳 `StagedTemp<'journal>`，借用仍有效的 journal。讓 `finish(self)` 在所有借用結束後才能呼叫，並使 `FsOp` 和 `StateStore::commit` 保留這個生命週期。
- **回歸測試** `staged_temp_cannot_be_used_after_journal_finish`。用單元測試編譯先 `finish`、再用已簽發名稱建立寫入操作的 fixture，斷言編譯器拒絕該借用。
- **信心** 高

### B-08 缺少讀取內容會被當成成功讀到空檔

- **元素** `FsObserve::prepare_read`、`FsObserve::read_file`、`OpOutcome`。`crates/core/src/ports/mod.rs:105`、`crates/core/src/ports/op.rs:130`
- **原則** LSP
- **影響** §11.2 要求各 adapter 遵守相同的讀取後置條件，但讀寫共用 `OpOutcome`，`content` 可以是 `None`。`read_file` 用 `unwrap_or_default()` 把缺少內容轉為空位元組，讓遺漏欄位的實作看起來成功。設定載入與原樣複製都可能因此取得錯誤內容。
- **具體變更** 讓 `prepare_read` 使用 `PreparedRead` 與 `ExecutedRead`，使 `confirm` 回傳 `Result<ReadOutcome, FsError>`。`ReadOutcome` 必須提供 `bytes: Vec<u8>` 與對應的 `Observation`。更新類別圖的讀取結果。
- **回歸測試** `bound_read_returns_the_bytes_of_the_confirmed_version`。同一個合約測試套用到 adapter 與 decorator，斷言非空檔案的結果等於原始位元組，且其 SHA-256 等於回傳觀測中的版本。
- **信心** 高

### B-09 `Observation` 可表示缺少版本的一般檔案

- **元素** `Observation`、`EntryState::Present`、`FsOp::ReplaceFile`。`crates/core/src/ports/observe.rs:119`、`crates/core/src/ports/op.rs:25`
- **原則** LSP
- **影響** §4.10 把觀測值視為綁定操作的依據，公開欄位卻允許 `kind: Regular` 搭配 `version: None`。面對同一筆觀測，adapter 可能拒絕取代，也可能只核對身分就繼續。上層無法依賴所有實作都核對內容版本。
- **具體變更** 將一般檔案表示為 `EntryState::Regular { id: FileId, version: Version }`，其他項目使用各自的 variant。將 `Observation` 欄位改為私有，提供 adapter 所需的建構函式與唯讀存取方法。
- **回歸測試** `replace_rejects_content_change_with_unchanged_file_identity`。觀測一般檔案後就地修改內容，保留身分與大小，斷言每個受測 adapter 都回傳 `Stale(Version)`，並保留修改後的內容。
- **信心** 高

### B-10 `LoadedState` 的紀錄與觀測可被獨立替換

- **元素** `LoadedState`、`StateStore::commit`。`crates/core/src/state/mod.rs:86`、`crates/core/src/state/mod.rs:111`
- **原則** information hiding
- **影響** `LoadedState.file` 與 `.observation` 都可修改。呼叫端可以把舊紀錄與新觀測組成基準。即使磁碟版本核對成功，提交仍可能從錯誤的紀錄集出發，丟失既有的納管紀錄。
- **具體變更** 讓 `LoadedState` 的欄位私有，僅由 `StateStore::load` 與成功的 `commit` 產生。提供 `file()`、`observation()` 唯讀存取，並讓 `commit` 核對基準觀測屬於該 store 的狀態路徑。
- **回歸測試** `state_commit_rejects_a_base_loaded_from_another_store_path`。從同一 adapter 上的 A 載入基準，再交給 B 的 `commit`，斷言拒絕提交且兩個狀態檔的位元組都保持原樣。
- **信心** 高

### B-11 `RecoveryManager` 接受其他批次的快照編號

- **元素** `SnapshotId::new`、`RecoveryManager::capture`、`RecoveryManager::record`、`Done`。`crates/core/src/recovery/mod.rs:23`、`crates/core/src/recovery/mod.rs:61`、`crates/core/src/recovery/mod.rs:100`
- **原則** information hiding
- **影響** `SnapshotId` 是可公開建構的批次內序號，`record` 也無法回報拒絕。把 A 批次的 `SnapshotId(1)` 交給 B，B 若也有第一份快照，可能查到 B 的快照。SHA-256 可以證明該快照檔案未變，無法證明它屬於要回復的原目標。
- **具體變更** 讓 `capture` 回傳欄位私有的 `SnapshotRef`，由 manager 綁定批次、原目標與用途。使 `record(&mut self, done: Done) -> Result<(), RecoveryError>` 在登記時拒絕外批次或目標不符的快照。
- **回歸測試** `recovery_rejects_snapshot_from_another_batch_with_same_sequence`。讓兩個批次都產生序號 `1`，交叉傳入快照，斷言 `record` 拒絕，而且回復流程未寫入該目標。
- **信心** 高

### B-12 遺留 journal 清理依賴回復管理器

- **元素** `RecoveryManager::clean_stale`、`RecoveryManager::report_stale`、`TempJournal::finish`。`crates/core/src/recovery/mod.rs:82`、`crates/core/src/journal/mod.rs:32`
- **原則** SRP
- **影響** §11.4 A3 以共用快照格式為由保留兩種責任，但 §4.13 明定遺留清理依 journal 記錄辨識暫存檔，且管理與初始化也會產生這種 journal。讓 `RecoveryManager` 負責舊 journal 的判讀，會使 journal 格式變更同時牽動 `journal` 與 `recovery`，也弱化 `TempJournal` 對自身格式的所有權。
- **具體變更** 把 `clean_stale` 與 `report_stale` 移到 `journal`。正常結束和下次啟動時的清理共用 `journal` 內的解析與刪除規則。保留 `recovery → journal`，同步更新 §3.2 與類別圖。
- **回歸測試** `stale_management_journal_cleans_temps_without_a_recovery_snapshot`。建立只有 journal 與已登記暫存檔的遺留批次，斷言清理會刪除該暫存檔與批次目錄，並保留未登記的檔案。
- **信心** 高

### B-13 預覽和摘要必須注入寫入介面

- **元素** `ApplyService::new`、`ApplyService::preview`。`crates/core/src/apply/mod.rs:29`、`crates/core/src/apply/mod.rs:47`
- **原則** ISP
- **影響** §4.15 用缺少 `WriteLock` 保護預覽，這限制了寫入呼叫，卻仍要求唯讀呼叫端提供完整的 `FsMutate`。唯讀 adapter 或只測預覽的替身必須額外實作目錄建立、暫存清理與其他寫入方法。
- **具體變更** 提供 `PreviewService::new(fs: &dyn FsObserve, host: &HostContext)`，由預覽與摘要使用。讓 `PreviewService` 和 `ApplyService` 共用同一個私有分析流程，套用服務負責後續核准與執行。同步調整 Facade 的類別圖。
- **回歸測試** `preview_accepts_an_observe_only_filesystem`。用僅實作 `FsObserve` 的替身執行預覽，斷言可產生預期計畫。若建構函式重新要求 `FsMutate`，測試會編譯失敗。
- **信心** 高

### B-14 內建範本的註冊資訊分散在四處

- **元素** `BuiltinTemplate`、`ALL`、`name`、`text`。`crates/core/src/config/builtin.rs:6`
- **原則** OCP
- **影響** 新增一份隨程式發佈的範本要同步修改 enum、`ALL` 及兩個 `match`。即使 `match` 都已補齊，漏改 `ALL` 仍可通過編譯。現有 round-trip 測試同樣從 `ALL` 枚舉，因此漏登錄的範本仍會讓 `builtin:<name>` 查詢失敗。
- **具體變更** 將 `BuiltinTemplate` 改為欄位私有的 descriptor。用單一靜態表宣告名稱與 `include_str!` 內容，查找與枚舉共用這份表。
- **回歸測試** `every_shipped_builtin_template_resolves_by_name`。從內建資源目錄列舉 `.j2` 檔，斷言每個檔名都恰好對應一筆公開可查的範本，且內容與資源檔相同。
- **信心** 高


---

> 結束：tokens {"input_tokens":1197819,"cached_input_tokens":1057920,"cache_write_input_tokens":0,"output_tokens":8019,"reasoning_output_tokens":990}

