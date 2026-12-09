# 詳細設計 UML

本文件放[詳細設計](detailed-design.md)的圖，文字說明以 detailed-design.md 為準。圖以 Mermaid 11 撰寫；Mermaid 沒有套件圖，以 flowchart 表示，箭頭由依賴的一方指向被依賴的一方。

## 1. 套件圖 P1：crate

對應 §3.1。`rosamta-platform` 到 `rosamta-core` 的箭頭同時表示實作 core 定義的 trait。`rosamta-testkit` 只供測試使用，哪些測試使用它見 §8。

```mermaid
flowchart TB
    bin["rosamta<br/>執行檔：命令列介面"]
    platform["rosamta-platform<br/>unix、windows、host、git"]
    core["rosamta-core<br/>服務與資料型別<br/>trait：FsObserve、FsLockProbe、<br/>FsLockAcquire、FsMutate、GitClient"]
    testkit["rosamta-testkit<br/>FaultFs、RecordingFs（只作 dev-dependency）"]
    rustix(["rustix"])
    winsys(["windows-sys"])
    libs(["toml_edit、minijinja、serde、serde_json、sha2、crc32fast"])
    binlibs(["clap、similar、serde、serde_json"])

    bin --> platform
    bin --> core
    bin --> binlibs
    platform -- "實作檔案系統 trait、GitClient" --> core
    platform -- "cfg(unix)" --> rustix
    platform -- "cfg(windows)" --> winsys
    core --> libs
    testkit --> core
    testkit --> platform
```

## 2. 套件圖 P2：core 的 module 分層

對應 §3.2。每個方框是一層，箭頭表示上層可以依賴下層。同層之間允許的依賴以虛線畫出，其餘同層依賴都不允許；每個 module 可依賴的完整清單見 §3.2 的表格。

```mermaid
flowchart TB
    subgraph L3["第 3 層：子指令"]
        apply["apply"]
        manage["manage"]
        query["query"]
        init["init"]
    end
    subgraph L2["第 2 層：流程"]
        plan["plan"]
        preflight["preflight"]
        journal["journal<br/>TempJournal"]
        recovery["recovery"]
        exec["exec"]
    end
    subgraph L1["第 1 層：資料"]
        config["config"]
        docedit["docedit"]
        resolve["resolve"]
        template["template"]
        state["state"]
    end
    subgraph L0["第 0 層：基礎"]
        diag["diag"]
        name["name"]
        host["host"]
        path["path"]
        ports["ports<br/>檔案系統 trait、GitClient、RepoUrl、<br/>WriteLock、BoundFs、SyncHook"]
        layout["layout"]
    end

    L3 --> L2
    L2 --> L1
    L1 --> L0

    init -. "ApplyUseCase" .-> apply
    preflight -.-> plan
    exec -.-> plan
    exec -.-> recovery
    recovery -.-> journal
    resolve -.-> config
    template -.-> config
    diag -.-> name
    diag -.-> path
    path -.-> host
    ports -.-> path
    layout -.-> path
```

層與層的箭頭表示可以依賴任何較低的層，例如第 3 層的 `manage` 直接使用第 1 層的 `docedit`。唯讀的 `config`、`template`、`plan`、`preflight`、`query` 雖然可以依賴 `ports`，但不得引用 `FsMutate` 與 `FsLockAcquire`（§3.2、§11.3）。`name`、`host`、`path` 以外的 module 都使用 `diag`，這類依賴不逐一畫出；這三個 module 不使用 `diag`，因為 `diag` 的來源位置要用到名稱與路徑，反過來會形成循環。

## 3. 詳細類別圖 D1：設定資料型別

對應 §4.2，細化 03 的 C1、C2。圖中省略 `Located` 的包裝與 `SourceLocation` 欄位；enum 以 `<<enumeration>>` 標示，成員是它的變體。`FieldType::check` 是欄位值從 `RawValue` 轉成 `FieldValue` 的唯一途徑。

