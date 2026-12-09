# 設計審查紀錄

HW5 Part B。兩個 AI 審查者以同一份 [prompt](prompt.md) 審查 commit `6972bed` 的設計，完整輸出見 [transcript.md](transcript.md)。AI 只當審查者，每一項建議由團隊決定接受或拒絕。

> **草稿**：「決定」欄寫「建議」的是查證後的建議，尚待團隊逐條確認；沒有「建議」的是團隊已確認的決定（A-01、A-06、A-11、B-08、B-12）。全部確認後刪除本段。

編號沿用審查者的編號：審查者 A（`claude-opus-5-5`）的 B-xx 記為 A-xx，審查者 B（`gpt-6.2-sol`）的記為 B-xx。「查證」欄說明我們對照程式碼與文件後，審查者的描述是否屬實。

## 審查者 A（`claude-opus-5-5`）

A-13 是審查者列在最後、沒有編號的「圖與程式不一致」，我們接著編號。

| # | 建議 | 原則 | 查證 | 決定 | 理由 | 證據 |
| --- | --- | --- | --- | --- | --- | --- |
| A-01 | 讀取的後置條件不在型別上，`read_file` 以 `unwrap_or_default()` 把缺少的內容當成空檔；把讀寫結果分開定型 | LSP | 屬實；與 B-08 是同一個問題，兩個審查者各自找到 | 接受（縮小範圍，已實作） | 同 B-08。不把 `OpOutcome` 改成 enum：要改四個 adapter 與所有寫入路徑 | 同 B-08 |
| A-02 | `HeldDir::work_dir` 對沒有真實目錄的實作不成立：`MemFs` 在 Unix 上 panic，在 Windows 上回傳相對路徑；改成 `Option<WorkDir>` | LSP、DIP | 屬實：`MemFs` 在非 Windows 平台直接 `panic!`，Windows 上回傳 `PathBuf::from(expect.at.as_str())`，接上真的 git 會寫進目前的工作目錄 | 建議接受 | 保留 §6.3 讓 git 在持有的 handle 中執行的設計，只讓沒有真實目錄的實作明確回報 `None`。與 B-05 不同，這個改法不把安全相關的對應移出 core | `testkit/src/mem.rs:1381`、`testkit/src/mem.rs:1418`；`ports/mod.rs:212` |
| A-03 | 架構測試的唯讀檢查只禁止 `FsMutate` 與 `FsLockAcquire` 兩個名稱，唯讀 module 改收 `BoundFs` 也能通過 | ISP | 屬實 | 建議接受 | 成本最低的修正：擴充 `WRITE_CAPABILITIES`，並仿照現有的自我測試加一個測試。§3.2 的唯讀規則目前只防住兩個名稱 | `tests/architecture.rs:152-153` |
| A-04 | 以 `InstanceToken` 在執行期核對 adapter 是耦合；改成 `WriteLock` 持有 adapter，刪除 `InstanceToken` | 耦合 | 部分屬實：`FaultFs` 轉交內層的 token，測試確實允許把鎖綁到內層 adapter | 建議拒絕 | 會推翻 D8 與 DD-2：`WriteLock` 帶上 adapter 的生命週期，會擴散到所有服務的簽章。轉交 token 是讓 `FaultFs` 能包裝 platform adapter 的刻意設計（§10.1 Decorator）；全域計數器只產生唯一編號，不是 §10.3 所說以全域狀態隱藏依賴。審查者自評 medium | `ports/mod.rs:47-84`；`tests/review_capabilities.rs:150`；SDS §2.3 DD-2 |
| A-05 | `ApplyOutcome::rejected` 從 `Diagnostics` 中有沒有某個錯誤代碼推導失敗原因 | 耦合 | 屬實：以 `diags.contains(APPLY_STRICT_CONFLICT)` 判斷 | 建議接受 | 以診斷內容傳遞控制資訊是控制耦合；`StrictBlocked` 與 `PreflightFailed` 是 MNT-003 承諾的 JSON 輸出。套用流程尚未實作，現在改成型別化的 `ApplyRejected` 成本低 | `exec/outcome.rs:61` |
| A-06 | `ApprovedPlan::new` 接受任何計畫，應以 `CheckedTargets`、`CheckedPlan` 型別保證已通過預檢 | 資訊隱藏 | 部分屬實：建構函式接受任何 `ApplyPlan`，但它是 `pub(crate)`，§11.3 的測試限定只有 `apply` 呼叫 | 拒絕 | 照設計只有 `apply_with_layout` 會建立 `ApprovedPlan`（apply 先取得 layout 再轉交給它），為此多加兩個型別不划算。漏跑預檢的錯編譯器和架構測試都抓不到，改由 06 測試計畫的 CFG-06、A2、A4、INI-03 擋下，實作 apply 時一併完成。§10.2 中 `ApprovedPlan` 的保證要註明由這些測試驗證，不是靠型別 | `exec/mod.rs:26`；`tests/architecture.rs` 的 `RESTRICTED_CONSTRUCTORS`；06 測試計畫 CFG-06、A2、A4、INI-03 |
| A-07 | `BoundFs::raw_temp_name` 與 `remove_temp` 是 `pub`，名稱掃描只涵蓋 core，執行檔可以繞過 journal 刪除暫存檔 | 資訊隱藏 | 屬實：執行檔持有 `BoundFs`，而掃描只看 core 的 `src/` | 建議接受 | 改成 `pub(crate)`，讓編譯器在 crate 邊界把關，比名稱掃描可靠。testkit 的合約測試仍需呼叫，比照 `StagedTemp::for_tests` 以 `test-support` feature 提供 | `ports/lock.rs:134-148`；`testkit/src/conformance.rs:414` |
| A-08 | `PlanItem` 的欄位各自公開，可以組出不合法的狀態；改成和型別 `PlannedOp` | 資訊隱藏 | 屬實 | 建議拒絕 | `PlanItem` 也是預覽與 JSON 輸出（IF-004）的資料，扁平欄位對應輸出格式；合法組合只由 `Planner` 依 §5.11 的判定表產生。改成和型別要重寫 `Planner`、`Executor` 與 CLI 輸出，第一版成本過高。審查者自評 medium | `plan/mod.rs:164-253` |
| A-09 | `ApplyUseCase` 屬於實作者 `apply`，重新匯出讓 `init` 間接依賴 `exec` 與 `recovery`，§3.2 沒有列出 | DIP | 屬實 | 建議接受（只改文件與測試） | 依賴確實存在卻沒寫進 §3.2，應如實列出，並讓架構測試把 `pub use` 算成依賴。不搬移 `ApplyUseCase`：只有一個實作與一個使用者（YAGNI） | `apply/mod.rs:13`；§3.2 |
| A-10 | platform 的 git 計畫型別全部公開，`cwd` 是字串，環境變數是 `BTreeMap<String, String>` | 資訊隱藏 | 屬實 | 建議接受 | §4.16 要求 Unix 以 fd 切換工作目錄、環境變數來自同一份快照；以字串表示會引導出以路徑切換目錄的寫法。`GitClient` 尚未實作，現在改計畫的型別最便宜 | `platform/src/git.rs:24-28`、`platform/src/git.rs:126-130` |
| A-11 | 遺留批次的清理拆成 `recovery` 內的 `StaleBatches`，快照格式以 `pub(super)` 共用 | SRP | 屬實 | 拒絕 | 同意把回復和清理拆開，但清理用不到快照格式。例如 `init` 寫完暫存檔、還沒取代 `local.toml` 就中止，下一個取得寫入鎖的指令讀 journal、核對父目錄身分，就能刪掉登記的暫存檔，再刪掉整個批次目錄（§6.5）。為了清理以 `pub(super)` 共用快照格式並不必要，改採 B-12 | `recovery/mod.rs:82-97`；§6.5；§11.4 A3 |
| A-12 | 第 0 層的 `OpKind` 列舉了第 3 層的用例，新增子指令要改 `ports` | OCP | 屬實 | 建議拒絕 | `OpKind` 是 `SyncHook` 測試縫的同步點名稱，對應 04 §5 的情境表，本來就是封閉集合；第一版的子指令由 SRS 固定（YAGNI）。審查者自評 low | `ports/sync.rs:32-62` |
| A-13 | 類別圖與程式不一致：`Layout::new` 的參數、`FsIdentity`、`FsMutate::remove_temp`、`SourceLoader::load` 的 `budget_remaining` | conceptual integrity | 屬實 | 建議接受 | 圖以程式碼形式保存，就能和程式一起 review 與更新；修正 `02-component-overview.mmd` 與 SDS 圖 2 | `sds/02-component-overview.mmd:35`、`:65`、`:113`、`:118` |