```mermaid
classDiagram
    direction TB
    class EffectiveConfig {
        +manifest Manifest
        +modules ModuleSet
        +profile Profile
        +assignments Vec~Assignment~
        +manifest_file Option~LoadedFile~
        +is_complete() bool
        +is_declared(name) bool
    }
    class Manifest {
        +get(name) Option~OutputDefinition~
        +outputs() Iterator
        +removed_builtins() Iterator
    }
    class OutputDefinition {
        +name OutputName
        +kind OutputKind
        +source SourceSpec
        +targets PlatformTargets
        +ownership Ownership
        +permissions Option~Permissions~
        +takeover bool
    }
    class SourceSpec {
        <<enumeration>>
        Template(TemplateRef)
        Verbatim(SourceRelPath)
    }
    class TemplateRef {
        <<enumeration>>
        Builtin(BuiltinTemplate)
        User(SourceRelPath)
    }
    class PlatformTargets {
        +get(platform) Option~RawPath~
    }
    class ModuleSet {
        +get(name) Option~ModuleDecl~
        +field(ref) Option~FieldDecl~
    }
    class ModuleDecl {
        +name ModuleName
        +builtin bool
        +version Option~u32~
    }
    class FieldDecl {
        +name FieldName
        +ty FieldType
        +required bool
        +description Option~String~
        +default Option~FieldValue~
    }
    class FieldType {
        <<enumeration>>
        String
        Integer
        Decimal
        Boolean
        Color
        Enum
        List
        Map
        +check(raw) Result~FieldValue, Violation~
    }
    class Assignment {
        +field FieldRef
        +value RawValue
    }
    class Profile
    class ProfileRule {
        +id Option~String~
        +os Option~Platform~
        +hostname Option~String~
        +tags BTreeSet~Tag~
        +enable Vec~OutputName~
        +matches(host, local) bool
    }
    class LocalSettings {
        +source Option~RawPath~
        +tags BTreeSet~Tag~
        +file Option~LoadedFile~
    }
    class HostContext {
        +platform Platform
        +hostname String
        +home PathBuf
        +env(name) Option~OsStr~
    }
    class RawValue
    class FieldValue

    EffectiveConfig *-- Manifest
    EffectiveConfig *-- ModuleSet
    EffectiveConfig *-- Profile
    EffectiveConfig *-- "0..*" Assignment : 層級 2
    Manifest *-- "0..*" OutputDefinition
    OutputDefinition *-- SourceSpec
    OutputDefinition *-- PlatformTargets
    SourceSpec --> TemplateRef
    ModuleSet *-- "0..*" ModuleDecl
    ModuleDecl *-- "0..*" FieldDecl
    FieldDecl *-- FieldType
    FieldType ..> FieldValue : 產生
    Assignment *-- RawValue
    FieldType ..> RawValue : 檢查
    Profile *-- "0..*" ProfileRule
    ProfileRule *-- "0..*" Assignment : 層級 3
    LocalSettings *-- "0..*" Assignment : 層級 4
    ProfileRule ..> HostContext : 比對
    ProfileRule ..> LocalSettings : 取得標籤
```

## 4. 詳細類別圖 D2：值的解析、範本與預檢

對應 §4.4–§4.6。`TemplateValues` 只由 `PreflightChecker.check_inputs` 建立，`CompiledTemplate.render` 只接受它，未通過檢查的值因此無法進入範本。`TargetSet`、`ApplyPlan`、`StateLoadResult` 與 `FsObserve` 在 §4.10–§4.12 定義（D5、D6），這裡只畫出依賴。`SourceLoader` 只持有唯讀的 `FsObserve`。`PreflightChecker.check_plan` 在寫入前擋下上層有非目錄項目的建立項目（`target.ancestor-not-dir`）。`TemplateEngine` 依 `RenderLimits` 限制渲染的指令數、遞迴深度與輸出大小。`SourceLoader.load` 的 `budget_remaining` 是整批記憶體預算剩下的額度（`Option<u64>`），原樣複製的來源超過時回報 `plan.budget-exceeded`；`template` 在第 1 層，因此只接收數值，不依賴 `plan` 的 `PlanBudget`。`Resolved` 的欄位私有，只由 `ValueResolver` 建立；Profile 層的來源以 `RuleId` 表示，有 `id` 的條件在編輯後仍可辨認。

```mermaid
classDiagram
    direction TB
    class ValueResolver {
        +resolve(config, host, local, diags)$ ResolvedValues
    }
    class ResolvedValues {
        +get(field) Option~Resolved~
        +is_conflicted(field) bool
    }
    class Resolved {
        -value Located~RawValue~
        -source ValueSource
        -overridden Vec~ValueSource~
        +value() Located~RawValue~
        +source() ValueSource
        +overridden() ValueSource[]
    }
    class ValueSource {
        +layer Layer
        +at SourceLocation
        +rule Option~RuleId~
    }
    class RuleId {
        +id Option~String~
        +declared_at SourceLocation
    }
    class Layer {
        <<enumeration>>
        BuiltinDefault
        UserModule
        Profile
        Local
    }
    class TemplateEngine {
        +new(limits) TemplateEngine
        +compile(text, diags) Checked~CompiledTemplate~
        +global_names()$ str[]
    }
    class RenderLimits {
        +fuel u64
        +recursion_limit usize
        +max_output_bytes u64
    }
    class SourceLoader {
        +load(output, budget_remaining, diags) Checked~LoadedSource~
        +references(output, diags) Checked~References~
    }
    class LoadedSource {
        <<enumeration>>
        Template(CompiledTemplate)
        Verbatim(bytes, observation)
    }
    class CompiledTemplate {
        +meta() TemplateMeta
        +references() References
        +unknown_references(modules) Vec~UnknownReference~
        +render(values, diags) Checked~bytes~
    }
    class TemplateMeta {
        +program Option~String~
        +format_version Option~String~
        +requires Map~ModuleName, u32[]~
    }
    class References {
        +fields BTreeSet~FieldRef~
        +whole_modules BTreeSet~ModuleName~
        +mentions_module(m) bool
        +mentions_field(f) bool
    }
    class TemplateValues
    class AnalysisContext {
        +host HostContext
        +layout Layout
        +local LocalSettings
        +config EffectiveConfig
        +values ResolvedValues
        +enabled EnabledOutputs
        +sources Map~OutputName, LoadedSource~
        +state StateLoadResult
    }
    class PreflightChecker {
        +check_inputs(ctx, diags)$ Checked~TemplateValues~
        +check_targets(ctx, targets, diags)$ Checked
        +check_plan(ctx, plan, diags)$ Checked
    }
    class TargetSet
    class ApplyPlan
    class FsObserve {
        <<interface>>
    }

    ValueResolver ..> ResolvedValues : 產生
    ResolvedValues *-- "0..*" Resolved
    Resolved *-- ValueSource
    ValueSource --> Layer
    ValueSource *-- "0..1" RuleId
    SourceLoader --> TemplateEngine
    TemplateEngine *-- RenderLimits
    SourceLoader ..> FsObserve : 讀取來源
    SourceLoader ..> LoadedSource : 產生
    LoadedSource --> CompiledTemplate
    CompiledTemplate *-- TemplateMeta
    CompiledTemplate *-- References
    CompiledTemplate ..> TemplateValues : 渲染時讀取
    PreflightChecker ..> AnalysisContext
    PreflightChecker ..> TargetSet
    PreflightChecker ..> ApplyPlan
    PreflightChecker ..> TemplateValues : 建立
    AnalysisContext --> ResolvedValues
    AnalysisContext --> LoadedSource
```

## 5. 詳細類別圖 D3：設定載入與管理

對應 §4.3、§4.7、§4.8。`WriteLock` 只能由 core 的 `WriteLock::acquire` 建立，`ManifestService` 的每個方法都要求它，再以 `bind` 取得 `BoundFs` 寫入。`ConfigLoader` 只持有唯讀的 `FsObserve`。`Layout` 的欄位私有，只能經由建構函式建立，三個目錄因此一定通過 `layout.overlap` 的檢查。`ManifestService` 的暫存檔都由 `TempJournal` 發行（§4.13）。`StateStore`、`WriteLock`、`BoundFs`、`SyncHook` 與檔案系統的 trait 在 §4.10、§4.11 定義（D5）。