## 審查者 B（`gpt-6.2-sol`）

| # | 建議 | 原則 | 查證 | 決定 | 理由 | 證據 |
| --- | --- | --- | --- | --- | --- | --- |
| B-01 | 寫入失敗但 `applied: Yes` 時，`Executor` 沒有回復所需的資料；新增 `MutationFailure` 型別區分各種失敗 | LSP | 屬實：§6.6 的回復表只處理記為 `Done` 的操作，沒有規定 `Err` 且 `applied: Yes` 時怎麼辦 | 建議接受（縮小範圍） | 缺口是真的，但不需要新型別：在 §6.6 補一條規則，這種項目不嘗試回復，直接列為未能回復並附路徑（FR-APL-004）。新增錯誤型別會改到四個 adapter 與 `FaultFs` | §6.6 回復表；`ports/error.rs:49` |
| B-02 | `Layout::new` 只以字串比較路徑元件，不區分大小寫的檔案系統上三個目錄可能互相包含 | 資訊隱藏 | 屬實：§5.2 最後一句要求「包含大小寫與別名」，`overlaps` 只比較字串 | 建議接受 | 文件與程式不一致；狀態目錄落進來源工作樹會把快照與備份推進 git。改為經 `FsObserve::location_key` 比較，`layout` 依賴同層的 `ports` 不違反 §3.2 的分層 | `layout.rs:216`；§5.2 |
| B-03 | `WriteLock::bind` 只核對 adapter，未核對狀態目錄 | 資訊隱藏 | 屬實：`TempJournal::open` 另外接收 `state_dir`，可以和鎖定的目錄不同 | 建議接受（改法不同） | 不新增 `bind_for`：`WriteLock` 已記錄 `state_dir`，讓 `BoundFs` 帶著它，`TempJournal::open` 刪掉 `state_dir` 參數改從 `BoundFs` 取得。少一個參數，也就無從傳錯（Demeter） | `ports/lock.rs:44`；`journal/mod.rs:18` |
| B-04 | `ApplyUseCase::apply_with_layout` 只收 `Layout`，首次套用拿不到剛合併的本機設定 | 耦合 | 屬實：§4.15 第 3 步的 `Profile::enabled(host, local)` 與 `ValueResolver` 都需要 `LocalSettings`，`EffectiveConfig` 不含它；只傳 `Layout` 就得重讀 `local.toml`，正是 D9 要避免的 | 建議接受 | 這是本輪最重要的發現：FR-INI-006 的 tags 與值會在第一次套用時遺失。改成同時傳入 `LocalSettings` 與 `Layout`（`load_layout` 本來就一起回傳），並更新 §4.15、§4.16 與類別圖。實作排在 C8 初始化 | `apply/mod.rs:20`；`config/mod.rs:397`；§4.15 第 3 步 |
| B-05 | `HeldDir::work_dir` 要求 adapter 提供原生的 fd 或路徑，port 的形狀由 git 子程序決定 | DIP | 屬實，但是刻意的設計 | 建議拒絕 | 讓 git 在持有的目錄 handle 中執行，是 §6.3 防 TOCTOU 的核心，屬於 SDS §2.3 列出的人類決策（三平台威脅模型）。改成不透明識別，會把安全相關的對應移到 core 的檢查之外。第一版只有系統 git 一種實作（YAGNI），假 adapter 也能提供暫存目錄的 fd | `ports/mod.rs:208`；§6.3 |
| B-06 | `FsMutate::hold_dir` 的回傳值沒有借用 `BindProof`，可在鎖定釋放後繼續持有 | 資訊隱藏 | 不屬實：`BindProof` 的欄位私有，`BoundFs` 也不提供它，core 以外拿不到證明，只能經由 `BoundFs::hold_dir` 呼叫，而它的回傳值綁在 `WriteLock` 的借用 `'a` 上 | 建議拒絕 | 描述的誤用無法從呼叫端發生；簽章不一致只在 adapter 內部可見 | `ports/lock.rs:33`、`ports/lock.rs:120` |
| B-07 | `StagedTemp` 在 `TempJournal::finish` 之後仍可使用 | 資訊隱藏 | 屬實，但只有 core 內部的錯誤才會發生 | 建議拒絕 | `StagedTemp` 只能由 `journal` 建立（§11.3 的測試檢查呼叫位置），誤用需要 core 自己的流程寫錯，由流程測試涵蓋。加上生命週期會擴散到 `FsOp` 與 `StateStore::commit` 已凍結的介面，成本大於效益（KISS） | `ports/temp.rs:16`；`tests/architecture.rs` |
| B-08 | `read_file` 以 `unwrap_or_default()` 把缺少的內容當成空檔 | LSP | 屬實 | 接受（縮小範圍，已實作） | 不新增 `PreparedRead` 型別（要改四個 adapter），改為 `content` 為 `None` 時回傳 `FsErrorKind::Io`。空檔是 `Some(vec![])`，`None` 只代表 adapter 違反後置條件。把 `read_file` 改回 `unwrap_or_default()` 時，測試會失敗（回傳 `Ok(([], ...))`），確認測試抓得到這個錯 | #33 的 review；commit `215909e`、`1235ae4`；測試 `ports::tests::read_file_rejects_a_confirmed_read_without_content` |
| B-09 | `Observation` 可以表示沒有版本的一般檔案 | LSP | 屬實：欄位公開，`EntryState::Present { kind: Regular, version: None }` 可以建立 | 建議拒絕 | 改成型別保證要重寫觀測型別與所有 adapter。這條後置條件已由 adapter 共用的合約測試檢查（`confirm_checks_content_and_mode`），每個 adapter 都要通過 | `ports/observe.rs:119`；`testkit/src/conformance.rs:548` |
| B-10 | `LoadedState` 的紀錄與觀測可以分別替換，組出錯誤的提交基準 | 資訊隱藏 | 屬實：兩個欄位都是 `pub` | 建議接受 | 改為私有欄位加唯讀存取，只由 `StateStore::load` 與 `commit` 產生；與 D11 移除 `ApplyPlan::state()` 的方向一致，成本低 | `state/mod.rs:88` |
| B-11 | `SnapshotId::new` 公開，可以把其他批次的快照編號交給 `record` | 資訊隱藏 | 部分屬實：建構函式確實公開；但一次執行只有一個批次，跨批次混用在實際流程中不會發生 | 建議接受（縮小範圍） | 只把 `SnapshotId::new` 改成 `pub(crate)`，讓 core 以外無法偽造。不採用綁定批次的 `SnapshotRef`（YAGNI） | `recovery/mod.rs:29` |
| B-12 | 遺留批次的清理應從 `RecoveryManager` 移到 `journal` | SRP | 屬實。A3 的理由不成立：清理不必讀快照，刪除整個批次目錄時快照就跟著刪掉（§6.5） | 接受 | 依 §4.13 和 §6.5，清完已登記的暫存檔後，直接移除整個批次目錄。快照跟著目錄刪除，格式可以留在 `recovery` 內部。清理交給 journal，套用、管理和初始化無論正常結束或中途停止，都能共用同一套核對與刪除規則。A3 改為已修正，`clean_stale`、`report_stale` 移到 `journal` | §4.13；§6.5；§11.4 A3 |
| B-13 | 預覽也要注入 `FsMutate`，應另設只收 `FsObserve` 的 `PreviewService` | ISP | 屬實，但已有決策 DD-1 | 建議拒絕 | 預覽不收 `WriteLock`，就拿不到 `BindProof`，編譯期已無法寫入（`lib.rs` 的 `compile_fail` 測試）。正式的 adapter 同時實作四個 trait，沒有額外負擔；拆成兩個 facade 反而讓呼叫端要知道兩個入口（deep modules，Ch.5 p.137） | SDS §2.3 DD-1；`apply/mod.rs:53` |
| B-14 | 內建範本的登記分散在 enum、`ALL` 與兩個 `match`，漏改 `ALL` 仍能編譯 | OCP | 屬實：`ALL` 是固定長度陣列，新增 variant 時編譯器不會提醒 | 建議接受（只採用測試） | 保留 enum，窮舉的 `match` 本身就是編譯器的檢查；只加入審查者提出的測試（列舉 `builtin/*.j2`，每個都要能以名稱查到），漏改 `ALL` 就會失敗 | `config/builtin.rs:16` |