```mermaid
classDiagram
    direction LR
    class Layout {
        -source HomePath
        -config HomePath
        -state HomePath
        +config_dir(host, diags)$ Checked~HomePath~
        +new(host, source, diags)$ Checked~Layout~
        +with_source(host, source, diags)$ Checked~Layout~
        +source() HomePath
        +config() HomePath
        +state() HomePath
        +reserved() Vec~Reserved~
    }
    class ConfigLoader {
        +new(fs, host) ConfigLoader
        +load_local(config_dir, diags) Checked~LocalSettings~
        +load_layout(diags) Checked~LocalSettings, Layout~
        +load(layout, diags) EffectiveConfig
    }
    class TomlEditor {
        +parse(text, origin, diags)$ Checked~TomlEditor~
        +get(path) Option~EditValue~
        +set(path, value)
        +remove(path) bool
        +remove_table(path) bool
        +to_text() String
    }
    class ManifestService {
        +add(lock, req, diags) Checked~OperationResult~
        +update(lock, name, patch, diags) Checked~OperationResult~
        +forget(lock, name, diags) Checked~OperationResult~
    }
    class AddRequest {
        +target PathBuf
        +name Option~OutputName~
    }
    class OutputPropertyPatch {
        +source PatchValue~SourceSpec~
        +target Vec~PlatformPatch~
        +ownership PatchValue~Ownership~
        +permissions PatchValue~Permissions~
        +takeover PatchValue~bool~
    }
    class PatchValue~T~ {
        <<enumeration>>
        Keep
        Set: T
        Reset
    }
    class OperationResult {
        +output OutputName
        +changes Vec~FileChange~
        +unchanged bool
    }
    class EffectiveConfig
    class FsObserve {
        <<interface>>
    }
    class FsMutate {
        <<interface>>
    }
    class SyncHook {
        <<interface>>
    }
    class StateStore
    class WriteLock
    class BoundFs
    class TempJournal

    ConfigLoader ..> Layout
    ConfigLoader ..> FsObserve : 讀取
    ConfigLoader ..> EffectiveConfig : 產生
    ManifestService ..> AddRequest
    ManifestService ..> OutputPropertyPatch
    OutputPropertyPatch *-- PatchValue
    ManifestService ..> OperationResult : 產生
    ManifestService ..> ConfigLoader : 載入 manifest
    ManifestService ..> TomlEditor : 修改文字
    ManifestService ..> WriteLock : 要求
    ManifestService ..> StateStore : 停止管理
    ManifestService ..> FsMutate : 持有
    ManifestService ..> BoundFs : 建立、取代
    ManifestService ..> TempJournal : 取得暫存檔
    WriteLock ..> BoundFs : bind
    FsMutate --|> FsObserve
    ManifestService ..> SyncHook
```

## 6. 詳細類別圖 D4：查詢

對應 §4.9。`QueryService` 只持有唯讀的 `FsObserve`，編譯期就呼叫不到寫入與鎖定的方法，也不需要 `WriteLock`。

```mermaid
classDiagram
    direction TB
    class QueryService {
        +list_outputs(diags) Vec~OutputListing~
        +find_outputs(query, diags) Checked~FindResult~
        +describe_output(key, diags) Checked~OutputDescription[]~
        +describe_value(field, diags) Checked~ResolvedValueDescription~
    }
    class RefQuery {
        <<enumeration>>
        Module: ModuleName
        Field: FieldRef
    }
    class OutputKey {
        <<enumeration>>
        Name: OutputName
        Path: PathBuf
    }
    class FindResult {
        +outputs Vec~OutputSummary~
        +undetermined Vec~OutputSummary~
    }
    class OutputSummary {
        +name OutputName
        +target TargetDisplay
        +enabled bool
    }
    class OutputListing {
        +kind ListingKind
        +source Option~SourceSpec~
        +enabled_by Vec~SourceLocation~
    }
    class OutputDescription {
        +source SourceSpec
        +references References
    }
    class ResolvedValueDescription {
        +field FieldRef
        +declared_at SourceLocation
        +value Option~RawValue~
        +source Option~ValueSource~
        +overridden Vec~ValueSource~
    }
    class EffectiveConfig
    class ResolvedValues
    class SourceLoader
    class FsObserve {
        <<interface>>
    }

    QueryService --> EffectiveConfig
    QueryService --> ResolvedValues
    QueryService --> SourceLoader : 取得引用
    QueryService ..> FsObserve : 只讀
    QueryService ..> RefQuery
    QueryService ..> OutputKey
    QueryService ..> FindResult
    QueryService ..> OutputListing
    QueryService ..> OutputDescription
    QueryService ..> ResolvedValueDescription
    FindResult *-- "0..*" OutputSummary
    OutputListing *-- OutputSummary
    OutputDescription *-- OutputSummary
```

## 7. 詳細類別圖 D5：檔案系統與狀態

對應 §4.10、§4.11。檔案系統依使用者分成四個 trait。`StagedTemp` 只由 `TempJournal::stage` 建立（D6），名稱已登記在 journal。`FsMutate` 的每個寫入方法都要求 `BindProof`，它只能由 `WriteLock::bind` 建立；清理暫存檔的 `remove_temp` 不接收 `StagedTemp`，核對父目錄身分、名稱格式與一般檔案後直接刪除，`parent` 為 `None` 時表示 home 根目錄本身；`WriteLock` 只由 core 的 `acquire` 建立，`acquire` 呼叫 `FsLockAcquire::lock_exclusive` 準備狀態目錄並取得鎖定，被共享鎖定擋住時最多重試 500 ms。`FsLockProbe` 探測到 `Free` 時帶回 `SharedGuard`，持有到掃描 `txn/` 結束（§6.7）。`bind` 核對實作的 `InstanceToken` 與取得鎖定時的相同。綁定的操作分成 `prepare`、`execute`、`confirm` 三次呼叫，同步點落在呼叫之間（E1）。`Prepared<'a>` 回傳的 `Executed` 帶有同一個生命週期。寫入操作的 `confirm` 遇到 `PathMoved` 時，可能需要復原寫入；`FsMutate::prepare` 與 `BoundFs::prepare` 的 `'a` 包含對 `BindProof` 的借用，所以寫入操作的 `Executed` 仍借用 `WriteLock`，釋放獨占鎖定後無法再呼叫 `confirm`。`prepare_read` 只借用實作，不涉及鎖定。

```mermaid
classDiagram
    direction TB
    class FsObserve {
        <<interface>>
        +inspect(at, content) Result~FileInspection~
        +list_dir(at) Result~DirEntry[]~
        +location_key(at) Result~LocationKey~
        +case_sensitive(dir) Result~bool~
        +home_id() Result~FileId~
        +list_tree(at) Result~TreeListing~
        +prepare_read(at, max_bytes) Result~Prepared~'a~~
        +read_file(at, max_bytes) Result~bytes, Observation~
    }
    class FsLockProbe {
        <<interface>>
        +probe(state_dir) Result~LockProbe~
    }
    class LockProbe {
        <<enumeration>>
        Absent
        Free(SharedGuard)
        HeldByWriter
    }
    class SharedGuard {
        <<interface>>
    }
    class FsIdentity {
        <<interface>>
        +instance() InstanceToken
    }
    class FsLockAcquire {
        <<interface>>
        +lock_exclusive(state_dir) Result~LockGuard~
    }
    class FsMutate {
        <<interface>>
        +ensure_private_dir(proof, at) Result
        +hold_dir(proof, expect) Result~HeldDir~
        +append_line(proof, file, line) Result
        +prepare(proof, op) Result~Prepared~'a~~
        +raw_temp_name(proof, at) HomePath
        +remove_temp(proof, parent Option~HomePath~, dir_id, name) Result
    }
    class InstanceToken {
        -id NonZeroU64
        +new()$ InstanceToken
    }
    class BindProof {
        -_bound PhantomData
    }
    class StagedTemp {
        +at() HomePath
    }
    class WriteLock {
        -instance_id NonZeroU64
        -_guard LockGuard
        +acquire(fs, state_dir, diags)$ Checked~WriteLock~
        +bind(fs) Result~BoundFs~
    }
    class BoundFs {
        -fs FsMutate
        -proof BindProof
        +observe() FsObserve
        +prepare(op) Result~Prepared~'b~~
        +hold_dir(expect) Result~HeldDir~
        +append_line(file, line) Result
        +raw_temp_name(at) HomePath
        +remove_temp(parent Option~HomePath~, dir_id, name) Result
    }
    class Prepared~'a~ {
        <<interface>>
        +execute() Result~Executed + 'a~
    }
    class Executed {
        <<interface>>
        +confirm() Result~OpOutcome~
    }
    class FsOp {
        <<enumeration>>
        CreateFile
        ReplaceFile
        DeleteFile
        SetMode
        CreateDir
        RemoveDir
        Capture
        Backup
        RestoreLink
        MoveDir
        RemoveTree
    }
    class OpOutcome {
        +result Observation
        +written Option~Version~
        +captured Option~CaptureInfo~
        +kept Vec~String~
    }
    class HeldDir {
        <<interface>>
        +at() HomePath
        +work_dir() WorkDir
        +recheck() Result
    }
    class TreeListing {
        +root Observation
        +entries Map~String, TreeEntry~
        +differences(other) Vec~String~
    }
    class Observation {
        +at HomePath
        +parents Vec~FileId~
        +entry EntryState
    }
    class EntryState {
        <<enumeration>>
        Missing
        Present
    }
    class FileId {
        +persistent() PersistentId
        +same_device(other) bool
    }
    class Version {
        +sha256 Sha256
        +mode Option~u32~
    }
    class LocationKey {
        +relation(other) Relation
    }
    class FsError {
        +kind FsErrorKind
        +at HomePath
        +applied Applied
    }
    class SyncHook {
        <<interface>>
        +reach(point, op, at)
    }
    class StateStore {
        +load() StateLoadResult
        +commit(bound, base, new, temp StagedTemp) Result~LoadedState~
    }
    class StateLoadResult {
        <<enumeration>>
        Loaded
        Corrupt
        Newer
        Unreadable
    }
    class LoadedState {
        +file StateFile
        +observation Observation
    }
    class StateFile {
        +records() Iterator
        +put(record)
        +remove(target) bool
        +to_bytes() bytes
    }
    class ManagedOutputRecord {
        +output OutputName
        +target HomePath
        +parent PersistentId
        +observed ComparisonMetadata
        +desired ComparisonMetadata
        +forget_pending bool
    }
    class ComparisonMetadata {
        +sha256 Sha256
        +mode Option~Permissions~
    }

    FsMutate --|> FsObserve
    FsMutate --|> FsIdentity
    FsLockAcquire --|> FsIdentity
    FsIdentity ..> InstanceToken
    FsLockProbe ..> LockProbe : 產生
    LockProbe --> SharedGuard : 掃描期間持有
    FsMutate ..> FsOp : 接收
    FsMutate ..> BindProof : 每個方法要求
    FsMutate ..> HeldDir : 產生
    FsObserve ..> Prepared : 產生
    FsObserve ..> Observation : 產生
    FsObserve ..> LocationKey : 產生
    FsObserve ..> TreeListing : 產生
    FsObserve ..> FsError : 失敗時
    Prepared ..> Executed : 產生
    Executed ..> OpOutcome : 產生
    FsOp ..> TreeListing : RemoveTree 依清單刪除
    FsOp ..> StagedTemp : 建立、取代、刪除的暫存檔
    WriteLock ..> FsLockAcquire : acquire
    WriteLock ..> BoundFs : bind 建立
    BoundFs *-- BindProof
    BoundFs --> FsMutate
    OpOutcome *-- Observation
    Observation *-- EntryState
    Observation *-- "0..*" FileId
    EntryState --> Version
    StateStore ..> FsObserve : 載入
    StateStore ..> BoundFs : 提交
    StateStore ..> SyncHook
    StateStore ..> StateLoadResult : 產生
    StateLoadResult --> LoadedState
    LoadedState *-- StateFile
    LoadedState *-- Observation
    StateFile *-- "0..*" ManagedOutputRecord
    ManagedOutputRecord *-- "2" ComparisonMetadata
```