## 統計

| | 審查者 A | 審查者 B | 合計 |
| --- | --- | --- | --- |
| 建議數 | 13 | 14 | 27 |
| 接受 | 8 | 9 | 17 |
| 拒絕 | 5 | 5 | 10 |
| 查證不屬實 | 0 | 1（B-06） | 1 |
| 部分屬實 | 2（A-04、A-06） | 1（B-11） | 3 |
| 審查者自評的信心 | high 4、medium 6、low 2 | 14 項全部 high | |

依原則分類：資訊隱藏 10、LSP 5、耦合 3、DIP 2、SRP 2、ISP 2、OCP 2、conceptual integrity 1。

兩個審查者重疊的地方：

- A-01 與 B-08 是同一個問題，兩者各自找到，也是我們實作的那一項。
- A-02 與 B-05 針對同一個元素（`HeldDir::work_dir`），改法不同：A-02 保留持有 handle 的安全設計，建議接受；B-05 會把對應移出 core，建議拒絕。
- A-11 與 B-12 都不同意 A3。A3 擔心拆開後快照格式會公開，但清理只要刪除整個批次目錄，用不到快照格式（§6.5），因此接受 B-12，把清理移到 `journal`。A-11 為了清理共用快照格式，並不必要，因此拒絕。

## 已實作的修改

B-08（A-01）：`FsObserve::read_file` 在 `confirm` 沒有附上內容時回傳 `FsErrorKind::Io`，不再當成空檔。

- #33（分支 `fix/read-file-requires-content`），commit `215909e`（程式與測試）、`1235ae4`（§4.10 文件）。rebase 後 hash 會改變，合併時更新本欄
- 先寫測試並確認失敗，再修改程式：`cargo test -p rosamta-core --lib read_file_rejects` 由失敗轉為通過
- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 全部通過。三平台 CI（Ubuntu、macOS、Windows 的 `check` 與四個 Release build）也全部通過：[run 48003275533](https://github.com/accidental-two-timer-sam-woof/rosamta-waterfall/actions/runs/48003275533)