## 8. 詳細類別圖 D6：規劃、執行與回復

對應 §4.12–§4.15，細化 03 的 C3 與 C4 的套用部分。`DesiredContent` 只由 `Planner` 建立，`ApprovedPlan` 只由 `ApplyService` 在預檢與模式檢查通過後建立；`Executor` 只接收 `ApprovedPlan`，只寫入 `DesiredContent` 的位元組。`Planner` 只持有 `FsObserve`；`Executor` 以 `WriteLock::bind` 取得 `BoundFs`，交給 `RecoveryManager` 與 `StateStore`。`RecoveryManager::temp_name` 委派給它持有的 `TempJournal`，`StagedTemp` 只由 `TempJournal` 發行。`TempJournal::finish` 與 `RecoveryManager::clean_stale` 以 `BoundFs::remove_temp` 刪除暫存檔，不經由 `StagedTemp`，也不建立新的 journal，清理不會形成循環。`ApplyPlan` 不公開規劃時的 `LoadedState`，`Executor` 經由 `ApprovedPlan::state_base`（`pub(crate)`，圖中以 `~` 表示）取得。`ApplyOutcome` 的七個值與 exit code 的對應都在 core（§9.7）。`ApplyService` 載入原樣複製的來源時就以 `SourceLoader::load` 計入 `PlanBudget`，`Planner::plan` 從 `used_bytes` 接著逐項累計，超過時停止渲染與讀取。回復本批建立的目錄時，其中有其他程式放入的項目就保留，記為 `RecoveryFailureKind::DirNotEmpty`。

```mermaid
classDiagram
    direction TB
    class ApplyUseCase {
        <<interface>>
        +apply_with_layout(lock, layout, req, diags) Checked~ApplyReport~
    }
    class ApplyService {
        +preview(req, diags) Checked~ApplyPlan~
        +apply(lock, req, diags) Checked~ApplyReport~
        +apply_with_layout(lock, layout, req, diags) Checked~ApplyReport~
    }
    class ApplyRequest {
        +choices Choices
        +diff bool
        +started_at SystemTime
    }
    class Planner {
        +targets(config, enabled) TargetSet
        +plan(input, budget, diags) Checked~ApplyPlan~
    }
    class PlanBudget {
        +max_total_bytes u64
        +used_bytes u64
    }
    class TargetSet {
        +entries Vec~TargetEntry~
        +reserved Vec
    }
    class ApplyPlan {
        +items() PlanItem[]
        +drift_conflicts() Iterator
        +strict_blocked() bool
        +total_desired_bytes() u64
    }
    class ApprovedPlan {
        ~state_base() LoadedState
    }
    class PlanItem {
        +output OutputName
        +target HomePath
        +origin ItemOrigin
        +action Action
        +disposition Disposition
        +drift bool
        +observation Observation
        +desired Option~DesiredContent~
        +record_before Option~ManagedOutputRecord~
        +record RecordChange
    }
    class Action {
        <<enumeration>>
        Create
        Update
        Delete
        Unchanged
    }
    class Disposition {
        <<enumeration>>
        Proceed
        Takeover
        Resolve(Choice)
        Retain(RetainReason)
    }
    class RecordChange {
        <<enumeration>>
        Keep
        Rename
        Remove
        Put
    }
    class DesiredContent {
        +bytes() bytes
        +metadata() ComparisonMetadata
    }
    class PreflightChecker
    class Executor {
        +execute(lock, plan, started_at, diags) ApplyReport
    }
    class RecoveryManager {
        +begin(bound, layout, sync, started_at, state)$ Result~Self, FsError~
        +temp_name(at) Result~StagedTemp~
        +capture(expect, content) Result~SnapshotId~
        +record(done)
        +rollback(diags) RecoveryReport
        +finish(diags)
        +clean_stale(bound, host, diags)$
        +report_stale(fs, probe, host, diags)$
    }
    class ApplyReport {
        +batch Option~BatchId~
        +items Vec~ItemResult~
        +failure Option~ExecError~
        +recovery Option~RecoveryReport~
        +outcome() ApplyOutcome
    }
    class ApplyOutcome {
        <<enumeration>>
        Completed
        Partial
        AllRetained
        PreflightFailed
        StrictBlocked
        RolledBack
        RollbackFailed
        +exit_code() u8
        +rejected(diags)$ ApplyOutcome
    }
    class ItemResult {
        +target HomePath
        +action Action
        +status ItemStatus
        +backup Option~HomePath~
    }
    class RecoveryReport {
        +failures Vec~RecoveryFailure~
        +state StateRecovery
    }
    class RecoveryFailure {
        +at HomePath
        +reason RecoveryFailureKind
        +backup Option~HomePath~
    }
    class RecoveryFailureKind {
        <<enumeration>>
        Changed
        SnapshotMismatch
        Occupied
        DirNotEmpty
        Fs(FsError)
    }
    class TempJournal {
        +open(bound, state_dir, op_id)$ Result~TempJournal~
        +stage(target) Result~StagedTemp~
        +finish(diags)
    }
    class StagedTemp
    class StateStore
    class FsObserve {
        <<interface>>
    }
    class FsMutate {
        <<interface>>
    }
    class FsLockProbe {
        <<interface>>
    }
    class BoundFs

    ApplyService ..|> ApplyUseCase
    ApplyService ..> ApplyRequest
    ApplyService ..> Planner
    ApplyService ..> PreflightChecker
    ApplyService ..> Executor
    ApplyService ..> StateStore : 載入
    ApplyService ..> ApprovedPlan : 建立
    Planner ..> TargetSet : 產生
    Planner ..> ApplyPlan : 產生
    Planner ..> DesiredContent : 建立
    Planner ..> FsObserve : 只讀
    Planner ..> PlanBudget : 逐項累計
    ApplyService ..> FsMutate : 持有
    PreflightChecker ..> TargetSet
    PreflightChecker ..> ApplyPlan
    ApprovedPlan *-- ApplyPlan
    ApplyPlan *-- "0..*" PlanItem
    PlanItem --> Action
    PlanItem --> Disposition
    PlanItem --> RecordChange
    PlanItem *-- "0..1" DesiredContent
    Executor ..> ApprovedPlan
    Executor ..> RecoveryManager
    Executor ..> StateStore : 提交
    Executor ..> BoundFs : bind 後寫入
    Executor ..> ApplyReport : 產生
    RecoveryManager ..> BoundFs : clean_stale 以 remove_temp 刪除
    RecoveryManager ..> FsLockProbe : report_stale
    RecoveryManager ..> RecoveryReport : 產生
    RecoveryManager *-- TempJournal : 本批的 journal
    TempJournal ..> StagedTemp : 唯一的發行者
    TempJournal ..> BoundFs : raw_temp_name、append_line、remove_temp
    ApplyReport ..> ApplyOutcome : 計算
    ApplyReport *-- "0..*" ItemResult
    ApplyReport *-- "0..1" RecoveryReport
    RecoveryReport *-- "0..*" RecoveryFailure
    RecoveryFailure --> RecoveryFailureKind
```

## 9. 詳細類別圖 D7：初始化

對應 §4.16。`GitClient` 定義在 `ports`，只把 repo clone 到 `InitializationService` 經由 `BoundFs` 建立的暫存目錄。`GitClient` 只接收 `RepoUrl`，它只能經由 `parse` 建立，不含帳號密碼或權杖。platform 的實作以環境變數白名單執行 git，clone 分成 `--no-checkout`、寫入 `info/attributes`、`checkout` 三步。第一次套用經由 `ApplyUseCase::apply_with_layout`，傳入已驗證的 `Layout`，實作是 `ApplyService`。

```mermaid
classDiagram
    direction LR
    class InitializationService {
        +initialize(lock, req, diags) Checked~InitializationResult~
    }
    class InitializationRequest {
        +repo Option~String~
        +source Option~PathBuf~
        +tags Vec~Tag~
        +values Vec~FieldRef, RawValue~
        +apply Option~ApplyRequest~
    }
    class InitializationResult {
        +source HomePath
        +source_created bool
        +changes Vec~FileChange~
        +apply Option~ApplyReport~
    }
    class GitClient {
        <<interface>>
        +clone_into(url RepoUrl, dest HeldDir) Result
    }
    class RepoUrl {
        +parse(raw)$ Result~RepoUrl, RepoUrlError~
        +as_str() str
    }
    class RepoUrlError {
        <<enumeration>>
        Empty
        ControlOrWhitespace
        UnsupportedScheme
        CredentialsInUrl
        InvalidHost
        InvalidPort
        InvalidPath
    }
    class ApplyUseCase {
        <<interface>>
        +apply_with_layout(lock, layout, req, diags) Checked~ApplyReport~
    }
    class ApplyService
    class ConfigLoader
    class TomlEditor
    class Layout
    class FsMutate {
        <<interface>>
    }
    class WriteLock
    class BoundFs
    class TempJournal

    InitializationService ..> InitializationRequest
    InitializationService ..> InitializationResult : 產生
    InitializationService ..> GitClient : clone
    InitializationService ..> RepoUrl : 檢查 repo
    GitClient ..> RepoUrl
    RepoUrl ..> RepoUrlError : parse 失敗
    InitializationService ..> FsMutate : 持有
    InitializationService ..> BoundFs : 暫存目錄、移入、本機設定
    InitializationService ..> TempJournal : manifest、本機設定的暫存檔
    InitializationService ..> ConfigLoader : 讀取本機設定
    InitializationService ..> TomlEditor : 合併本機設定
    InitializationService ..> Layout
    InitializationService ..> ApplyUseCase : 第一次套用
    ApplyService ..|> ApplyUseCase
    InitializationService ..> WriteLock : 要求
    WriteLock ..> BoundFs : bind
```

## 10. 循序圖 E1：一個項目的執行

對應 §4.10、§4.13、§4.14 與 §6.6，以「更新」為例。`Executor` 在批次開始時已以 `WriteLock::bind` 取得 `BoundFs`，圖中的寫入都經由它，它把 `BindProof` 轉交給 `FsMutate`。同步點（§8.2）以 `SyncHook` 的呼叫表示；任一步失敗時停止，交給 `RecoveryManager.rollback`。

```mermaid
sequenceDiagram
    participant E as Executor
    participant R as RecoveryManager
    participant J as TempJournal
    participant F as BoundFs
    participant H as SyncHook
    E->>R: temp_name(target)
    R->>J: stage(target)
    J->>F: raw_temp_name(target)
    J->>F: append_line(journal)
    J-->>R: StagedTemp
    R-->>E: StagedTemp
    E->>R: capture(observation, true)
    R->>F: prepare(Capture)
    F-->>R: Prepared（已核對父目錄與目標）
    R->>H: reach(BeforeCapture, Capture)
    R->>F: execute()
    F-->>R: 副本與實際讀到的 SHA-256
    R->>H: reach(AfterCapture, Capture)
    R->>R: SHA-256 與觀測的版本比較
    R->>F: confirm()
    R-->>E: SnapshotId
    E->>F: prepare(ReplaceFile)
    F-->>E: Prepared
    E->>H: reach(BeforeOperation, Replace)
    E->>F: execute()
    F-->>E: Executed（交換後已核對舊檔）
    E->>H: reach(AfterOperation, Replace)
    E->>F: confirm()
    F-->>E: OpOutcome（結果的觀測、寫入的版本）
    E->>E: 寫入的版本與 DesiredContent 比較
    E->>R: record(Replaced)
```
