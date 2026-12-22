# 詳細設計

## 1. 設計基準

### 1.1 基準文件

需求範圍、優先序與驗收條件以 [SRS](../02-srs/srs.md) 為準。本文件定義[初步設計](../03-preliminary-design/uml.md)與[設計分析](../04-design-analysis/design-analysis.md)的介面、格式與演算法。各階段的對應見 §12。

HW5 的軟體設計規格書（SDS）由本文件整理而成，各版的 PDF 放在 Release，最新版是 [`hw5-sds-v1.2`](https://github.com/accidental-two-timer-sam-woof/rosamta-waterfall/releases/tag/hw5-sds-v1.2)。SDS 是各階段的定稿紀錄，不會跟著本文件隨時更新，設計以本文件為準。SDS 的 7 張圖，Mermaid 原始碼放在 [`sds/`](sds/)。

### 1.2 第一版範圍

第一版包含全部 `essential` 需求，以及下表納入的 `conditional` 需求（SRS §2.6）。下表列出全部 33 條 `conditional` 與 2 條 `optional` 需求：納入 23 條，延後 10 條 `conditional` 與 2 條 `optional`。

| 需求 | 決定 | 理由 |
| --- | --- | --- |
| IF-003 | 納入 | 預覽本來就要顯示差異，採用 unified diff 的成本與自訂格式相同，還能直接交給 `patch` 驗收 |
| IF-004 | 納入 | 自動化程式與 AI 助理只能從輸出判斷結果（SRS §2.3）。計畫與回報在程式內已是結構化資料，序列化的成本低 |
| IF-005 | 納入 | 使用者與 AI 助理須自行撰寫四種設定檔。說明可由設定格式的型別宣告產生，不必另外維護 |
| IF-006 | 納入 | FR-MOD-003 已要求內建模組宣告每個欄位，列出這些宣告即可 |
| IF-009 | 納入 | 只需判斷標準輸出與標準錯誤是否連接終端機 |
| FR-MOD-004 | 納入 | 使用者模組沿用內建模組的欄位宣告格式與 `PreflightChecker` 的檢查，不需要另一套驗證 |
| FR-TPL-004 | 納入 | 使用者覆寫內建範本後，內建模組改版時才能在寫入前發現不相容（SRS §3.2.2 簡介） |
| FR-TPL-005 | 納入 | 與 FR-TPL-004 一起提供；預檢只多一項版本比較 |
| FR-TPL-007 | 納入 | 研究中，配色的衍生格式要靠外部產生器（[chezmoi §5.2](../01-research/chezmoi.md) 缺什麼第 2 點），這是模組共用配色的主要情境。以範本的自訂函式實作（§2.3） |
| FR-TPL-008 | 納入 | 同 FR-TPL-007 |
| FR-MAN-013 | 納入 | 程式會自行改寫的設定檔需要這種擁有程度（chezmoi §5.2 缺什麼第 5 點）；規劃時只多一種動作判定 |
| FR-MAN-015 | 納入 | 03 C1 已有權限屬性，04 的 A6、A14 驗證情境也以它為前提 |
| FR-DRF-008 | 納入 | 04 §3.2 建議納入。延後前須先釐清 FR-MOD-002 是否允許保留曾接受 drift 的輸出（04 §6） |
| FR-DRF-014 | 納入 | 非互動執行時，這是刪除已修改舊輸出的唯一方式；沿用既有的清除流程 |
| FR-QRY-002 | 納入 | 延後前須先在 SRS 明訂 FR-QRY-004 的驗收方式（04 §6）。§2.3 的範本靜態分析已能取得欄位層級的引用 |
| FR-QRY-005 | 納入 | 與預覽共用 `Planner`，只是不輸出內容差異 |
| FR-INI-003 | 納入 | 04 §2 已有未指定遠端時不執行首次套用的流程，指定遠端時沿用 |
| FR-INI-005 | 納入 | 初始化本來就要記錄來源目錄的位置，後續指令才不必再指定（04 §2） |
| PERF-001 | 納入 | 作為狀態檔與比較基準（§5）的設計目標，並在 06 量測 |
| USE-004 | 納入 | `PreflightChecker` 本來就在寫入前檢查整批計畫（04 §2），改為收集所有錯誤後再回報 |
| SEC-003 | 納入 | 接管備份本來就要限制存取（04 §3.3），保留原權限只多一步 |
| MNT-002 | 納入 | 第一版沒有舊版可比較。第一版建立回歸測試用的設定集，之後的 minor 版本依此檢查 |
| MNT-003 | 納入 | 與 MNT-002 相同，第一版建立結構化輸出的範例，作為之後比對的基準 |
| FR-MAN-022 | 延後 | 互動模式須在三平台處理終端機輸入。非互動的接管授權已能處理同樣的情況（FR-MAN-019） |
| FR-DRF-010 | 延後 | 同 FR-MAN-022；非互動時可指定覆寫或接受（FR-DRF-005、FR-DRF-006） |
| FR-DRF-011 | 延後 | 只在互動模式下適用 |
| FR-DRF-017 | 延後 | 同 FR-MAN-022；非互動時可指定刪除（FR-DRF-014） |
| FR-MAN-017 | 延後 | 依賴檢查要分平台取得字型與程式的安裝資訊。依賴不影響寫入與 exit code（FR-PLN-014），延後不改變其他需求的行為 |
| FR-PLN-011 | 延後 | 同 FR-MAN-017 |
| FR-PLN-012 | 延後 | 同 FR-MAN-017 |
| FR-PLN-013 | 延後 | 同 FR-MAN-017 |
| FR-PLN-014 | 延後 | 同 FR-MAN-017 |
| FR-MAN-027 | 延後 | 使用者可用 FR-QRY-003 查到範本或來源檔的路徑，再自行開啟 |
| FR-MAN-014（optional） | 延後 | 須逐一支援各種輸出格式的解析與局部合併 |
| FR-INI-007（optional） | 延後 | 屬於互動模式，理由同 FR-MAN-022 |

互動模式與依賴檢查延後，第一版不建立這兩項功能的服務或介面（03 §11、04 §6）。

延後的需求依 SRS 附錄 A.3 的規定，記錄在 A.3 與修訂紀錄（SRS 1.2 版）。USE-002 的驗收條件以「啟用互動」為前提，延後互動模式後如何滿足，見 §12。

## 2. 技術選擇

本節依 04 §4 的三項選擇，分別寫出比較、定案與驗證條件。§2.2、§2.3 的表格記錄 2026-11-09 在 Linux（Arch、rustc 1.99.1）的探查。可重跑的 pilot 測試 P4、P5 位於 `prototypes/pilot/`，跨平台結果見 §7.1。

### 2.1 實作語言、工具鏈與發佈

實作語言為 Rust（SRS TBD-4）。Rust 可以產生不依賴 runtime 的單一執行檔（DC-004），也能直接呼叫各平台的檔案 API，用來實作 04 §3.3 要求的重檢與操作綁定。§2.2、§2.3 選用的 crate 也都是 Rust 生態系的成熟套件。

| 項目 | 定案 | 依據 |
| --- | --- | --- |
| 工具鏈 | stable Rust、edition 2024。第一版以 rustc 1.99 為基準；`Cargo.toml` 以 `rust-version` 標出最低版本，CI 固定使用同一版本 | 結果可重現；MNT-001 的回歸測試不受編譯器版本影響 |
| Linux | `x86_64-unknown-linux-musl`，靜態連結 | 不依賴發行版的 glibc 版本（DC-004） |
| Windows | `x86_64-pc-windows-msvc`，以 `-C target-feature=+crt-static` 靜態連結 C runtime | 不需要另外安裝 Visual C++ 可轉散發套件（DC-004） |
| macOS | `x86_64-apple-darwin` 與 `aarch64-apple-darwin` | 只依賴每台 macOS 都有的系統函式庫 |
| 發佈 | CI 在三平台的 matrix 中建置，每個平台、每種架構一個執行檔 | DC-004。正式支援的平台版本由 06 決定（PORT-001） |
| git | 呼叫系統上的 `git` 執行檔 | DC-004 允許依賴 git；SSH 沿用使用者既有的金鑰與設定（AS-4、IF-012） |

git 的另外兩個選項：git2 須連結 libgit2，SSH 與 HTTPS 再分別依賴 libssh2 與 OpenSSL，難以在三平台都做成單一執行檔；gix 是純 Rust 實作，但 SSH 傳輸同樣要呼叫外部的 `ssh`。兩者都沒有比直接呼叫 `git` 更少依賴，因此不採用。

檔案操作的平台 API，Unix 預定用 rustix（`openat`、`renameat`、`unlinkat` 等以目錄 handle 為基準的呼叫），Windows 預定用 windows-sys（以 handle 開檔、查詢最終路徑、以 handle 改名）。可行性由 pilot P1–P3 驗證，結果記在 §6、§7。

驗證條件（04 §4 第 3 列）：

- 單檔替換、符號連結接管與回復：pilot P1–P3 在三平台以一般使用者權限執行。
- 單一執行檔：pilot 的 CI 為三平台建置原型，以 `ldd`、`otool -L`、`dumpbin /dependents` 檢查動態依賴（ASM-14）。只安裝作業系統與 git 的乾淨環境驗收，由 06 的 DIST-01 使用首版成品執行。

### 2.2 設定格式與保留格式的編輯

manifest、模組、Profile 與本機設定使用同一種格式。這四種檔案由使用者或 AI 助理直接撰寫，rosamta 的指令也會修改它們（SRS §3.1.2）。

| 候選 | UTF-8 與註解（IF-010） | 保留格式的編輯（FR-MAN-030） | 錯誤位置（FR-MAN-029） | 熟悉程度 |
| --- | --- | --- | --- | --- |
| TOML | 支援 | toml_edit 以語法樹保留註解、空白與順序，cargo 修改 `Cargo.toml` 也用它 | 回報行號、欄位與原始片段 | Rust、Python 等工具普遍使用；Dotter 也採用 |
| YAML | 支援 | Rust 沒有像 toml_edit 這樣廣泛使用的保留格式編輯器，常用的 serde_yaml 也已停止維護。須依來源位置局部修改，自行處理各種結構的新增與刪除 | 依解析器而定 | README 的範例使用 YAML；縮排與隱式型別容易出錯 |
| KDL | 支援 | kdl crate 能保留格式 | 有 | 使用者與 AI 助理較不熟悉 |
| JSONC | 註解是 JSON 的非標準擴充 | 有能保留格式的解析器 | 有 | JSON 普及，但手寫時須處理引號與逗號 |

定案：採用 TOML，以 toml_edit 做語法樹編輯，也就是 04 §4 的第一個方向。讀取時用同一個解析器把文件轉成設定型別（`toml_edit::de`），讀取與編輯對同一份檔案的解讀才會一致。可接受的語法是鎖定版本的 toml_edit 所支援的 TOML 1.1.0。升級 toml_edit 前，須以 MNT-002 的回歸設定集確認舊檔仍能讀取。檔名、表格結構與欄位寫法見 §5。

探查使用 toml_edit 0.25.19（TOML 1.1.0），結果如下：

| 案例 | 結果 |
| --- | --- |
| 含中文註解、行尾註解、空行、空格與 tab 縮排的 manifest，解析後原樣輸出 | 逐位元組相同 |
| 同一份檔案改用 CRLF 換行 | 輸出全部變成 LF，整份檔案都不同 |
| CRLF 檔案先轉成 LF 再編輯，完成後轉回 CRLF | 原樣輸出逐位元組相同；以下各項編輯只改動目標行 |
| 修改一個值 | 直接指定新值時，`=` 後的空白與行尾註解都會被重設；沿用原值的前後空白與行尾註解（decor）後，只有值改變 |
| 修改 inline table 中的一個鍵 | 只改動該行 |
| 新增屬性或新增輸出 | 只新增行；新增的鍵不會沿用同一表格的縮排 |
| 移除一個輸出 | 該表格連同緊接在上方的註解與空行一起移除，其他行不變 |
| 只修改本機設定的標籤 | 只有標籤所在的行改變，行尾註解保留 |
| 語法錯誤、屬性名稱拼錯、重複鍵、重複表格、型別錯誤 | 都能回報行號與欄位位置；拼錯的屬性會列出可用的屬性名稱 |
| 多行字串中的 CRLF | 解析後的值保留 CRLF；先轉成 LF 再解析，值也會變成 LF |

由結果得出的編輯規則：修改值時沿用原值的 decor；整份使用 CRLF 的檔案，先轉成 LF 編輯，再轉回 CRLF。移除輸出時，緊接在上方的註解視為該輸出宣告的一部分。混用換行的檔案如何處理、新增的鍵是否沿用同一表格的縮排，在 §5 決定。錯誤訊息由 rosamta 補上檔案路徑。

### 2.3 範本引擎

| 候選 | 靜態取得欄位引用（FR-QRY-002–004） | 錯誤訊息（USE-003） | 預覽限制（FR-PLN-005） | 相容性與維護（MNT-001） |
| --- | --- | --- | --- | --- |
| MiniJinja | `undeclared_variables` 不需要資料即可列出引用，包含未執行的分支 | 有範本名稱、行號、原因；未定義的欄位會指出名稱 | 從空環境開始，只註冊需要的函式；載入其他範本須經過 rosamta 提供的 loader | 鎖定版本；公開的語法、函式與測試由 rosamta 決定 |
| Handlebars | 沒有公開 API，須自行走訪語法樹 | strict mode 有行號、欄位名稱 | 預設沒有外部命令，helper 由程式註冊 | Dotter 採用；條件判斷較受限 |
| Tera | 沒有列出引用變數的公開 API | 有行號 | 內建函式包含讀取環境變數的 `get_env`，須排除 | 與 MiniJinja 同為 Jinja 風格 |
| 自訂語法 | 可直接設計 | 須自行實作 | 可完全控制 | 語法、錯誤訊息與相容性都要自行維護 |

Askama 等在編譯期處理範本的引擎無法載入使用者的範本，不列入比較。

定案：採用 MiniJinja，鎖定版本（第一版為 3.1.0）。設定如下：

- 從 `Environment::empty()` 開始，不使用 HTML 跳脫。公開的過濾器、測試與函式（包括 FR-TPL-007、FR-TPL-008 的色碼轉換）逐一註冊，每一個都有回歸測試（MNT-001）。不註冊任何會讀寫檔案、讀取環境變數或執行外部命令的函式（FR-PLN-005）。
- 未定義的值採 `Strict`：輸出、迭代、屬性存取或條件判斷遇到未定義的值都會失敗。選填欄位沒有值時，以 `none` 傳入範本，不視為未定義；範本以 `is not none` 判斷是否輸出該設定（DATA-004）；`Environment::empty()` 不含任何內建測試，`none` 測試須另外註冊。這樣「未定義」只代表引用了不存在的欄位。
- 保留範本結尾的換行（`keep_trailing_newline`）。MiniJinja 預設會去掉這個換行，輸出就會和範本作者寫的內容不同。
- 範本只能透過 rosamta 提供的 loader 載入其他範本，loader 負責來源目錄的邊界檢查（04 §3.1）。
- 啟用 MiniJinja 的 `fuel` feature，限制每次渲染執行的指令數，並設定遞迴深度的上限；渲染結果寫入 16 MiB 上限的 `LimitedWriter`。範本是使用者或 AI 助理寫的，寫錯的無窮迴圈或不斷變長的字串，不應讓預覽超過 USE-001 的時間，或耗盡記憶體（§4.5）。

欄位引用規則：渲染與查詢共用 `undeclared_variables(true)` 的結果。`theme.foreground` 這類路徑記為對該欄位的引用；只出現模組名稱時（例如 `theme[key]` 或 `theme['cursor']`），記為引用整個模組。這種保守的做法可能多列，但不會漏列（FR-QRY-004）。已註冊的函式名稱與主機資訊的變數不算欄位引用。預檢也用這份結果比對模組的欄位宣告，在渲染前找出拼錯的欄位，包括不會執行到的分支。

探查使用 MiniJinja 3.1.0，以 Handlebars 6.4.4 對照，結果如下：

| 案例 | 結果 |
| --- | --- |
| 含條件分支、迴圈、動態索引與自訂函式的範本，列出引用 | 列出 `theme.foreground`、`theme.opacity`、`font.family`、`shellrc.windows_shell` 等路徑，包含未執行的分支；動態索引只列出 `theme`；自訂函式名稱也列在其中，須排除 |
| 範本以 `include` 載入另一個範本 | 列出的引用不含被載入範本中的欄位 |
| 引用不存在的欄位（例如 `theme.forground`） | 錯誤類型為未定義，訊息含範本名稱、行號與 `theme.forground` |
| 引用不存在的模組或函式 | 訊息含範本名稱、行號與名稱 |
| 條件判斷中引用不存在的欄位 | `Strict` 下報錯 |
| 未閉合的 `{% if %}` | 回報開頭所在的行 |
| `{{ }}` 中的字串沒有結束 | 回報的行號是檔案結尾，不是字串開始的那一行 |
| 選填欄位以 `none` 傳入並以 `is not none` 判斷 | 註冊 `none` 測試後，不輸出該設定 |
| 以 `include` 載入來源目錄外的路徑 | 沒有設定 loader 時找不到範本；設定 loader 後，由 loader 回報錯誤 |
| `Environment::empty()` 中使用未註冊的內建函式、過濾器或測試 | 回報找不到該函式、過濾器或測試 |
| Handlebars：語法錯誤、引用不存在的欄位 | 都有行號，欄位錯誤含名稱；沒有列出引用的 API |

USE-003 要求的四項內容中，範本路徑、行號與原因或欄位名稱可由 MiniJinja 的錯誤取得；修正提示由 rosamta 依錯誤類型與欄位宣告產生，例如列出名稱相近的欄位。以下兩項的處理見 §4.5：

- 字串沒有結束時，錯誤指向檔案結尾，須補上字串開始的行號。
- 靜態比對找到的錯誤欄位沒有行號，須另外定位。

開放 `include` 時，靜態分析須自行展開被載入的範本；§4.5 決定第一版不開放。

## 3. 套件結構

本節把 03 C1–C4 的類別分配到 crate 與 module，並規定依賴方向。圖見 [uml.md](uml.md) 的 P1、P2；各類別的公開介面見 §4。

### 3.1 crate 劃分

程式以 Cargo workspace 分成四個 crate：

| crate | 種類 | 內容 | 依賴的 workspace crate | 外部 crate |
| --- | --- | --- | --- | --- |
| `rosamta` | 執行檔 | 命令列介面（§9）。啟動時收集主機資訊，建立 platform 的實作，交給 core 的服務 | core、platform | clap、similar、serde、serde_json（§9.10） |
| `rosamta-core` | 函式庫 | 03 的全部服務與資料型別；檔案系統的四個 trait（`FsObserve`、`FsLockProbe`、`FsLockAcquire`、`FsMutate`）與 `GitClient` trait | 無 | toml_edit、minijinja、serde、serde_json、sha2、crc32fast |
| `rosamta-platform` | 函式庫 | 檔案系統 trait 的 Unix 與 Windows 實作、`GitClient` 的實作（呼叫 `git` 執行檔），以及主機資訊的收集 | core | rustix（Unix）、windows-sys（Windows） |
| `rosamta-testkit` | 函式庫，只作 dev-dependency | 可注入故障的檔案系統實作 `FaultFs`、記錄呼叫的 `RecordingFs`、在同步點執行注入的 `SyncHook`、建立測試用 home 的工具（§8） | core、platform | — |

外部 crate 一律以 `=` 鎖定版本。toml_edit、minijinja、rustix、windows-sys 沿用 pilot 驗證過的版本；其餘在實作開始時鎖定，升級時以 MNT-002 的回歸設定集檢查。

依賴方向是 `rosamta` → `rosamta-platform` → `rosamta-core`，執行檔也直接使用 core。trait 定義在 core，實作放在 platform，也就是依賴反轉：core 的服務只認得 trait，§8 與 06 可以把 platform 的實作換成 testkit 的實作，不必修改 core。

不採用「單一 crate 加 `#[cfg]`」，理由有二：

- core 的 `Cargo.toml` 不列 rustix 與 windows-sys，core 誤用平台 API 就無法編譯，不必靠 review 發現。
- core 在三平台編譯出同一份邏輯，平台差異集中在 platform 的 `unix`、`windows` 兩個 module，PORT-001 的測試重點因此明確。

core 不直接使用 `std::fs`、`std::process`、`std::net`、`std::env`。檔案操作經過 `ports` 的檔案系統 trait（§4.10），git 經過 `GitClient`；作業系統、主機名稱、home 與環境變數由執行檔在啟動時收集成 `HostContext`（C2）傳入，整次執行使用同一份（04 §2）。這項限制以 clippy 的 `disallowed-methods`、`disallowed-types` 設定在 core 檢查，CI 把警告當作錯誤。如此 core 沒有建立網路連線的途徑，唯一的對外連線是初始化時 `GitClient` 呼叫的 `git`，IF-013 只需檢查這一處。

讀取來源目錄也經過 `FsObserve`：04 §3.1 要求實際讀取的檔案位於來源目錄內，A9、A24 會在開檔前替換路徑，所以來源與目標使用同一套不跟隨連結的開檔方式（§6）。只依檔案系統而定的行為，例如目錄是否區分大小寫，也由 `FsObserve` 回答（§6），core 不依作業系統猜測。

### 3.2 core 的 module

core 的 module 分成四層。依賴只能指向較低的層，或下表「可依賴」欄列出的同層 module，不得形成循環。

| 層 | module | 03 的類別與型別 | 責任 | 可依賴 |
| --- | --- | --- | --- | --- |
| 0 基礎 | `diag` | `Diagnostics` | 診斷、來源位置（檔案、行、欄）與 `Located`，所有 module 共用 | `name`、`path` |
| 0 | `name` | — | 有格式限制的名稱與 `FieldRef`（§4.1），以及權限位元 `Permissions`（§5.4） | — |
| 0 | `host` | `HostContext`、`Platform` | 主機資訊與環境變數的快照 | — |
| 0 | `path` | 目標路徑的型別 | `~` 與環境變數的展開、home 內的相對路徑、路徑比較（§6） | `host` |
| 0 | `ports` | `FileSystem`、`FileInspection` | 檔案系統的四個 trait：唯讀的 `FsObserve`、探測鎖定的 `FsLockProbe`、取得鎖定的 `FsLockAcquire`、寫入的 `FsMutate`（§4.10），以及它們使用的檔案身分、類型、內容指紋與目錄 handle；鎖定 `WriteLock`、實例編號 `InstanceToken`、綁定 `BoundFs` 與 `BindProof`；已登記的暫存檔名稱 `StagedTemp`；`GitClient` trait 與它接收的已檢查位址 `RepoUrl`（§4.16）；測試接縫 `SyncHook` trait（§8.2） | `diag`、`path` |
| 0 | `layout` | `Layout` | 程式使用的位置（§5.1）與保留位置（§5.2） | `diag`、`host`、`path` |
| 1 資料 | `config` | `ConfigLoader`、`EffectiveConfig`、`Manifest`、`OutputDefinition`、`ModuleDecl`、`FieldDecl`、`Assignment`、`Profile`、`ProfileRule`、`LocalSettings`、`TemplateRef` | 讀取四種設定檔與內建資源，合併內建輸出與覆寫（§5.3–§5.9） | 第 0 層 |
| 1 | `docedit` | `TomlEditor` | 保留格式的 TOML 編輯（§5.3） | `diag` |
| 1 | `resolve` | `ValueResolver`、`ResolvedValues`、`ValueSource` | 四層覆寫與值的來源 | 第 0 層、`config` |
| 1 | `template` | `TemplateEngine`、`SourceLoader`、`TemplateMeta`、`References`、`TemplateValues` | MiniJinja 環境、範本 loader、靜態引用、原樣複製來源的讀取 | 第 0 層、`config` |
| 1 | `state` | `StateStore`、`StateFile`、`ManagedOutputRecord`、`ComparisonMetadata`、`StateLoadResult` | 狀態檔的格式、載入與原子提交（§5.10） | 第 0 層 |
| 2 流程 | `plan` | `Planner`、`ApplyPlan`、`PlanItem` | 計畫與比較基準的判定（§5.11） | 第 0 層、`config`、`resolve`、`template`、`state` |
| 2 | `preflight` | `PreflightChecker`、`AnalysisContext` | 整批預檢 | 第 0 層、`config`、`resolve`、`template`、`state`、`plan` |
| 2 | `journal` | `TempJournal` | 暫存檔的登記與清理，包括程序中止後殘留的批次目錄；`StagedTemp` 唯一的發行者（§4.13、§6.5） | 第 0 層 |
| 2 | `recovery` | `RecoveryManager`、`RecoveryReport` | 本批回復快照的保存與還原 | 第 0 層、`state`、`journal` |
| 2 | `exec` | `Executor`、`ApplyReport`、`ItemResult` | 執行計畫、製作接管備份（§5.12） | 第 0 層、`state`、`plan`、`recovery` |
| 3 子指令 | `apply` | `ApplyService`、`ApplyUseCase`、`ApplyRequest` | 預覽、摘要與套用的流程 | 第 0 層、`config`、`resolve`、`template`、`state`、第 2 層 |
| 3 | `manage` | `ManifestService`、`AddRequest`、`OutputPropertyPatch`、`OperationResult` | 納入、修改屬性、停止管理（§5.13） | 第 0 層、`config`、`docedit`、`state`、`journal` |
| 3 | `query` | `QueryService`、`OutputSummary`、`OutputListing`、`OutputDescription`、`ResolvedValueDescription` | 引用、輸出與欄位值的查詢 | 第 0 層、`config`、`resolve`、`template` |
| 3 | `init` | `InitializationService`、`InitializationRequest`、`InitializationResult` | 初始化 | 第 0 層、`config`、`docedit`、`journal`、`apply`（只用 `ApplyUseCase`） |

03 C4 的服務關係在 module 層級細化如下：

- `ConfigLoader` 經由 `FsObserve` 讀取來源目錄，理由見 §3.1。
- `PreflightChecker` 使用 `template` 的靜態引用，在渲染前找出拼錯的欄位（§2.3）。
- `QueryService` 使用 `template` 的靜態引用回答引用查詢。這項依賴對應 03 C4 的來源載入及 04 §2 的範本引用查詢。
- `ManifestService` 使用 `config` 取得內建輸出的名稱，使用 `docedit` 修改設定檔。C4 只畫出 `StateStore` 與 `FileSystem`。
- `GitClient` 與檔案系統的 trait 一樣放在第 0 層的 `ports`：platform 實作它，而 platform 不應依賴第 3 層的 `init`。
- `StagedTemp` 定義在 `ports`，因為第 1 層的 `StateStore::commit` 也要接收它；建構函式是 `pub(crate)`，只有第 2 層的 `journal` 呼叫（§11.3）。套用、管理與初始化的暫存檔都經由 `TempJournal` 登記，`apply` 永遠不修改來源目錄的不變量不受影響：`TempJournal` 只記錄與刪除暫存檔，不重做任何高層的操作。
- `init` 只經由 `apply` 的 `ApplyUseCase` trait 呼叫套用，不依賴具體的 `ApplyService`（§4.15、§4.16）。
- 摘要（FR-QRY-005）是 `ApplyService` 的一種模式，不屬於 `QueryService`，因為它與預覽共用 `Planner`（§1.2）。

依賴方向由 module 的 `use` 決定，編譯器不會檢查層級。§11 依 §4 的介面核對每個 module 的依賴，並以 core 的測試檢查各 module 引用的 `crate::` 路徑都在上表的範圍內（§11.3）。

唯讀的 module 不得取得寫入或鎖定的能力：`config`、`template`、`plan`、`preflight`、`query` 不得引用 `ports::FsMutate` 與 `ports::FsLockAcquire`，同樣由 §11.3 的測試檢查。

### 3.3 platform 與執行檔的 module

| crate | module | 責任 |
| --- | --- | --- |
| `rosamta-platform` | `unix` | 檔案系統 trait 的 Linux 與 macOS 實作，以 rustix 呼叫 `openat`、`renameat`、`unlinkat`、`linkat` 等以目錄 fd 為基準的操作（§7.3） |
| `rosamta-platform` | `windows` | 檔案系統 trait 的 Windows 實作，以 windows-sys 呼叫 `CreateFileW`、`SetFileInformationByHandle`、`MoveFileExW` 等操作（§7.3） |
| `rosamta-platform` | `host` | 收集 `HostContext`：作業系統、主機名稱（IF-011）、home 與環境變數 |
| `rosamta-platform` | `git` | `GitClient` 的實作，以 `std::process` 執行系統上的 `git`（§2.1） |
| `rosamta` | `main`、`cli`、`args`、`run`、`output`、`term` | 子指令、參數與輸出格式（§9.10） |

`unix` 與 `windows` 以 `#[cfg]` 選擇，對外只提供靜態工廠 `rosamta_platform::default_fs(home, umask)`，回傳同時實作四個 trait 的平台型別。home 與 umask 由執行檔在啟動時取得後傳入：工廠要開啟並持有 home（§6.1），umask 只能在還沒有其他執行緒時讀取一次（§6.4）。platform 不建立 `WriteLock`：它只實作 `FsLockAcquire::lock_exclusive`，回傳持有鎖定的 guard，`WriteLock` 由 core 的 `WriteLock::acquire` 建立（§4.10）。

### 3.4 實作對照

`feat/project-scaffold` 分支上的實作是在 SDS 之前寫的，介面、模組與檔案格式都和本文件不同。這份實作已經廢棄，不會合併進 `main`，重寫時只當作參考。

新的實作照本文件從頭寫起：先建立 Layer 0 的型別與 trait，再依 §3.2 的層級往上實作。實作改變介面、資料格式或行為時，請在同一個 PR 更新本文件的對應章節及 [uml.md](uml.md) 中受影響的圖。

## 4. 類別詳細規格

本節把 03 C1–C4 的類別細化成 Rust 的公開介面。每個類別寫出責任、介面、前置與後置條件、錯誤，以及它對其他 module 隱藏的設計決定：這些決定改變時，只需要修改該 module。§4.1–§4.9 是設定、範本、管理與查詢；§4.10–§4.16 是檔案系統、狀態、規劃、回復、執行、套用與初始化。詳細類別圖見 [uml.md](uml.md) 的 D1–D7。

介面以 Rust 簽名表示，省略 derive、私有欄位與 `pub(crate)` 的項目。生命週期 `'a` 表示服務借用呼叫端建立的依賴（§8.1）。實作時可以調整名稱，但型別表達的限制必須保留，例如「先取得鎖定才能修改設定檔」。

03 C1–C4 的概念介面與本節的對應：

| 03 | 本節 | 理由 |
| --- | --- | --- |
| C1 `FieldDecl` 與使用者欄位設定 | `FieldDecl` 與 `Assignment` | 欄位宣告含型別、必填與預設值；各層級的設定值另記錄來源（§5.5–§5.8） |
| C1 `sourceKind` 與 `sourcePath` | 一個 enum `SourceSpec` | 範本與原樣複製只能選一種，以型別排除兩者都有或都沒有的情況 |
| C1 `Template` | 來源 `TemplateRef` 與中繼資料 `TemplateMeta` | 中繼資料寫在範本裡（§5.9），讀到範本才知道 |
| C2 `ResolvedValues` | `Resolved` 同時保存未檢查的 `RawValue` 與來源，`conflicted` 另記同層衝突 | `PreflightChecker` 驗證後才產生 `TemplateValues`，供範本使用（04 §2） |
| C4 `ConfigLoader.load()` | `load_local`、`load_layout` 與 `load` | 來源目錄的位置記在本機設定（§5.1），必須先讀本機設定 |
| C4 `PreflightChecker` | `check_inputs`、`check_targets`、`check_plan`，分別接收各階段的資料 | USE-004 要求欄位值有錯時仍找出目標碰撞，碰撞檢查不可等到渲染之後 |
| C4 `QueryService::list_outputs` | 與其他查詢共用已載入的設定及 Profile 判定 | FR-MAN-026 的列出輸出是唯讀操作 |
| C4 管理方法的參數 | 加上 `&WriteLock`；`add` 改收 `AddRequest` | 以型別確保修改前已取得鎖定（§6.7）；納入時可以指定輸出名稱 |
| C4 各服務的診斷 | 以 `&mut Diagnostics` 收集（§4.1） | 錯誤與警告走同一條路，USE-004 才能一次列出全部 |
| C3 `PlanItem` | 動作與處理方式為 enum；細化 `observation`、`desired` 與紀錄變更（§4.12） | 依觀測核對並寫入既有的期望內容，以型別表達保留原因與紀錄更新 |
| C3 `ApplyReport` | `outcome()`、`failure`、`recovery`（§4.14） | core 計算批次結果與 exit code（`ApplyOutcome::exit_code()`），CLI 只轉發（§9.7） |
| C4 `Planner.targets` 與 `Planner.plan` | `TargetSet` 只含路徑資訊；`PlanInput` 提供已核對的規劃輸入 | 目標碰撞須在渲染前檢查（§4.6） |
| C4 `FileSystem` | 拆成 `FsObserve`、`FsLockProbe`、`FsLockAcquire`、`FsMutate` 四個 trait | 唯讀的服務只拿到 `FsObserve`，編譯期就呼叫不到寫入與鎖定的方法（§4.10） |
| C4 的 `FileSystem.prepare`、`Prepared.execute`、`Executed.confirm` | `FsMutate::prepare` 接收 `BindProof` 及具體的 `FsOp`；`confirm` 回傳 `OpOutcome` | 同步點落在各次呼叫之間，備份與快照也沿用同一操作契約（§4.10、§8.2） |
| C4 `RecoveryManager` | `begin` 接收狀態基準，`capture` 接收觀測，`finish` 結束成功批次；另有 `record`、`temp_name`；暫存檔的登記與殘留的清理抽成 `TempJournal` | 快照要依觀測核對（A16）；回復要知道本批做過的每個操作 |
| C4 `StateStore.commit(base, newState)` | `commit(bound, base, new, temp)` | 被取代的必須是載入的版本（A23） |
| C4 `ApplyService` 的 `preview`、`apply` 與 `Executor.execute` | 只有 `apply` 要求 `&WriteLock`；`execute` 要求 `ApprovedPlan` | 預覽唯讀；只執行通過檢查的計畫 |
| C4 `GitClient.clone_into(url, heldDir)` | `clone_into(url, dest)`，`dest` 由持有的目錄衍生 | 暫存目錄由 `FsMutate` 建立，才能核對身分（§6.3） |

### 4.1 共通約定

**診斷**（`diag`）：使用者輸入的問題與 I/O 失敗都以診斷回報，不用 Rust 的 panic。panic 只表示程式本身的錯誤，例如違反內部的不變量。

```rust
pub enum Severity { Error, Warning }

pub struct SourceLocation {
    pub origin: Origin,
    pub line: Option<u32>,   // 從 1 起算；對應原檔的行（§5.3）
    pub column: Option<u32>, // 從 1 起算，以 Unicode 字元計
}

pub enum Origin {
    Source(SourceRelPath),   // 來源目錄中的檔案
    Home(HomePath),          // home 內的其他檔案，例如本機設定
    Builtin(&'static str),   // 內建資源，例如 "builtin:ghostty"
    Environment(String),     // 環境變數的名稱
    Argument(String),        // 命令列參數
}

pub struct Diagnostic {
    pub severity: Severity,
    pub code: DiagCode,
    pub message: String,
    pub primary: Option<SourceLocation>,
    pub related: Vec<(SourceLocation, String)>, // 其他相關位置與說明，例如重複的另一處
    pub subjects: Vec<Subject>,                 // 涉及的輸出、模組、欄位或路徑
    pub hint: Option<String>,                   // 修正方式的提示（USE-003）
}

pub struct Diagnostics { /* 依加入順序保存 */ }

impl Diagnostics {
    pub fn error(&mut self, d: Diagnostic) -> Reported;
    pub fn warning(&mut self, d: Diagnostic);
    pub fn has_errors(&self) -> bool;
    pub fn iter(&self) -> impl Iterator<Item = &Diagnostic>;
}

/// 只能由 `Diagnostics::error` 建立，表示錯誤已經記錄。
pub struct Reported(());
pub type Checked<T> = Result<T, Reported>;
```

- 每個可能遇到使用者輸入問題的函式都接收 `&mut Diagnostics`。回傳 `Checked<T>` 的函式失敗時，至少已記錄一個錯誤；呼叫端用 `?` 往上傳，不必再回報一次。能在錯誤之後繼續檢查的函式，例如 `ConfigLoader::load`，直接回傳結果，錯誤留在 `Diagnostics` 中。
- `DiagCode` 是 enum，每個值有固定的字串，例如 `config.unknown-key`，供 IF-004 的結構化輸出使用，同一個 major 版本內不改名（MNT-003）。各類別可能產生的代碼列在該類別的「錯誤」中。
- `message` 的語言與輸出格式由 §9.5 決定。core 不組合絕對路徑：`Origin` 保存 home 內的相對位置，由執行檔依 `HostContext` 轉成使用者看到的路徑。
- 除了套用，子指令的 exit code 只看 `has_errors()`：有錯誤為 `1`，否則為 `0`（IF-007）。套用與初始化的 exit code 見 §9.7。

**名稱**：以 newtype 表示，建構時檢查 §5.3 的格式，之後不必再檢查。

```rust
pub struct OutputName(String); // [A-Za-z0-9][A-Za-z0-9_-]*
pub struct ModuleName(String); // [A-Za-z_][A-Za-z0-9_]*
pub struct FieldName(String);  // 同 ModuleName
pub struct Tag(String);        // [A-Za-z0-9_-]+
pub struct FieldRef { pub module: ModuleName, pub field: FieldName } // 顯示為 theme.foreground

impl std::str::FromStr for OutputName { type Err = NameError; /* … */ }
// 其餘名稱型別同樣實作 FromStr；FieldRef 以第一個 "." 分開模組與欄位

pub struct Located<T> { pub value: T, pub at: SourceLocation }
```

名稱型別與 `Permissions` 放在 `name` module，`Located` 放在 `diag`（§3.2）。`state` 的紀錄與 `diag` 的 `Subject` 都使用名稱，所以名稱不能放在第 1 層的 `config`。

**路徑**（`path`）：§6.1 的展開與正規化，以三種型別區分處理的階段。

```rust
/// manifest 的 target、本機設定的 source 與 XDG_* 變數的原文，已檢查語法（§5.4）。
pub struct RawPath { /* 文字片段、~、${NAME} 的序列 */ }
impl RawPath {
    pub fn parse(text: &str) -> Result<RawPath, PathSyntaxError>;
    pub fn expand(&self, host: &HostContext) -> Result<HomePath, PathError>; // §6.1 第 1–5 步
}

/// home 內正規化後的相對路徑，不含 home 本身；顯示為 ~/a/b。
pub struct HomePath { /* 元件的序列，至少一個 */ }

/// 來源目錄內的相對路徑：manifest 的 template 與 copy。
pub struct SourceRelPath { /* 元件的序列，至少一個 */ }
impl SourceRelPath {
    pub fn parse(text: &str) -> Result<SourceRelPath, PathSyntaxError>;
}

impl HomePath {
    /// 命令列給的絕對路徑，例如納入管理的檔案（§6.1 第 3–5 步）。
    pub fn from_absolute(path: &Path, host: &HostContext) -> Result<HomePath, PathError>;
}
```

`SourceRelPath::parse` 只接受以 `/` 分隔的相對路徑，不得含 `\`；去掉 `.` 與空元件，`..` 移除前一個元件，超出來源目錄時失敗（FR-MAN-005、04 §3.1）。元件的名稱限制與 §6.1 第 5 步相同，三個平台都檢查，來源目錄才能在三個平台使用。這是純文字的處理，實際讀取時路徑中的連結由 `FsObserve` 拒絕（§6.1）。

**主機資訊**（`host`）：

```rust
pub enum Platform { Linux, Macos, Windows }

pub struct HostContext {
    pub platform: Platform,
    pub hostname: String,          // IF-011
    pub home: std::path::PathBuf,  // home 的原值（§6.1）
    home_real: Option<PathBuf>,    // home 的實際路徑（§6.1）
    env: Env,
}
impl HostContext {
    pub fn new(platform: Platform, hostname: String, home: PathBuf,
               env: impl IntoIterator<Item = (OsString, OsString)>) -> Self;
    /// platform 開啟 home 後記下實際路徑；路徑轉換時原值與實際路徑都算在 home 內（§6.1 第 4 步）。
    pub fn with_home_real(self, real: PathBuf) -> Self;
    pub fn home_real(&self) -> Option<&Path>;
    /// Windows 上不分大小寫比對名稱，與作業系統相同。
    pub fn env(&self, name: &str) -> Option<&OsStr>;
}
```

**本節用到的後半介面**：`FsObserve` 的讀取與列出目錄，`FsMutate` 的建立、取代與刪除，`Observation`（§6.3 的觀測），`WriteLock` 與 `BoundFs`（§6.7 的鎖定），`SyncHook`（§8.2），以及 `StateStore`、`StateLoadResult`、`TargetSet`、`ApplyPlan`，都在 §4.10–§4.12 定義。本節只依賴下列行為：

- 讀取：以 home 或來源目錄為起點，依 §6.1 走訪，只開啟一般檔案，回傳內容與觀測。路徑中有連結、檔案是連結或其他類型時失敗，並說明類型。
- 列出目錄：回傳每個項目的名稱與類型，不跟隨連結。
- 建立、取代、刪除：依 §6.3 綁定；取代時要求被取代的檔案仍是指定的觀測版本。
- `WriteLock` 只能由 core 的 `WriteLock::acquire` 建立，持有到程序結束。寫入前以 `WriteLock::bind` 取得 `BoundFs`；只持有 `&dyn FsMutate` 而沒有鎖定時，無法呼叫任何寫入方法。

### 4.2 設定資料型別

C1、C2 的資料型別，放在 `config` module。所有型別都是讀取後不再修改的值；修改設定檔經由 `TomlEditor`（§4.7），寫入後重新載入。

```rust
pub struct EffectiveConfig {
    pub manifest: Manifest,
    pub modules: ModuleSet,
    pub profile: Profile,
    pub assignments: Vec<Assignment>,  // 覆寫層級 2：modules/ 中的 [values.*]
    pub manifest_file: Option<LoadedFile>,
    broken: BTreeSet<Origin>,          // 無法完整讀取的檔案
}
impl EffectiveConfig {
    pub fn is_complete(&self) -> bool;
    /// 包含因錯誤而未進入 manifest 的輸出，用來避免連帶的「沒有這個輸出」警告。
    pub fn is_declared(&self, name: &OutputName) -> bool;
}

pub struct LoadedFile { pub origin: Origin, pub text: String, pub observation: Observation }

pub struct Manifest {
    outputs: BTreeMap<OutputName, OutputDefinition>,      // 合併內建宣告與覆寫後的有效輸出
    removed_builtins: BTreeMap<OutputName, SourceLocation>, // removed = true 的內建輸出（§5.13）
    broken_targets: BTreeMap<OutputName, PlatformTargets>,  // 有錯誤而未進入 outputs 的輸出，只含沒錯的平台的 target（§4.3）
}
impl Manifest {
    pub fn get(&self, name: &OutputName) -> Option<&OutputDefinition>;
    pub fn outputs(&self) -> impl Iterator<Item = &OutputDefinition>; // 依名稱排序
    pub fn removed_builtins(&self) -> impl Iterator<Item = (&OutputName, &SourceLocation)>;
    /// 只供目標的檢查使用（§4.6、§4.12），不用於規劃或查詢。
    pub fn broken_targets(&self) -> impl Iterator<Item = (&OutputName, &PlatformTargets)>;
}

pub struct OutputDefinition {
    pub name: OutputName,
    pub kind: OutputKind,                    // Builtin、BuiltinOverridden、User
    pub declared_at: SourceLocation,         // [outputs.x] 或 [builtin.x] 的表格標頭；未覆寫的內建輸出為 Builtin
    pub source: Located<SourceSpec>,
    pub targets: PlatformTargets,
    pub ownership: Located<Ownership>,
    pub permissions: Option<Located<Permissions>>,
    pub takeover: Located<bool>,
}

pub enum SourceSpec { Template(TemplateRef), Verbatim(SourceRelPath) }
pub enum TemplateRef { Builtin(BuiltinTemplate), User(SourceRelPath) }
pub enum Ownership { Full, CreateOnly }      // FR-MAN-012、FR-MAN-013
pub struct Permissions(u16);                 // 0..=0o777（§5.4）；宣告時另須含 0o400，由 ConfigLoader 檢查；定義在 name（§3.2）

pub struct PlatformTargets { linux: Option<Located<RawPath>>,
                             macos: Option<Located<RawPath>>,
                             windows: Option<Located<RawPath>> }
impl PlatformTargets {
    pub fn get(&self, platform: Platform) -> Option<&Located<RawPath>>;
}
```

每個屬性都帶有位置。覆寫過的內建輸出，屬性的位置指向 `[builtin.*]` 中寫下它的那一行；沿用內建宣告的屬性，位置是 `Origin::Builtin`。FR-PLN-009 回報碰撞時，使用 `target` 的位置。

```rust
pub struct ModuleSet { modules: BTreeMap<ModuleName, ModuleDecl> }
impl ModuleSet {
    pub fn get(&self, name: &ModuleName) -> Option<&ModuleDecl>;
    pub fn field(&self, r: &FieldRef) -> Option<&FieldDecl>;
    pub fn iter(&self) -> impl Iterator<Item = &ModuleDecl>;
}

pub struct ModuleDecl {
    pub name: ModuleName,
    pub builtin: bool,
    pub version: Option<u32>,                   // FR-TPL-004
    pub fields: BTreeMap<FieldName, FieldDecl>,
    pub declared_at: SourceLocation,
}

pub struct FieldDecl {
    pub name: FieldName,
    pub ty: FieldType,
    pub required: bool,
    pub description: Option<String>,
    pub default: Option<FieldValue>,            // 只有內建模組有（§5.6）
    pub declared_at: SourceLocation,
}

pub enum FieldType {
    String,
    Integer { min: Option<i64>, max: Option<i64> },
    Decimal { min: Option<f64>, max: Option<f64> },
    Boolean,
    Color,
    Enum { options: Vec<String> },
    List { items: Box<FieldType>, min_items: Option<usize>, max_items: Option<usize> },
    Map { keys: KeyFormat, values: Box<FieldType> },
}
pub enum KeyFormat { Identifier, Word }

impl FieldType {
    /// §5.5 的檢查與正規化，例如色碼轉成小寫。
    pub fn check(&self, raw: &Located<RawValue>) -> Result<FieldValue, Violation>;
}

/// 設定檔中的值，尚未依欄位宣告檢查。不含 toml_edit 的型別。
pub enum RawValue {
    String(String), Integer(i64), Float(f64), Boolean(bool), Datetime(String),
    Array(Vec<Located<RawValue>>), Table(BTreeMap<String, Located<RawValue>>),
}

/// 通過檢查的值。
pub enum FieldValue {
    String(String), Integer(i64), Decimal(f64), Boolean(bool), Color([u8; 3]),
    Enum(String), List(Vec<FieldValue>), Map(BTreeMap<String, FieldValue>),
}

pub struct Violation {
    pub at: SourceLocation,  // 違反條件的值，清單元素或對照表的值時指向該元素
    pub element: Vec<ElementKey>, // 例如 ansi[3]、env.EDITOR
    pub condition: String,   // 違反的條件，例如「1 到 72 的整數」
}

pub struct Assignment {
    pub field: FieldRef,
    pub value: Located<RawValue>, // 位置是值所在的行（FR-PLN-008）
    pub key_at: SourceLocation,   // 鍵所在的行，供重複時列出（FR-PRF-012）
}
```

`FieldType` 是遞迴的：`List` 的元素與 `Map` 的值都是一個 `FieldType`，對應 §5.5 中 `items`、`values` 以欄位宣告的寫法描述。

```rust
pub struct Profile { pub rules: Vec<ProfileRule> }      // profile.toml 不存在時為空

pub struct ProfileRule {
    pub id: Option<String>,           // 使用者給的規則名稱（§5.7），同一檔案內不得重複
    pub index: usize,                 // 在檔案中的順序，只用來顯示；結果不受它影響（FR-PRF-011）
    pub os: Option<Platform>,
    pub hostname: Option<String>,
    pub tags: BTreeSet<Tag>,
    pub enable: Vec<Located<OutputName>>,
    pub values: Vec<Assignment>,      // 覆寫層級 3
    pub declared_at: SourceLocation,  // [[rules]] 所在的行
}
impl ProfileRule {
    /// os 相同、hostname 不分 ASCII 大小寫相同、tags 都在本機標籤中；未寫的項目不限制。
    pub fn matches(&self, host: &HostContext, local: &LocalSettings) -> bool;
}
impl Profile {
    /// 每個啟用的輸出，以及啟用它的條件。名稱不在 manifest 中的也列入，由預檢警告。
    pub fn enabled(&self, host: &HostContext, local: &LocalSettings) -> EnabledOutputs;
}
pub struct EnabledOutputs { by_output: BTreeMap<OutputName, Vec<usize>> }

pub struct LocalSettings {
    pub source: Option<Located<RawPath>>,
    pub tags: BTreeSet<Tag>,
    pub values: Vec<Assignment>,      // 覆寫層級 4
    pub file: Option<LoadedFile>,     // 本機設定不存在時為 None
}
```

`ProfileRule::matches` 與 `Profile::enabled` 是純函式，Profile 的 AND、OR 規則（FR-PRF-007）只寫在這裡，`ValueResolver`、`Planner` 與 `QueryService` 都呼叫它們。

**內建資源**（`config::builtin`）：內建模組、內建輸出與內建範本是編進執行檔的文字（DC-004）。內建模組與內建輸出以 §5.5、§5.4 的 TOML 格式撰寫，由同一個解析器讀取，內建輸出寫成 `[outputs.*]` 表格。

```rust
pub enum BuiltinTemplate { Ghostty, Alacritty, PosixShell, Powershell } // 清單見 §5.6
impl BuiltinTemplate {
    pub fn from_name(name: &str) -> Option<Self>;  // builtin: 之後的名稱
    pub fn name(self) -> &'static str;
    pub fn text(self) -> &'static str;
}

/// 內建模組的宣告（§5.6）。預檢與 `schema builtin`（§9.9）使用同一份。
pub fn modules() -> &'static ModuleSet;
```

內建資源有錯誤是程式的錯誤，不是使用者的錯誤。單元測試逐一確認內建資源載入時沒有任何診斷，所以執行時遇到這類錯誤會 panic。

### 4.3 ConfigLoader

**責任**：讀取本機設定、manifest、Profile 與使用者模組，合併內建宣告，建立 `EffectiveConfig`。保留每個值的位置，一個檔案有錯時繼續檢查其他檔案。

**位置**：`layout` module 依 §5.1 決定三個目錄，`ConfigLoader` 使用它。

```rust
/// 欄位私有，只能經由下列建構函式建立，因此一定通過了它們的檢查。
pub struct Layout { source: HomePath, config: HomePath, state: HomePath }
pub struct BatchId(String); // §5.1 的批次編號，可能帶 -2、-3；由 RecoveryManager 選定（§4.13）
impl Layout {
    /// 設定目錄，依 XDG_CONFIG_HOME 或預設位置（§5.1）。
    pub fn config_dir(host: &HostContext, diags: &mut Diagnostics) -> Checked<HomePath>;
    /// 狀態目錄，依 XDG_STATE_HOME 或預設位置。取得鎖定前使用（§6.7）。
    pub fn state_dir(host: &HostContext, diags: &mut Diagnostics) -> Checked<HomePath>;
    /// 三個目錄，來源目錄依本機設定的 source；未設定時為 None。
    /// 三個目錄都不等於 home，元件序列也互不包含，否則回報 layout.overlap。
    pub fn new(host: &HostContext, source: Option<&Located<RawPath>>, diags: &mut Diagnostics) -> Checked<Layout>;
    /// 指定來源目錄；初始化使用（§4.16）。檢查同 new。
    pub fn with_source(host: &HostContext, source: HomePath, diags: &mut Diagnostics) -> Checked<Layout>;
    pub fn source(&self) -> &HomePath;
    pub fn config(&self) -> &HomePath;
    pub fn state(&self) -> &HomePath;
    pub fn local_settings(&self) -> HomePath;   // <設定目錄>/local.toml
    pub fn manifest(&self) -> HomePath;
    pub fn profile(&self) -> HomePath;
    pub fn modules(&self) -> HomePath;
    pub fn state_file(&self) -> HomePath;
    pub fn lock_file(&self) -> HomePath;
    pub fn txn_root(state_dir: &HomePath) -> HomePath;     // <狀態目錄>/txn
    pub fn txn_dir(&self, batch: &BatchId) -> HomePath;     // <狀態目錄>/txn/<批次編號>
    pub fn backup_dir(&self, batch: &BatchId) -> HomePath;  // <狀態目錄>/backups/<批次編號>
    pub fn reserved(&self) -> Vec<Reserved>;    // §5.2 的保留位置
}
```

**介面**：

```rust
pub struct ConfigLoader<'a> { fs: &'a dyn FsObserve, host: &'a HostContext }

impl<'a> ConfigLoader<'a> {
    pub fn new(fs: &'a dyn FsObserve, host: &'a HostContext) -> Self;

    /// 讀取 <設定目錄>/local.toml。不存在時回傳空的本機設定。
    pub fn load_local(&self, config_dir: &HomePath, diags: &mut Diagnostics)
        -> Checked<LocalSettings>;

    /// 依序呼叫 Layout::config_dir、load_local 與 Layout::new。
    pub fn load_layout(&self, diags: &mut Diagnostics) -> Checked<(LocalSettings, Layout)>;

    /// 讀取來源目錄。永遠回傳結果；有錯誤的部分不進入結果，記在 diags。
    pub fn load(&self, layout: &Layout, diags: &mut Diagnostics) -> EffectiveConfig;
}

/// 解析 manifest 的文字，不經過檔案系統。ManifestService 用它確認修改後的內容。
pub fn parse_manifest(text: &str, origin: &Origin, diags: &mut Diagnostics) -> Checked<Manifest>;

/// 四種設定檔可用的鍵（§5.4、§5.5、§5.7、§5.8）。
pub mod schema {
    pub enum FileKind { Manifest, Module, Profile, Local }
    pub struct KeyDoc {
        pub key: &'static str,              // 例如 outputs.<名稱>.target、rules[].tags
        pub toml_type: &'static str,
        pub required: bool,
        pub default: Option<&'static str>,
        pub description: &'static str,
    }
    pub fn keys(kind: FileKind) -> &'static [KeyDoc];
    pub fn example(kind: FileKind) -> &'static str;  // 範例檔
}
```

`ConfigLoader` 以 `schema::keys` 判定不認得的鍵，並列出該位置可用的鍵（FR-MAN-029）；`schema` 子指令以同一份資料產生說明（IF-005、§9.9）。說明與實際接受的鍵因此出自同一個來源。

呼叫順序：`load_layout` → `load`。`load_layout` 把 `Layout::config_dir` → `load_local` → `Layout::new` 的順序寫在一處，套用、管理與查詢都呼叫它；初始化的來源目錄可能由參數指定，另以 `load_local` 與 `Layout::with_source` 建立（§4.16）。`layout` 在第 0 層，不能使用 `config` 的 `LocalSettings`，也不讀取檔案，所以 `Layout::new` 只接收 `source` 的值，只做文字的處理：以元件序列比較三個目錄，等於 home 或互相包含時回報 `layout.overlap`。欄位是私有的，其他 module 無法以 struct literal 建立 `source` 等於 `state` 之類的佈局，§5.2 的保留位置（A11）因此不會被繞過。文字比較看不出連結與 bind mount 造成的包含，依 §6.2 的位置鍵判定由初始化負責（§5.2、§4.16）。

**前置條件**：會寫入的子指令已取得鎖定（§6.7），讀到的檔案在指令結束前不會被其他 rosamta 程序改寫。預覽與查詢不取得鎖定，讀到的是當下的檔案。

**後置條件**：

- 讀取規則依 §5.3：UTF-8、略過 BOM、解析前把 CRLF 轉成 LF、不認得的鍵是錯誤並列出可用的鍵、名稱依 §5.3 的格式。
- 每個檔案經由 `FsObserve` 讀取並記錄觀測。manifest 與本機設定的文字與觀測保存在 `LoadedFile`，供 `ManifestService` 與初始化修改時確認版本（§6.3）。
- 本機設定不存在時為空；`profile.toml` 不存在時 `Profile` 為空；`modules/` 不存在時沒有使用者模組；`manifest.toml` 不存在是錯誤（§5.4）。
- `modules/` 依 §5.5 遞迴讀取所有 `*.toml`，其他副檔名略過。檔案依路徑排序後讀取，但結果與順序無關：同一模組在兩個檔案宣告是錯誤，不由順序決定。
- 內建輸出依 §5.4 與覆寫合併：以屬性為單位，`target` 的表格形式依平台合併；`removed = true` 的內建輸出不進入 `Manifest::get`，只列在 `removed_builtins`（§5.13）。
- 語法錯誤時，該檔案只回報語法錯誤，整個檔案不進入結果。語法正確時，每個輸出表格、模組宣告與 Profile 條件分別檢查，一個表格的錯誤不影響其他表格。有錯誤的輸出不進入 `Manifest`，但 `is_declared` 仍認得它的名稱。合併後的 `target` 依平台分開看，沒錯的平台另外留在 `broken_targets`，有錯的平台留空，讓同一次預檢仍能檢查它與其他輸出的碰撞（USE-004）。例如只有 `permissions` 不合法時，宣告的平台都留下；`target.windows` 寫錯時，Linux 與 macOS 仍留下。三個平台都沒有可用的 `target` 時不列入。
- 有任何錯誤時 `is_complete()` 為 `false`。套用與查詢依此決定是否繼續（§4.6、§4.9）。
- `target` 與 `source` 只檢查語法（`RawPath::parse`），三個平台的 `target` 都檢查。展開要用到目前主機的環境變數，由預檢處理（§4.6）。

**FR-MAN-004 的重複輸出診斷**：toml_edit 仍負責正式解析。manifest 無法解析時，以補充掃描找出重複的輸出宣告。掃描只建立名稱與來源位置的索引，結果不用於合併設定、產生計畫或寫入。做法如下：

1. 依 TOML 的詞法切分表格標頭、鍵與指定值。略過註解，辨識基本與字面字串、多行字串及逸出，追蹤陣列與 inline table 的括號，避免把值中的 `[outputs.x]` 認成表格。以同一套 TOML 鍵規則解碼每個路徑元件，帶引號的點留在同一個元件；記錄名稱在原檔的行與欄。
2. 依目前表格與 inline table 的範圍組成完整鍵路徑，對 `outputs` 底下的名稱分組。顯式表格如 `[outputs.same]`、`[outputs . "same"]`，以及指定整個輸出值的鍵如 `outputs.same = { … }`，依解碼後的名稱識別。以不同的點分屬性填入同一個輸出（如 `outputs.same.copy`、`outputs.same.target.linux`）只算一個定義。依 TOML 的表格定義規則區分可補上顯式標頭的隱含父表格、已由點分鍵定義的表格與已封閉的 inline table，只有重複定義輸出本身才納入這項診斷。
3. 保留正式解析器回報的重複位置與第一處宣告（可重解析第二處前的有效前綴補足）。以補充掃描加入其他已確認的位置，去除重複的診斷位置。宣告重複時繼續掃描至檔尾，不因單一名稱已重複而停止。每個重複名稱回報一次 `config.duplicate`，位置含第一次及其後每一處宣告，按原檔順序列出。可辨識的其他 TOML 語法問題仍用原解析診斷；掃描遇到無法可靠定位的語法時停止，保留原解析錯誤。一般重複屬性鍵或其他 TOML 語法錯誤沿用正式解析器的診斷。

**錯誤**：

| 代碼 | 情況 |
| --- | --- |
| `config.read-failed` | 讀取失敗，附作業系統的錯誤；或檔案、路徑中有連結（§6.1） |
| `config.not-utf8` | 無法以 UTF-8 解碼，指出所在的行 |
| `config.syntax` | TOML 語法錯誤 |
| `config.duplicate` | 重複的輸出、表格或鍵，列出每一處。重複輸出名稱另依上述掃描補足所有宣告位置（FR-MAN-004） |
| `config.unknown-key` | 不認得的鍵，列出該位置可用的鍵（FR-MAN-029） |
| `config.invalid-value` | 型別錯誤、名稱格式不符、`permissions` 超出範圍或不含擁有者的讀取位元（FR-MAN-015）、`target` 語法錯誤等 |
| `config.missing-key` | 缺少必要的鍵，例如 `[outputs.*]` 沒有 `target`，欄位宣告沒有 `type` |
| `config.source-choice` | `template` 與 `copy` 都有或都沒有 |
| `config.unknown-builtin` | `[builtin.*]` 的名稱不是內建輸出，列出相近的名稱（§5.4） |
| `config.builtin-name` | `[outputs.*]` 使用內建輸出的名稱，提示改用 `[builtin.*]` |
| `config.removed-with-properties` | `removed = true` 的表格有其他屬性（§5.13） |
| `config.duplicate-module` | 同一個模組在兩個檔案宣告，列出每一處（§5.5） |
| `config.invalid-field-decl` | 欄位宣告不合理：`options` 為空或重複、`min` 大於 `max`、`min`/`max` 用在不適用的型別等 |
| `config.missing-manifest` | 來源目錄沒有 `manifest.toml` |
| `profile.duplicate-rule-id` | `profile.toml` 中兩條規則的 `id` 相同，列出兩處的行（§5.7） |
| `layout.overlap` | 來源目錄、設定目錄或狀態目錄等於 home，或以元件序列比較時互相包含（§5.2） |

**隱藏的設計決定**：設定檔使用 TOML 與 toml_edit，其他 module 只看到 `RawValue`、`Located` 等本 module 的型別；BOM、換行與行號的對應；逐表格檢查的方式；找出重複輸出宣告位置的方式；內建資源的嵌入方式與合併演算法。

### 4.4 ValueResolver

**責任**：依四個覆寫層級決定每個欄位的值，保留值的來源，找出同一層級的重複設定（C2、FR-PRF-009–012）。

**介面**：

```rust
pub struct ValueResolver;

impl ValueResolver {
    pub fn resolve(config: &EffectiveConfig, host: &HostContext, local: &LocalSettings,
                   diags: &mut Diagnostics) -> ResolvedValues;
}

pub enum Layer { BuiltinDefault = 1, UserModule = 2, Profile = 3, Local = 4 }

pub struct ValueSource {
    pub layer: Layer,
    pub at: SourceLocation,     // 內建預設值為 Origin::Builtin
    pub rule: Option<RuleId>,   // Profile 層：是哪一個條件
}

/// Profile 條件的識別。id 是使用者給的名稱，在檔案前方插入新條件時不變；
/// declared_at 只是位置，會隨編輯改變。
pub struct RuleId { pub id: Option<String>, pub declared_at: SourceLocation }

/// 欄位私有，只由 ValueResolver 建立。
pub struct Resolved {
    value: Located<RawValue>,
    source: ValueSource,
    overridden: Vec<ValueSource>, // 被較高層級取代的較低層級設定，由高到低
}
impl Resolved {
    pub fn value(&self) -> &Located<RawValue>;
    pub fn source(&self) -> &ValueSource;
    pub fn overridden(&self) -> &[ValueSource];
}

pub struct ResolvedValues {
    values: BTreeMap<FieldRef, Resolved>,
    conflicted: BTreeSet<FieldRef>,   // 有同層重複的欄位
}
impl ResolvedValues {
    pub fn get(&self, field: &FieldRef) -> Option<&Resolved>;
    pub fn is_conflicted(&self, field: &FieldRef) -> bool;
    pub fn iter(&self) -> impl Iterator<Item = (&FieldRef, &Resolved)>;
}
```

C2 的 `Resolved` 同時包含值與來源。這裡另保留被較高層級取代的來源，供欄位查詢（§4.9）。條件原本以陣列索引識別，在檔案前方插入條件後，所有索引都會改變；改為 `RuleId` 後，有 `id` 的條件在 JSON 輸出中保持穩定（MNT-003、§9.6）。

**前置條件**：`config` 與 `local` 由 `ConfigLoader` 產生。`config` 不完整時仍可呼叫，結果只涵蓋讀到的部分。

**後置條件**：

- 層級 1 是內建模組欄位的 `default`；層級 2 是 `config.assignments`；層級 3 是 `matches` 成立的條件中的 `values`；層級 4 是 `local.values`。
- 每個欄位取有設定的最高層級。較高層級取代整個值，清單與對照表不合併：FR-PRF-010 以欄位為單位，合併清單需要另外定義刪除元素的寫法。
- 同一層級有兩個以上的設定時回報錯誤，列出每一處的檔案與行（FR-PRF-012）。該欄位記為 `conflicted`，不取這一層的值；`PreflightChecker` 因此不會再為它回報「缺少必填值」。
- 結果與檔名、模組名稱及條件的順序無關（FR-PRF-011）：同層重複是錯誤，不需要決定勝負。
- 引用未宣告的模組或欄位的設定也照樣解析，由 `PreflightChecker` 回報，這樣錯誤訊息可以列出名稱相近的欄位。
- 不檢查值的型別。未設定任何值的欄位不在結果中。

**錯誤**：`values.duplicate`（同層重複，FR-PRF-012）。

**隱藏的設計決定**：層級的順序與「整個值取代」的規則。

### 4.5 範本與原樣複製

`template` module 讀取範本與原樣複製的來源、編譯範本、取得欄位引用並渲染。MiniJinja 只出現在這個 module 內。

**介面**：

```rust
pub struct TemplateEngine { /* MiniJinja 的 Environment */ }

/// 渲染的資源上限（§2.3）。Default 為下列常數。
pub struct RenderLimits {
    pub fuel: u64,              // 每次渲染可執行的指令數，預設 10_000_000
    pub recursion_limit: usize, // macro 呼叫與巢狀區塊的深度，預設 100
    pub max_output_bytes: u64,  // 每個輸出的渲染結果，預設 16 MiB
}

impl TemplateEngine {
    pub fn new(limits: RenderLimits) -> Self;
    pub fn compile(&self, text: TemplateText, diags: &mut Diagnostics) -> Checked<CompiledTemplate>;
    /// 範本的全域名稱：host 與註冊的函式（§5.5 的模組名稱限制）。
    pub fn global_names() -> &'static [&'static str];
}

pub struct TemplateText { pub origin: Origin, pub text: String, pub observation: Option<Observation> }

pub struct CompiledTemplate { /* 中繼資料、引用、編譯結果 */ }

impl CompiledTemplate {
    pub fn meta(&self) -> &TemplateMeta;
    pub fn references(&self) -> &References;
    /// 引用了 modules 中不存在的模組、欄位或 host 屬性，附上所在的行（USE-003）。
    pub fn unknown_references(&self, modules: &ModuleSet) -> Vec<UnknownReference>;
    pub fn render(&self, values: &TemplateValues, diags: &mut Diagnostics) -> Checked<Vec<u8>>;
}

pub struct TemplateMeta {                    // §5.9
    pub program: Option<String>,             // C1 的 targetProgram
    pub format_version: Option<String>,      // C1 的 targetFormatVersion
    pub requires: BTreeMap<ModuleName, Located<Vec<u32>>>,
}

pub struct References {
    pub fields: BTreeSet<FieldRef>,          // theme.foreground 這類引用
    pub whole_modules: BTreeSet<ModuleName>, // 只出現模組名稱的引用（§2.3）
}
impl References {
    pub fn mentions_module(&self, m: &ModuleName) -> bool; // 有該模組的欄位，或整個模組
    pub fn mentions_field(&self, f: &FieldRef) -> bool;    // 有該欄位，或整個模組
}

/// 交給範本的值：每個模組的每個宣告欄位都有一項，選填欄位沒有值時為 None；
/// 另有 host 的作業系統、主機名稱與本機標籤。
pub struct TemplateValues { /* 模組 → 欄位 → Option<FieldValue>，以及 host */ }

pub struct SourceLoader<'a> { fs: &'a dyn FsObserve, layout: &'a Layout, engine: &'a TemplateEngine }

impl<'a> SourceLoader<'a> {
    pub fn new(fs: &'a dyn FsObserve, layout: &'a Layout, engine: &'a TemplateEngine) -> Self;
    /// 讀取並編譯範本，或讀取原樣複製的來源檔。
    /// budget_remaining 是整批記憶體預算剩下的額度，只限制原樣複製的來源；不需要時傳 None。
    pub fn load(&self, output: &OutputDefinition, budget_remaining: Option<u64>,
                diags: &mut Diagnostics) -> Checked<LoadedSource>;
    /// 只取得引用。原樣複製不開啟來源檔（04 A9），直接回傳空的引用。
    pub fn references(&self, output: &OutputDefinition, diags: &mut Diagnostics) -> Checked<References>;
}

pub enum LoadedSource {
    Template(CompiledTemplate),
    Verbatim { bytes: Vec<u8>, observation: Observation },
}
```

**前置條件**：`render` 的 `values` 已通過 `check_inputs`。`TemplateValues` 的建構函式是 `pub(crate)`，core 中只有 `check_inputs` 呼叫它，由 §11.3 的測試檢查；core 以外的程式無法建立它。

**後置條件**：

- `TemplateEngine::new` 從 `Environment::empty()` 開始，未定義的值為 `Strict`，不做 HTML 跳脫，保留結尾換行，只註冊下表的名稱（§2.3）。
- 渲染的變數：每個模組一個同名變數，值是它的欄位；另有 `host`。選填欄位沒有值時是 `none`（DATA-004）。
- `render` 的結果是渲染出的 UTF-8 位元組，不做其他轉換。原樣複製的 `bytes` 是來源檔的位元組（FR-TPL-006）。
- `render` 以 `limits.fuel` 與 `limits.recursion_limit` 設定 MiniJinja，結果寫入 `LimitedWriter`：寫入超過 `max_output_bytes` 時立刻失敗，不再繼續渲染。fuel 用完回報 `template.fuel-exhausted`，輸出超過上限回報 `template.output-too-large`，兩者都附範本路徑與 MiniJinja 停下時的行號；超過遞迴深度為 `template.render`。三種錯誤都只影響該輸出，`plan` 回傳 `Err`（§4.12）。
- 範本與原樣複製的來源都從來源目錄的 handle 走訪讀取（§6.1），以 `FsObserve::read_file` 指定大小上限：範本 4 MiB（`MAX_TEMPLATE_BYTES`），原樣複製 16 MiB（`MAX_VERBATIM_BYTES`）。超過時回報 `template.read-failed`，附上限與檔案大小，不讀入內容。`builtin:` 範本取自 `BuiltinTemplate::text`，不讀檔案。
- `budget_remaining` 為 `Some(r)` 時，原樣複製的來源以 `min(MAX_VERBATIM_BYTES, r)` 作為 `read_file` 的 `max_bytes`。回傳 `TooLarge` 時依它附的檔案大小區分：超過 16 MiB 回報 `template.read-failed`；未超過 16 MiB、但超過 `r` 時回報 `plan.budget-exceeded`，附該來源的路徑、大小與剩下的額度，不讀入內容。呼叫端據此停止載入後續的來源（§4.15）。範本不受 `budget_remaining` 限制：範本文字編譯後不留作期望內容，渲染結果由 `Planner::plan` 計入預算（§4.12）。為 `None` 時只有單檔上限，供不需要整批預算的呼叫端使用，例如查詢單一輸出。
- 引用依 §2.3 從 `undeclared_variables(true)` 取得：去掉全域名稱後，第一段是模組；有第二段時記為欄位引用，更深的部分（例如 `shellrc.env.EDITOR` 的 `EDITOR`）不再細分；只有第一段時記為整個模組。

範本可用的名稱。這是範本語言的公開介面，同一個 major 版本內只增不減，每一個都有回歸測試（MNT-001）：

| 名稱 | 種類 | 說明 |
| --- | --- | --- |
| `host.os` | 變數 | `"linux"`、`"macos"` 或 `"windows"` |
| `host.hostname` | 變數 | 主機名稱（IF-011） |
| `host.tags` | 變數 | 本機設定的標籤，依名稱排序 |
| `rgb(color)` | 函式 | 色碼的 R、G、B，0–255 的整數清單（FR-TPL-007） |
| `rgb_unit(color)` | 函式 | 色碼的 R、G、B，0–1 的小數清單（FR-TPL-008） |
| `none` | 測試 | 選填欄位沒有值（§2.3） |
| `lower`、`upper` | 過濾器 | 轉成小寫、大寫 |
| `replace(old, new)` | 過濾器 | 取代所有出現處 |
| `split(sep)`、`join(sep)` | 過濾器 | 切開字串、以分隔字串連接清單 |
| `items` | 過濾器 | 對照表轉成依名稱排序的（名稱，值）清單 |
| `length` | 過濾器 | 字串、清單或對照表的長度 |
| `tojson` | 過濾器 | JSON 表示。控制字元（含 U+007F）一律寫成 `\uXXXX`，字串的結果因此也是合法的 TOML 字串 |
| `sh_quote` | 過濾器 | POSIX shell 的單引號寫法 |
| `ps_quote` | 過濾器 | PowerShell 的單引號寫法 |

`host` 不提供 home 與環境變數：範本的輸出依主機改變的部分越少，預覽越容易預期；需要時可在之後的 minor 版本加入，不破壞相容性。

**`include` 不開放**：第一版的範本不能載入其他範本。`include`、`import`、`from` 與 `extends` 經由 loader 時一律失敗，訊息說明第一版不支援，並提示把共用的內容寫進同一個範本。理由：

- 開放後，引用分析要自行展開被載入的範本（§2.3）。範本名稱可以是變數，無法靜態展開，FR-QRY-004 就無法保證。
- 內建範本彼此獨立，不需要共用片段；使用者的範本可以用 `{% macro %}` 在同一個檔案中重複使用。
- 之後加入 `include` 不影響既有的範本。

loader 在渲染時才被呼叫，所以本次沒有執行到的分支中的 `include` 不會被發現，到了會執行的主機才回報。

**USE-003 的位置與提示**：

- 編譯與渲染的錯誤取 MiniJinja 錯誤中的範本名稱、行號與原因，範本名稱換成 `Origin`。
- 字串沒有結束時，MiniJinja 的錯誤指向檔案結尾（§2.3）。錯誤是語法錯誤、且行號是最後一行時，rosamta 掃描 `{{ }}` 與 `{% %}` 中的引號，找到沒有結束的字串，補上它開始的行號。
- `unknown_references` 的結果沒有位置（§2.3）。rosamta 在範本的 `{{ }}` 與 `{% %}` 中搜尋這個路徑的寫法，例如 `theme.forground` 或中間有空白的 `theme . forground`，列出每一個出現的行。找不到時只列範本路徑。不使用 MiniJinja `unstable_machinery` 的語法樹：它的 span 不是穩定的 API。
- 提示依錯誤種類產生：不存在的欄位或模組，列出編輯距離 2 以內的名稱，沒有時列出該模組的所有欄位；語法錯誤，依 MiniJinja 的錯誤種類給固定的提示，例如補上對應的 `{% endif %}`；未註冊的函式、過濾器或測試，列出上表中名稱相近的項目。

**錯誤**：

| 代碼 | 情況 |
| --- | --- |
| `template.read-failed` | 讀取來源失敗、來源不是一般檔案、超過大小上限，或路徑中有連結（§6.1、A9） |
| `template.not-utf8` | 範本不是 UTF-8。原樣複製沒有這項限制 |
| `template.meta` | 中繼資料的 TOML 有錯，行號對應範本的實際行 |
| `template.syntax` | 範本語法錯誤 |
| `template.render` | 渲染時的錯誤，例如未定義的值、`rgb` 收到不是色碼的字串、超過遞迴深度 |
| `template.fuel-exhausted` | 渲染執行的指令數超過 `RenderLimits::fuel`，多半是沒有結束條件的迴圈 |
| `template.output-too-large` | 渲染結果超過 `RenderLimits::max_output_bytes`（16 MiB） |
| `template.include` | 使用了 `include`、`import`、`from` 或 `extends` |
| `template.unknown-reference` | 引用了不存在的模組、欄位或 `host` 屬性（由 `PreflightChecker` 依 `unknown_references` 回報） |
| `plan.budget-exceeded` | 原樣複製的來源未超過 16 MiB，但超過 `budget_remaining`（§4.12） |

**隱藏的設計決定**：範本引擎是 MiniJinja 與它的設定，包括 fuel 與遞迴深度如何對應到 MiniJinja 的 API；引用的取得方式與路徑的切法；錯誤位置的補充方式；`include` 的處理。換掉範本引擎時，只要保留上表的名稱與語法，其他 module 不受影響。

### 4.6 PreflightChecker

**責任**：寫入前檢查整批輸入與計畫，收集所有不通過的檢查（FR-PLN-007、USE-004）。只檢查，不寫入，也不決定 exit code。

**介面**：

```rust
pub struct AnalysisContext<'a> {
    pub host: &'a HostContext,
    pub layout: &'a Layout,
    pub local: &'a LocalSettings,
    pub config: &'a EffectiveConfig,
    pub values: &'a ResolvedValues,
    pub enabled: &'a EnabledOutputs,
    pub sources: &'a BTreeMap<OutputName, LoadedSource>, // 啟用輸出中成功載入的來源
    pub state: &'a StateLoadResult,
}

pub struct PreflightChecker;

impl PreflightChecker {
    /// 第一階段：不需要觀測目標的檢查。全部通過時回傳交給範本的值。
    pub fn check_inputs(ctx: &AnalysisContext, diags: &mut Diagnostics) -> Checked<TemplateValues>;
    /// 第二階段：目標路徑的碰撞與保留位置。
    pub fn check_targets(ctx: &AnalysisContext, targets: &TargetSet, diags: &mut Diagnostics) -> Checked<()>;
    /// 第三階段：依計畫中觀測到的目標與來源。
    pub fn check_plan(ctx: &AnalysisContext, plan: &ApplyPlan, diags: &mut Diagnostics) -> Checked<()>;
}
```

`TargetSet` 與 `ApplyPlan` 由 `Planner` 產生（§4.12）。`TargetSet` 是每個啟用輸出在目前平台的目標，包含正規化後的路徑、位置鍵（§6.2）與 `target` 的宣告位置，以及保留位置的位置鍵；它不需要渲染，欄位值有錯時也能建立。

**前置條件**：每個階段的輸入都已產生。`ApplyService` 依序呼叫：`check_inputs` 與 `check_targets` 都會執行，不因前者失敗而略過；兩者都通過才渲染並建立計畫，再呼叫 `check_plan`。如此 USE-004 的三種錯誤（欄位值、目標碰撞、manifest 屬性）會在同一次回報（§4.15）。

**後置條件**：每個階段都執行該階段的所有檢查，不在第一個錯誤停止。已經由前面的步驟回報的問題不重複回報，例如 `ConfigLoader` 回報過的檔案，或 `conflicted` 的欄位。

| 階段 | 檢查 | 需求 | 代碼 |
| --- | --- | --- | --- |
| 輸入 | 狀態檔損毀或由較新的版本寫入（§5.10） | REL-004 | `preflight.state` |
| 輸入 | 使用者模組的名稱與內建模組或範本的全域名稱相同（§5.5） | FR-MOD-004 | `preflight.module-name` |
| 輸入 | 設定值引用未宣告的模組或欄位，列出相近的名稱（§5.5） | FR-PLN-008 | `preflight.unknown-field` |
| 輸入 | 每一個設定值都符合欄位的型別、範圍與格式，包括不成立的 Profile 條件中的值 | FR-PLN-008、DATA-001 | `preflight.invalid-value` |
| 輸入 | 必填欄位有最終值；缺少時指出欄位宣告所在的檔案（04 §2） | FR-PLN-008 | `preflight.missing-value` |
| 輸入 | Profile 的 `enable` 列出不存在的輸出（警告，§5.7） | — | `preflight.unknown-output` |
| 輸入 | 啟用的輸出有目前平台的 `target` | FR-MAN-008 | `preflight.no-target` |
| 輸入 | 啟用輸出的 `target` 能展開，結果在 home 內（§6.1），包括 `Manifest::broken_targets` 中的輸出（§4.3） | FR-MAN-009、FR-MAN-010 | `preflight.target-path` |
| 輸入 | 啟用輸出的來源都已載入、編譯。錯誤由 `SourceLoader::load` 回報（§4.5），這裡只確認每個啟用輸出都在 `sources` 中 | FR-PLN-007、USE-003 | `template.*` |
| 輸入 | 範本的 `requires` 與模組的格式版本相容（§5.9） | FR-TPL-005 | `preflight.incompatible-template` |
| 輸入 | 範本沒有引用不存在的模組、欄位或 `host` 屬性，包括不會執行的分支（§2.3） | USE-003 | `template.unknown-reference` |
| 目標 | 兩個輸出的位置鍵相同，或一個是另一個的前段，列出每個輸出的名稱與 `target` 的位置 | FR-PLN-009、FR-PLN-010 | `preflight.collision` |
| 目標 | 目標位於保留位置、是保留目錄的上層，或檔名含 `.rosamta-tmp.`（§5.2） | FR-PLN-007、DATA-005 | `preflight.reserved` |
| 目標 | 目標的某一層上層目錄是連結（§6.1） | DC-002、SEC-002 | `preflight.linked-parent` |
| 目標 | 走訪目標的上層目錄失敗，例如權限不足（§4.12） | FR-PLN-007 | `preflight.target-path` |
| 計畫 | 必須操作的目標或來源的類型不受支援（04 §3.1、§4.12） | FR-PLN-007、DC-003 | `preflight.unsupported-type` |
| 計畫 | 要建立的目標，某一層上層存在但不是目錄（`Missing` 的 `blocker`），而且不是本批要刪除的舊輸出：未受管理的檔案、保留的舊輸出或連結。列出那一層的路徑與類型（§4.12） | FR-PLN-007、DC-003 | `target.ancestor-not-dir` |
| 計畫 | 要接管的連結與狀態目錄不在同一個檔案系統（§6.5） | SEC-002 | `preflight.backup-device` |
| 計畫 | 整批的期望內容與預覽保留的目前內容超過 `PlanBudget`（256 MiB），列出最大的幾個輸出。`SourceLoader::load` 與 `Planner::plan` 共用同一份預算：`ApplyService` 第 4 步載入原樣複製的來源時，以剩下的額度呼叫 `SourceLoader::load`，超過時由它回報（§4.5）；其餘由 `Planner::plan` 從已用量接著累計時回報（§4.12、§4.15） | USE-001 | `plan.budget-exceeded` |
| 計畫 | `--overwrite`、`--accept`、`--delete-modified` 指定的路徑不在計畫中（錯誤），或不是 drift 衝突、已修改的舊輸出（警告）。由 `Planner::plan` 比對時回報（§4.12） | FR-DRF-005、FR-DRF-006、FR-DRF-014 | `choices.unknown-target`、`choices.no-conflict` |

嚴格模式的 drift 衝突不屬於預檢，由 `ApplyService` 的模式檢查處理（04 §2、§4.15）。

`check_inputs` 檢查所有層級的值，而不只是最終值：值的型別與主機無關，在一台主機上被覆寫的錯誤值，到了另一台主機仍會出錯，因此在每台主機都回報。必填的檢查只看最終值。

**錯誤**：上表的代碼。`check_inputs` 有任何錯誤時回傳 `Err`，否則回傳 `TemplateValues`；其他兩個階段同樣以 `Checked<()>` 表示是否通過。

**隱藏的設計決定**：檢查的順序與分組；名稱相近的判定方式（編輯距離）；如何避免重複回報。

### 4.7 TomlEditor

**責任**：以保留格式的方式修改 TOML 設定檔（FR-MAN-030），供 `ManifestService` 與初始化使用。只處理文字，不讀寫檔案，也不知道設定的意義。

**介面**（`docedit`）：

```rust
pub struct TomlEditor { /* toml_edit 的文件、換行方式、是否有 BOM */ }

pub enum EditValue {
    String(String), Integer(i64), Float(f64), Bool(bool),
    Array(Vec<EditValue>), InlineTable(Vec<(String, EditValue)>),
}

impl TomlEditor {
    /// 混用 LF 與 CRLF 時拒絕（§5.3）。
    pub fn parse(text: &str, origin: &Origin, diags: &mut Diagnostics) -> Checked<Self>;
    pub fn get(&self, path: &[&str]) -> Option<EditValue>;
    pub fn has_table(&self, path: &[&str]) -> bool;
    /// 設定值；表格不存在時建立。
    pub fn set(&mut self, path: &[&str], value: EditValue);
    pub fn remove(&mut self, path: &[&str]) -> bool;
    /// 移除整個表格，連同緊接在上方的註解（§5.3）。
    pub fn remove_table(&mut self, path: &[&str]) -> bool;
    /// 還原換行方式與 BOM 後的完整文字。
    pub fn to_text(&self) -> String;
}
```

`path` 是鍵的序列，例如 `["outputs", "nvim", "target", "linux"]`。

**後置條件**：§5.3 的編輯規則全部在這裡實作：修改值時沿用原值的 decor；修改 inline table 中的鍵時維持 inline table；CRLF 的檔案先轉成 LF 再轉回；保留 BOM；新增的鍵沿用同一表格最後一個鍵的縮排；新增的表格加在檔案結尾，前面空一行；移除表格時一併移除上方的註解。`to_text` 與原文相比，只有被修改的鍵、表格所在的行不同。pilot P4 的案例改寫成這個型別的單元測試。

**錯誤**：`config.mixed-line-endings`（混用換行，指出第一個不同的行）；`config.syntax`（無法解析）。

**隱藏的設計決定**：toml_edit 的 decor 與表格位置的處理，以及 §5.3 第 3、4 點的換行與縮排規則。

### 4.8 ManifestService

**責任**：納入管理、修改輸出屬性、停止管理（FR-MAN-023–025），只修改這次操作涉及的部分（FR-MAN-030）。不改動任何目標檔。

**介面**（`manage`）：

```rust
pub struct ManifestService<'a> {
    fs: &'a dyn FsMutate, host: &'a HostContext, layout: &'a Layout,
    state: &'a StateStore<'a>, sync: &'a dyn SyncHook,
}

impl<'a> ManifestService<'a> {
    pub fn new(fs: &'a dyn FsMutate, host: &'a HostContext, layout: &'a Layout,
               state: &'a StateStore<'a>, sync: &'a dyn SyncHook) -> Self;
    pub fn add(&self, lock: &WriteLock, req: AddRequest, diags: &mut Diagnostics)
        -> Checked<OperationResult>;
    pub fn update(&self, lock: &WriteLock, name: &OutputName, patch: OutputPropertyPatch,
                  diags: &mut Diagnostics) -> Checked<OperationResult>;
    pub fn forget(&self, lock: &WriteLock, name: &OutputName, diags: &mut Diagnostics)
        -> Checked<OperationResult>;
}

pub struct AddRequest {
    pub target: PathBuf,            // 絕對路徑；相對路徑由執行檔依工作目錄轉換
    pub name: Option<OutputName>,   // 未指定時由檔名產生
}

pub enum PatchValue<T> { Keep, Set(T), Reset }   // Reset：使用者輸出移除該鍵；內建輸出回到內建值

pub struct OutputPropertyPatch {
    pub source: PatchValue<SourceSpec>,
    pub target: Vec<(Option<Platform>, PatchValue<RawPath>)>, // None 表示三個平台
    pub ownership: PatchValue<Ownership>,
    pub permissions: PatchValue<Permissions>,
    pub takeover: PatchValue<bool>,
}

pub struct OperationResult {
    pub output: OutputName,
    pub changes: Vec<FileChange>,   // 建立或修改的檔案，例如來源副本、manifest、狀態檔
    pub unchanged: bool,            // 指定的值與現況相同，沒有寫入
}
```

**共同的前置條件**：已取得鎖定。manifest 能完整載入，沒有任何錯誤：toml_edit 無法編輯有語法錯誤的檔案，而在有錯的 manifest 上修改，結果是否正確也無法確認。其他設定檔的錯誤不影響管理指令。

**共同的後置條件**：

- 每個方法先以 `lock.bind(fs)` 取得 `BoundFs`，所有寫入都經由它（§4.10）；`bind` 失敗時不改動任何檔案。
- 每個方法以子指令名稱開啟一個 `TempJournal`，來源副本、manifest 與狀態檔的暫存檔都由它的 `stage` 取得，結束時呼叫 `finish`。中止後留在來源目錄的暫存檔，由下一個寫入的指令依 journal 清除（§4.13）。
- manifest 經由 `TomlEditor` 修改，再以 `parse_manifest` 解析修改後的文字；有錯誤時不寫入。這樣指令不會寫出自己無法讀取的 manifest。
- manifest 依 §6.3 以「取代」寫入，被取代的必須是載入時的版本；使用者在指令執行期間修改了 manifest 時，指令失敗，保留使用者的版本。
- 不改動任何目標檔。

**add**（FR-MAN-023）：

1. 依 §6.1 把 `target` 轉成 `HomePath`。它必須在 home 內、不在保留位置（§5.2），而且是一般檔案，路徑中沒有連結。
2. 任何有效輸出（包括內建輸出）在目前平台的目標與它的位置鍵相同時失敗，回報該輸出的名稱。
3. 名稱：使用 `req.name`；未指定時取檔名，去掉開頭的 `.`，把不符合輸出名稱格式的字元換成 `-`，合併連續的 `-` 並去掉頭尾的 `-`，例如 `.gitconfig` 為 `gitconfig`、`init.lua` 為 `init-lua`；結果為空時用 `file`。名稱已被使用者輸出、內建輸出或已移除的內建輸出使用時，產生的名稱依序加上 `-2`、`-3`，到 `-99` 仍被占用就失敗；指定的名稱被占用時直接失敗。
4. 經由 `FsObserve::read_file` 讀取目標的內容並記錄觀測，依 §5.4 在 `files/` 下以「建立」寫入副本，需要時建立上層目錄。預定位置被占用時，包括在最後一次確認後才被占用，改用下一個名稱（§6.3）。
5. 在 manifest 結尾新增 `[outputs.<名稱>]`，寫入 `copy` 與目前平台的 `target.<平台>`，路徑以 `~/` 開頭、以 `/` 分隔。只寫目前平台：檔案只在這個平台確認過，其他平台的路徑可能不同；在其他平台啟用時，FR-MAN-008 會指出缺少的目標路徑。
6. 取代 manifest。失敗時依 §6.3 刪除本次建立的副本。

結果列出副本與 manifest。輸出不會自動啟用，回報提示在 Profile 中啟用；啟用後，目標與副本相同，依 FR-MAN-021 直接納管，動作為「不變」。

**update**（FR-MAN-024）：

1. 使用者輸出修改 `[outputs.<名稱>]`；未移除的內建輸出修改或新增 `[builtin.<名稱>]`，只寫入這次指定的屬性。已移除的內建輸出、不存在的輸出都失敗，後者列出相近的名稱。
2. 新的值依 §5.4 檢查：`permissions` 的範圍與擁有者的讀取位元（FR-MAN-015）、`target` 與來源路徑的語法。
3. 設定 `source` 時，寫入 `template` 或 `copy`，並移除同一表格中的另一個。
4. 設定所有平台的 `target` 時寫成字串；設定單一平台時寫成 `target.<平台>`。原本是字串形式而只改一個平台時，改寫成表格形式，其他兩個平台沿用原字串，三個平台的結果才與修改前一致（只有指定的平台改變）。
5. `Reset`：使用者輸出移除該鍵，回到 §5.4 的預設值；內建輸出移除覆寫中的該鍵，回到內建宣告。`[builtin.*]` 因此變空時，移除整個表格。使用者輸出不能 `Reset` 必要的 `target` 與來源。
6. 修改後的文字與原文相同時不寫入，`unchanged` 為 `true`。

**forget**（FR-MAN-025）依 §5.13 的三個步驟：

1. 載入狀態檔。損毀時失敗，不改動任何檔案（REL-004）。找出這個輸出的所有紀錄：
   - 名稱相同的紀錄。同一個輸出可能有兩筆紀錄（§5.10）。
   - 輸出仍在 manifest 中、有目前平台的目標時，位置鍵與該目標相同（§6.2）、名稱不屬於 manifest 中其他輸出的紀錄。輸出改名後，保留的項目不改紀錄（§4.12），紀錄可能仍是舊名稱；只以名稱比對會漏掉它，manifest 移除後它就成為清除項目，未修改的檔案會被刪除，違反 FR-MAN-025。目標無法展開或走訪失敗時，指令失敗，不改動任何檔案。
2. 有紀錄、而且有任何一筆沒有 `forget_pending` 或名稱不同時，全部加上 `forget_pending`，名稱改成這個輸出的名稱，提交狀態檔。這樣第 3 步之後中止時，再次執行能以名稱找到這些紀錄。
3. 輸出仍在 manifest 中時：使用者輸出移除 `[outputs.<名稱>]` 與上方的註解；內建輸出把 `[builtin.<名稱>]` 改成只有 `removed = true`，原有的其他屬性一併移除。取代 manifest。
4. 有紀錄時，刪除這些紀錄，提交狀態檔。

輸出不在 manifest 中，但有帶 `forget_pending` 的紀錄時，表示上次在第 3 步之後中止，只執行第 4 步。輸出不在 manifest 中也沒有紀錄時失敗。狀態檔的寫入依 `StateStore` 的提交規則（§4.11），被取代的必須是第 1 步載入的版本。

**錯誤**：

| 代碼 | 情況 |
| --- | --- |
| `manage.manifest-invalid` | manifest 有錯誤，附上載入時的診斷 |
| `manage.not-in-home`、`manage.reserved` | 納入的路徑不在 home 內，或位於保留位置 |
| `manage.not-regular-file` | 納入的路徑不存在、不是一般檔案，或路徑中有連結 |
| `manage.already-managed` | 已有輸出以這個路徑為目標 |
| `manage.name-taken` | 指定的名稱已被使用，或產生的名稱到 `-99` 仍被占用 |
| `manage.copy-location` | 來源副本的名稱到 `-99` 仍被占用 |
| `manage.unknown-output` | 沒有這個輸出，列出相近的名稱 |
| `manage.target-unavailable` | 停止管理時，輸出目前平台的目標無法展開或走訪失敗，無法找出舊名稱的紀錄 |
| `manage.builtin-removed` | 修改已移除的內建輸出，提示先刪除 `[builtin.*]` 表格 |
| `manage.invalid-patch` | 修改的值不合法，或 `Reset` 必要的屬性 |
| `manage.concurrent-edit` | manifest 或狀態檔在指令執行期間被修改 |
| `manage.write-failed` | 寫入失敗，附作業系統的錯誤；說明已建立的副本是否已刪除 |
| `config.mixed-line-endings`、`preflight.state` | 見 §4.7、§4.6 |

**隱藏的設計決定**：輸出名稱與來源副本名稱的產生規則；寫入的順序與失敗時的處理；停止管理的三個步驟。

### 4.9 QueryService

**責任**：唯讀的查詢：列出輸出（FR-MAN-026）、依模組或欄位找出引用的輸出（FR-QRY-001、FR-QRY-002、FR-QRY-004）、說明輸出的來源與引用（FR-QRY-003），以及欄位的最終值與來源（FR-PRF-013）。不寫入任何檔案（FR-QRY-006）。

**介面**（`query`）：

```rust
pub struct QueryService<'a> {
    fs: &'a dyn FsObserve, host: &'a HostContext, layout: &'a Layout,
    config: &'a EffectiveConfig, local: &'a LocalSettings,
    values: &'a ResolvedValues, sources: &'a SourceLoader<'a>,
}

impl<'a> QueryService<'a> {
    pub fn new(/* 同上的欄位 */) -> Self;
    pub fn list_outputs(&self, diags: &mut Diagnostics) -> Vec<OutputListing>;
    pub fn find_outputs(&self, query: &RefQuery, diags: &mut Diagnostics) -> Checked<FindResult>;
    pub fn describe_output(&self, key: &OutputKey, diags: &mut Diagnostics) -> Checked<Vec<OutputDescription>>;
    pub fn describe_value(&self, field: &FieldRef, diags: &mut Diagnostics) -> Checked<ResolvedValueDescription>;
}

pub enum RefQuery { Module(ModuleName), Field(FieldRef) }
pub enum OutputKey { Name(OutputName), Path(PathBuf) } // Path 為絕對路徑

pub struct OutputSummary {
    pub name: OutputName,
    pub target: TargetDisplay,  // 目前平台展開後的路徑；沒有目前平台的 target，或無法展開時說明原因
    pub enabled: bool,
}

pub struct OutputListing {
    pub summary: OutputSummary,
    pub kind: ListingKind,               // 使用者、內建、覆寫過的內建、已移除的內建
    pub source: Option<SourceSpec>,      // 已移除的內建輸出為 None
    pub ownership: Option<Ownership>,
    pub permissions: Option<Permissions>,
    pub takeover: Option<bool>,
    pub enabled_by: Vec<SourceLocation>, // 啟用它的條件
}

pub struct FindResult {
    pub outputs: Vec<OutputSummary>,      // 引用該模組或欄位的輸出
    pub undetermined: Vec<OutputSummary>, // 無法讀取或編譯範本，無法判定的輸出
}

pub struct OutputDescription {
    pub summary: OutputSummary,
    pub source: SourceSpec,
    pub references: References,           // 原樣複製為空
}

pub struct ResolvedValueDescription {
    pub field: FieldRef,
    pub declared_at: SourceLocation,
    pub value: Option<Located<RawValue>>, // 選填欄位在四個層級都沒有值時為 None
    pub source: Option<ValueSource>,
    pub overridden: Vec<ValueSource>,
}
```

**前置條件**：`config.is_complete()` 為 `true`；否則執行檔不建立 `QueryService`，只回報載入的錯誤，回傳 `1`。設定不完整時，查詢結果可能漏掉輸出或值的來源，FR-QRY-004 不允許這種結果被當成完整的答案。不取得鎖定（§6.7）。

**後置條件**：

- `list_outputs` 列出所有有效輸出與已移除的內建輸出，依名稱排序；未啟用的輸出也列出（FR-MAN-026）。
- `find_outputs` 對有效 manifest 中的**每一個**輸出取得引用，不論是否啟用、是否有目前平台的目標（FR-QRY-004）。原樣複製不開啟來源檔。範本無法讀取或編譯時，該輸出列在 `undetermined`，並回報錯誤，結果不會被當成完整的答案。模組或欄位沒有宣告時失敗。
- `describe_output` 以名稱查詢時回傳一項。以路徑查詢時，把路徑依 §6.1 轉成 home 內的路徑，再依 §6.2 的位置鍵與每個輸出在目前平台的目標比較，列出所有相符的輸出（碰撞時可能不只一個）；沒有相符的輸出時失敗。比較時走訪目錄但不開啟檔案。
- `describe_value` 回傳 `ValueResolver` 的結果與欄位宣告的位置。欄位在同一層級重複時，回報 `values.duplicate` 的錯誤，不給最終值。
- 只持有 `FsObserve`，編譯期就無法呼叫寫入或鎖定的方法（FR-QRY-006）；不清理殘留檔案（§6.5）。

**錯誤**：`query.unknown-module`、`query.unknown-field`、`query.unknown-output`（列出相近的名稱）、`query.no-match`（沒有輸出以該路徑為目標）、`query.path`（路徑不在 home 內或無法轉換），以及 §4.5 的 `template.*`。

**隱藏的設計決定**：路徑查詢的比對方式；引用無法判定時的處理。

### 4.10 檔案系統 trait、鎖定與同步點

`ports` module 定義檔案系統的四個 trait、觀測與位置鍵的型別、鎖定與綁定，以及同步點。平台的實作在 `rosamta-platform`（§3.3），core 只認得這裡的型別。

**檔案身分與觀測**：

```rust
/// 一次執行內有效的檔案身分（ASM-04）：Linux 與 macOS 為 st_dev 加 st_ino，Windows 為 volume 序號加 128 位元 file ID。
pub struct FileId { /* 由 platform 建立 */ }
impl FileId {
    /// 寫進狀態檔的部分（§5.10）：Linux 與 macOS 不含 st_dev（ASM-15）。
    pub fn persistent(&self) -> PersistentId;
    /// 是否在同一個檔案系統（§6.5 連結的接管）。
    pub fn same_device(&self, other: &FileId) -> bool;
}
pub struct PersistentId { pub volume: Option<u64>, pub file: u128 }

pub struct Sha256([u8; 32]);
pub struct Version { pub sha256: Sha256, pub mode: Option<u32> } // mode 只在 Linux 與 macOS 有值，是實際的權限位元

pub enum EntryKind { Regular, Directory, Symlink, Other(OtherKind) }
pub enum OtherKind { Fifo, Device, Socket, ReparsePoint } // ReparsePoint：IO_REPARSE_TAG_SYMLINK 以外（§6.3）

/// §6.3 的觀測。
pub struct Observation {
    pub at: HomePath,
    pub parents: Vec<FileId>, // home 之下到父目錄，已存在的每一層
    pub entry: EntryState,
}
pub enum EntryState {
    /// 目標不存在。parents 比路徑的層數少時，表示上層目錄也不存在。
    /// blocker：第一個不存在的層之前，有一層存在但不是目錄（也不是連結）。
    Missing { blocker: Option<(HomePath, EntryKind)> },
    /// version 只有一般檔案才有。
    Present { kind: EntryKind, id: FileId, version: Option<Version> },
}

pub struct FileInspection { pub observation: Observation, pub content: Option<Vec<u8>> }
/// 一般檔案的內容是否保留在結果中。Keep 時檔案超過 max_bytes 以 FsErrorKind::TooLarge 失敗，不讀入內容。
pub enum Content { Keep { max_bytes: u64 }, Discard }

pub struct DirEntry { pub name: String, pub kind: EntryKind }

/// 目錄樹的清單（§4.16 撤回來源目錄）：根目錄之下的每個項目，不跟隨連結。
pub struct TreeListing { pub root: Observation, pub entries: BTreeMap<String, TreeEntry> } // 以 / 分隔的相對路徑為鍵
pub struct TreeEntry {
    pub kind: EntryKind, pub id: FileId, pub size: u64,
    pub modified: SystemTime,   // 修改時間
    pub changed: SystemTime,    // 狀態變更時間：Linux、macOS 的 st_ctime，Windows 的 ChangeTime
}
impl TreeListing {
    /// 兩份清單中不同的相對路徑：只出現在一邊，或類型、身分、大小、兩個時間任一項不同。
    pub fn differences(&self, other: &TreeListing) -> Vec<String>;
}

/// 管理與初始化回報的檔案變更（§4.8、§4.16）。
pub struct FileChange { pub at: HomePath, pub kind: ChangeKind }
pub enum ChangeKind { Created, Modified, Removed }
```

`Observation` 只能由檔案系統的 trait 產生，或由 `ports` module 依已有的觀測推導，例如「本批建立的目錄」（見下方的綁定操作）。§5.11 的判定以它為輸入，單元測試以 `pub(crate)` 的建構函式直接建立（§8.1）。

**位置鍵**（§6.2）：

```rust
pub struct LocationKey { /* 已存在部分的身分，以及其後的名稱 */ }
pub enum Relation { Same, Ancestor, Descendant, Unrelated }
impl LocationKey {
    pub fn relation(&self, other: &LocationKey) -> Relation;
}
```

`relation` 依 §6.2 判定：兩者最深的已存在元件身分相同，而且其後的名稱相同時為 `Same`；一個位於另一個之內時為 `Ancestor` 或 `Descendant`。名稱是否轉成小寫，在建立位置鍵時依目錄是否區分大小寫決定，比較時不再處理。

**介面**：檔案系統依使用者分成四個 trait（ISP）。

```rust
/// 唯讀的觀測：走訪不跟隨連結（§6.1），沒有寫入與鎖定的能力。
pub trait FsObserve {
    fn inspect(&self, at: &HomePath, content: Content) -> Result<FileInspection, FsError>;
    fn list_dir(&self, at: &HomePath) -> Result<Vec<DirEntry>, FsError>;
    fn location_key(&self, at: &HomePath) -> Result<LocationKey, FsError>;
    fn case_sensitive(&self, dir: &HomePath) -> Result<bool, FsError>;
    /// home 目錄本身的身分。HomePath 不能表示 home，Observation::parents 也不含 home，所以另設這個方法。
    /// platform 的實作在啟動時已開啟並持有 home 的 handle（§6.1），回傳這個 handle 的身分。
    fn home_id(&self) -> Result<FileId, FsError>;
    /// 走訪 at 之下的整個目錄樹。走訪經由從 home 起持有的 handle，結束時依 §6.3 步驟 4 確認路徑仍通往 at。
    fn list_tree(&self, at: &HomePath) -> Result<TreeListing, FsError>;
    /// 讀取一般檔案的綁定版本：prepare 走訪並核對類型，execute 經由持有的 handle 開檔讀取，
    /// confirm 重新走訪（§6.3）。其他類型以 FsErrorKind::NotRegular 失敗。
    /// 檔案超過 max_bytes 時，execute 以 FsErrorKind::TooLarge 失敗，不讀入內容。
    fn prepare_read<'a>(&'a self, at: &HomePath, max_bytes: u64) -> Result<Box<dyn Prepared<'a> + 'a>, FsError>;
    /// prepare_read 的三次呼叫連續執行，中間沒有同步點。confirm 沒有附上內容時以 FsErrorKind::Io 失敗：
    /// 空檔的內容是 Some(vec![])，None 表示 adapter 違反讀取的後置條件，不能當成空檔。
    fn read_file(&self, at: &HomePath, max_bytes: u64) -> Result<(Vec<u8>, Observation), FsError> { /* … */ }
}

/// 不寫入的指令探測鎖定的狀態（§6.7）。不建立狀態目錄，也不建立鎖定檔。
pub trait FsLockProbe {
    fn probe(&self, state_dir: &HomePath) -> Result<LockProbe, FsError>;
}
pub enum LockProbe {
    Absent,                     // 鎖定檔不存在：還沒有任何寫入的指令執行過
    Free(Box<dyn SharedGuard>), // 鎖定檔存在，已取得共享鎖定；drop 時釋放
    HeldByWriter,               // 另一個程序持有獨占鎖定，正在執行會寫入的子指令
}
pub trait SharedGuard {}

/// 實作的身分，供 WriteLock::bind 核對（見下方）。
pub trait FsIdentity { fn instance(&self) -> &InstanceToken; }

/// 只有 core 的 WriteLock::acquire 呼叫（§11.3 檢查）。
pub trait FsLockAcquire: FsIdentity {
    /// 依 §5.1 以私有權限建立缺少的 state_dir，再取得 <state_dir>/lock 的獨占鎖定。
    /// 被共享鎖定擋住時以退避重試，最多 500 ms，之後回傳 FsErrorKind::Locked（§6.7）。
    fn lock_exclusive(&self, state_dir: &HomePath) -> Result<Box<dyn LockGuard>, FsError>;
}

/// 會改變檔案的操作。每個方法都要求 BindProof，只能經由 WriteLock::bind 取得。
pub trait FsMutate: FsObserve + FsIdentity {
    /// 程式自己的目錄（§5.1）。
    fn ensure_private_dir(&self, proof: &BindProof<'_>, at: &HomePath) -> Result<(), FsError>;
    /// 從 home 走訪到 expect 的目錄，核對每一層的身分，持有每一層的 handle 直到 drop（§6.3 初始化）。
    fn hold_dir<'a>(&'a self, proof: &BindProof<'_>, expect: &Observation) -> Result<Box<dyn HeldDir + 'a>, FsError>;
    /// 附加一行到 journal（§6.5）並 fsync。
    fn append_line(&self, proof: &BindProof<'_>, file: &HomePath, line: &str) -> Result<(), FsError>;
    /// 綁定的操作（§6.3）：三次呼叫。結果借用 proof，所以不會比 WriteLock 活得久。
    fn prepare<'a>(&'a self, proof: &'a BindProof<'_>, op: FsOp<'a>) -> Result<Box<dyn Prepared<'a> + 'a>, FsError>;
    /// 與 at 同一目錄的暫存檔名稱：.<名稱>.rosamta-tmp.<程序編號>.<序號>（§5.1）。
    fn raw_temp_name(&self, proof: &BindProof<'_>, at: &HomePath) -> HomePath;
    /// 依 dir_id 核對父目錄，驗證 name 符合暫存檔格式且為一般檔案（不跟隨連結）後直接刪除；
    /// 目標或父目錄已不存在時視為成功（冪等）。供 TempJournal::finish 與 clean_stale 清理使用。
    /// parent 為 None 表示暫存檔直接位於 home 根目錄（HomePath 不允許空路徑），Some(dir) 為 home 下的子目錄。
    fn remove_temp(&self, proof: &BindProof<'_>, parent: Option<&HomePath>, dir_id: &PersistentId, name: &str) -> Result<(), FsError>;
}

/// 'a 是對實作的借用，由 FsMutate::prepare 產生時也包含對 BindProof 的借用；Executed 沿用同一個 'a（見下方）。
pub trait Prepared<'a> { fn execute(self: Box<Self>) -> Result<Box<dyn Executed + 'a>, FsError>; }
pub trait HeldDir {
    fn at(&self) -> &HomePath;
    /// git 的工作目錄：Linux 與 macOS 為持有的目錄 fd，Windows 為實際路徑（每一層都持有中）。
    fn work_dir(&self) -> WorkDir<'_>;
    /// §6.3 步驟 4：從 home 再走訪一次，確認路徑仍通往持有的目錄。
    fn recheck(&self) -> Result<(), FsError>;
}
pub enum WorkDir<'a> { #[cfg(unix)] Fd(BorrowedFd<'a>), #[cfg(windows)] Path(&'a Path) }
pub trait Executed { fn confirm(self: Box<Self>) -> Result<OpOutcome, FsError>; }
pub trait LockGuard {}
```

四個 trait 的使用者：

| trait | 使用者 | 理由 |
| --- | --- | --- |
| `FsObserve` | `ConfigLoader`、`SourceLoader`、`Planner`、`QueryService`、`StateStore::load` | 只讀取。拿不到寫入與鎖定的方法，預覽與查詢的唯讀要求由編譯器檢查（FR-PLN-004、FR-QRY-006） |
| `FsLockProbe` | `TempJournal::report_stale` | 不寫入的指令要分辨殘留的批次與正在執行的批次，又不能建立鎖定檔（§4.13、§6.7） |
| `FsLockAcquire` | `WriteLock::acquire` | 鎖定檔在狀態目錄中，取得鎖定前必須先建立狀態目錄；這是唯一不要求鎖定就能建立目錄的方法 |
| `FsMutate` | `ApplyService`、`Executor`、`RecoveryManager`、`StateStore::commit`、`ManifestService`、`InitializationService` | 會寫入。繼承 `FsObserve`，寫入端也能讀取 |

platform 的實作與 testkit 的 `FaultFs`、`RecordingFs` 都實作全部四個 trait；服務只接收自己需要的那一個。

**綁定的操作**：每個操作分成三次呼叫，對應 §6.3 的步驟。core 在呼叫之間到達同步點（§8.2）：

| 呼叫 | §6.3 的步驟 | 之後的同步點 |
| --- | --- | --- |
| `prepare` | 1、2：從 home 走訪、核對父目錄與目標，持有 handle | `BeforeOperation`；擷取快照與製作備份為 `BeforeCapture` |
| `execute` | 3：系統呼叫；取代與刪除另含交換或移開後的核對，不符時換回原位 | `AfterOperation`；擷取快照與製作備份為 `AfterCapture` |
| `confirm` | 4、5：再從 home 走訪，確認路徑仍通往持有的目錄，目標是預期的結果；路徑已改變時經由 handle 復原 | — |

`Prepared<'a>` 的 `'a` 是對實作的借用；由 `FsMutate::prepare` 或 `BoundFs::prepare` 產生時，也包含對 `BindProof` 的借用。`execute` 回傳的 `Executed` 沿用同一個 `'a`，所以寫入操作的 `Executed` 仍借用 `BindProof` 與它背後的 `WriteLock`。寫入操作的 `confirm` 遇到 `PathMoved` 時，可能需要經由 handle 復原寫入，這個綁定讓編譯器擋下「釋放獨占鎖定後仍呼叫 `confirm`」的寫法。`prepare_read` 只讀取，它的 `Prepared<'a>` 只借用實作，不涉及鎖定。

```rust
pub enum FsOp<'a> {
    CreateFile   { expect: &'a Observation, content: Source<'a>, mode: NewMode, temp: &'a StagedTemp },
    ReplaceFile  { expect: &'a Observation, content: Source<'a>, mode: NewMode, temp: &'a StagedTemp },
    DeleteFile   { expect: &'a Observation, temp: &'a StagedTemp },
    SetMode      { expect: &'a Observation, mode: u32 },
    CreateDir    { expect: &'a Observation, private: bool },
    RemoveDir    { expect: &'a Observation },                  // 必須是空的
    Capture      { expect: &'a Observation, into: &'a HomePath }, // 複製成 0600 的新檔，不覆蓋
    Backup       { expect: &'a Observation, into: &'a HomePath, copy: bool }, // copy 為 false 時先試 hard link，不行時複製；連結只能 hard link
    RestoreLink  { backup: &'a Observation, expect: &'a Observation }, // 把連結的備份改名回目標，取代 expect
    MoveDir      { expect: &'a Observation, to: &'a Observation }, // 不覆蓋的改名（§6.3 初始化）
    RemoveTree   { expect: &'a Observation, listing: &'a TreeListing }, // 只用於初始化的暫存目錄與 txn/ 下的批次目錄；只刪除清單中、身分相符的項目
}

pub enum Source<'a> {
    Bytes(&'a [u8]),
    Snapshot { copy: &'a Observation }, // 回復時從快照讀取，邊讀邊核對 SHA-256
}

pub enum NewMode {
    Declared(u32),          // 宣告的權限（FR-MAN-015）
    KeepExisting,           // 原檔的權限，Windows 依 §6.4 複製 DACL（FR-MAN-016）
    Default,                // 0666 去掉 umask；Windows 繼承目錄的 ACL
    Restore(SecurityInfo),  // 回復：擷取快照時記下的權限或 DACL
}

pub struct OpOutcome {
    pub result: Observation,               // 操作後的目標；刪除時為 Missing
    pub written: Option<Version>,          // 建立與取代：實際寫入的內容，邊寫邊計算
    pub captured: Option<CaptureInfo>,     // 擷取快照與製作備份
    pub content: Option<Vec<u8>>,          // prepare_read 讀到的內容
    pub kept: Vec<String>,                 // RemoveTree 沒有刪除的項目（相對路徑）
}
pub struct CaptureInfo { pub copy: Observation, pub sha256: Sha256, pub security: SecurityInfo, pub linked: bool }
pub struct SecurityInfo { /* Linux 與 macOS 的權限位元，或 Windows 的 DACL */ }
```

`expect` 的父目錄可以是本批建立的目錄：`CreateDir` 的 `OpOutcome::result` 帶有新目錄的身分，`Observation::under(&created, name)` 以它推導子項目的預期觀測。這就是 §6.3 步驟 1「本批建立的目錄，以建立時記下的身分核對」。

**前置條件**：`HomePath` 已依 §6.1 正規化。`temp` 是 `StagedTemp`，只能由 `TempJournal::stage` 取得，所以名稱已先寫入 journal（§4.13、§6.5）。`raw_temp_name` 只有 `TempJournal` 呼叫；`remove_temp` 只有 `TempJournal::finish` 與 `TempJournal::clean_stale` 呼叫（§11.3）。`remove_temp` 不接收 `StagedTemp`：它清理的是已登記過的名稱，不建立新的暫存檔，也不寫入 journal。

**後置條件**：

- 走訪、開檔與各操作的系統呼叫依 §6.1、§6.3、§6.4 與 §6.8，只依賴 §7 的假設。
- `inspect` 不開啟非一般檔案（04 §3.1、A18）；一般檔案以 `O_NOFOLLOW | O_NONBLOCK` 開啟後，以 handle 核對類型再讀取（ASM-21）。`Content::Discard` 時以固定大小的緩衝區只計算 SHA-256，不受大小限制。
- 讀入記憶體的讀取都有上限：`read_file`、`prepare_read` 與 `Content::Keep` 開檔後先以 handle 取得大小，超過上限就回傳 `TooLarge`；讀取中檔案變大時，讀到上限加 1 個位元組即停止並回傳 `TooLarge`。呼叫端使用的上限：設定檔（manifest、模組、Profile、本機設定）與範本 4 MiB，原樣複製的來源、`add` 納入的檔案與狀態檔 16 MiB，原樣複製的來源另不超過整批預算剩下的額度（§4.5），預覽保留的目前內容為 `PlanBudget` 剩下的額度（§4.12）。
- `prepare` 的核對不符時回傳 `Stale`，不執行任何系統呼叫。`execute` 失敗時，平台已撤回的部分不留下效果，例如交換後發現版本不符而換回原位；`FsError::applied` 說明操作是否已生效。
- `confirm` 發現路徑不再通往持有的目錄時，經由 handle 復原，回傳 `Stale` 並標明已復原（ASM-06）。發現目標不是預期的結果時，不再動它。
- `RemoveTree` 由深到淺刪除，每個項目刪除前經由持有的上層 handle 核對類型與身分仍是 `listing` 中的。不符或清單以外的項目不刪除，它的上層目錄因此不是空的，也保留下來，相對路徑列在 `kept`。`RemoveTree` 只用在兩處：初始化的暫存目錄（§4.16），以及 `TempJournal` 刪除 `txn/` 下 rosamta 自己的批次目錄（§4.13）。
- `written` 由實作在寫入暫存檔時計算，是實際寫入檔案的位元組；core 以它核對期望的版本（§4.14）。
- 錯誤不會被當成「不存在」：只有作業系統回報不存在（`ENOENT`、`ERROR_FILE_NOT_FOUND` 等）才是 `Missing`（03 C4）。
- `remove_temp` 只做一步，不經過 `prepare`、`execute`、`confirm`，也不使用 `StagedTemp`：
  1. 依 §6.1 從 home 不跟隨連結走訪到 `parent`，持有它的 handle P，核對 P 的身分等於 `dir_id`；不符時回傳 `Stale(Parent)`。`parent` 為 `None` 時，P 就是 home 目錄本身，例如 `~/.gitconfig` 的暫存檔，核對 home 目錄的身分。走訪時 `parent` 或它的上層不存在（`ENOENT`、`ERROR_FILE_NOT_FOUND`、`ERROR_PATH_NOT_FOUND`），直接視為成功。這個位置已經沒有目錄，暫存檔也不會在這裡，例如回復已刪除本批建立的空目錄（§6.6），或使用者自己刪除了目錄。目錄若是被搬到別處，裡面的暫存檔會留下，但不會刪錯檔案。
  2. 再檢查一次 `name` 符合 `^\.[^/]+\.rosamta-tmp\.[0-9]+(\.[0-9]+)?$`，不符時回傳 `NotTempName`，不刪除。
  3. 不跟隨連結取得 `name` 的類型：Linux 與 macOS 用 `fstatat(P, name, AT_SYMLINK_NOFOLLOW)`；Windows 以 `DELETE` 權限、`FILE_FLAG_OPEN_REPARSE_POINT` 開啟，共用模式只有 `FILE_SHARE_READ`，不跟隨 reparse point。類型必須是一般檔案（`EntryKind::Regular`）；目錄、連結或其他類型回傳 `NotRegular`，不刪除。
  4. 刪除：Linux 與 macOS 用 `unlinkat(P, name, 0)`；Windows 經由第 3 步的 handle 設定 `FileDispositionInfo`。`unlinkat` 不跟隨連結，也不刪除目錄，所以第 3、4 步之間名稱被換成連結時，最多刪除這個連結本身，不會刪除它指向的檔案。
  5. 第 3 或第 4 步回報不存在（`ENOENT`、`ERROR_FILE_NOT_FOUND`）時也視為成功，同一個名稱可以重複清理。

  呼叫端遇到錯誤時略過這個檔案，以警告 `apply.cleanup` 回報（§4.13）。

```rust
pub struct FsError {
    pub kind: FsErrorKind,
    pub at: HomePath,
    pub os: Option<OsErrorInfo>, // 作業系統的錯誤代碼與訊息
    pub applied: Applied,        // No、Undone（已經由 handle 復原）、Yes
}

pub enum FsErrorKind {
    LinkInPath { component: HomePath, points_to: Option<String> }, // §6.1
    NotRegular(EntryKind),
    Stale(StaleWhat),       // 觀測失效（§6.3）
    AlreadyExists,          // 不覆蓋的建立或改名遇到既有項目（A15、A22）
    Locked,                 // 另一個程序持有鎖定（§6.7）
    ForeignLock,            // 鎖定屬於另一個實作（WriteLock::bind）
    PermissionDenied,
    NoSpace,
    CrossDevice,            // hard link 無法跨檔案系統
    Unsupported,            // 例如檔案系統不支援交換時，連 renameat 也失敗
    TooLarge { limit: u64, size: u64 }, // 讀取的檔案超過呼叫端指定的上限
    NotTempName,            // remove_temp 的名稱不符合暫存檔的格式
    Io,
}

pub enum StaleWhat {
    Parent { depth: usize }, // 某一層上層目錄的身分不符，或已不存在
    Kind, Identity, Version, // 目標的類型、身分或版本與觀測不同
    Occupied,                // 預期不存在的目標已存在
    PathMoved,               // 操作後路徑不再通往持有的目錄（ASM-06）
    UnexpectedResult,        // 操作後的目標不是預期的結果
}
```

**同步點**（§8.2）：`SyncHook` 是測試接縫（test seam），不是 Observer：core 只呼叫一個固定的對象，沒有訂閱與通知清單。

```rust
pub trait SyncHook { fn reach(&self, point: SyncPoint, op: OpKind, at: Option<&HomePath>); }
pub struct NoSync; // 正式執行使用，什麼都不做

pub enum SyncPoint {
    AfterPreflight, BeforeCapture, AfterCapture, BeforeOperation, AfterOperation,
    BeforeRecheck, BeforeCommit, BeforeCompletion, BeforeRollback,
}

pub enum OpKind {
    StateLoad, StateCapture, StateCommit, StateRollback,             // 狀態檔
    Capture, Backup, Create, Replace, Delete, SetMode, CreateDir,    // 目標
    RevertDelete, RevertReplace, RevertCreate, RevertSetMode, RevertRemoveDir, // 回復
    ManifestWrite, LocalWrite, SourceCopy, SourceMoveIn,             // 管理與初始化
    SourceClone, SourceWithdraw, SourceRemove,                       // 初始化的 clone 與撤回來源目錄（§4.16）
}
```

**鎖定與綁定**（§6.7）：

```rust
/// 一次執行內唯一的實例編號，由 core 以單調遞增的計數器配給；不實作 Clone。
pub struct InstanceToken { id: NonZeroU64 }
impl InstanceToken { pub fn new() -> Self; }

/// 寫入的證明。欄位私有，只有 WriteLock::bind 能建立，借用該 WriteLock。
pub struct BindProof<'a> { _bound: PhantomData<&'a ()> }

/// 不實作 Clone，也不是 Send、Sync；沒有公開的建構函式，持有到程序結束。
pub struct WriteLock { instance_id: NonZeroU64, _guard: Box<dyn LockGuard>, _local: PhantomData<*const ()> }
impl WriteLock {
    /// 呼叫 fs.lock_exclusive，記下 fs 的 InstanceToken。
    pub fn acquire(fs: &dyn FsLockAcquire, state_dir: &HomePath, diags: &mut Diagnostics) -> Checked<WriteLock>;
    /// fs 的 InstanceToken 與取得鎖定時記下的不同時，回傳 FsErrorKind::ForeignLock。
    pub fn bind<'a>(&'a self, fs: &'a dyn FsMutate) -> Result<BoundFs<'a>, FsError>;
}

/// 綁定後的檔案系統。提供 FsMutate 的寫入方法，呼叫時自動轉交自己的 proof。
pub struct BoundFs<'a> { fs: &'a dyn FsMutate, proof: BindProof<'a> }
impl<'a> BoundFs<'a> {
    pub fn observe(&self) -> &'a dyn FsObserve;
    pub fn ensure_private_dir(&self, at: &HomePath) -> Result<(), FsError>;
    pub fn hold_dir(&self, expect: &Observation) -> Result<Box<dyn HeldDir + 'a>, FsError>;
    pub fn append_line(&self, file: &HomePath, line: &str) -> Result<(), FsError>;
    pub fn prepare<'b>(&'b self, op: FsOp<'b>) -> Result<Box<dyn Prepared<'b> + 'b>, FsError>;
    pub fn raw_temp_name(&self, at: &HomePath) -> HomePath;
    pub fn remove_temp(&self, parent: Option<&HomePath>, dir_id: &PersistentId, name: &str) -> Result<(), FsError>;
}
```

`WriteLock` 只有 core 的 `acquire` 能建立，platform 只回傳 `LockGuard`。寫入要經過兩道檢查：

- **有鎖定才能寫入**：`FsMutate` 的每個方法都要求 `&BindProof`，而 `BindProof` 只能由 `WriteLock::bind` 建立。只持有 `&dyn FsMutate` 的程式，例如 `ApplyService::preview`，取不到 `BindProof`，編譯期就無法呼叫任何寫入方法。core 中會寫入的類別都接收 `&BoundFs`，不直接接收 `BindProof`。
- **鎖定屬於同一個實作**：`bind` 比較 `fs.instance()` 與取得鎖定時記下的 `InstanceToken`，不同時回傳 `ForeignLock`，不能拿 A 的鎖定寫入 B。`InstanceToken` 由計數器配給，不使用物件的位址，所以物件搬移或位址被重複使用都不會誤判。testkit 的 `FaultFs`、`RecordingFs` 包裝其他實作時，`instance()` 回傳被包裝者的 token，包裝後仍能與原本的鎖定綁定（§8.3）。

這兩道檢查防的是誤用：忘記取得鎖定、把鎖定用在另一個實作上。在同一個程序內刻意實作假的 trait 來偽造，不在防範的範圍內；§11.3 另以測試限制只有 platform 與 testkit 能實作 `FsLockAcquire` 與 `FsIdentity`。

執行檔對會寫入的子指令，在讀取任何設定之前呼叫 `acquire`，接著以 `bind` 取得 `BoundFs`，呼叫 `TempJournal::clean_stale`（§4.13）。不寫入的子指令不呼叫 `acquire`，只以 `FsLockProbe` 探測，探測得到的共享鎖定持有到掃描 `txn/` 結束（§4.13、§6.7）。

**錯誤**：`FsError` 不是診斷；呼叫它的類別把它轉成自己的代碼，例如 `config.read-failed`、`template.read-failed`。本節只產生 `lock.busy`（另一個 rosamta 程序正在執行，附鎖定檔的路徑）、`lock.failed`（建立狀態目錄或開啟鎖定檔失敗）與 `lock.apply-in-progress`（不寫入的指令探測到另一個程序正在寫入，§4.13）。`ForeignLock` 表示程式本身的錯誤（執行檔只會把同一個實作交給 `acquire` 與 `bind`），呼叫端以 `lock.failed` 回報。

**隱藏的設計決定**：走訪與綁定的系統呼叫、各平台的檔案身分、交換不支援時的退回方式、暫存檔的命名、hard link 失敗時改用複製的判斷、DACL 的複製，以及鎖定的實作。這些都在 platform 中，core 只看到上面的型別。

### 4.11 StateStore

**責任**：狀態檔的格式、載入與提交（§5.10）。只處理狀態檔本身；快照與回復由 `RecoveryManager` 負責（§4.13）。

**資料型別**（`state`）：

```rust
pub struct StateFile { records: BTreeMap<HomePath, ManagedOutputRecord> } // 以 target 為鍵
impl StateFile {
    pub fn records(&self) -> impl Iterator<Item = &ManagedOutputRecord>; // 依 target 排序
    pub fn get(&self, target: &HomePath) -> Option<&ManagedOutputRecord>;
    pub fn put(&mut self, record: ManagedOutputRecord);     // 取代同一個 target 的紀錄
    pub fn remove(&mut self, target: &HomePath) -> bool;
    pub fn by_output(&self, name: &OutputName) -> Vec<&ManagedOutputRecord>;
    pub fn to_bytes(&self) -> Vec<u8>;                       // §5.10 的 JSON，依 target 排序
}

pub struct ManagedOutputRecord {
    pub output: OutputName,
    pub target: HomePath,
    pub parent: PersistentId,
    pub observed: ComparisonMetadata,   // O
    pub desired: ComparisonMetadata,    // D
    pub forget_pending: bool,
}

pub struct ComparisonMetadata { pub sha256: Sha256, pub mode: Option<Permissions> } // §5.10

pub enum StateLoadResult {
    Loaded(LoadedState),
    Corrupt { reason: String, line: Option<u32> }, // §5.10 的損毀
    Newer { format: u64 },                         // 由較新的版本寫入
    Unreadable(FsError),                           // 讀取失敗、路徑中有連結、不是一般檔案
}

/// 狀態檔不存在時，file 為空，observation 為 Missing。
pub struct LoadedState { pub file: StateFile, pub observation: Observation }
```

`StateStore` 本身只持有 `FsObserve`：預覽也要載入狀態檔，卻不能寫入。寫入由 `commit` 的 `bound` 提供，沒有鎖定就無法提交。

C3 的 `StateFile` 與 03 C4 的 `StateLoadResult` 在此成為具體型別。03 把「不存在」列為一種結果；這裡併入 `Loaded`，以 `observation` 區分：兩者在規劃時的處理相同（REL-003），差別只在提交時用建立還是取代。

**介面**：

```rust
pub struct StateStore<'a> { fs: &'a dyn FsObserve, layout: &'a Layout, sync: &'a dyn SyncHook }

impl<'a> StateStore<'a> {
    pub fn new(fs: &'a dyn FsObserve, layout: &'a Layout, sync: &'a dyn SyncHook) -> Self;
    pub fn load(&self) -> StateLoadResult;
    /// 寫入 new；被取代的必須是 base（A23）。回傳新的基準，供同一個指令的下一次提交使用。
    pub fn commit(&self, bound: &BoundFs<'_>, base: &LoadedState, new: &StateFile, temp: StagedTemp)
        -> Result<LoadedState, FsError>;
    pub fn path(&self) -> HomePath;
}
```

**前置條件**：`commit` 的 `base` 是本指令載入或提交的結果，`temp` 由呼叫端的 `TempJournal` 取得，已寫入 journal。

**後置條件**：

- `load` 經由 `FsObserve::prepare_read` 讀取，在 `prepare_read` 與 `execute` 之間到達 `BeforeCapture`（`StateLoad`），A20 的第一列以此注入。載入規則依 §5.10：不存在時為空的 `Loaded`；損毀與較新的版本分開回報，都不會被當成空紀錄（REL-004）。
- `commit`：`base` 為 `Missing` 時以 `CreateFile`，否則以 `ReplaceFile` 寫入，`expect` 是 `base.observation`（§6.3）。權限為 `Declared(0o600)`；Windows 繼承狀態目錄的 DACL（§6.4）。在 `BeforeOperation`、`AfterOperation`（`StateCommit`）到達同步點。`written` 與 `new.to_bytes()` 的 SHA-256 不同時，視為寫入失敗。
- 格式版本：`to_bytes` 寫入 `"format": 1`。載入時 `format` 大於 `1` 為 `StateLoadResult::Newer`，與損毀分開回報，預檢阻擋，不覆寫（§5.10、REL-004）。
- 相同的狀態是相同的位元組（§5.10）。`commit` 不比較新舊內容；是否需要提交由呼叫端決定（§4.14）。

**錯誤**：載入的結果由 `PreflightChecker` 回報為 `preflight.state`（§4.6）；`commit` 的錯誤由呼叫端轉成 `manage.concurrent-edit`、`manage.write-failed`（§4.8），或批次的執行錯誤（§4.14）。

**隱藏的設計決定**：JSON 的欄位名稱、十六進位的寫法與排序；損毀的判定；檔案身分轉成 `PersistentId` 的方式。

### 4.12 Planner

**責任**：判定啟用輸出的目標、比對狀態紀錄、渲染期望內容並觀測目標，依 §5.11 產生計畫。預覽、摘要與套用共用同一個 `Planner`（04 §2、FR-PLN-006）。不寫入任何檔案。

**介面**（`plan`）：

```rust
pub struct Planner<'a> { fs: &'a dyn FsObserve, host: &'a HostContext, layout: &'a Layout }

impl<'a> Planner<'a> {
    pub fn new(fs: &'a dyn FsObserve, host: &'a HostContext, layout: &'a Layout) -> Self;
    /// 不需要渲染的目標集合，給 PreflightChecker::check_targets（§4.6）。
    pub fn targets(&self, config: &EffectiveConfig, enabled: &EnabledOutputs) -> TargetSet;
    /// 逐項累計 budget，超過時立刻停止渲染與讀取。
    pub fn plan(&self, input: &PlanInput, budget: &PlanBudget, diags: &mut Diagnostics) -> Checked<ApplyPlan>;
}

/// 一次計畫保留在記憶體中的位元組上限：期望內容與預覽保留的目前內容。
pub struct PlanBudget {
    pub max_total_bytes: u64,   // Default 為 256 MiB
    pub used_bytes: u64,        // 呼叫 plan 前已計入的位元組，即已載入的原樣複製來源；Default 為 0
}

pub struct TargetSet { pub entries: Vec<TargetEntry>, pub reserved: Vec<(Reserved, LocationKey)> }
pub struct TargetEntry {
    pub output: OutputName,
    pub path: HomePath,
    pub declared_at: SourceLocation,          // target 的位置（FR-PLN-009）
    pub key: Result<LocationKey, FsError>,    // 走訪失敗時為錯誤，例如上層目錄是連結
}

pub struct PlanInput<'a> {
    pub config: &'a EffectiveConfig,
    pub enabled: &'a EnabledOutputs,
    pub sources: &'a BTreeMap<OutputName, LoadedSource>,
    pub values: &'a TemplateValues,
    pub state: &'a LoadedState,
    pub targets: &'a TargetSet,
    pub choices: &'a Choices,
    pub keep_current: bool,                   // 預覽要顯示差異時保留目前的內容（FR-PLN-003）
}

pub struct Choices {
    pub strict: bool,
    pub drift: Vec<(Selector, DriftChoice)>,  // FR-DRF-005、FR-DRF-006
    pub delete_modified: Vec<Selector>,       // FR-DRF-014
}
pub enum Selector { All, Path(Located<HomePath>) }
pub enum DriftChoice { Overwrite, Accept }
```

`plan` 不接收 `AnalysisContext`：`AnalysisContext` 定義在 `preflight`，而 `preflight` 依賴 `plan`（§3.2），反過來會形成循環。

**計畫的資料型別**：

```rust
pub struct ApplyPlan { items: Vec<PlanItem>, state: LoadedState, strict: bool }
impl ApplyPlan {
    pub fn items(&self) -> &[PlanItem];                       // 依執行順序，也是預覽列出的順序
    pub fn drift_conflicts(&self) -> impl Iterator<Item = &PlanItem>;
    pub fn strict_blocked(&self) -> bool;                     // 嚴格模式且有 drift 衝突（FR-DRF-009）
    pub fn total_desired_bytes(&self) -> u64;                 // 計入 PlanBudget 的位元組
    // 不公開規劃時的 LoadedState；Executor 經由 ApprovedPlan::state_base 取得（§4.14）
}

pub struct PlanItem {
    pub output: OutputName,
    pub target: HomePath,
    pub origin: ItemOrigin,
    pub action: Action,
    pub disposition: Disposition,
    pub drift: bool,                          // 有外部修改（FR-DRF-001），包括被接受或覆寫的
    pub observation: Observation,             // 規劃時的觀測，執行時每個操作都依它核對
    pub current: Option<Arc<[u8]>>,           // keep_current 時，目前一般檔案的內容
    pub desired: Option<DesiredContent>,      // 啟用輸出的期望內容 N；清除項目為 None
    pub record_before: Option<ManagedOutputRecord>,
    pub record: RecordChange,
}

pub enum ItemOrigin { Enabled { declared_at: SourceLocation, ownership: Ownership, takeover: bool }, Cleanup }
pub enum Action { Create, Update, Delete, Unchanged }       // C3 的 action

pub enum Disposition {                                      // C3 的 disposition
    Proceed,                                                // 依規則執行，包括只更新紀錄
    Takeover,                                               // 備份未受管理的目標後寫入（FR-MAN-019）
    Resolve(Choice),                                        // 使用者指定的處理
    Retain(RetainReason),
}
pub enum Choice { Overwrite, Accept, Delete }

pub enum RetainReason {
    DriftConflict,                // FR-DRF-004；嚴格模式下另由 strict_blocked 阻擋整批
    Unmanaged(EntryKind),         // 未受管理、沒有接管授權（FR-MAN-020）
    Modified,                     // 待清除的舊輸出已被修改（FR-DRF-013）
    UnsupportedType(EntryKind),   // 待清除的舊目標不是一般檔案
    LocationUnconfirmed,          // 紀錄的位置無法確認（§5.11、A5）
    Reserved,                     // 紀錄指向保留位置（§5.2）
    ForgetPending,                // 停止管理尚未完成（§5.13）
}

pub enum RecordChange {
    Keep,                                                     // record_before 不變
    Rename,                                                   // 只把 record_before 的名稱改成本項目的輸出名稱
    Remove,                                                   // 刪除 record_before
    Put { observed: ComparisonMetadata, desired: ComparisonMetadata }, // 取代 record_before，或新增
}

/// 期望內容：規劃時渲染或讀入的位元組，建立後不可修改。
pub struct DesiredContent { bytes: Arc<[u8]>, metadata: ComparisonMetadata }
impl DesiredContent {
    pub fn bytes(&self) -> &[u8];
    pub fn metadata(&self) -> &ComparisonMetadata;            // N
}
```

C3 的 `action`、`disposition` 在本節以 enum 表示，保留原因隨 `Retain` 保存。每個 enum 值有固定的字串，供 IF-004 使用（MNT-003）。

**期望內容與 Executor 的傳遞契約**（03 C3、04 §2）：

- 執行期參照就是 `DesiredContent`：規劃時把渲染結果或原樣複製來源的位元組放進記憶體，同時計算 SHA-256。`DesiredContent` 的建構函式是 `pub(crate)`，core 中只有 `Planner` 呼叫它（§11.3 的測試檢查），所以內容一定來自預檢時的那一次讀取或渲染。
- `Executor` 只寫入 `desired.bytes()`，不讀取來源、不渲染（A24）。寫入後以 `OpOutcome::written` 核對 `metadata().sha256`；不同時是執行錯誤（§4.14）。內容無法取得的情況因此只剩寫入途中損毀，§8.3 以 `FaultFs` 注入。
- 狀態檔只記錄 `metadata()`，不記錄 `bytes()`（SEC-001）。
- `observation` 是執行時每個操作的 `expect`。`Executor` 不重新觀測後再決定動作：動作由計畫決定，執行時只核對觀測是否仍然成立。

**前置條件**：`targets` 在 `check_inputs` 之前或之後呼叫皆可，不依賴值的檢查。`plan` 在 `check_inputs` 與 `check_targets` 都通過之後呼叫：`values` 只能由 `check_inputs` 產生（§4.5），目標沒有碰撞，狀態檔已成功載入。

**後置條件**：

- `targets`：每個啟用、在 manifest 中或在 `Manifest::broken_targets` 中、有目前平台 `target` 且能展開的輸出一項。無法展開的不列入，由 `check_inputs` 回報。`key` 經由 `FsObserve::location_key` 取得；上層目錄是連結時為 `LinkInPath`，`check_targets` 回報 `preflight.linked-parent`，其他走訪錯誤回報 `preflight.target-path`。保留位置來自 `Layout::reserved`。
- 期望內容：範本以 `render` 渲染，原樣複製直接沿用 `LoadedSource::Verbatim` 的位元組，不再讀取來源。`metadata().mode` 只在輸出宣告了權限，而且平台是 Linux 或 macOS 時有值（§5.10）。渲染錯誤記在 `diags`，該輸出不進入計畫，`plan` 回傳 `Err`。
- 觀測：每個啟用輸出的目標與每筆紀錄的目標各觀測一次（`inspect`）。`keep_current` 為 `false` 時不保留內容，只計算 SHA-256；為 `true` 時以 `Content::Keep` 讀取，`max_bytes` 是 `budget` 剩下的額度。
- 記憶體預算：累計值從 `budget.used_bytes` 開始。每渲染一個期望內容、每讀入一個目前內容，就把位元組數加到累計值。原樣複製的期望內容已在載入時計入 `used_bytes`（§4.15 第 4 步），不再重複計入。累計值超過 `budget.max_total_bytes` 時，立刻停止渲染與讀取後續的項目，回報錯誤 `plan.budget-exceeded`，列出累計值與最大的幾個輸出，`plan` 回傳 `Err`。上限檢查在配置記憶體之前：`Content::Keep` 以剩下的額度為上限，渲染結果另有 16 MiB 的上限（§4.5），因此超過時最多多用一個輸出的記憶體。500 個輸出各數 MB 時也不會一次配置數 GB。
- 紀錄的比對：每筆紀錄的 `target` 轉成位置鍵（§6.2），與啟用輸出的位置鍵比較；`Same` 的紀錄是該輸出的紀錄，**不論名稱是否相同**。輸出改名而目標不變時，紀錄沿用，不清除後重建；名稱的更新見下面的 `Rename`。比對後，依 §5.11 的「紀錄位置確認」檢查父目錄的 `PersistentId`。位置鍵相同的紀錄超過一筆時，全部視為位置無法確認。
- 啟用的輸出依 §5.11 決定 `action`、`disposition` 與 `record`：
  - 有紀錄而且位置確認、目標是一般檔案時，依 §5.11 的五列。第 5 列的 drift 衝突依 `choices` 決定 `Resolve(Overwrite)`、`Resolve(Accept)` 或 `Retain(DriftConflict)`。
  - 沒有紀錄、位置無法確認，或目標不是一般檔案時，依 §5.11 的未受管理規則：一般檔案或連結，有接管授權為 `Takeover`，否則 `Retain(Unmanaged(類型))`。目錄與其他類型沒有接管授權時為 `Retain(Unmanaged(類型))`；有接管授權時，`check_plan` 回報 `preflight.unsupported-type`（04 §3.1）。
  - `create-only` 依 §5.11：目標存在時為 `Unchanged`、`Proceed`、`RecordChange::Keep`。
  - 比對到的紀錄帶有 `forget_pending` 時一律 `Retain(ForgetPending)`。
  - 比對到的紀錄名稱與本輸出不同時，依上述規則得到 `RecordChange::Keep` 的項目改為 `RecordChange::Rename`，保留的項目除外；`Put` 本來就以本輸出的名稱寫入。所以輸出改名而路徑與內容都沒變時（§5.11 第 3 列、`create-only` 的目標已存在），紀錄也改成新名稱。`Rename` 的項目只更新紀錄，結果為完成，與其他預定完成的項目一樣在提交前重檢（§6.6 第 3 步）。保留的項目依 FR-APL-009 不改紀錄，名稱維持舊的，直到之後某次套用不再保留它；`forget` 因此另外以位置鍵找紀錄（§4.8）。
- 帶有 `forget_pending` 的紀錄先於其他規則判定，不論 manifest 是否仍宣告該輸出：

  | manifest 宣告該輸出 | 輸出啟用 | 項目 | 處理 |
  | --- | --- | --- | --- |
  | 是 | 是 | 啟用的項目 | `Retain(ForgetPending)`：不更新、覆寫或接管目標，不改紀錄 |
  | 是 | 否 | 清除項目 | `Retain(ForgetPending)`：不刪除 |
  | 否（停止管理在第 2 步後中止） | — | 清除項目 | `Retain(ForgetPending)`：不刪除 |

  三種情況都提示重新執行 `rosamta forget <名稱>`，完成中斷的停止管理（§5.13）。
- 沒有被啟用輸出比對到的紀錄，各產生一個清除項目，依 §5.11 的清除表。觀測遇到 `LinkInPath` 時為 `Retain(LocationUnconfirmed)`；位於保留位置時為 `Retain(Reserved)`；已修改而 `choices` 指定刪除時為 `Resolve(Delete)`。
- 嚴格模式：drift 衝突一律為 `Retain(DriftConflict)`，不套用 `choices`（03 §12「嚴格模式與 exit code」），`strict_blocked()` 為 `true`。
- `Selector::Path` 以與 `targets` 相同的正規化轉成位置鍵，再與項目比較。不對應計畫中的任何項目時，回報錯誤 `choices.unknown-target`：多半是路徑打錯，照常套用會讓使用者以為指定生效，`plan` 因此回傳 `Err`。對應到項目，但該項目不是 drift 衝突（`drift`）或已修改的舊輸出（`delete_modified`）時，回報警告 `choices.no-conflict`：指定沒有作用，但計畫本身正確。同一個項目同時被指定覆寫與接受時，回報錯誤 `apply.choice-conflict`；`All` 與 `Path` 都指定時，`Path` 優先。
- 順序：先列清除項目，再列啟用輸出，各自依 `target` 排序。清除在前，舊輸出刪除後空出的路徑才能給新輸出使用。新目標的某一層上層是本批判定為刪除（`Delete`）的舊輸出時，該項目的觀測改為「從那一層起不存在」；上層是其他非目錄的項目（`blocker`），例如未受管理的檔案、保留的舊輸出或連結時，`check_plan` 在寫入任何檔案之前回報 `target.ancestor-not-dir`。不在預檢擋下，執行到這一項的 `CreateDir` 才失敗，前面已完成的項目都要回復。
- `Planner` 只持有 `FsObserve`，編譯期就無法寫入（FR-PLN-004）。

**錯誤**：`template.render`、`template.fuel-exhausted`、`template.output-too-large`（§4.5）；`plan.budget-exceeded`；`apply.choice-conflict`、`choices.unknown-target`、`choices.no-conflict`（警告）；觀測時的讀取失敗為 `plan.inspect-failed`，附路徑與作業系統的錯誤。

**隱藏的設計決定**：紀錄與目標的比對方式；項目的順序；`Choices` 的優先順序；期望內容保存在記憶體中。

### 4.13 RecoveryManager 與 TempJournal

**責任**：`RecoveryManager` 保存回復快照、記錄本批的每一個操作，在失敗時依相反順序回復（§6.5、§6.6），並清理本批的快照與暫存檔。`TempJournal` 登記暫存檔的名稱，是 `StagedTemp` 唯一的發行者，套用、管理與初始化共用它；它也負責清理程序中止後殘留的批次目錄（§6.5）。殘留的清理只依 journal 刪除暫存檔，再刪除整個批次目錄，快照跟著目錄刪除，所以不需要知道快照的格式，快照格式留在 `recovery` 內部。

**介面**（`journal`）：

```rust
/// 已登記在 journal 的暫存檔名稱。定義在 ports，建構函式只有 TempJournal::stage 呼叫（§11.3）。
pub struct StagedTemp { /* 私有欄位 */ }
impl StagedTemp { pub fn at(&self) -> &HomePath; }

pub struct TempJournal<'a> { /* bound、journal 的位置、批次目錄的身分、已登記的名稱 */ }
impl<'a> TempJournal<'a> {
    /// 以不覆蓋的方式建立 <狀態目錄>/txn/<op_id>/ 與其中的 journal；名稱已存在時依 §5.1 加上 -2、-3。
    pub fn open(bound: &'a BoundFs<'a>, state_dir: &HomePath, op_id: &str) -> Result<Self, FsError>;
    /// 以 raw_temp_name 取得 target 旁的暫存檔名稱，附加一行到 journal 並 fsync，之後才回傳。
    pub fn stage(&mut self, target: &HomePath) -> Result<StagedTemp, FsError>;
    /// 以 BoundFs::remove_temp 刪除仍存在的已登記暫存檔，再以 list_tree 取得 txn/<op_id>/ 的清單，
    /// 核對它仍是 open 建立的目錄後，以 FsOp::RemoveTree 刪除。
    /// 失敗只回報警告 apply.cleanup。
    pub fn finish(self, diags: &mut Diagnostics);

    /// 取得鎖定後、規劃前，清理殘留的批次目錄（§6.5）。由執行檔呼叫。
    pub fn clean_stale(bound: &BoundFs<'_>, host: &HostContext, diags: &mut Diagnostics);
    /// 不取得鎖定的指令：只提示殘留的批次目錄，不刪除。
    pub fn report_stale(fs: &dyn FsObserve, probe: &dyn FsLockProbe, host: &HostContext,
                        diags: &mut Diagnostics);
}
```

`op_id` 決定 journal 的位置：套用是批次編號；管理與初始化是子指令的名稱，例如 `forget`。同一時間只有一個會寫入的程序（§6.7），上次中止留下的目錄也已由 `clean_stale` 清除；只有 journal 損毀而保留的目錄（見下方）會占用名稱，這時加上 `-2` 等後綴。

journal 每行登記一個暫存檔，內容是 8 位十六進位的 CRC32、一個空格，以及一個 JSON 物件：

```
1a2b3c4d {"parent":".config/ghostty","dir_id":{"file_id":"00000000000002f1"},"name":".config.rosamta-tmp.4242.3"}
```

- `parent`：暫存檔所在目錄在 home 內的相對路徑。`null` 表示 home 根目錄本身，例如 `~/.gitconfig` 的暫存檔，讀入後對應 `remove_temp` 的 `parent` 為 `None`（`HomePath` 不允許空路徑）。這個鍵必須出現：缺少 `parent` 的行無法分辨是 home 根目錄還是被改寫過，視為無法解析的損毀行，依下方損毀行的規則處理（§6.5）；CRC32 相符而缺少 `parent` 的行不是寫到一半，即使是最後一行也視為損毀。單元測試分別以 `"parent":null`、缺少 `parent` 與子目錄路徑的行，確認解析成 home 根目錄、損毀與子目錄（§8.4）。
- `dir_id`：該目錄的 `PersistentId`，寫法同狀態檔的 `parent`（§5.10）。`stage` 登記時取得：子目錄以 `inspect` 觀測該目錄，取觀測中的 `FileId`；home 根目錄取 `FsObserve::home_id`。兩者都以 `FileId::persistent` 轉換。清理時核對它，目錄被換成別的目錄時不刪除；`parent` 為 `null` 時核對 home 目錄的 `PersistentId`。
- `name`：暫存檔的名稱，必須符合 `^\.[^/]+\.rosamta-tmp\.[0-9]+(\.[0-9]+)?$`，清理時再檢查一次，journal 被改寫成其他名稱時不刪除。
- CRC32 以 JSON 的位元組計算（crc32fast），用來分辨程序中止時寫到一半的最後一行與其他損毀。

**介面**（`recovery`）：

```rust
pub struct RecoveryManager<'a> { /* bound、layout、sync、批次目錄、TempJournal、已完成的操作 */ }

impl<'a> RecoveryManager<'a> {
    /// §6.6 步驟 1：選定批次編號、建立 txn/<批次編號>/，狀態檔存在時擷取它的快照。
    pub fn begin(bound: &'a BoundFs<'a>, layout: &'a Layout, sync: &'a dyn SyncHook,
                 started_at: SystemTime, state: &LoadedState) -> Result<Self, FsError>;
    pub fn batch(&self) -> &BatchId;
    /// 取得暫存檔名稱：委派給自己持有的 TempJournal::stage，本身不建立 StagedTemp。
    pub fn temp_name(&mut self, at: &HomePath) -> Result<StagedTemp, FsError>;
    /// 擷取快照（§6.5 第 1–3 步）。content 為 false 時不開檔，只記下觀測中的權限（只變更權限的項目）。
    pub fn capture(&mut self, expect: &Observation, content: bool) -> Result<SnapshotId, FsError>;
    /// 記下一個已生效的操作，以及回復它需要的資料。
    pub fn record(&mut self, done: Done);
    pub fn rollback(self, diags: &mut Diagnostics) -> RecoveryReport;
    /// 批次成功：依 journal 清理暫存檔，刪除 txn/<批次編號>/（C4 的 finish）。
    pub fn finish(self, diags: &mut Diagnostics);
}

pub enum Done {
    Created     { result: Observation },
    Replaced    { result: Observation, snapshot: SnapshotId, backup: Option<Observation> },
    LinkTakenOver { result: Observation, backup: Observation },
    Deleted     { parent: Observation, snapshot: SnapshotId },
    ModeChanged { result: Observation, snapshot: SnapshotId },
    DirCreated  { result: Observation },
    StateCommitted { result: Observation },
}

pub struct RecoveryReport {
    pub failures: Vec<RecoveryFailure>,     // 空的表示全部已回復（FR-APL-003）
    pub state: StateRecovery,               // Untouched、Restored、NotRestored（附原因）
}
pub struct RecoveryFailure {
    pub at: HomePath,
    pub reason: RecoveryFailureKind,
    pub backup: Option<HomePath>,           // 接管過的目標無法回復時，備份的位置（§5.12）
}
pub enum RecoveryFailureKind {
    Changed,          // 回復前的核對不符
    SnapshotMismatch, // 快照的 SHA-256 與擷取時不同（A16）
    Occupied,         // 位置已被占用（A22）
    DirNotEmpty,      // 本批建立的目錄中有其他程式放入的項目，保留目錄與項目
    Fs(FsError),
}
```

`BatchId` 選定時，`txn/` 與 `backups/` 底下都不能已有同名的目錄，兩者因此使用同一個編號；`txn/<批次編號>/` 以不覆蓋的方式建立，`backups/<批次編號>/` 在第一次接管時建立（§5.12）。

**前置條件**：已取得鎖定。`begin` 只在計畫有要改動的目標，或需要提交狀態時呼叫（§4.14）；不改動任何東西的批次不建立 `txn/`。

**後置條件**：

- `begin` 以批次編號為 `op_id` 開啟 `TempJournal`，再依 §6.5 擷取狀態檔的快照，在 `BeforeCapture`、`AfterCapture`（`StateCapture`）到達同步點，核對副本與 `state.observation` 的版本相同（A25）。失敗時以 `TempJournal::finish` 刪除剛建立的批次目錄，回傳錯誤，不改動任何目標（03 S5）。
- `capture` 以 `FsOp::Capture` 寫入 `txn/<批次編號>/<序號>`，比較 `CaptureInfo::sha256` 與 `expect` 的版本，再 `confirm`。三步都通過才回傳 `SnapshotId`；版本不符時刪除副本，回傳觀測失效（A16）。
- `rollback` 依 §6.6 的回復表，以與 `record` 相反的順序處理每一個 `Done`，最後處理狀態檔。到達 `BeforeRollback` 一次，每個操作在 `BeforeOperation`、`AfterOperation`（`Revert*`、`StateRollback`）到達同步點。使用快照前，以 `Source::Snapshot` 邊讀邊核對 SHA-256（A16）。一項失敗時記下原因，繼續下一項（04 §3.3）。回復成功的接管項目，刪除它的備份；無法回復的，保留備份並列在 `RecoveryFailure::backup`（§5.12）。
- `rollback` 與 `finish` 都以 `TempJournal::finish` 清理 journal 中的暫存檔與批次目錄，`rollback` 另外移除變空的 `backups/<批次編號>/`。清理失敗只以警告 `apply.cleanup` 回報，不改變結果（04 §3.3）。
- `report_stale` 只有 `FsObserve` 與 `FsLockProbe`，不會建立或刪除任何東西。它先以 `probe` 探測鎖定：`HeldByWriter` 時另一個程序正在執行，`txn/` 中的批次目錄可能屬於它，不當作殘留，改回報警告 `lock.apply-in-progress`。`Free` 時持有 `SharedGuard` 直到掃描 `txn/` 結束，掃描期間寫入的程序無法開始，探測與掃描因此相對於寫入是一次完成的，不會把剛開始的批次誤報為殘留。`Absent` 表示鎖定檔還沒建立過，沒有可以持有的鎖定，直接掃描：這時 `txn/` 通常不存在；第一個寫入的程序剛好在這段時間建立鎖定檔與批次目錄時，可能誤報一次殘留，列為已知的限制。
- `clean_stale` 與 `report_stale` 以 `Layout::state_dir`、`Layout::config_dir` 與 `Layout::txn_root` 找出位置，不需要來源目錄，所以初始化在決定來源目錄之前也能呼叫。
- `clean_stale` 依 `txn/` 中每個殘留目錄的 journal 清理（§6.5），清理的步驟與 `finish` 相同，以警告 `apply.stale-batch` 說明發現上次留下的暫存檔，以及這次有沒有清掉。只看批次目錄還在，分不出上次是中途停止，還是已經正常結束、只是最後的清理失敗，所以警告不說上次沒有正常結束。管理與初始化寫入來源目錄與設定目錄時也經由 `TempJournal` 登記，所以這些操作中止後，留在來源目錄中的暫存檔也依 journal 刪除，不會出現在使用者的 `git status` 中；清理不依賴 `Layout` 的來源目錄，只依 journal 中的 `parent` 與 `dir_id`。不以名稱掃描目錄，沒有登記的檔案一律不刪除。
- journal 的最後一行不完整或 CRC32 不符時，視為程序中止時寫到一半，略過這一行；該暫存檔在登記寫完之前還沒建立。其他行的 CRC32 不符或無法解析時，這個 journal 不可信，不刪除它列出的任何檔案，保留整個目錄，回報警告 `recovery.journal-corrupt`。
- `TempJournal::finish` 與 `clean_stale` 都以 `BoundFs::remove_temp` 刪除每個暫存檔（§4.10）：從 home 走訪到 `parent`，路徑中沒有連結、目錄的身分等於 `dir_id`、名稱符合上述格式、類型是一般檔案，才刪除；暫存檔或它的父目錄已不存在時視為成功。不使用 `FsOp::DeleteFile`：`DeleteFile` 要求 `StagedTemp`，也要求目標有預期的 SHA-256，清理時用它就要再向 `TempJournal` 登記新的暫存檔，形成循環。`remove_temp` 不經由 `StagedTemp`、不建立新的 journal，一步就結束。遇到目錄、連結或其他類型時不刪除，略過並回報 `apply.cleanup`。
- 暫存檔都處理完後，才刪除批次目錄。有暫存檔沒有刪除時（暫存檔或父目錄已不存在的不算），保留整個批次目錄與 journal，以 `apply.cleanup` 回報，留給下次 `clean_stale` 再清理；否則刪除 journal 後，這個暫存檔就沒有登記可以依據。全部處理完時，以 `list_tree` 取得 `txn/<op_id>/` 的清單，先核對清單的 `root` 與記下的批次目錄身分相同，再以 `FsOp::RemoveTree` 刪除，`expect` 是清單的 `root`，journal 與快照都在清單中（§4.10）。`finish` 記下的是 `open` 建立目錄時的身分，`clean_stale` 則在讀取 journal 之前先取得。身分不同時，表示讀取 journal 之後，批次目錄被換成另一個同名的目錄。這時清單和 `root` 都來自替代的目錄，`RemoveTree` 逐項核對也擋不下來，所以不刪除，保留目錄，以 `apply.cleanup` 回報。清單以外或身分已改變的項目不刪除，列在 `kept`，以警告 `apply.cleanup` 回報，目錄也因此保留。`prepare`、`execute`、`confirm` 連續呼叫，中間沒有同步點：批次目錄在私有權限的狀態目錄中（§5.1），`TempJournal` 也不持有 `SyncHook`，所以 `OpKind` 沒有對應的種類。
- 已知的邊界：`stage` 先寫入 journal 並 `fsync`，之後才建立暫存檔（先記意圖），所以登記時暫存檔還不存在，無法記下它的 `FileId`。改成建立後再補寫 `FileId` 也沒有幫助：建立後到補寫前中止，同樣有一段無法確認的空窗。程序恰好在登記後、建立前中止，而其他程式在同一個 `dir_id` 的目錄中建立了同名的 `.rosamta-tmp.<程序編號>.<序號>` 一般檔案時，下次 `clean_stale` 會刪除它。`.rosamta-tmp.` 是 rosamta 保留的命名空間（§5.2），`remove_temp` 也同時限制目錄的身分、嚴格的名稱格式，以及只刪除一般檔案、不刪除目錄與連結，所以這列為已知並接受的取捨。

**錯誤**：`begin`、`temp_name`、`capture` 回傳 `FsError`，觀測失效為 `FsErrorKind::Stale`，由 `Executor` 加上項目轉成 `ExecError`（§4.14）。`ExecError` 定義在 `exec`，而 `exec` 依賴 `recovery`，`recovery` 因此不使用它。`RecoveryFailureKind` 的每個值有固定的字串：`recovery.changed`（回復前的核對不符）、`recovery.snapshot-mismatch`、`recovery.occupied`（位置已被占用，A22）、`recovery.dir-not-empty`、`recovery.failed`（附作業系統的錯誤）。警告：`apply.cleanup`、`apply.stale-batch`、`lock.apply-in-progress`、`recovery.journal-corrupt`。

**隱藏的設計決定**：快照的命名與保存位置；回復的順序；備份在回復後的處理。journal 的格式、暫存檔的命名與殘留批次的清理只在 `TempJournal`；快照的格式只在 `RecoveryManager`。

### 4.14 Executor

**責任**：依通過預檢與模式檢查的計畫，執行每個項目、製作接管備份、重檢並提交狀態，失敗時交給 `RecoveryManager` 整批回復（§6.6、03 S2、S5）。

**介面**（`exec`）：

```rust
/// 通過 check_plan 與模式檢查的計畫。建構函式是 pub(crate)，只有 ApplyService 建立（§11.3 的測試檢查）。
pub struct ApprovedPlan(ApplyPlan);
impl ApprovedPlan {
    /// 規劃時載入的狀態；RecoveryManager::begin 與 StateStore::commit 都以它為基準。
    pub(crate) fn state_base(&self) -> &LoadedState;
}

pub struct Executor<'a> {
    fs: &'a dyn FsMutate, layout: &'a Layout, sync: &'a dyn SyncHook, state: &'a StateStore<'a>,
}

impl<'a> Executor<'a> {
    pub fn new(fs: &'a dyn FsMutate, layout: &'a Layout, sync: &'a dyn SyncHook,
               state: &'a StateStore<'a>) -> Self;
    pub fn execute(&self, lock: &WriteLock, plan: ApprovedPlan, started_at: SystemTime,
                   diags: &mut Diagnostics) -> ApplyReport;
}

pub struct ApplyReport {
    pub batch: Option<BatchId>,
    pub items: Vec<ItemResult>,                 // 與計畫的項目一一對應，順序相同
    pub failure: Option<ExecError>,             // 原始的執行錯誤（FR-APL-003）
    pub recovery: Option<RecoveryReport>,       // 有回復時（FR-APL-003、FR-APL-004）
}
impl ApplyReport { pub fn outcome(&self) -> ApplyOutcome; }

pub enum ApplyOutcome {
    Completed,        // 全部完成，包括空計畫（FR-APL-006）
    Partial,          // 有完成也有保留（FR-APL-007）
    AllRetained,      // 只有保留（FR-APL-008）
    PreflightFailed,  // 預檢失敗，沒有執行
    StrictBlocked,    // 嚴格模式下有 drift 衝突，沒有執行（FR-DRF-009）
    RolledBack,       // 執行錯誤，已全部回復（FR-APL-003）
    RollbackFailed,   // 執行錯誤，有項目或狀態檔未能回復（FR-APL-004）
}
impl ApplyOutcome {
    /// 套用唯一的 exit code 對應（B-5）：Completed 為 0，Partial 為 2，其餘為 1。
    pub fn exit_code(&self) -> u8;
    /// apply 回傳 Err 時的結果：有 apply.strict-conflict 為 StrictBlocked，否則為 PreflightFailed。
    pub fn rejected(diags: &Diagnostics) -> ApplyOutcome;
}

pub struct ItemResult {
    pub output: OutputName,
    pub target: HomePath,
    pub action: Action,
    pub status: ItemStatus,
    pub backup: Option<HomePath>,               // 接管備份的位置（FR-MAN-019）
}
pub enum ItemStatus {
    Done, Retained(RetainReason),               // 正常結束（C3 的完成、保留）
    Failed,                                     // 發生執行錯誤的項目，原因在 ApplyReport::failure
    Reverted, NotReverted,                      // 已回復；無法回復，原因在 RecoveryReport
    NotRun,                                     // 錯誤發生時尚未處理
}

pub struct ExecError {
    pub item: Option<usize>,                    // 計畫中的項目；狀態檔為 None
    pub at: HomePath,
    pub kind: ExecErrorKind,
}
pub enum ExecErrorKind {
    Fs(FsError),                                // exec.write-failed：建立、取代、刪除、權限、快照或備份失敗
    Stale(StaleWhat),                           // exec.stale：觀測失效（§6.3）
    ContentMismatch,                            // exec.content-mismatch：寫入的內容不是期望內容
    StateChanged,                               // exec.state-changed：狀態檔不是首次載入或本批寫入的版本
}
```

依 C3 的分工，core 的 `outcome()` 計算批次結果，exit code 也由 core 的 `ApplyOutcome::exit_code()` 決定，執行檔只轉發（§9.7）。原本三個值的 `Failed` 混合了五種情況，自動化程式要再讀診斷才知道是預檢失敗還是回復失敗；七個值分開後，JSON 的 `outcome` 就能說明（§9.6）。批次在第一個執行錯誤就停止（§6.6），原始錯誤記在 `failure`，各項回復結果記在 `recovery`。

**每個項目的操作**（§6.6 步驟 2）：

| 項目 | 操作的順序 |
| --- | --- |
| `Retain` | 無 |
| `Unchanged`，只更新或不更新紀錄（包括 `Resolve(Accept)`、直接納管、`create-only` 已存在） | 無；由步驟 3、5 核對 |
| `Delete`，舊目標已不存在 | 無；只移除紀錄 |
| `Create` | 不存在的上層目錄依序 `CreateDir`，再 `CreateFile`，權限見 §6.4 |
| `Update`，內容不同（`Proceed`、`Resolve(Overwrite)`） | `capture` → `ReplaceFile` |
| `Update`，只有權限不同 | `capture`（只記權限）→ `SetMode` |
| `Takeover`，一般檔案 | `capture` → `Backup` → `ReplaceFile`；內容相同、只有權限不同時，`Backup` 以複製建立（`copy: true`），最後一步改為 `SetMode`（§6.5） |
| `Takeover`，連結 | `Backup`（hard link，§6.5）→ `ReplaceFile`；不另外擷取快照 |
| `Delete`（`Proceed`、`Resolve(Delete)`） | `capture` → `DeleteFile` |

每個操作的 `expect` 是項目的 `observation`；目錄由本批建立時，依 `CreateDir` 的結果推導（§4.10）。`Backup` 寫到 `backups/<批次編號>/<目標的相對路徑>`，需要的目錄以 `CreateDir`（`private`）建立（§5.12）。每個操作依 §4.10 的三次呼叫執行，成功後以 `RecoveryManager::record` 記下。

**前置條件**：已取得鎖定；`plan` 由 `ApplyService` 在 `check_plan` 與模式檢查都通過後建立，`strict_blocked()` 為 `false`。

**後置條件**：

- 先以 `lock.bind(fs)` 取得 `BoundFs`，之後的寫入、`RecoveryManager` 與 `StateStore::commit` 都使用它；`bind` 失敗時不改動任何檔案。
- 依 §6.6 的六個步驟。計畫有要改動的目標或要提交狀態時才呼叫 `RecoveryManager::begin`；否則直接執行步驟 3 與 5。
- 新的狀態從 `plan.state_base()` 複製，依每個 `Done` 項目的 `RecordChange` 修改：`Rename` 只把 `record_before` 的名稱改成本項目的輸出名稱，其他欄位不變；`Remove` 刪除 `record_before`；`Put` 刪除 `record_before`，再加入新紀錄，名稱與目標是本項目的，`parent` 取自操作後（或規劃時，若沒有操作）父目錄的 `PersistentId`。保留的項目不改紀錄（FR-APL-009）。新狀態與載入時的位元組相同時不提交。
- 步驟 3、5 的核對以 `inspect` 進行：寫入的項目核對身分與 `written`；刪除的項目核對仍不存在，或那裡是本批建立的目錄（§4.12，身分相同），父目錄相同；其他項目核對身分、版本與宣告的權限仍與 `observation` 相同。狀態檔核對身分與版本。
- 任何一步失敗，停止處理後續項目，呼叫 `rollback`。失敗的項目為 `Failed`，已處理的項目依回復結果為 `Reverted` 或 `NotReverted`，未處理的為 `NotRun`，保留的項目仍為 `Retained`。drift 衝突與未授權的接管不是執行錯誤，不觸發回復（03 S5）。
- `outcome()`：有 `failure` 時，`recovery` 的 `failures` 為空且狀態檔不是 `NotRestored` 為 `RolledBack`，否則為 `RollbackFailed`；沒有 `failure` 時，沒有保留項目為 `Completed`（包括空計畫，FR-APL-006），有完成也有保留為 `Partial`（FR-APL-007），只有保留為 `AllRetained`（FR-APL-008）。「不變」算完成。`PreflightFailed` 與 `StrictBlocked` 沒有 `ApplyReport`，由 `ApplyOutcome::rejected` 得到。
- `RecoveryManager` 回傳的 `FsError` 轉成 `ExecError`：`Stale` 為 `ExecErrorKind::Stale`，其他為 `Fs`，`item` 是正在處理的項目。
- `ExecErrorKind` 的每個值有固定的字串，見上方的註解。

**隱藏的設計決定**：每個項目的操作順序；何時開始批次；新狀態的組合方式；完成與回復時各項目狀態的判定。

### 4.15 ApplyService

**責任**：預覽、摘要與套用的流程（03 S1）。依固定的順序呼叫載入、解析、預檢、規劃與執行，套用前做模式檢查。

**介面**（`apply`）：

```rust
/// 套用的抽象介面；初始化經由它呼叫第一次套用（§4.16）。
pub trait ApplyUseCase {
    /// 以呼叫端已驗證的 layout 套用，不重新讀取本機設定。
    fn apply_with_layout(&self, lock: &WriteLock, layout: &Layout, req: &ApplyRequest,
                         diags: &mut Diagnostics) -> Checked<ApplyReport>;
}

pub struct ApplyService<'a> { fs: &'a dyn FsMutate, host: &'a HostContext, sync: &'a dyn SyncHook }
impl ApplyUseCase for ApplyService<'_> { /* … */ }

impl<'a> ApplyService<'a> {
    pub fn new(fs: &'a dyn FsMutate, host: &'a HostContext, sync: &'a dyn SyncHook) -> Self;
    /// 預覽與摘要（FR-QRY-005）。不取得鎖定，不寫入任何檔案。
    pub fn preview(&self, req: &ApplyRequest, diags: &mut Diagnostics) -> Checked<ApplyPlan>;
    /// 以 ConfigLoader::load_layout 取得 layout，再呼叫 apply_with_layout。
    pub fn apply(&self, lock: &WriteLock, req: &ApplyRequest, diags: &mut Diagnostics) -> Checked<ApplyReport>;
}

pub struct ApplyRequest {
    pub choices: Choices,          // §4.12：嚴格模式與指定的處理方式
    pub diff: bool,                // 預覽是否顯示內容差異；摘要與套用為 false
    pub started_at: SystemTime,    // 批次編號（§5.1、§8.1），由執行檔取得目前時間
}
```

C4 的 `preview` 與 `apply` 分開，只有套用要求 `&WriteLock`。`ApplyService` 雖然持有 `&dyn FsMutate`，預覽沒有 `WriteLock` 就取不到 `BindProof`，編譯期就無法呼叫任何寫入方法（§4.10）。`started_at` 由呼叫端傳入，core 不讀取系統時間，測試可以指定（§8.1）。

**流程**：`preview`、`apply` 與 `apply_with_layout` 共用第 1–8 步：

1. `ConfigLoader::load_layout` → `ConfigLoader::load`。`apply_with_layout` 不呼叫 `load_layout`，直接以傳入的 `layout` 呼叫 `load`。
2. `StateStore::load`。
3. `ValueResolver::resolve`；`Profile::enabled`。
4. 對 manifest 中每個啟用的輸出呼叫 `SourceLoader::load`。`ApplyService` 以 `PlanBudget::default()` 的 `max_total_bytes`（256 MiB）為整批的額度，每次呼叫傳入剩下的額度；每載入一個 `LoadedSource::Verbatim`，就把它的位元組數加到已用量。這次呼叫回報了 `plan.budget-exceeded` 時（§4.5），立刻停止載入後續的來源，到此結束，回傳 `Err`。範本的錯誤不停止，繼續載入其他輸出，在第 6 步一起列出。
5. `Planner::targets`。
6. `check_inputs` 與 `check_targets` 都執行（§4.6）。`config.is_complete()` 為 `false`、或任一階段失敗時，到此結束，回傳 `Err`。
7. `Planner::plan`，再 `check_plan`。傳入的 `PlanBudget` 上限同第 4 步，`used_bytes` 為第 4 步的已用量，`Planner::plan` 從這裡接著累計範本的渲染結果與 `Content::Keep` 保留的目前內容（§4.12）。
8. 模式檢查：`plan.strict_blocked()` 時，對每個 drift 衝突回報錯誤 `apply.strict-conflict`，附輸出名稱與目標路徑（03 §12「嚴格模式與 exit code」）。

`preview` 在第 7 步後回傳計畫；第 8 步只在套用時阻擋，預覽照常回傳計畫，並在計畫中標出嚴格模式將不寫入任何輸出（FR-DRF-003）。`apply` 與 `apply_with_layout` 在第 8 步通過後到達 `AfterPreflight`，建立 `ApprovedPlan`，交給 `Executor::execute`，回傳它的回報。

**前置條件**：套用時已取得鎖定，執行檔已呼叫 `TempJournal::clean_stale`；預覽時執行檔已呼叫 `report_stale`。`apply_with_layout` 的 `layout` 已依 §5.2 檢查過，三個目錄互不包含。

`apply_with_layout` 讓初始化把第 1 步建立的 `Layout` 直接交給套用：初始化剛寫入本機設定，`apply` 若再讀一次，結果取決於寫入是否已完成，形成時序上的耦合；初始化也只依賴 `ApplyUseCase`，測試可以換成假的套用。

**後置條件**：

- 預覽、摘要與套用使用同一個 `Planner` 與同一組 `Choices`，所以在 FR-PLN-006 的條件下，套用的項目與動作與預覽相同。
- 第 6 步的錯誤在同一次回報，USE-004 的三種錯誤因此一起列出（§4.6）。設定不完整時仍執行第 6 步，檢查讀到的部分。
- 預覽只使用 `FsObserve` 的方法，不取得鎖定，不建立任何目錄（FR-PLN-004）。
- 預檢或模式檢查失敗時，不建立 `ApprovedPlan`，不呼叫 `Executor`，不改動任何檔案（FR-APL-008、FR-DRF-009）。

**錯誤**：`apply.strict-conflict`；其他代碼由各步驟產生。執行錯誤不是診斷，記在 `ApplyReport`（§4.14）。

**隱藏的設計決定**：步驟的順序，以及哪一步失敗時停止。

### 4.16 InitializationService 與 GitClient

**責任**：準備來源目錄、建立或合併本機設定、記錄來源目錄的位置，並依選項執行第一次套用（03 S6、FR-INI-001–011）。`GitClient` 只負責把遠端 repo clone 到指定的目錄。

**介面**：`GitClient` 在 `ports`，其餘在 `init`。

```rust
/// 已檢查的遠端位址（IF-012）。欄位私有，只能經由 parse 建立，所以不含帳號密碼或權杖。
pub struct RepoUrl(String);
impl RepoUrl {
    pub fn parse(raw: &str) -> Result<RepoUrl, RepoUrlError>;
    pub fn as_str(&self) -> &str;
}
impl Display for RepoUrl { /* 原文；合法的位址不含機密，可以直接顯示 */ }

pub enum RepoUrlError {
    Empty,
    ControlOrWhitespace,   // 含控制字元或空白
    UnsupportedScheme,     // 不是 https://、ssh:// 或 SCP 形式，例如 file://、ext::、本機路徑
    CredentialsInUrl,      // https:// 的 userinfo；ssh:// 與 SCP 的密碼、斜線或以 - 開頭的使用者名稱
    InvalidHost,           // host 為空、以 - 開頭或含 /
    InvalidPort,           // 不是 1–65535 的十進位整數
    InvalidPath,           // https:// 含 ? 或 #，或缺少路徑
}

pub trait GitClient {
    /// 在 dest 中 clone url。dest 是持有中的空目錄（§4.10）。不讀取標準輸入，不詢問使用者。
    fn clone_into(&self, url: &RepoUrl, dest: &dyn HeldDir) -> Result<(), GitError>;
}
pub enum GitError {
    NotFound,                                       // 找不到 git 執行檔
    Failed { status: Option<i32>, stderr: String }, // git 的 exit status 與錯誤訊息
}

pub struct InitializationService<'a> {
    fs: &'a dyn FsMutate, host: &'a HostContext, sync: &'a dyn SyncHook,
    git: &'a dyn GitClient, apply: &'a dyn ApplyUseCase,
}

impl<'a> InitializationService<'a> {
    pub fn new(/* 同上的欄位 */) -> Self;
    pub fn initialize(&self, lock: &WriteLock, req: &InitializationRequest, diags: &mut Diagnostics)
        -> Checked<InitializationResult>;
}

pub struct InitializationRequest {
    pub repo: Option<String>,                 // 遠端 repo 的位址，第 3 步以 RepoUrl::parse 檢查（IF-012）
    pub source: Option<PathBuf>,              // 絕對路徑（FR-INI-005）；相對路徑由執行檔轉換
    pub tags: Vec<Tag>,                       // FR-INI-006
    pub values: Vec<(FieldRef, RawValue)>,    // FR-INI-006；文字轉成 RawValue 的規則見 §9.2
    pub apply: Option<ApplyRequest>,          // None 表示只初始化（FR-INI-003）
}

pub struct InitializationResult {
    pub source: HomePath,
    pub source_created: bool,                 // 這次建立或取得來源目錄
    pub changes: Vec<FileChange>,             // 建立或修改的檔案：manifest、本機設定
    pub apply: Option<ApplyReport>,
}
```

C4 的 `GitClient.clone_into` 接收字串位址與從持有目錄衍生的 `dest`；這裡改為接收 `RepoUrl`，未檢查的字串在型別上交不到 git。暫存目錄由 `InitializationService` 經由 `BoundFs` 建立並持有，才能依 §6.3 記下身分、在 clone 期間限制 git 的寫入位置，並在 clone 後核對；`GitClient` 只執行 git。

**位址的檢查**（`RepoUrl::parse`）：只接受 `https://`、`ssh://` 與 SCP 形式（`user@host:path`），拒絕 `file://`、`ext::`、本機路徑，以及含控制字元或空白的位址。

- `https://` 一律拒絕 userinfo、`?` 與 `#`。`https://<權杖>@host/…` 與 `?token=…` 會讓權杖出現在 `.git/config`、診斷與程序列表中；拒絕後改用 credential helper 或 SSH agent，合法的位址因此不含機密，可以原樣顯示。
- `ssh://` 與 SCP 形式只允許使用者名稱（例如 `git@host:path`），拒絕密碼、使用者名稱中的 `/` 與 `%2f`，以及以 `-` 開頭的使用者名稱或 host：後者會被 ssh 當成選項（`-oProxyCommand=…`）。SCP 形式的 host 不得含 `/`，`a@b/c:d` 會被 git 當成本機路徑。
- 連接埠必須是 1–65535 的十進位整數。

`CredentialsInUrl` 回報 `init.url-credentials`，其他回報 `init.url-invalid`，兩者都在第 3 步任何寫入之前。git 的命令列另加 `-c transfer.credentialsInUrl=die`，git 2.37 以上會再擋一次。

**git 子程序**：platform 的實作以 `std::process` 執行 git，啟動前把 `git` 解析成絕對路徑，拒絕位於目前工作目錄或來源目錄內的執行檔。

- 環境變數先 `env_clear()`，再只放回白名單：`PATH`、`HOME`、`USERPROFILE`、`SSH_AUTH_SOCK`、`LANG`、`HTTP_PROXY`、`HTTPS_PROXY`、`NO_PROXY`（含小寫），以及 credential helper 需要的變數：Linux 與 macOS 的 `DBUS_SESSION_BUS_ADDRESS`、`XDG_RUNTIME_DIR`、`XDG_CONFIG_HOME`、`GIT_CONFIG_GLOBAL`，Windows 的 `SYSTEMROOT`、`COMSPEC`、`APPDATA`、`LOCALAPPDATA`、`TEMP`、`TMP`、`USERNAME`、`PROGRAMDATA`。`GIT_DIR`、`GIT_WORK_TREE`、`GIT_SSH_COMMAND`、`GIT_CONFIG_PARAMETERS` 等不在白名單中，因此被清除。
- 白名單的比對依平台：Windows 的環境變數名稱不分大小寫，以 ASCII 不分大小寫比對，`Path`、`SystemRoot`、`ComSpec`、`ProgramData` 都保留，而且每個名稱只保留一份；Linux 與 macOS 區分大小寫。比對方式以 `EnvNameCase`（`Sensitive`、`Insensitive`）表示，三平台的 CI 都能測試兩種方式。
- 另外設定 `GIT_TERMINAL_PROMPT=0`、`GCM_INTERACTIVE=never`、`SSH_ASKPASS_REQUIRE=never` 與 `GIT_LFS_SKIP_SMUDGE=1`，標準輸入接到空裝置：git 需要帳號密碼時直接失敗，不等待輸入，也不開啟登入視窗（FR-INI-006、§9.8）。SSH 使用使用者既有的金鑰與設定（AS-4）。
- 每次呼叫都加上固定的 `-c`：`protocol.allow=never`、`protocol.https.allow=always`、`protocol.ssh.allow=always`、`core.hooksPath=<空的私有目錄>`、`init.templateDir=`、`core.fsmonitor=false`、`transfer.credentialsInUrl=die`。

**clone 的三個步驟**：遠端 repo 的 `.gitattributes` 可以為檔案指定 `filter`，checkout 時 git 會執行使用者全域設定或 `includeIf` 條件設定中對應的 filter 程式。rosamta 不列舉 filter driver，而是在產生工作樹之前停用所有 filter，適用所有 git 版本：

1. `git clone --no-checkout --no-recurse-submodules -- <url> .`：只取得 repo，不產生工作樹。
2. 以 `HeldDir::work_dir()` 為起點建立 `.git/info/`（`init.templateDir=` 讓它不存在），寫入 `.git/info/attributes`，內容為 `* -filter`：Linux 與 macOS 以持有的 fd 呼叫 `mkdirat`、`openat(O_CREAT | O_EXCL | O_NOFOLLOW)`，Windows 經由持有中的路徑。這一步由 platform 的 `GitClient` 實作完成，`HeldDir` 不另加寫入方法。`info/attributes` 的優先順序最高，蓋過 repo 中所有的 `.gitattributes` 與 `core.attributesFile`。
3. `git checkout -f HEAD`：在同一個暫存目錄、以同一組環境變數產生工作樹，此時沒有任何 filter 會執行。

三個步驟都在持有的暫存目錄中執行。Linux 與 macOS 在子程序 exec 之前以 `pre_exec` 呼叫 `fchdir`，進入 `WorkDir::Fd` 的目錄：git 以工作目錄的實際位置解析 `.`，clone 開始前路徑上的目錄被換成連結，git 仍寫入持有的目錄（ASM-22）。Windows 沒有以 handle 指定工作目錄的方式，以暫存目錄的路徑作為工作目錄，由 `HeldDir` 在三個步驟期間持有 home 到暫存目錄的每一層，替換被擋下（ASM-08）。`--` 避免以 `-` 開頭的位址被當成選項。git 的標準錯誤過濾控制字元，截斷到 8 KiB，才放進 `GitError::Failed`（FR-INI-010）。

**流程**：

1. 依 `Layout::config_dir` 與 `load_local` 讀取既有的本機設定。來源目錄依序取 `req.source`、本機設定的 `source`、預設位置（§5.1），以 `Layout::with_source` 建立 `Layout`。
2. 依 §5.2 檢查：三個目錄都不等於 home，彼此的位置鍵沒有 `Same`、`Ancestor` 或 `Descendant` 的關係，路徑中沒有連結。
3. 準備來源目錄：
   - 指定了 `repo`：先以 `RepoUrl::parse` 檢查位址，失敗時回報 `init.url-credentials` 或 `init.url-invalid`，不改動任何檔案。來源目錄的位置不得存在，包括空目錄，否則失敗，不改動任何檔案（FR-INI-009）；空目錄的提示是先刪除它。該位置旁邊有 `.<名稱>.rosamta-tmp.*` 的項目時也失敗，不改動任何檔案，回報 `init.staging-exists`，列出它們的位置，由使用者確認內容後自行刪除再重試。這些項目可能是程序中止後的殘留，也可能是先前回報 `init.stale` 或 `init.rollback-kept` 時保留的目錄；從名稱分辨不出來，所以不自動刪除。建立不存在的上層目錄，在同一個目錄以 `CreateDir` 建立暫存目錄，以 `hold_dir` 持有它，到達 `BeforeOperation`（`SourceClone`），呼叫 `clone_into`。`clone_into` 回傳後，不論 git 成功與否，先以 `HeldDir::recheck` 確認路徑仍通往持有的暫存目錄；git 成功時再以 `list_tree` 記下暫存目錄的清單（第 5 步使用），以 `MoveDir` 移到正式位置（§6.3），同步點為 `SourceMoveIn`。`recheck` 失敗時，表示 Linux 或 macOS 上其他程式在 clone 前後搬移或替換了路徑上的目錄，暫存目錄與 git 寫入的檔案可能在 home 外：不刪除它們，回報 `init.stale`，列出暫存目錄原本的位置，說明 git 寫入的檔案可能位於 home 外（SRS 3.5 節 DC-002 的適用範圍）；git 也失敗時，診斷另附 git 的 exit status 與錯誤訊息。git 失敗時也要先核對，因為暫存目錄可能在 clone 期間被搬到 home 外，git 才失敗，這時刪除暫存目錄會刪到 home 外的檔案。`recheck` 通過，而 git 或之後的步驟失敗時，以 `list_tree` 取得暫存目錄目前的清單，再以 `RemoveTree` 刪除暫存目錄，並刪除本次建立、仍是空的上層目錄，回報 repo 的位址與原因，不建立本機設定（FR-INI-010）。
   - 沒有指定 `repo`：來源目錄不存在時建立它；`manifest.toml` 不存在時以 `CreateFile` 建立空的 manifest（FR-INI-002）。既有的檔案不改動。
4. 合併本機設定（FR-INI-008）：以 `TomlEditor` 解析既有的 `local.toml`（不存在時從空文字開始），只修改這次指定的值：
   - `req.source` 有值時，寫入 `source`，以 `~/` 開頭、以 `/` 分隔。
   - `req.tags` 加到既有的 `tags` 之後，略過已有的標籤，不移除任何標籤。
   - `req.values` 的每一項寫入 `[values.<模組>]` 的 `<欄位>`，已有的值被取代。
   原本不存在時以 `CreateFile` 寫入，否則以 `ReplaceFile` 取代，被取代的必須是第 1 步讀到的版本（§6.3）。設定目錄不存在時以 `ensure_private_dir` 建立。同步點為 `LocalWrite`。文字與原文相同時不寫入。
5. 第 4 步失敗，而第 3 步取得了遠端來源時，撤回來源目錄，回到初始化之前的狀態，使用者可以直接重試；不撤回，再次初始化會因 FR-INI-009 而失敗。來源目錄移入正式位置後，其他程式可能已在其中新增或修改檔案，例如發現新目錄就開始同步的工具，撤回不得刪除這些內容：
   1. 以 `MoveDir` 把來源目錄以不覆蓋的方式改名為新的暫存名稱，同步點為 `SourceWithdraw`。先移開，之後經由正式路徑的修改就不會落在比較之後。
   2. 以 `list_tree` 走訪，與第 3 步的清單比較（`differences`）。
   3. 清單相同時，以 `RemoveTree` 刪除，`listing` 是第 3 步的清單，同步點為 `SourceRemove`。`kept` 不是空的時，回報 `init.rollback-kept`，列出保留的項目與暫存名稱的位置。
   4. 清單不同或走訪失敗時，不刪除任何項目，以 `MoveDir` 移回正式位置，回報 `init.rollback-kept`，列出來源目錄的位置與不同的項目，由使用者確認後自行刪除再重試。移不回時（正式位置已被占用），回報暫存名稱的位置。

   比較包含狀態變更時間（ASM-23）：一般程式能把修改時間設回原值，Linux 與 macOS 上卻無法設定狀態變更時間，所以修改內容、大小不變又還原修改時間的情況也會被發現。Windows 的 `ChangeTime` 可由程式設回，同時還原兩個時間的修改偵測不到。另一個限制是比較之後到刪除單一項目之間的空窗：`RemoveTree` 逐項核對身分，能發現新增與替換，但同一個檔案在這段空窗內被就地修改時，仍會被刪除（§6.3 的空窗）。
6. 指定了 `repo` 而且 `req.apply` 有值時，以 `ApplyUseCase::apply_with_layout` 執行第一次套用，傳入第 1 步建立的 `Layout`，不重新讀取本機設定（FR-INI-001、FR-INI-011），回報放在 `apply`。沒有指定 `repo` 時不套用（04 §2）。

**前置條件**：已取得鎖定，執行檔已呼叫 `TempJournal::clean_stale`。

**後置條件**：

- 取得來源失敗時，來源目錄與本機設定都不存在或維持原狀，沒有寫入任何輸出（FR-INI-010）。第 5 步保留來源目錄或其中部分項目時，回報它們的位置。
- 第一次套用沿用一般套用的預檢、drift 與接管的處理，回報與 exit code 都與一般套用相同（FR-INI-011）。套用失敗不撤銷已完成的初始化（03 S6）。
- `tags` 以加入的方式合併：FR-INI-008 不允許改變這次沒有指定的值，既有的標籤屬於其中。移除標籤要編輯本機設定。
- 指定的欄位值只檢查名稱的格式；型別與欄位是否存在，由第一次套用或之後的預覽檢查（§4.6 對所有層級檢查）。
- 除了 git 的寫入，所有寫入都經由 `BoundFs` 的綁定操作；manifest 與本機設定的暫存檔由以 `init` 開啟的 `TempJournal` 取得（§4.13）。clone 用的暫存目錄不登記在 journal：它可能是刻意保留給使用者檢查的目錄（第 3 步），不自動清理。git 的寫入由持有的暫存目錄限制（§6.3、ASM-22）；Linux 與 macOS 上，clone 前後的搬移與 clone 期間的替換是殘餘的情況：clone 結束後 `recheck` 時路徑仍是改變後的狀態，才會發現；路徑在 `recheck` 之前被還原時發現不了（§6.3）。

**錯誤**：

| 代碼 | 情況 |
| --- | --- |
| `init.url-credentials` | 位址含帳號、密碼或權杖：`https://` 的 userinfo，或 `ssh://`、SCP 形式的密碼；提示改用 credential helper 或 SSH agent（IF-012） |
| `init.url-invalid` | 位址不是 `https://`、`ssh://` 或 SCP 形式，或 host、連接埠、路徑不合法（IF-012） |
| `init.source-exists` | 指定遠端時，來源目錄的位置已存在（FR-INI-009） |
| `init.layout` | 三個目錄互相包含、等於 home，或路徑中有連結（§5.2） |
| `init.staging-exists` | 指定遠端時，來源目錄的位置旁邊有 `.<名稱>.rosamta-tmp.*` 的項目；列出它們的位置，不刪除（第 3 步） |
| `init.clone-failed` | git 回報失敗，而且 `recheck` 通過，附 repo 的位址、git 的 exit status 與錯誤訊息（FR-INI-010） |
| `init.git-missing` | 找不到 `git` 執行檔 |
| `init.stale` | clone 結束後，不論 git 成功與否，路徑不再通往持有的暫存目錄（git 寫入的檔案可能位於 home 外，不刪除；git 失敗時另附 git 的 exit status 與錯誤訊息），或移入時正式位置已被占用（A7） |
| `init.write-failed` | 建立來源目錄、manifest 或本機設定失敗，附作業系統的錯誤 |
| `init.rollback-kept` | 撤回來源目錄時，其他程式新增或修改了其中的檔案；列出來源目錄的位置與保留的項目（第 5 步） |
| `init.concurrent-edit` | 本機設定在初始化期間被修改 |
| `config.mixed-line-endings`、`config.syntax` | 既有的本機設定無法編輯（§4.7） |

**隱藏的設計決定**：暫存目錄的命名與清理；來源目錄移入的方式；本機設定的合併規則；git 的呼叫方式、`-c` 設定、clone 的三個步驟與環境變數的白名單。

## 5. 資料與檔案格式

本節定義 rosamta 讀寫的檔案：程式使用的位置、四種使用者設定檔、範本的中繼資料、狀態檔與比較基準、接管備份，以及停止管理的表示。檔案格式依 §2.2 採用 TOML，狀態檔例外（§5.10）。

### 5.1 程式使用的位置

| 位置 | 預設路徑 | 可改變位置的設定 | 內容 |
| --- | --- | --- | --- |
| 來源目錄 | `~/.local/share/rosamta` | 本機設定的 `source`；未設定時依 `XDG_DATA_HOME` | manifest、Profile、使用者模組、範本與原樣複製的來源檔（§5.4） |
| 設定目錄 | `~/.config/rosamta` | `XDG_CONFIG_HOME` | 本機設定 `local.toml`（§5.8） |
| 狀態目錄 | `~/.local/state/rosamta` | `XDG_STATE_HOME` | 狀態檔 `state.json`（§5.10）、鎖定檔 `lock`（§6）、接管備份 `backups/`（§5.12）、回復快照 `txn/`（§6） |

- 三個平台使用同一套規則，`~` 是使用者的 home（取得方式見 §6）。如此 IF-005 的說明只需一份。Windows 不採用 `AppData\Roaming`：在漫遊設定檔的環境中，它會同步到其他主機，而本機設定與狀態檔只屬於一台主機（SRS §3.4.3）。
- 設定了 `XDG_DATA_HOME`、`XDG_CONFIG_HOME` 或 `XDG_STATE_HOME` 時，位置改為「該變數的值／`rosamta`」。值必須是 home 內的絕對路徑，否則除了顯示說明以外的子指令都回報該變數與值，回傳 `1`（DC-002）。
- 本機設定的 `source` 記錄來源目錄的位置，後續指令從這裡取得（FR-INI-004）。初始化時指定了來源目錄（FR-INI-005），就寫入這個值；沒有指定時不寫，使用預設位置。
- 設定目錄、狀態目錄以及 `backups/`、`txn/` 底下的目錄，在第一次需要時建立。Linux 與 macOS 的權限為 `0700`；Windows 的存取控制見 §6。

暫存檔放在被替換檔案的同一個目錄（ASM-01、ASM-02），名稱為 `.<原檔名>.rosamta-tmp.<程序編號>.<序號>`，與 pilot 相同。狀態檔的暫存檔也依此命名，放在狀態目錄。

每次套用以批次開始時的 UTC 時間產生批次編號，格式為 `YYYYMMDDTHHMMSSZ`。接管備份與回復快照的目錄都以批次編號命名。建立目錄時要求該名稱尚不存在；已存在時依序加上 `-2`、`-3`，直到建立成功。

### 5.2 保留位置

04 §3.1 要求預檢保護程式自己使用的位置。保留位置如下：

| 保留位置 | 範圍 |
| --- | --- |
| 來源目錄 | 整個目錄樹 |
| 設定目錄 | 整個目錄樹，包含本機設定 |
| 狀態目錄 | 整個目錄樹，包含狀態檔、鎖定檔、接管備份與回復快照 |
| 暫存檔 | 任何目錄中，檔名含 `.rosamta-tmp.` 的檔案 |

啟用的輸出符合下列任一情況時，預檢失敗，指出輸出名稱、它在 manifest 的位置與衝突的保留位置，回傳 `1`。動作為「不變」或目標尚不存在時同樣適用（A11）：

- 目標路徑等於某個保留目錄，或位於保留目錄之內
- 目標路徑是某個保留目錄的上層，也就是同一路徑同時被當成檔案與目錄（04 §3.1）
- 目標的檔名含 `.rosamta-tmp.`

清除計畫不得刪除保留位置內的檔案；狀態檔的舊紀錄指向保留位置時，該項目保留並回報原因。初始化時，來源目錄、設定目錄與狀態目錄也不得互相包含。路徑是否相同或互相包含，依 §6 的路徑比較判定，包含大小寫與別名。

### 5.3 設定檔的共通規則

manifest、Profile、使用者模組與本機設定都是 TOML 檔，遵守以下規則。

讀取：

- 檔案須是 UTF-8。開頭的 UTF-8 BOM 會被略過；其他無法解碼的位元組，回報檔案路徑與所在的行。
- 解析前把 CRLF 轉成 LF。來源目錄在 Windows 上可能被 git 轉成 CRLF；轉換後，多行字串的值在三個平台都相同（§2.2 探查結果的最後一列）。換行數目不變，診斷的行號仍對應原檔。
- 不認得的鍵一律是錯誤，回報檔案、行號與鍵名，並列出該位置可用的鍵（FR-MAN-029）。四種檔案都適用，打錯的鍵才不會被默默忽略。
- 名稱的格式：輸出名稱為 `[A-Za-z0-9][A-Za-z0-9_-]*`；模組與欄位名稱為 `[A-Za-z_][A-Za-z0-9_]*`，因為範本以 `theme.foreground` 這種屬性語法引用它們；標籤為 `[A-Za-z0-9_-]+`。名稱區分大小寫。

指令修改這四種檔案時（FR-MAN-030），沿用 §2.2 的規則。§2.2 留下的兩項，在下列第 3、4 點決定：

- 修改值時沿用原值的 decor（前後空白與行尾註解）。修改 inline table 中的鍵時，維持 inline table 的寫法。
- 整份使用 CRLF 的檔案，先轉成 LF 編輯，完成後轉回 CRLF。檔案開頭有 BOM 時保留。
- **混用 LF 與 CRLF 的檔案拒絕編輯**，回報檔案路徑與第一個換行方式不同的行，回傳 `1`。無論統一成哪一種，都會改到與這次修改無關的行，違反 FR-MAN-030；讓使用者先統一換行，結果才可預期。讀取不受影響。
- **在既有表格中新增鍵時，沿用同一表格最後一個鍵的縮排**（decor 的前綴）；表格是空的時不縮排。toml_edit 本身不會沿用（§2.2）。
- 新增表格（新的輸出或內建輸出的覆寫）加在檔案結尾，與前文隔一個空行，以 `key = value` 的標準寫法輸出。
- 移除表格時，緊接在上方的註解視為該宣告的一部分，一起移除（§2.2）。

### 5.4 來源目錄與 manifest

來源目錄的結構：

```
<來源目錄>/
├── manifest.toml   輸出的宣告
├── profile.toml    Profile（§5.7）
├── modules/        使用者模組（§5.5），底下任意層的 *.toml
├── templates/      慣例位置，不是必要的
└── files/          納入管理的檔案（FR-MAN-023）的預設位置
```

只有 `manifest.toml`、`profile.toml` 與 `modules/` 的名稱有固定意義。範本與原樣複製來源的位置由 manifest 指定，檔名不影響任何屬性（FR-MAN-006）。`manifest.toml` 不存在時，回報來源目錄的路徑，回傳 `1`。`profile.toml` 不存在時視為沒有條件，所有輸出都不啟用。`modules/` 不存在時視為沒有使用者模組。

納入管理（FR-MAN-023）預設把檔案複製到 `files/` 底下，沿用目標在 home 內的相對路徑，例如 `~/.config/nvim/init.lua` 複製到 `files/.config/nvim/init.lua`。預定位置已被占用時，在副檔名前依序加上 `-2`、`-3`，例如 `init-2.lua`、`.gitconfig-2`，加到 `-99` 仍被占用就回報失敗（04 §2）。

manifest 有兩種表格，檔案的頂層不能有其他鍵：

- `[outputs.<名稱>]`：使用者宣告的輸出
- `[builtin.<名稱>]`：內建輸出的覆寫（FR-MAN-011）

覆寫與新輸出分成兩種表格，拼錯內建輸出的名稱時，回報的是「沒有這個內建輸出」並列出相近的名稱，而不是被當成一個缺少屬性的新輸出。`[outputs.*]` 的名稱與內建輸出相同時，預檢失敗，指出應改用 `[builtin.*]`。

| 屬性 | TOML 型別 | 未寫時 | 說明 | 需求 |
| --- | --- | --- | --- | --- |
| `template` | 字串 | — | 範本的路徑，相對於來源目錄，以 `/` 分隔。以 `builtin:` 開頭時指內建範本 | FR-MAN-001、FR-TPL-003 |
| `copy` | 字串 | — | 原樣複製的來源檔路徑，規則同 `template` | FR-TPL-006 |
| `target` | 字串或表格 | — | 字串表示三個平台相同；表格的鍵為 `linux`、`macos`、`windows`，只寫需要的平台 | FR-MAN-007–010 |
| `ownership` | 字串 | `"full"` | `"full"`（完整管理）或 `"create-only"`（只在不存在時建立） | FR-MAN-012、FR-MAN-013 |
| `permissions` | 字串 | 不宣告 | 八進位的權限位元，`"400"`–`"777"`，也就是必須含擁有者的讀取位元 `0400`。可加前導 `0`，例如 `"0600"`；唯讀的 `"0400"` 可以，`"0200"` 不行。不接受 setuid 等特殊位元。三個平台都檢查，但 Windows 上不套用 | FR-MAN-015、FR-MAN-016 |
| `takeover` | 布林 | `false` | 是否接管目標路徑上未受管理的檔案 | FR-MAN-018–020 |
| `removed` | 布林 | `false` | 只用於 `[builtin.*]`，見 §5.13 | FR-MAN-025 |

`[outputs.*]` 必須有 `target`，以及 `template`、`copy` 兩者之一。延後的 FR-MAN-014、FR-MAN-017 沒有對應的屬性，寫了會被當成不認得的鍵。`permissions` 以字串表示，因為 TOML 的整數不允許前導零，使用者寫 `0600` 會是語法錯誤，寫 `0o600` 又不是一般的寫法。

`permissions` 不含擁有者的讀取位元時，`ConfigLoader` 回報 `config.invalid-value`，位置是該輸出的 `permissions` 那一行，`subjects` 列出該輸出。manifest 因此不完整，預檢失敗，不寫入任何輸出（§4.15，FR-MAN-015）。擁有者要能讀取，rosamta 之後才能讀取輸出檔、比較內容，判斷是否有 drift（§5.11）。同一份 manifest 在三個平台共用，所以 Windows 上也檢查。這條規則只檢查宣告的值，`Permissions` 型別本身仍是 `0`–`0o777`：狀態檔的 `mode`（§5.10）也用這個型別，接受 drift 時記錄的目前權限不一定含 `0400`。

`target` 的寫法（展開、正規化與 home 邊界的檢查見 §6）：

- 以 `~` 開頭表示 home；`${NAME}` 引用環境變數 `NAME`（FR-MAN-009）；`$$` 表示字面的 `$`。
- 路徑以 `/` 分隔，manifest 中的文字不得含 `\`；環境變數的值可以含 `\`，例如 Windows 的 `APPDATA`。
- 展開後不是絕對路徑、引用了未定義的環境變數，或含有無法以 UTF-8 表示的字元時，預檢失敗。

`[builtin.*]` 只寫要改的屬性，其餘沿用內建宣告（FR-MAN-011）。合併以屬性為單位，`target` 例外：表格形式依平台合併，只寫 `target.linux` 時，其他平台沿用內建路徑；字串形式則取代三個平台。覆寫 `template` 或 `copy` 時，取代內建輸出的來源。

```toml
# 原樣複製，三個平台相同的目標路徑
[outputs.gitconfig]
copy = "files/.gitconfig"
target = "~/.gitconfig"

[outputs.nvim]
copy = "files/.config/nvim/init.lua"
target.linux = "~/.config/nvim/init.lua"
target.macos = "~/.config/nvim/init.lua"
target.windows = "${LOCALAPPDATA}/nvim/init.lua"
takeover = true             # 第一次套用時接管既有的設定檔

[outputs.ssh-config]
template = "templates/ssh_config.j2"
target = "~/.ssh/config"
permissions = "0600"

# 只改內建輸出在 Linux 的目標路徑與範本（FR-TPL-003）
[builtin.ghostty]
target.linux = "~/.config/ghostty/rosamta"
template = "templates/ghostty.j2"
```

### 5.5 使用者模組與欄位宣告

`modules/` 底下的檔案有兩種表格，可以寫在同一個檔案，也可以分開；檔名與檔案的讀取順序不影響結果（FR-PRF-011）：

- `[modules.<模組>]`：宣告使用者模組與它的欄位（FR-MOD-001、FR-MOD-004）
- `[values.<模組>]`：設定欄位值，屬於覆寫層級 2「使用者模組」。內建模組與使用者模組的值都寫在這裡

```toml
# modules/colors.toml
[values.theme]
foreground = "#c0caf5"
background = "#1a1b26"

[modules.prompt]
version = 1

[modules.prompt.fields.width]
type = "integer"
required = true
min = 1
max = 72
description = "提示列的最大寬度"

[modules.prompt.fields.style]
type = "enum"
options = ["plain", "powerline"]

[values.prompt]
width = 40
```

`[modules.<模組>]` 的 `version` 是模組格式版本，供範本宣告相容版本（FR-TPL-004、§5.9）；未寫時沒有版本，宣告了相容版本的範本引用這個模組時，預檢失敗。模組名稱不得與內建模組相同，也不得與範本的全域名稱相同（`host` 與 §4.5 註冊的函式）。

欄位宣告的鍵：

| 鍵 | 適用的型別 | 說明 |
| --- | --- | --- |
| `type` | 全部 | `"string"`、`"integer"`、`"decimal"`、`"boolean"`、`"color"`、`"enum"`、`"list"`、`"map"`，對應 SRS §3.4.1 的八種型別。必填 |
| `required` | 全部 | 是否必填，預設 `false` |
| `description` | 全部 | 說明文字，供 IF-006 顯示 |
| `min`、`max` | `integer`、`decimal` | 允許的最小值、最大值（含） |
| `options` | `enum` | 選項清單，不得為空、不得重複。必填 |
| `items` | `list` | 元素的宣告，寫成 inline table，可用的鍵與欄位宣告相同，但不含 `required`、`description`。必填 |
| `min_items`、`max_items` | `list` | 元素個數的下限、上限（含） |
| `keys` | `map` | 名稱的格式：`"identifier"`（`[A-Za-z_][A-Za-z0-9_]*`）或 `"word"`（不含空白與控制字元的非空字串），預設 `"word"` |
| `values` | `map` | 值的宣告，寫法同 `items`。必填 |
| `default` | 全部 | 只用於內建模組的宣告（§5.6）；使用者模組的值寫在 `[values.*]` |

名稱的格式只提供這兩種，不開放正規表示式：格式本身也是設定檔相容性的一部分（MNT-002），固定的格式較容易在同一個 major 版本內維持不變。

欄位值的 TOML 表示：

| 型別 | TOML 表示 | 檢查與正規化 |
| --- | --- | --- |
| `string` | 字串 | 不得為空 |
| `integer` | 整數 | 64 位元有號整數 |
| `decimal` | 浮點數或整數 | 整數視為同值的小數；不接受 `nan`、`inf` |
| `boolean` | 布林 | — |
| `color` | 字串 | `#` 加 6 位十六進位數字，不分大小寫（DATA-001）。檢查後轉成小寫再交給範本，`#FF8000` 與 `#ff8000` 因此產生相同的輸出 |
| `enum` | 字串 | 必須是 `options` 之一 |
| `list` | 陣列 | 每個元素依 `items` 檢查 |
| `map` | 表格或 inline table | 名稱依 `keys` 檢查，值依 `values` 檢查 |

同一層級的重複：同一個模組只能在一個檔案中宣告；同一個欄位值只能由一個檔案設定。違反時預檢失敗，列出每一處的檔案與行號（FR-PRF-012）。不同檔案設定同一個模組的不同欄位不算重複。`[values.*]` 引用未宣告的模組或欄位時，預檢失敗並列出名稱相近的欄位。

選填欄位在四個層級都沒有值時，以 `none` 傳入範本（§2.3）。

### 5.6 內建模組、輸出與範本

內建模組以與 §5.5 相同的格式宣告，加上 `default`，編進執行檔（DC-004）。四個模組的格式版本都是 `1`。

| 模組 | 欄位 | 型別 | 必填 | 範圍或格式 | 預設值 | SRS §3.4.2 的設定 |
| --- | --- | --- | --- | --- | --- | --- |
| `theme` | `foreground` | color | 是 | — | `#e5e5e5` | 前景色 |
| `theme` | `background` | color | 是 | — | `#000000` | 背景色 |
| `theme` | `cursor` | color | 否 | — | — | 游標顏色 |
| `theme` | `ansi` | list，元素為 color | 是 | 剛好 16 個 | xterm 的預設 16 色（下方） | ANSI 16 色 |
| `theme` | `opacity` | decimal | 否 | 0–1 | — | 背景透明度 |
| `font` | `family` | string | 否 | — | — | 字型名稱 |
| `font` | `size` | decimal | 否 | 1–200 | — | 字級 |
| `shellrc` | `env` | map，名稱為 `identifier`，值為 string | 否 | — | — | 環境變數 |
| `shellrc` | `aliases` | map，名稱為 `word`，值為 string | 否 | — | — | alias |
| `shellrc` | `path` | list，元素為 string | 否 | — | — | 加入 `PATH` 的目錄 |
| `terminal` | `cursor_shape` | enum | 否 | `block`、`beam`、`underline` | — | 游標形狀 |
| `terminal` | `scrollback` | integer | 否 | 0–100000 | — | 捲動行數 |
| `terminal` | `keybindings` | map，名稱為 `word`，值為 enum | 否 | 名稱是按鍵組合，例如 `ctrl+shift+c`；值為 `copy`、`paste`、`new_tab`、`close_tab`、`next_tab`、`previous_tab`、`increase_font_size`、`decrease_font_size`、`reset_font_size` | — | 快捷鍵 |

`ansi` 的預設值依序為 `#000000`、`#cd0000`、`#00cd00`、`#cdcd00`、`#0000ee`、`#cd00cd`、`#00cdcd`、`#e5e5e5`、`#7f7f7f`、`#ff0000`、`#00ff00`、`#ffff00`、`#5c5cff`、`#ff00ff`、`#00ffff`、`#ffffff`；`foreground` 與 `background` 取其中第 7 與第 0 色。

必填欄位都有預設值（DATA-003）。沒有預設值的欄位都是選填，未設定時內建範本不輸出對應的設定，讓程式使用自己的預設值（DATA-004）。字型名稱與字級沒有跨平台都適用的預設值，因此是選填。快捷鍵的值是不分程式的動作名稱，由各內建範本轉成目標程式的寫法，同一份設定才能套用到不同的終端機。

**內建輸出與內建範本**：每個內建範本對應一個同名的內建輸出，以 `builtin:<名稱>` 引用（§5.4）。內建輸出不會自動啟用，要在 Profile 的 `enable` 列出（FR-PRF-006）。

| 內建輸出與範本 | 程式 | `program` | `format_version` | 目標路徑 | 引用的模組 |
| --- | --- | --- | --- | --- | --- |
| `ghostty` | Ghostty | `ghostty` | `1.2` | Linux、macOS：`~/.config/ghostty/config` | `theme`、`font`、`terminal` |
| `alacritty` | Alacritty | `alacritty` | `0.15` | Linux、macOS：`~/.config/alacritty/alacritty.toml`；Windows：`${APPDATA}/alacritty/alacritty.toml` | `theme`、`font`、`terminal` |
| `posix-shell` | POSIX shell（bash、zsh 等） | `sh` | `POSIX.1-2017` | Linux、macOS：`~/.config/shell/rosamta.sh` | `shellrc` |
| `powershell` | PowerShell | `powershell` | `5.1` | Windows：`~/Documents/PowerShell/rosamta.ps1` | `shellrc` |

- 兩個終端機涵蓋三個平台：Ghostty 沒有 Windows 版，Alacritty 三個平台都有。shell 環境依平台分成 POSIX shell 與 PowerShell。
- 終端機的設定檔直接寫到程式讀取的位置，與 SRS 3.2.8 的例子相同；已有設定檔的使用者可宣告 `takeover`，或以 `[builtin.*]` 改變目標路徑。shell 的輸出則寫到獨立的檔案，由使用者在自己的啟動檔載入，例如在 `~/.bashrc` 加上 `. ~/.config/shell/rosamta.sh`：`~/.bashrc` 與 PowerShell 的 `$PROFILE` 通常還有使用者自己的內容，完整管理會覆寫它們。
- `format_version` 是撰寫範本時依據的版本。`powershell` 只使用 Windows PowerShell 5.1 也支援的語法，PowerShell 7 同樣能載入。實作開始時若各程式已有新的穩定版，依新版撰寫範本並更新本表。
- 每個欄位至少由一個內建範本使用（DATA-002）。`terminal.scrollback` 只有 Alacritty 的範本使用：Ghostty 的捲動上限以位元組計，無法由行數換算。上限 100000 是 Alacritty 接受的最大值。單元測試逐一修改每個欄位的值，確認至少一個內建輸出的內容改變，並逐一確認每個內建範本都有 `program` 與 `format_version`（FR-TPL-002）。

### 5.7 Profile

`profile.toml` 以 `[[rules]]` 列出條件：

| 鍵 | TOML 型別 | 說明 | 需求 |
| --- | --- | --- | --- |
| `os` | 字串 | `"linux"`、`"macos"` 或 `"windows"` | FR-PRF-001 |
| `hostname` | 字串 | 主機名稱，比較時不分 ASCII 大小寫。Windows 的主機名稱常以大寫顯示 | FR-PRF-002 |
| `tags` | 字串陣列 | 主機必須具備的標籤，全部都要有 | FR-PRF-003 |
| `enable` | 字串陣列 | 條件成立時啟用的輸出名稱 | FR-PRF-005 |
| `values` | 表格 | `[rules.values.<模組>]`，條件成立時的欄位值，屬於覆寫層級 3 | FR-PRF-008 |
| `id` | 字串 | 選填。條件的名稱，格式同輸出名稱（§5.3），同一檔案內不得重複。欄位查詢以它表示值來自哪個條件 | FR-PRF-013 |

```toml
[[rules]]                   # 所有主機
enable = ["gitconfig", "nvim"]

[[rules]]
os = "linux"
tags = ["laptop"]
enable = ["ghostty"]

[[rules]]
id = "work"
tags = ["work"]
enable = ["ssh-config"]
[rules.values.font]
size = 13
```

`os`、`hostname`、`tags` 都沒寫的條件對所有主機成立。同一條件內的項目全部符合才成立；一個輸出被多個條件啟用時，任一條件成立就啟用（FR-PRF-007）。條件的列出順序不影響結果：兩個成立的條件設定同一個欄位時，預檢失敗並列出兩處（FR-PRF-012），不由順序決定勝負。不成立的條件中的 `values` 不參與比較。

`id` 讓欄位查詢的來源在編輯後仍可辨認：沒有 `id` 的條件只能以所在的行表示，在前方插入條件後行號就變了。兩條規則的 `id` 相同時，載入失敗，列出兩處的行（`profile.duplicate-rule-id`）。`id` 已列在 `config::schema` 中，`schema profile` 會說明它。

`enable` 列出不存在的輸出名稱時，只在標準錯誤顯示警告，不阻擋套用。停止管理（FR-MAN-025）只修改 manifest，Profile 中留下的名稱因此不會讓下次套用失敗。

### 5.8 本機設定

`local.toml` 放在設定目錄（§5.1），不在來源目錄（DATA-005）：

| 鍵 | TOML 型別 | 說明 | 需求 |
| --- | --- | --- | --- |
| `source` | 字串 | 來源目錄的位置，可用 `~`，必須在 home 內；未寫時使用預設位置 | FR-INI-004、FR-INI-005 |
| `tags` | 字串陣列 | 這台主機的標籤 | FR-PRF-004 |
| `values` | 表格 | `[values.<模組>]`，覆寫層級 4 的欄位值 | FR-PRF-009 |

```toml
source = "~/dotfiles"
tags = ["work", "laptop"]

[values.font]
size = 14
```

本機設定不存在時，視為沒有標籤、沒有覆寫，來源目錄使用預設位置。初始化時合併本機設定的方式見 §4（FR-INI-008），編輯規則依 §5.3。

### 5.9 範本的中繼資料

範本可以在檔案開頭以 MiniJinja 的註解寫中繼資料，內容是 TOML：

```
{#- rosamta
program = "ghostty"
format_version = "1.1"
[requires]
theme = 1
font = [1, 2]
-#}
background = {{ theme.background }}
```

| 鍵 | 說明 | 需求 |
| --- | --- | --- |
| `program` | 對應的程式名稱 | FR-TPL-002 |
| `format_version` | 該程式設定格式的版本，字串 | FR-TPL-002 |
| `requires` | 相容的模組格式版本，每個模組寫一個整數或整數陣列 | FR-TPL-004 |

只有檔案的開頭恰好是 `{#- rosamta` 加換行時，這段註解才被當成中繼資料。內建範本必須有 `program` 與 `format_version`，以單元測試逐一檢查；使用者範本可以省略整段。預檢比較 `requires` 與模組的格式版本：模組的版本不在宣告之列，或模組沒有宣告版本，預檢失敗，列出範本路徑、模組名稱與雙方的版本（FR-TPL-005）。

中繼資料寫在範本裡，而不是 manifest：相容的版本取決於範本引用了哪些欄位，是範本內容的性質；寫在範本裡，範本被複製到其他來源目錄或覆寫內建範本時，宣告會一起帶過去。

這個寫法不需要另外剝除：MiniJinja 渲染時把註解當成空白，`-#}` 去掉註解後的換行，錯誤訊息的行號仍是檔案的實際行號，中繼資料也不會被列為欄位引用。pilot P5 以 MiniJinja 3.1.0 驗證了這幾點。`-#}` 也會去掉中繼資料之後的空行，範本的內容若須以空行開頭，改用 `{{ "\n" }}` 輸出。

### 5.10 狀態檔

狀態檔是狀態目錄中的 `state.json`。狀態檔只由 rosamta 讀寫，不需要保留註解與格式，所以不用 TOML。JSON 的讀寫與 IF-004 的結構化輸出共用 serde_json，不需要另一個套件；500 筆紀錄約 150 KB，解析時間遠小於 PERF-001 的 1 秒。

```json
{
  "format": 1,
  "outputs": [
    {
      "name": "ssh-config",
      "target": ".ssh/config",
      "parent": { "file_id": "00000000000002f1" },
      "observed": { "sha256": "9f86d081…", "mode": "0600" },
      "desired": { "sha256": "9f86d081…", "mode": "0600" }
    }
  ]
}
```

| 欄位 | 說明 |
| --- | --- |
| `format` | 狀態檔的格式版本，第一版為 `1` |
| `outputs[].name` | 輸出名稱（DATA-006） |
| `outputs[].target` | 目標路徑，以 home 內的相對路徑表示，以 `/` 分隔（DATA-006）。不含 home 本身，使用者的 home 改名後紀錄仍有效 |
| `outputs[].parent` | 寫入或確認紀錄時，目標父目錄的檔案身分：`file_id` 為十六進位的檔案編號，Windows 另有十六進位的 `volume`。用來確認父目錄在兩次套用之間沒有被替換（04 §3.1、§5.11） |
| `outputs[].observed` | 實際基準：上次記錄時目標的比較資料 |
| `outputs[].desired` | 期望基準：上次記錄時期望內容的比較資料 |
| `outputs[].forget_pending` | 只在停止管理尚未完成時出現，值為 `true`（§5.13） |

比較資料（03 的 `ComparisonMetadata`）有兩個欄位：

- `sha256`：內容的 SHA-256，十六進位小寫。原樣複製的期望內容是來源檔的位元組；範本的期望內容是渲染結果的 UTF-8 位元組。
- `mode`：權限位元，以八進位字串表示，範圍 `"000"`–`"777"`。不檢查擁有者的讀取位元（§5.4）：接受 drift 時記下的是目標目前的權限，可能不含 `0400`。只在輸出宣告了權限，而且平台是 Linux 或 macOS 時記錄；否則為 `null`。未宣告的權限因此不會參與 drift 判定（FR-MAN-016）。

紀錄以 `target` 識別，同一個目標路徑只有一筆紀錄（依 §6 的路徑比較）。同一個輸出名稱可以有兩筆紀錄，例如輸出改了目標路徑，而舊路徑上被修改過的檔案仍保留（FR-DRF-013）。寫入時依 `target` 排序，內容相同的狀態就是相同的位元組。

`parent` 不記錄 Linux 與 macOS 的 `st_dev`：裝置編號由核心在掛載時配給，例如 btrfs 的 subvolume 使用匿名裝置編號，重新開機後可能改變（ASM-15）。

SEC-001：狀態檔只有名稱、路徑、檔案編號、權限位元與 SHA-256，沒有輸出的內容。SHA-256 無法還原內容，但很短而且可猜測的內容，例如只有四位數字的檔案，可以用窮舉比對出來。輸出中的機密由使用者保護（AS-7），狀態目錄的權限為 `0700`。

載入時（REL-003、REL-004）：

- 檔案不存在：視為空紀錄。
- JSON 語法錯誤、缺少欄位、有不認得的欄位、`target` 重複、`sha256` 或 `file_id` 不是合法的十六進位，都視為損毀：預檢失敗，指出狀態檔路徑，不覆寫它。
- `format` 大於 `1`：同樣阻擋，但訊息說明狀態檔由較新版本的 rosamta 寫入，而不是說檔案損毀。

### 5.11 比較基準與判定

本節是 03 C3 兩份基準的演算法，以 03 §12「兩份比較基準」的三組案例驗證。以下 C 表示目標現況的比較資料，N 表示本次的期望，O、D 分別是紀錄中的實際基準與期望基準。C 是否含權限，依本次輸出的宣告決定（§5.10）。

- **C 符合 N**：`sha256` 相同；N 有 `mode` 時，目前的權限也與它相同。
- **外部修改**：C 與 O 的 `sha256` 不同，或 O 有 `mode` 而目前的權限與它不同。O 沒有 `mode` 時不比較權限，宣告權限之前的紀錄因此不會被當成 drift。
- **來源改變**：N 與 D 的 `sha256` 或 `mode` 不同。

**紀錄位置確認**：紀錄的 `target` 與本次目標路徑相同，而且目前父目錄的檔案身分等於 `parent`。父目錄不存在時，目標也不存在。位置無法確認時，啟用的輸出依「沒有紀錄」處理，清除則保留。只有一般檔案才比較內容；目標是符號連結或其他類型時，依 04 §3.1 的表格與 §6 處理。

完整管理、啟用、有紀錄且位置確認的輸出，依序判斷：

| 列 | 條件 | 動作 | 處理 | 套用後的紀錄 |
| --- | --- | --- | --- | --- |
| 1 | 目標不存在 | 建立 | — | O = D = N |
| 2 | C 的內容與 N 相同 | 不變；N 有 `mode` 而目前的權限不同時為更新，只變更權限（FR-MAN-015） | 不列為 drift 衝突。O ≠ C、D ≠ N 或權限有變更時更新紀錄，項目為完成（FR-DRF-002） | O = D = N |
| 3 | 沒有外部修改，來源沒有改變 | 不變 | —（曾接受 drift 時，目標維持接受的內容）；紀錄的名稱與輸出不同時只改名稱，項目為完成（§4.12） | 不變，名稱為本輸出的名稱 |
| 4 | 沒有外部修改，來源改變 | 更新 | 內容不同才重寫；權限不同才變更（FR-PLN-002） | O = D = N |
| 5 | 有外部修改 | drift 衝突 | 略過、覆寫或接受（FR-DRF-004–006）；嚴格模式下整批不寫入（FR-DRF-009） | 略過：不變；覆寫：O = D = N；接受：O = C，D = N |

沒有紀錄、或紀錄位置無法確認的一般檔案：C 符合 N 時直接納管，O = C，D = N（FR-MAN-021）；不符合時，有接管授權就備份後寫入，O = D = N，否則保留（FR-MAN-019、FR-MAN-020）。C 的內容相同但權限不同時不算符合，要變更權限也須接管授權，才不會在未授權的情況下改動未受管理的檔案。

只在不存在時建立（FR-MAN-013）：目標不存在時建立，O = D = N；目標存在時為「不變」，不比較內容，除了改成本輸出的名稱（§4.12）以外不更新紀錄，不列為 drift。沒有紀錄而目標已存在時，也不建立紀錄。

清除（輸出被移除、停用或改了目標路徑）：

| 舊目標的狀況 | 處理 |
| --- | --- |
| 不存在 | 只移除紀錄，項目為完成（FR-DRF-015） |
| 不是一般檔案、位置無法確認，或位於保留位置 | 保留檔案與紀錄，回報原因 |
| 沒有外部修改 | 刪除，並移除紀錄（FR-DRF-012） |
| 有外部修改 | 保留檔案與紀錄（FR-DRF-013）；指定刪除時才刪除（FR-DRF-014） |

紀錄帶有 `forget_pending` 時，無論輸出是否仍啟用，項目一律保留，原因是停止管理尚未完成（§5.13）。

三組案例。目標原為 A，紀錄 O = D = A，接著被外部改成 B：

| 案例 | 步驟 | C | N | 判定前的 O、D | 判定 | 結果 |
| --- | --- | --- | --- | --- | --- | --- |
| 接受後重跑不變 | 指定接受並套用 | B | A | A、A | 第 5 列，接受 | 目標仍為 B；O = B，D = A |
| | 不做任何修改再套用 | B | A | B、A | 第 3 列 | 不變，不列為衝突（FR-DRF-006） |
| 來源改後一般更新 | 接受後，模組改變，期望變成 E | B | E | B、A | 第 4 列 | 更新為 E，預覽的差異是 B 到 E；O = D = E（FR-DRF-008） |
| | 同上，但新期望恰好是 B | B | B | B、A | 第 2 列 | 不重寫，只把 D 更新為 B（04 §3.2） |
| 目標再改後偵測 drift | 接受後，目標又被改成 F | F | A | B、A | 第 5 列 | drift 衝突 |
| | 同上，但改成的內容恰好是 A | A | A | B、A | 第 2 列 | 只更新紀錄，項目為完成（FR-DRF-002） |

04 A4 的三個輸出共用前景色的情境，是第一組案例與第二組案例的組合：曾接受 drift 的輸出走第 4 列或第 2 列，另外兩個輸出走第 4 列。

權限的兩個例子。宣告 `"0600"` 的輸出被外部改成 `0644`、內容不變：內容與 N 相同，屬第 2 列，把權限改回 `0600`，項目為完成，不列為 drift 衝突（SRS 3.2.7 節、FR-DRF-002、FR-MAN-015）。原本沒有宣告權限的輸出，在 manifest 加上 `"0600"`：內容同樣與 N 相同，屬第 2 列，只變更權限、不重寫內容（FR-MAN-015）。

### 5.12 接管備份

03 §12「接管備份與回復快照」的定案：

- 位置：`<狀態目錄>/backups/<批次編號>/<目標在 home 內的相對路徑>`，例如 `~/.local/state/rosamta/backups/20261109T061530Z/.config/ghostty/config`。沿用目標的相對路徑，使用者不必查表就能找到原檔。批次編號已唯一（§5.1），同一批次內兩個目標不會解析為同一路徑（FR-PLN-009），所以備份的名稱唯一。
- 只在批次中有接管時才建立批次目錄。目錄權限為 `0700`。
- 備份就是原本的目錄項目：一般檔案保留原內容與權限（SEC-003）；符號連結只保存連結本身（§7.4、ASM-11）。建立方式與跨檔案系統時的處理見 §6；備份目錄與目標不在同一個檔案系統時，建立方式不同，但位置與命名規則相同。
- 回報列出備份的絕對路徑（FR-MAN-019）。
- 保留：批次成功後，rosamta 不刪除也不覆寫備份，由使用者自行刪除。備份可能是原檔唯一的副本，SRS 也沒有規定保留期限。一個目標被接管後就成為受管理的輸出，之後不會再接管，所以備份的數量不超過被接管的目標數。
- 批次失敗：整批回復把原檔還原到目標路徑後，移除該項的備份，因為原檔已經回到原處；本批的備份目錄變空時一併移除。某個目標無法回復時，它的備份保留，回報列出備份位置，讓使用者自行取回（FR-APL-004）。

接管備份與回復快照是兩個不同的東西（03 S2）：快照放在 `txn/<批次編號>/`，供程式回復用，批次結束時清理；接管備份供使用者取回原檔，依上述規則保留。

### 5.13 停止管理的表示

**內建輸出**（03 §12「停止管理與同位置新輸出」）：內建輸出不在 manifest 中，無法「移除宣告」。停止管理時，在 manifest 寫入只含 `removed = true` 的覆寫：

```toml
[builtin.alacritty]
removed = true
```

- 合併內建宣告時，`removed = true` 的內建輸出不進入有效 manifest，所以不會在下次載入時重新出現，也不會被啟用、套用或清除。
- 表格中不得有其他屬性，否則預檢失敗。停止管理時，這個表格原有的其他屬性一併移除。
- 列出輸出（FR-MAN-026）仍顯示這個內建輸出，標示為已移除，使用者刪除這個表格就能恢復。
- 這與移除使用者輸出的宣告效果相同：手動寫入 `removed = true` 而不刪除狀態紀錄時，舊目標依 §5.11 清除，就像手動從 manifest 刪掉一個使用者輸出。寫在 manifest 而不是本機設定，因為從 manifest 移除使用者輸出也會影響所有主機，兩者一致。

**未完成的停止管理**：停止管理要寫兩個檔案，manifest 在來源目錄，狀態檔在狀態目錄，無法一次替換。04 §2 要求能辨識只完成一筆寫入的情況，在兩份資料一致前不清除、接管或改動該項目。寫入順序如下：

1. 狀態檔：在該輸出的紀錄加上 `forget_pending: true`，紀錄的名稱改成該輸出的名稱（§4.8）。
2. manifest：移除 `[outputs.<名稱>]`，或寫入 `[builtin.<名稱>] removed = true`。
3. 狀態檔：刪除該紀錄。

在第 1、2 步之後中止，紀錄都帶有 `forget_pending`，套用時該目標一律保留（§5.11），不會因為 manifest 已移除而被清除，也不會因為紀錄將被刪除而被接管。回報的原因提示使用者再執行一次停止管理；指令對已完成的步驟不重做，可以直接再執行。輸出從未套用過、沒有紀錄時，只做第 2 步。停止管理與套用之間的互斥見 §6。

## 6. 關鍵演算法與平台處理

本節定義路徑的表示與比較、檔案操作如何與重檢綁定、寫入與回復，以及多程序互斥，細化 03 §12 的「並行與外部修改」「路徑安全」，以及本文件 §5 的路徑規則。演算法只依賴 §7 的平台假設，其中本節新增的列在 §7.7。各演算法由哪個類別負責見 §4；同步點與故障注入見 §8。

### 6.1 home 與路徑

**home**：執行檔啟動時以 Rust 的 `std::env::home_dir` 取得 home，放進 `HostContext`，整次執行使用同一個值。Linux 與 macOS 取環境變數 `HOME`，未設定或為空時查詢使用者資料庫（`getpwuid_r`）；Windows 取 `USERPROFILE`，未設定或為空時呼叫 `GetUserProfileDirectoryW`。測試因此可以用環境變數指定 home（§8.1）。

home 必須是存在的目錄，而且是絕對路徑，不得是檔案系統的根目錄（`/`、`C:\`）；也必須屬於目前的使用者，其他帳號不能寫入：

- Linux 與 macOS：以 home 的 handle `fstat`，`st_uid == geteuid()`，而且 `mode & 0o002 == 0`（不是 world-writable）。判斷是 core `host` 的純邏輯 `validate_unix_home_metadata(home, st_uid, euid, mode)`，platform 只取得 `fstat` 的結果，三平台的 CI 都能測試。
- Windows：擁有者是目前的使用者，DACL 沒有授予 `Everyone` 或 `Users` 寫入的權限。

任一項不符時，除了顯示說明以外的子指令都回報 `host.home-invalid`，附 home 的值與原因，回傳 `1`。`HOME=/tmp` 這類共用目錄（`1777`）會被擋下：其他帳號能在其中預先放入連結或檔案，rosamta 的觀測與綁定就無法保護輸出。容器與 CI 建立的臨時 home 屬於執行者，可以通過；`HOME` 與使用者資料庫的 home 不同時不另外警告。home 本身與它上層的路徑可以含連結，例如 `/home` 連到 `/var/home` 的系統，這是系統的配置，不在 rosamta 檢查的範圍內（ASM-05）。啟動時開啟 home 並持有它的 handle，記下檔案身分與實際路徑（Linux 與 macOS 用 `realpath`，Windows 用 `GetFinalPathNameByHandleW`）。之後所有的走訪都從這個 handle 開始。Windows 上這個 handle 不含 `FILE_SHARE_DELETE`，執行期間 home 不能被改名（ASM-08）。

**展開與正規化**：manifest 的 `target`、本機設定的 `source` 與 `XDG_*` 變數，依下列步驟轉成 home 內的相對路徑：

1. 展開 `~`、`${NAME}` 與 `$$`（§5.4），`~` 換成 home 的原值。
2. 展開後必須是絕對路徑。Linux 與 macOS 以 `/` 開頭；Windows 以磁碟代號加分隔符號開頭，例如 `C:\`，不接受 UNC 路徑（`\\server\share`）與裝置路徑（`\\?\`、`\\.\`）。
3. 以 `/` 分割，Windows 也以 `\` 分割。去掉空的元件與 `.`；遇到 `..` 時移除前一個元件。這是純文字的處理：rosamta 只依正規化後的路徑操作，不把原本的寫法交給作業系統解析，所以 `~/a/../b.conf` 一律指 `~/b.conf`，即使 `a` 是連結也一樣（FR-PLN-010）。
4. 去掉 home 的前綴。與 home 的原值或實際路徑相符都可以，例如 home 為 `/home/u`、實際路徑為 `/var/home/u` 時，兩種寫法都在 home 內。Linux 與 macOS 逐位元組比較；Windows 不分大小寫，因為磁碟代號與使用者目錄都由系統建立在不分大小寫的目錄中。不在 home 內時預檢失敗，回報原本的寫法與展開後的路徑（FR-MAN-010）。
5. 每個元件須符合名稱限制：不得為空；Windows 上不得含 `<>:"|?*` 與控制字元，不得以 `.` 或空格結尾，不得是保留的裝置名稱（`CON`、`PRN`、`AUX`、`NUL`、`COM1`–`COM9`、`LPT1`–`LPT9`，加上副檔名也一樣）。Win32 路徑會默默去掉結尾的 `.` 與空格，並把裝置名稱解讀成裝置，兩個不同的寫法因此可能指向同一個位置，或指向檔案系統以外，所以直接拒絕。拒絕 `:` 也排除了 NTFS 的替代資料流。

結果是 home 內的相對路徑，§5.10 的 `target` 就是它以 `/` 連接的寫法。目標、來源目錄、設定目錄與狀態目錄都不得等於 home 本身。Windows 的實作以 `\\?\` 加絕對路徑呼叫 API，不受 `MAX_PATH` 的長度限制；`\\?\` 不處理 `.` 與 `..`，所以正規化必須在此之前完成。

**走訪**：所有檔案操作都從 home 的 handle 逐層開啟目錄，不跟隨連結。Linux 與 macOS 用 `openat(O_NOFOLLOW | O_DIRECTORY)`（ASM-05）；Windows 以 `FILE_FLAG_OPEN_REPARSE_POINT` 開啟，拒絕 reparse point 並核對最終路徑（ASM-09），handle 帶 `FILE_LIST_DIRECTORY`、不含 `FILE_SHARE_DELETE`（ASM-08）。來源目錄中的範本與原樣複製來源，以同樣的方式從來源目錄的 handle 走訪（§3.1）。

規則只有一條：**路徑中的目錄都不得是連結**。目標本身可以是連結，依 04 §3.1 的表格處理。

| 情況 | 處理 |
| --- | --- |
| 啟用的輸出，目標的某一層上層目錄是連結 | 預檢失敗，指出是哪一層、連結指向哪裡，提示把 `target` 改成實際的路徑，回傳 `1`（04 §3.1「必須操作的目標類型不受支援」） |
| 待清除的舊目標，某一層上層目錄是連結 | 位置無法確認，保留檔案與紀錄（§5.11、A5） |
| 來源目錄、設定目錄或狀態目錄的路徑中有連結 | 除了顯示說明以外的子指令都失敗，回傳 `1` |
| 範本或原樣複製的來源檔是連結，或它的路徑中有連結 | 預檢失敗，回報路徑與類型（04 §3.1、A9） |

不跟隨目錄的連結，是因為預檢無法分辨使用者自己建立的連結和 A10 那種在兩次檢查之間換入的連結，兩者在檔案系統上完全相同。若要跟隨，每次重檢都要重新解析連結，並確認結果仍在 home 或來源目錄內，pilot 驗證的逐層 `O_NOFOLLOW` 也不再適用。代價是 `~/.config` 本身是連結的使用者，必須把 `target` 寫成連結指向的實際位置，預檢的訊息會指出這一點。來源檔不接受連結，理由相同；多個輸出可以直接在 manifest 引用同一個來源檔，不需要以連結共用。git 在不支援連結的環境（例如 Windows 未開啟 `core.symlinks`）會把連結存成一般檔案，這時讀到的是一般檔案。

尚不存在的上層目錄在執行時建立（§6.3）。

### 6.2 位置的比較

FR-PLN-009 與 FR-PLN-010 的目標碰撞、§5.2 的保留位置、§5.10 的紀錄比對，以及初始化時三個目錄互不包含，都使用同一種比較。路徑先依 §6.1 正規化，再從 home 走訪，轉成**位置鍵**：

- 已存在的元件，以檔案身分表示（ASM-04）。目標本身存在時也一樣。
- 從第一個不存在的元件起，以名稱表示。最深一個存在的目錄不分大小寫時，名稱逐字元轉成小寫（Unicode 的小寫對應）後再比較；新建的目錄沿用上層的設定，所以其後的元件都依同一規則。目錄是否區分大小寫由 `FsObserve` 回答（§3.1、§6.8）。

兩個位置鍵相同，表示同一個位置；一個是另一個的前段，表示一個路徑被當成另一個路徑的上層目錄，也就是同一路徑同時被當成檔案與目錄（04 §3.1）。

已存在的部分以身分比較，不必猜測檔案系統的命名規則：只差大小寫的名稱、Windows 的 8.3 短檔名，以及在 home 內兩處掛載同一個目錄（bind mount），都會得到相同的身分。指向同一個檔案的兩個 hard link 也算碰撞。

尚不存在的部分只能比較名稱，可能與檔案系統的實際規則不同，例如 macOS 把 Unicode 標準等價的名稱視為同一個檔案，而上述規則只處理大小寫。這類漏判不會造成覆寫：建立檔案一律不覆蓋既有項目（§6.3），後建立的一項會因目標已存在而失敗，依執行失敗整批回復（§6.6）。

FR-PLN-010 的兩個驗收例：`~/a/../b.conf` 在正規化時就變成 `~/b.conf`。Windows 上的 `~/.Config/app.conf` 與 `~/.config/app.conf`，若 `.config` 已存在，兩者走訪到同一個目錄身分；若不存在，home 不分大小寫，比較轉成小寫的名稱。兩種情況都判為碰撞，回報列出每個輸出的名稱、宣告位置與目標路徑（FR-PLN-009）。

位置鍵只在一次執行內有效（ASM-04）。狀態檔以相對路徑與父目錄身分記錄位置（§5.10）；載入後把紀錄的路徑轉成位置鍵，再與本次的目標比對。因此在 Windows 上把 `target` 的 `.Config` 改成 `.config`，新舊路徑是同一個位置，紀錄沿用並改寫成新的寫法，不會清除後重建。

### 6.3 觀測與操作綁定

預檢通過，不代表執行時目標仍然相同（03 §12「並行與外部修改」）。本節的做法：規劃時記錄觀測；每次操作前依觀測核對，並把核對和操作綁在同一組 handle 上；平台無法綁定的空窗，以操作後的核對找出並復原。

**觀測**：規劃時，`Planner` 為每個目標記錄下列資料。狀態檔、本機設定與 manifest 的讀取也記錄同樣的觀測。

- 位置：從 home 到父目錄，每一層的檔案身分。
- 存在狀態與類型：一般檔案、目錄、連結或其他類型，不跟隨連結判斷。Windows 只有 `IO_REPARSE_TAG_SYMLINK` 算連結，其他 reparse point（junction、OneDrive 的雲端檔案等）屬於其他類型（ASM-09）。
- 身分：目標存在時的檔案身分。
- 版本：一般檔案內容的 SHA-256，以及 Linux 與 macOS 的權限位元。開檔時使用 `O_NOFOLLOW | O_NONBLOCK`（ASM-21），開啟後以 handle 核對身分與類型，再讀取內容。不是一般檔案的目標只看類型，不開檔讀取（04 §3.1、A18）。

**綁定**：每一個會改變檔案、或讀取快照與備份的操作，都依下列步驟執行：

1. 從 home 走訪到父目錄，核對每一層的身分與觀測相同。本批建立的目錄，以建立時記下的身分核對。
2. 核對目標的存在狀態、類型與身分。操作依賴內容時（取代、刪除、擷取快照、製作備份），經由開啟的 handle 計算 SHA-256，與觀測的版本比較。
3. 透過步驟 1 持有的父目錄 handle 執行操作（下表）。
4. 再從 home 走訪一次，確認路徑仍通往持有的父目錄，且目標是操作預期的結果：本批寫入的檔案，或已不存在。
5. 步驟 1、2 不符時，不執行操作。步驟 4 發現路徑已不通往持有的目錄時，經由同一組 handle 復原這次操作（ASM-06）；發現目標不是預期的結果時，不再動它。三種情況都是觀測失效，依執行失敗處理（§6.6）。

Windows 的目錄 handle 擋下了改名（ASM-08），步驟 4 是多一層保險；Linux 與 macOS 擋不住（ASM-06），步驟 4 是唯一的防線。

各操作的實作如下，P 是持有的父目錄 handle，N 是目標的名稱，暫存檔見 §6.4：

| 操作 | Linux、macOS | Windows |
| --- | --- | --- |
| 建立 | 暫存檔寫好後 `linkat(P, 暫存檔, P, N)`，再以 `unlinkat` 移除暫存檔的名稱。N 已存在時 `linkat` 以 `EEXIST` 失敗，不覆蓋（ASM-16） | 以暫存檔的 handle 設定 `FileRenameInfoEx`，`RootDirectory` 為 P，不指定 `FILE_RENAME_FLAG_REPLACE_IF_EXISTS`（ASM-24）。不支援時改用 `MoveFileExW(暫存檔, N, MOVEFILE_WRITE_THROUGH)`，不指定 `MOVEFILE_REPLACE_EXISTING`。兩者在 N 已存在時都失敗（ASM-16） |
| 取代 | 交換式改名：以 `renameat2(RENAME_EXCHANGE)`（Linux）或 `renameatx_np(RENAME_SWAP)`（macOS）交換暫存檔與 N（ASM-17）。交換後，暫存檔的名稱指向被取代的檔案；核對它的身分與版本仍是觀測所見，不符時再交換一次換回來 | 以 `FILE_READ_DATA` 開啟目標，共用模式為 `FILE_SHARE_READ \| FILE_SHARE_DELETE`，不含 `FILE_SHARE_WRITE`，核對身分與版本；持有期間其他程序無法寫入目標。持有這個 handle，以暫存檔的 handle 設定 `FileRenameInfoEx`，旗標為 `FILE_RENAME_FLAG_REPLACE_IF_EXISTS \| FILE_RENAME_FLAG_POSIX_SEMANTICS`，`RootDirectory` 為 P（ASM-24）。磁碟區不支援時（FAT32、exFAT 等），改為共用模式只有 `FILE_SHARE_READ`（ASM-18），核對後關閉，立即 `MoveFileExW(MOVEFILE_REPLACE_EXISTING \| MOVEFILE_WRITE_THROUGH)`（ASM-02） |
| 刪除 | 以 `renameat` 把 N 改成暫存檔名稱，核對它的身分與版本，相符才 `unlinkat`；不符時以不覆蓋的改名移回 N（ASM-16）。被換入的可能是目錄，`linkat` 無法為目錄建立名稱，所以不用「建立」的方式 | 以 `DELETE \| FILE_READ_DATA` 開啟，共用模式只有 `FILE_SHARE_READ`，核對身分與版本後設定 `FileDispositionInfo`（ASM-10、ASM-18） |
| 變更權限 | `openat(O_NOFOLLOW \| O_NONBLOCK)` 開啟，核對身分與版本後 `fchmod` | 不適用（§5.4） |
| 建立目錄 | `mkdirat(P, N, 0777)`，權限為 `0777` 去掉 umask；再以 `O_NOFOLLOW` 開啟並記下身分 | `CreateDirectoryW`，繼承上層的 DACL；再依 §6.1 開啟並記下身分 |
| 刪除目錄（回復） | 核對身分後 `unlinkat(P, N, AT_REMOVEDIR)`，只能刪除空目錄 | 核對身分後設定 `FileDispositionInfo`，只能刪除空目錄 |

取代與刪除都先把舊檔移到另一個名稱、確認無誤後才放手：被換入的檔案、特殊檔案，或在最後一次核對後對原檔的就地修改，都會在交換或移開後被發現，並移回原位保留（A18、A19）。建立不覆蓋，所以最後一次確認位置為空之後才出現的檔案也會保留（A15）。

**剩下的空窗**：Windows 的取代改用 `FileRenameInfoEx` 後，核對的 handle 不含 `FILE_SHARE_WRITE`，持有到改名完成，其他程序無法對已核對的原檔就地寫入。但這個 handle 必須含 `FILE_SHARE_DELETE`，`FILE_RENAME_FLAG_POSIX_SEMANTICS` 才能取代仍開著的目標，所以其他有權限的程序在改名完成前，仍可把目標名稱改走，或換入另一個檔案；`FileRenameInfoEx` 依名稱取代，被取代的就是換入的檔案。改名換檔的空窗因此仍然存在（ASM-24）。退回 `MoveFileExW` 時，在關閉 handle 到 `MoveFileExW` 之間，就地寫入與改名換檔兩種空窗都有；Linux 與 macOS 的檔案系統不支援交換時（`EINVAL` 或 `ENOTSUP`），改用 `renameat` 直接取代，在最後一次核對與 `renameat` 之間也有空窗（ASM-07）。空窗內被換入的檔案或對原檔的修改會被取代掉，事後也無法發現。這段空窗只有一次系統呼叫的長度，位於同一個 `Prepared::execute` 呼叫內部，§8 的同步點都在它之外。

**管理與初始化的寫入**（04 §3.3 末段、A7、A12）沿用同一套操作：

- manifest 與本機設定的修改用「取代」，被取代的必須是讀取時的版本。使用者在指令執行期間以編輯器修改了檔案時，指令回報失敗，保留使用者的版本。原本不存在的本機設定用「建立」。
- 納入管理的來源副本用「建立」。預定位置在最後一次確認後才被占用時，依 §5.4 改用下一個名稱。寫入順序是先建立副本、再修改 manifest；manifest 修改失敗時刪除本次建立的副本。
- 輸出的上層目錄不存在時，`Executor` 以「建立目錄」依序建立，權限是上表的預設值。第一版沒有宣告目錄權限的方式：`~/.ssh` 這類需要私有權限的目錄不存在時，建立出來的權限是 `0777` 去掉 umask（通常是 `0755`），Windows 繼承上層的 DACL。這列為已知的限制，使用者須先自行建立私有的上層目錄（§12.3）。`private` 只用於 rosamta 自己的狀態目錄與備份目錄（§6.5）。
- 初始化在 clone 與 checkout 之間寫入的 `.git/info/attributes`，以持有的暫存目錄為起點建立，不跟隨連結（§4.16）。它與 git 寫入的檔案一樣，位置由持有的暫存目錄限制，不另外記錄觀測。
- 初始化取得遠端來源時，先 clone 到正式位置所在目錄中的 `.<名稱>.rosamta-tmp.<程序編號>.<序號>/`，確保與正式位置在同一個檔案系統，再以不覆蓋的方式把整個目錄改名到正式位置：Linux 用 `renameat2(RENAME_NOREPLACE)`，macOS 用 `renameatx_np(RENAME_EXCL)`，Windows 用不指定取代的 `MoveFileExW`（ASM-16）。git 的寫入不經由 rosamta 的 handle，改以下列方式限制在暫存目錄內（ASM-22，pilot P7）：Linux 與 macOS 以 `fchdir` 進入持有的暫存目錄後，依序執行 `git clone --no-checkout -- <url> .`、寫入 `.git/info/attributes`、`git checkout -f HEAD`（§4.16）；Windows 在三個步驟期間持有 home 到暫存目錄的每一層，不含 `FILE_SHARE_DELETE`（ASM-08）。clone 結束後，不論 git 成功與否，依步驟 4 確認路徑仍通往持有的暫存目錄。Linux 與 macOS 上仍有兩種情況：最後一次核對之後，暫存目錄或它的上層被整個搬到 home 外時，clone 寫入搬出去的目錄（同 ASM-06）；clone 進行中路徑上的目錄被換成連結時，git 已改用絕對路徑，之後的寫入可能經由連結落在 home 外。clone 後核對時路徑仍是改變後的狀態，兩者才會被發現，依 §4.16 回報，不刪除可能在 home 外的檔案。路徑在核對之前被還原時，核對通過，初始化依 git 的結果繼續：目錄被換成連結的期間，git 經由連結寫入的檔案可能留在 home 外，rosamta 無法發現。Linux 與 macOS 無法阻止其他程式替換路徑上的目錄，這個情況不另外處理。SRS 3.5 節把這些情況列入 DC-002 的適用範圍（SRS 1.4 版）。

### 6.4 檔案的寫入與權限

**暫存檔**：寫入一律先寫暫存檔，放在目標所在的目錄，命名依 §5.1。Linux 與 macOS 以 `openat(P, O_CREAT | O_EXCL | O_NOFOLLOW, 0600)` 建立（ASM-03），Windows 以 `CREATE_NEW` 建立。寫入完整內容後 `fsync`（Windows 為 `FlushFileBuffers`），設定最終的權限，記下它的身分，再依 §6.3 建立或取代。與 pilot P2 相同（ASM-01、ASM-02）。

**權限**（Linux、macOS）：暫存檔以 `0600` 建立，內容寫完後、建立或取代之前，以 `fchmod` 設成最終的權限：

| 情況 | 最終的權限 |
| --- | --- |
| 輸出宣告了 `permissions` | 宣告的值（FR-MAN-015） |
| 未宣告，目標已存在 | 原檔的權限位元（FR-MAN-016） |
| 未宣告，目標不存在 | `0666` 去掉 umask，與一般程式建立的檔案相同 |

內容在 `0600` 下寫入，寫完才放寬，不完整的內容不會被其他帳號讀到；最終的權限與輸出寫好後本來就會有的權限相同。新建的輸出不預設 `0600`，因為設定檔通常不需要保密，預設值與使用者以編輯器建立的檔案一致；需要保密的輸出以 `permissions` 宣告，例如 §5.4 的 `ssh-config`。umask 只能透過設定它來讀取，由執行檔在啟動時、還沒有其他執行緒時讀取一次並立即還原，交給 platform 的檔案系統實作。

**Windows 的存取控制**：

- 暫存檔沿用目錄繼承的 ACL（ASM-02）。取代既有檔案時，若原檔的 DACL 含有明確設定的項目，或設為不繼承上層，在寫入內容之前以 `GetSecurityInfo`、`SetSecurityInfo` 把原檔的 DACL 複製到暫存檔（ASM-19），取代後保有原本的存取設定（FR-MAN-016）。原檔的 DACL 全是繼承來的項目時不必複製，暫存檔繼承到的是同一組。
- rosamta 建立的狀態目錄、設定目錄，以及 `backups/`、`txn/` 底下的批次目錄，建立時就指定不繼承上層的 DACL：目前的使用者、`SYSTEM` 與 `Administrators` 完全控制，並由子項目繼承（ASM-19）。這與 Windows 為使用者 home 預設的設定相同，其他一般帳號無法存取（04 §3.3）。Linux 與 macOS 上這些目錄是 `0700`（§5.1）。目錄已存在時，不修改它的權限或 ACL。
- Windows 沒有權限位元，`permissions` 不套用，狀態檔的 `mode` 為 `null`（§5.4、§5.10）。SEC-003 只適用於 Linux 與 macOS。

### 6.5 回復快照、接管備份與殘留檔案

**回復快照**：批次中第一次要改動檔案時，`RecoveryManager` 建立 `txn/<批次編號>/`（§5.1）。每個要被取代或刪除的既有一般檔案，在操作前擷取快照：

1. 依 §6.3 步驟 1、2 開啟目標，經由同一個 handle 讀取，邊讀邊計算 SHA-256，寫入 `txn/<批次編號>/` 中的副本（Linux 與 macOS 為 `0600`），另記下原檔的權限位元，Windows 則記下 DACL。
2. 讀完後，以計算出的 SHA-256 與觀測的版本比較；不符時捨棄副本，視為觀測失效（A16）。比較的是實際讀到的位元組，讀取期間的修改會使結果不符，即使讀完後又改回也一樣。
3. 依 §6.3 步驟 4 確認路徑仍通往原本的目錄，確保讀到的不是替代位置的檔案（A16）。

只變更權限的項目不複製內容，只記下原權限。副本以序號命名，與目標的對應關係保存在記憶體中：批次只在同一個程序內回復，03 S5 沒有程序中止後自動復原的需求。

快照用複製，不用 hard link。hard link 與原檔是同一個檔案，擷取後原檔被就地修改時，快照也跟著改變，保存不了規劃時的版本。複製的代價是空間（§6.6）。

**接管備份**的建立方式（§5.12）：

- 一般檔案：先嘗試在備份目錄為原檔建立 hard link。Linux 與 macOS 用 `linkat`，建立後核對備份的身分與原檔相同；Windows 以原檔的 handle 用 `FileLinkInformation` 建立（ASM-11）。hard link 就是原檔本身，權限自然相同（SEC-003），也不占額外空間。備份目錄與目標不在同一個檔案系統，或無法建立 hard link 時（例如 `EXDEV`、`ERROR_NOT_SAME_DEVICE`，或 Linux 的 `fs.protected_hardlinks` 拒絕），改以快照的方式複製，Linux 與 macOS 再把副本的權限設成原檔的權限（SEC-003）。接管後只變更權限時（§4.14），目標仍是原檔，hard link 的備份會跟著變成新權限，所以一律改以複製建立。兩種方式都在建立後核對備份的版本。
- 連結：只能以 hard link 備份（§7.4），所以備份目錄必須與目標在同一個檔案系統。規劃時比較兩者的檔案系統（Linux 與 macOS 的 `st_dev`、Windows 的 volume 序號，在同一次執行內有效，ASM-04），不同時預檢失敗，回報目標與狀態目錄，回傳 `1`（04 §3.1「無法安全備份」）。不改用 `readlinkat` 加 `symlinkat` 複製連結：那樣回復時就要在目標路徑建立新的連結，正是 §7.4 為了 Windows 標準使用者與 DC-003 而避開的做法。連結的回復以這份備份為來源，不另外擷取快照。

**殘留檔案的清理**（§5.1 的暫存檔與 `txn/`）：

- 每個暫存檔，包括 §6.3 交換或移開後指向舊檔的名稱，在建立前先由 `TempJournal::stage` 登記到 `txn/<op_id>/journal` 並 `fsync`（§4.13）。每行含父目錄的相對路徑與身分 `dir_id`、暫存檔名稱與 CRC32。套用以批次編號為 `op_id`；管理與初始化以子指令名稱，它們寫入來源目錄與設定目錄的暫存檔也登記在這裡。
- 操作成功或回復結束後，依 journal 刪除仍存在的暫存檔，再刪除整個 `txn/<op_id>/`。暫存檔的刪除使用 `BoundFs::remove_temp`（§4.10），不經由 `StagedTemp`，也不建立新的 journal，所以清理不會再產生需要清理的暫存檔。它經過 §6.1 的走訪，父目錄的身分須等於 `dir_id`，名稱須符合 §4.13 的格式，不跟隨連結，只刪除一般檔案；暫存檔或它的父目錄已不存在時視為成功，所以回復刪除本批建立的目錄後，清理不會卡住。批次目錄連同其中的 journal 與快照，先以 `list_tree` 取得清單，核對清單的 `root` 仍是讀取 journal 時的批次目錄，再以 `FsOp::RemoveTree` 刪除；身分不同時保留目錄；清單以外或身分已改變的項目不刪除，以 `apply.cleanup` 回報（§4.13）。§6.3 中移不回原位而保留下來的外部檔案不刪除，回報它的位置。
- 程序中止後，下一個取得鎖定（§6.7）的指令在規劃之前，依 journal 以 `remove_temp` 清理每一個殘留的目錄，包括管理與初始化留在來源目錄中的暫存檔，再同樣以 `RemoveTree` 刪除該目錄。最後一行寫到一半時略過；其他行損毀時不刪除任何檔案，回報 `recovery.journal-corrupt`（§4.13）。journal 先登記、後建檔，所以登記時無法記下暫存檔的 `FileId`：程序在登記後、建檔前中止，而其他程式恰好在同一個目錄建立同名的一般檔案時，這個檔案會被刪除。這是 §4.13 列出的已知取捨。清理時以 `apply.stale-batch` 說明發現上次留下的暫存檔，以及這次有沒有清掉。中止的批次可能已改動部分輸出，但每個輸出都是完整的舊版或新版（REL-001），狀態檔也是（REL-002）。已寫入、狀態卻未提交的輸出，下次規劃時內容符合期望，依 §5.11 只更新紀錄或直接納管；已刪除而未提交的，依「舊檔不存在」只移除紀錄。所以不需要另外的復原步驟。
- 初始化取得遠端來源時使用的暫存目錄（§6.3）不在自動清理的範圍：它可能是 §4.16 回報 `init.stale` 或 `init.rollback-kept` 時刻意保留的目錄。下次初始化發現它時回報 `init.staging-exists`，由使用者確認後刪除。
- 預覽與查詢不取得鎖定，也不寫入，所以不清理；發現殘留的批次目錄時，只在標準錯誤提示。
- 清理失敗只在標準錯誤警告，不改變已提交的結果與 exit code（04 §3.3）。

### 6.6 批次的執行與回復

本節細化 03 S5。預檢通過後，`Executor` 依下列步驟執行：

1. **開始**：狀態檔存在時，依 §6.5 擷取它的快照，核對與首次載入的版本相同（A25）；不存在時記下「不存在」。失敗時不改動任何目標。
2. **逐項處理**：依計畫的順序處理每個項目，順序與預覽列出的相同。保留的項目不動。要建立的目標，先由淺到深建立不存在的上層目錄，每一個記為 `Done::DirCreated`；權限依 §6.3 的預設值，不能宣告（已知限制，§12.3）。要改動目標的項目，先擷取快照、需要時製作接管備份，再依 §6.3 執行。只更新紀錄的項目不動目標。任何一步失敗或觀測失效，停止處理後續項目，進入回復。
3. **提交前重檢**：依 04 §3.3，核對所有預定回報完成的項目，包括「不變」與只更新紀錄的項目。建立或更新的目標仍是本批寫入的檔案，內容與適用的權限都相同；刪除的目標仍不存在，或那裡是本批建立的目錄（§4.12）；其餘項目的身分、版本與宣告的權限仍與觀測相同。狀態檔仍是首次載入的版本。任何一項不符就是觀測失效。
4. **提交狀態**：狀態有變更時，把新狀態寫成暫存檔，依 §6.3 取代狀態檔，被取代的必須是首次載入的版本（A23）；原本沒有狀態檔時用「建立」。
5. **完成確認**：再做一次步驟 3 的核對；狀態檔改為核對它是本批寫入的檔案（有提交時），或仍是首次載入的版本（無須提交時）。通過才判定批次完成（A17、A26）。
6. **結束**：依 §6.5 清理快照、journal 與暫存檔，回報各項結果與接管備份的位置。

步驟 3 讓已經失效的批次不必提交狀態；步驟 5 涵蓋提交期間發生的改動。04 §3.3 要求重檢條件「維持到批次完成」，以步驟 5 為界，之後的改動不屬於本批。

**回復**：步驟 2 到 5 失敗時，依操作的相反順序處理本批改動過的每個目標，最後處理狀態檔。每一項都依 §6.3 綁定，先核對目標仍是本批操作後的結果：

| 本批的操作 | 回復前的核對 | 回復方式 |
| --- | --- | --- |
| 建立 | 目標仍是本批寫入的檔案，內容與權限相同 | 依 §6.3 刪除 |
| 更新、接管一般檔案 | 同上 | 以快照的內容與原權限（Windows 為原 DACL）寫成暫存檔，依 §6.3 取代。接管的備份在取代成功後刪除（§5.12） |
| 接管連結 | 同上 | 把備份改名回目標路徑，取代本批寫入的檔案（§7.4） |
| 刪除 | 父目錄仍在原位，目標仍不存在 | 以快照的內容與原權限依 §6.3 建立；位置已被占用時不覆蓋（A22） |
| 變更權限 | 目標的身分與內容未變，權限仍是本批設定的值 | 以 `fchmod` 改回原權限 |
| 建立目錄 | 仍是本批建立的目錄（身分相同），而且是空的 | 由深到淺，依 §6.3 刪除空目錄。身分不同時記為 `Changed`；身分相同而其中有其他程式放入的項目時，保留目錄與那些項目，記為 `RecoveryFailureKind::DirNotEmpty`，列出目錄的位置（FR-APL-004） |
| 狀態檔 | 目前是本批寫入的版本 | 核對快照仍是首次載入的版本後（A25），依 §6.3 取代；原本沒有狀態檔時刪除 |

使用快照之前，先核對副本的 SHA-256 仍與擷取時相同；不同時不使用它（A16）。核對不符或無法確認的項目保留現況，記下路徑與原因，繼續處理下一項（04 §3.3）。回報說明是否全部已回復，否則逐項列出未能回復的路徑與原因（FR-APL-003、FR-APL-004）。

**空間**（04 §3.3）：執行期間需要的空間有四部分：

- 所有啟用輸出的期望內容，在規劃時讀入記憶體，執行時不重讀來源（04 §2、A24）。
- 同一時間最多一個暫存檔，位於目標所在的檔案系統，大小等於該輸出。
- 回復快照，位於狀態目錄的檔案系統，總和等於本批要取代或刪除的既有檔案大小。
- 跨檔案系統或只變更權限的接管備份，大小等於被接管的檔案；其他同一個檔案系統的接管備份是 hard link，不占空間。

空間不足時，寫入暫存檔或快照會失敗，依執行失敗整批回復。回復只寫入暫存檔，需要的空間不超過被回復的單一檔案；它在本批取代時已經寫入過同樣大小的暫存檔。

### 6.7 多程序互斥

SRS AS-5 假設同一組目標同時只有一個 rosamta 程序在套用；03 §12「並行與外部修改」要求說明多個 rosamta 同時執行時怎麼處理。

- 會寫入的子指令（套用，包括指定接受 drift；納入管理、修改屬性、停止管理；初始化）在讀取任何設定之前，取得 `<狀態目錄>/lock` 的獨占鎖定，持有到程序結束。被另一個寫入的程序擋住，或被不寫入的指令短暫持有的共享鎖定擋住時，以退避重試，總共最多 500 ms；仍取不到時回報「另一個 rosamta 程序正在執行」與鎖定檔的路徑，回傳 `1`。不無限等待：USE-001 要求排程與自動化的執行不會卡住。
- 預覽、摘要、查詢與說明不取得鎖定：鎖定檔可能需要建立，違反預覽與查詢的唯讀要求（FR-PLN-004、FR-QRY-006）。另一個程序正在套用時，預覽看到的是當下的檔案。這些指令只以 `FsLockProbe` 探測：鎖定檔不存在時不建立它；存在時以唯讀開啟並取得共享鎖定，持有到掃描 `txn/` 結束；取不到表示有程序正在寫入（§4.13 的 `report_stale`）。共享鎖定只持有掃描的時間，寫入端的 500 ms 重試涵蓋它，所以狀態列等工具反覆執行 `status` 時，排程的 `apply` 不會隨機以 `1` 失敗。
- Linux 與 macOS：經 §6.1 的走訪，以 `openat(O_RDWR | O_CREAT | O_NOFOLLOW, 0600)` 開啟鎖定檔，再呼叫 `flock(LOCK_EX | LOCK_NB)`。不用 `fcntl` 的記錄鎖：同一個程序關閉該檔案的任何一個 fd，`fcntl` 鎖就會釋放。共享鎖定用 `flock(LOCK_SH | LOCK_NB)`。Windows：以 `OPEN_ALWAYS` 開啟鎖定檔，共用模式允許讀寫，再以 `LockFileEx(LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY)` 鎖定固定的位元組範圍；共享鎖定不加 `LOCKFILE_EXCLUSIVE_LOCK`。被其他程序鎖住時以 `ERROR_LOCK_VIOLATION` 失敗（ASM-20）。不用共用模式 `0`：防毒軟體或備份程式短暫開啟鎖定檔時，共用模式 `0` 也會失敗，被誤判成另一個 rosamta 程序。
- 程序結束或被終止時，作業系統釋放鎖定，不會留下需要手動刪除的鎖。鎖定檔建立後不刪除：刪除後再建立，兩個程序可能各自鎖住不同的檔案。
- 狀態目錄與鎖定檔可能還不存在。只有會寫入的子指令會呼叫 `WriteLock::acquire`；它呼叫 platform 的 `FsLockAcquire::lock_exclusive`，依 §5.1 以私有權限建立缺少的狀態目錄，再建立或開啟鎖定檔並取得鎖定。這一步只準備鎖定，其他變更須等鎖定成功、以 `WriteLock::bind` 取得 `BoundFs` 後再做（§4.10）。

**停止管理與套用**（§5.13、FR-MAN-025、04 §2）：兩者取得同一個鎖定，不會交錯執行。套用在取得鎖定之後才規劃，不沿用先前預覽的計畫，所以停止管理完成後的套用，一定依新的 manifest 與狀態檔規劃；04 §2 提到的計畫版本檢查不需要另外實作。A5 最後一個情境中，若在套用持有鎖定時執行停止管理，停止管理重試 500 ms 後仍取不到鎖定而失敗，套用依原計畫完成，屬於 04 §5「平台阻止外部操作」的情形。

鎖定只協調 rosamta 程序之間的執行。其他程式的改動，由 §6.3 的核對處理。兩個 rosamta 程序使用不同的狀態目錄時（例如 `XDG_STATE_HOME` 不同），鎖定無效，這已超出 AS-5 的範圍，但 §6.3 的核對仍然有效。

### 6.8 三平台差異

| 項目 | Linux | macOS | Windows |
| --- | --- | --- | --- |
| home | `HOME`，未設定時查 `getpwuid_r` | 同 Linux | `USERPROFILE`，未設定時 `GetUserProfileDirectoryW` |
| 檔案身分 | `st_dev` 加 `st_ino`；狀態檔只記 `st_ino`（ASM-15） | 同 Linux | volume 序號加 128 位元 file ID |
| 走訪目錄 | `openat(O_NOFOLLOW \| O_DIRECTORY)` | 同 Linux | `FILE_FLAG_OPEN_REPARSE_POINT`，拒絕 reparse point，核對最終路徑 |
| 操作期間目錄被改名 | 擋不住；操作後重檢並復原（ASM-06） | 同 Linux | handle 不含 `FILE_SHARE_DELETE`，擋下（ASM-08） |
| 是否區分大小寫 | 預設區分；目錄有 casefold 屬性（`FS_CASEFOLD_FL`）時不分 | 依 `fpathconf(_PC_CASE_SENSITIVE)`；APFS 預設不分 | 預設不分；目錄設定了區分大小寫（`FILE_CS_FLAG_CASE_SENSITIVE_DIR`）時區分 |
| 建立 | `linkat`，不覆蓋 | 同 Linux | `MoveFileExW`，不指定取代 |
| 取代 | `renameat2(RENAME_EXCHANGE)` 後核對；不支援時 `renameat` | `renameatx_np(RENAME_SWAP)` 後核對；不支援時 `renameat` | 持有 handle 核對後，`MoveFileExW` 取代 |
| 刪除 | 移開、核對後 `unlinkat`；不符時 `renameat2(RENAME_NOREPLACE)` 移回 | 移開、核對後 `unlinkat`；不符時 `renameatx_np(RENAME_EXCL)` 移回 | handle 的 `FileDispositionInfo` |
| 不覆蓋的改名（初始化、刪除時移回） | `renameat2(RENAME_NOREPLACE)` | `renameatx_np(RENAME_EXCL)` | `MoveFileExW`，不指定取代 |
| 權限 | 權限位元；新檔為 `0666` 去掉 umask | 同 Linux | 不套用 `permissions`；有明確項目的 DACL 複製到新檔 |
| 程式目錄的存取限制 | `0700` | 同 Linux | 不繼承的 DACL：本人、`SYSTEM`、`Administrators` |
| 視為連結的目標 | 符號連結 | 同 Linux | 只有 `IO_REPARSE_TAG_SYMLINK`；其他 reparse point 屬於其他類型 |
| 不開檔讀取的類型 | 目錄、FIFO、裝置檔、通訊端 | 同 Linux | 目錄、`IO_REPARSE_TAG_SYMLINK` 以外的 reparse point |
| 建立符號連結 | 不需要（ASM-13） | 不需要 | 不需要 |
| 鎖定 | `flock`；寫入端最多重試 500 ms | `flock`；同 Linux | `LockFileEx`；同 Linux |
| 名稱限制 | 不含 `/` 與 NUL | 同 Linux | §6.1 第 5 步 |
| 路徑長度 | — | — | 內部使用 `\\?\` |

是否區分大小寫的查詢只影響尚不存在的路徑的碰撞判定。查詢失敗時（例如舊版 Windows 不支援 `FileCaseSensitiveInfo`），採用該平台的預設值；判定有誤時，最壞的結果是碰撞在執行時才被不覆蓋的建立擋下（§6.2）。

## 7. 平台假設清單

本節列出設計依賴、而 Rust 標準函式庫不保證的作業系統行為。每項假設以 `ASM-NN` 編號，列出官方文件依據、文件保證的範圍，以及 pilot 結果（`prototypes/pilot/`）。§6 的演算法只依賴本節列出的行為；06 為每個 `ASM-NN` 安排測試情境（§13）。

pilot 結果分四種：

- 通過：官方文件有保證，pilot 在三平台的結果也相符。
- 有條件：pilot 在三平台都相符，但相關行為官方文件沒有寫明，或須由設計另外確保某個前提。條件寫在「保證範圍與條件」欄。
- 未驗證：pilot 無法重現這個行為，例如需要重新開機。須寫明假設不成立時的後果，以及由 pilot 或 06 如何驗證。
- 不可行：這個做法無法滿足需求，須改變設計或修訂 SRS（04 §3.3 末段）。

本版沒有「不可行」的項目。「未驗證」的只有 ASM-15。P4、P5 驗證的是選定套件的行為，不屬於平台假設，結果見 §2.2、§2.3；兩者在三平台都通過。

### 7.1 驗證環境

證據來自 pilot workflow 的 CI run 42634818704，P1–P5 與發佈檢查全部通過。§7.7 的 P6 結果來自 CI run 42785134928，這個 run 也重跑了 P1–P5 與發佈檢查，全部通過；環境與下表相同，只有 ubuntu runner 的 kernel 為 7.0.0-1014-aws。§7.8 的 P7 結果來自 CI run 42932273514（ASM-22）與 42933094074（ASM-23），環境與下表相同，兩個 run 的 P1–P6 與發佈檢查也全部通過。runner 映像檔固定版本；正式支援的平台版本由 06 決定（PORT-001）。

| 環境 | 作業系統 | 測試目錄的檔案系統 | 執行身分 |
| --- | --- | --- | --- |
| ubuntu-24.04 | kernel 7.0.0-1017-azure | ext4 | uid 1001，非 root |
| macos-15 | macOS 15.8.2（24H232）、arm64 | APFS | uid 501，非 root |
| windows-2025 | Windows Server 2025 build 26100 | NTFS | 新建的標準使用者，未提權；開發人員模式開啟與關閉各跑一次 |
| 本機（補充） | Arch Linux、kernel 7.2.14 | btrfs | 一般使用者 |

Windows 的開發人員模式以登錄值 `AllowDevelopmentWithoutDevLicense` 切換，不需重新開機就生效（見 ASM-13 的結果）。runner 預設以已提權的管理員身分執行，所以 pilot 另建只屬於 Users 群組的帳號來跑測試。本機結果只作補充，不當作基準。

### 7.2 檔案替換

| 編號 | 假設 | 依據 | 保證範圍與條件 | pilot 結果 |
| --- | --- | --- | --- | --- |
| ASM-01 | Linux 與 macOS 上，同一目錄內的 `rename` 以一次操作取代目標；程序在任何時間點被終止，目標都是完整的舊檔或新檔 | POSIX `rename`：取代期間名稱為 new 的目錄項目持續可見，且指向原本的 new 或 old | 只涵蓋程序終止，不涵蓋斷電與系統當機。macOS 的 `fsync` 不要求磁碟清空快取（須用 `F_FULLFSYNC`），REL-001、REL-002 也只要求程序終止的情境 | 通過。P2 在 Linux、macOS 各終止 100 次，輸出 1 MiB 與狀態檔 4 KiB 都沒有損毀或消失 |
| ASM-02 | Windows 上，`MoveFileExW(MOVEFILE_REPLACE_EXISTING \| MOVEFILE_WRITE_THROUGH)` 以一次操作取代目標 | `MoveFileExW` 文件說明會取代既有檔案，`MOVEFILE_WRITE_THROUGH` 等到移動寫入磁碟才返回；文件沒有說明是否為原子操作 | 依 pilot 在本機 NTFS 的結果。取代後的檔案使用暫存檔的安全描述元，也就是目錄繼承的 ACL，不保留原檔的 ACL。`ReplaceFileW` 會保留原檔屬性，但程序被終止後目標可能消失，不採用 | 有條件。兩個 Windows job 各終止 100 次，沒有損毀或消失。同一 run 中，`ReplaceFileW` 在兩個 job 共有 7 次目標消失 |
| ASM-03 | Linux 與 macOS 上，以 `O_CREAT \| O_EXCL` 和模式 `0600` 建立的暫存檔，建立當下就不允許其他帳號存取 | POSIX `open`：新檔的權限位元取自 mode 參數，再由 umask 移除位元 | umask 只會移除權限，不會增加，所以權限不會比 `0600` 寬。Windows 的暫存檔沿用目錄繼承的 ACL，保護方式在 §6 定義，以 06 的 A13 驗證 | 通過。P2 在 Linux、macOS 留下的暫存檔與替換後的目標都是 `0600` |
| ASM-24 | Windows 10 1709 以上的 NTFS 磁碟區，以暫存檔的 handle 設定 `FileRenameInfoEx`、`RootDirectory` 為持有的父目錄 handle 時，改名相對於該目錄進行；加上 `FILE_RENAME_FLAG_REPLACE_IF_EXISTS \| FILE_RENAME_FLAG_POSIX_SEMANTICS` 時，即使目標仍被以 `FILE_SHARE_DELETE` 開啟，也以一次操作取代目標；不加 `REPLACE_IF_EXISTS` 時，目標已存在就失敗 | `FILE_RENAME_INFORMATION` 文件：`RootDirectory` 指定相對的目錄；`FILE_RENAME_FLAG_POSIX_SEMANTICS` 讓已開啟的目標也能被取代 | 只用於 §6.3 的建立與取代。取代時核對的 handle 含 `FILE_SHARE_DELETE`，只擋得住對原檔的就地寫入；其他有權限的程序在取代前仍可把目標名稱改走或換入另一個檔案，`FileRenameInfoEx` 依名稱取代，取代的是換入的檔案（§6.3 的「剩下的空窗」）。FAT32、exFAT 等不支援的磁碟區，以及較舊的 Windows，回傳錯誤後退回 `MoveFileExW`（ASM-02、ASM-16）；退回時恢復關閉 handle 到取代之間的空窗。三平台的退回組合：Linux 為 `renameat2` → `renameat`，macOS 為 `renameatx_np` → `renameat`（ASM-17），Windows 為 `FileRenameInfoEx` → `MoveFileExW` | 待驗證。補進 pilot P2：NTFS 上建立與取代各終止 100 次，以及持有 `FILE_SHARE_DELETE` 的 handle 時取代成功；取代前另一個程序把目標名稱改走或換入另一個檔案、目標身分改變時的行為；exFAT 上確認回傳錯誤並退回 |

### 7.3 不跟隨連結與操作綁定

| 編號 | 假設 | 依據 | 保證範圍與條件 | pilot 結果 |
| --- | --- | --- | --- | --- |
| ASM-04 | 檔案身分可由 handle 取得並比較：Linux 與 macOS 用 `st_dev` 加 `st_ino`，Windows 用 volume 序號加 128 位元的 file ID | POSIX `<sys/stat.h>`：`st_ino` 與 `st_dev` 合起來在系統內唯一識別一個檔案。`FILE_ID_INFO` 文件：file ID 在同一 volume 內識別檔案 | 檔案刪除後編號可能被重複使用，所以只在同一批次內、對仍存在或剛確認過的檔案比較。網路檔案系統不在驗證範圍 | 通過。P1、P3 都用身分比較偵測替換，所有成功的替換都被偵測到 |
| ASM-05 | Linux 與 macOS 上，從 home 以 `openat(O_NOFOLLOW \| O_DIRECTORY)` 逐層開啟目錄，遇到符號連結就失敗；之後以目錄 fd 為基準的 `openat`、`renameat`、`unlinkat`、`linkat` 和 `fstatat(AT_SYMLINK_NOFOLLOW)`，都作用在該 fd 對應的目錄 | POSIX `open`：`O_NOFOLLOW` 遇到符號連結以 `ELOOP` 失敗；`O_DIRECTORY` 遇到非目錄以 `ENOTDIR` 失敗；相對路徑以 fd 對應的目錄為基準 | home 本身的路徑不在此範圍，由 §6 的正規化規則處理 | 通過。預檢後替換父目錄或上層目錄的 24 個案例，在 Linux、macOS 都被拒絕；P3 讀取連結時以 `ELOOP` 失敗，不會讀到所指檔案 |
| ASM-06 | Linux 與 macOS 上，持有目錄 fd 不能阻止其他程序改名或搬移該目錄。設計因此在操作後重新走訪路徑；若路徑已不通往持有的目錄，就經同一個 fd 復原 | POSIX `rename`：目錄正被其他程序使用時，是否以 `EBUSY` 失敗由實作決定；Linux 與 macOS 不會因目錄已被開啟而拒絕改名 | DC-002 在 Unix 的保證範圍：寫入不會落在替代的目錄或連結指向的位置。但若外部程序把原目錄整個搬到 home 外，本批寫入會短暫出現在搬出去的目錄中，重檢後隨即復原 | 有條件。最後一次檢查後替換的 24 個案例，Linux、macOS 的建立、更新、刪除都已復原，快照都判定失效；其中搬出 home 的 6 個寫入案例，寫入曾短暫出現在 home 外。另一個程序持續替換父目錄時跑 300 輪，沒有違反任何檢查條件 |
| ASM-07 | Linux 與 macOS 沒有以 handle 刪除或改名檔案的操作，核對檔案身分到 `unlinkat`、`renameat` 之間仍有空窗 | POSIX `unlinkat`、`renameat` 只接受名稱 | 這個空窗內的替換無法事先阻止。§6.3 的取代以交換式改名（ASM-17）、刪除以先移開再核對，把被換入的檔案移到另一個名稱後再核對，不會刪除它；只有檔案系統不支援交換時，取代仍有這個空窗。§8.2 的 `BeforeOperation` 同步點就在這個空窗；不支援交換時退回 `renameat` 的情形由 06 驗證 | 有條件。P1 的同步點不在這個空窗內；持續替換的 300 輪沒有違反檢查條件。P6 在這個空窗換入一般檔案、連結或目錄，或就地修改，交換式改名的取代與先移開的刪除都發現並放回原位（ASM-17） |
| ASM-08 | Windows 上，以具資料存取權（`FILE_LIST_DIRECTORY`）、不含 `FILE_SHARE_DELETE` 的 handle 持有目錄時，其他程序無法改名或刪除該目錄。在這些目錄內的寫入可以用路徑操作 | `CreateFileW` 文件：沒有 `FILE_SHARE_DELETE` 時，其他程序以 delete 存取權開啟會失敗，而 delete 存取權同時涵蓋刪除與改名 | 文件沒有說明哪些存取權會參與共用檢查。pilot 發現只有 `FILE_READ_ATTRIBUTES` 和 `SYNCHRONIZE` 的 handle 擋不住改名，所以須加上 `FILE_LIST_DIRECTORY` | 有條件。兩個 Windows job 中，最後一次檢查後的 48 次替換都被擋下（sharing violation），操作照計畫完成。持續替換時，外部程序的嘗試被擋下 225–242 次 |
| ASM-09 | Windows 上，以 `FILE_FLAG_OPEN_REPARSE_POINT` 開啟會取得 reparse point 本身，不跟隨；開啟目錄後以 `GetFinalPathNameByHandleW` 核對最終路徑 | `CreateFileW` 文件：指定此旗標時不做一般的 reparse point 處理，直接開啟 reparse point | 符號連結、junction 以及其他 reparse point 一律視為連結。路徑中的目錄是 reparse point 時拒絕操作；目標是 reparse point 時，只有 `IO_REPARSE_TAG_SYMLINK` 可以接管（§6） | 通過。預檢後換成 junction 的案例都被拒絕；P3 讀取連結時開到的是連結本身，判定類型不符，不會讀到所指檔案 |
| ASM-10 | Windows 上，以 handle 設定 `FileDispositionInfo` 刪除檔案，刪除的就是核對過身分的那個檔案 | `FILE_DISPOSITION_INFO` 文件：handle 關閉時刪除該檔案 | 須以 `DELETE` 存取權開啟 | 通過。P1 的刪除案例照計畫完成 |

### 7.4 符號連結的接管與回復

原規劃以 `symlink_metadata` 判斷連結、只備份連結本身，回復時重建連結。pilot 確認：Windows 標準使用者在未開啟開發人員模式時無法建立符號連結（ASM-13），DC-001 要求標準使用者也能套用，所以回復時重建連結的做法在這個條件下不可行。改用下列做法，整個過程都不建立新的符號連結：

1. 備份：核對目標仍是預檢所見的連結後，在備份目錄為連結本身建立 hard link（ASM-11）。目標路徑上仍是原本的連結。
2. 接管：以 ASM-01、ASM-02 的方式，一次把連結換成一般檔案（ASM-12）。目標路徑上不是原本的連結，就是完整的新檔案。備份目錄裡的名稱成為這個連結唯一的名稱。
3. 回復：核對目標仍是本批寫入的檔案後，把備份 rename 回目標路徑，取代本批寫入的檔案。

回復後目標路徑上是原本的連結：檔案身分、連結內容都與接管前相同，並不是新建的連結，因此不違反 DC-003。

| 編號 | 假設 | 依據 | 保證範圍與條件 | pilot 結果 |
| --- | --- | --- | --- | --- |
| ASM-11 | 可以為符號連結本身建立 hard link，不跟隨到所指檔案。Linux 與 macOS 用不帶 `AT_SYMLINK_FOLLOW` 的 `linkat`；Windows 先以 `FILE_FLAG_OPEN_REPARSE_POINT` 開啟連結，再以 `NtSetInformationFile(FileLinkInformation)` 建立，`RootDirectory` 指定持有的備份目錄 handle | POSIX `linkat`：未設 `AT_SYMLINK_FOLLOW` 且 path1 是符號連結時，為符號連結本身建立 hard link。`FILE_LINK_INFORMATION` 文件：`RootDirectory` 為新連結所在目錄的 handle，此時 `FileName` 只寫檔名；設定時不需要特定存取權 | hard link 不能跨檔案系統（POSIX `EXDEV`），所以備份目錄須與目標在同一個檔案系統。Windows 上路徑中的 mount point 也是 reparse point，已依 ASM-09 拒絕。Linux 與 macOS 的 home 內可能有掛載點，跨檔案系統時如何處理由 §6 決定。Linux 開啟 `fs.protected_hardlinks` 時，連結須屬於目前的使用者 | 有條件。兩個平台、兩種所指位置（home 內與 home 外）的備份，身分都與原連結相同。Linux 以 `/dev/shm` 測試跨檔案系統，以 `EXDEV` 失敗，原連結不變，備份目錄沒有留下檔案；macOS runner 沒有第二個檔案系統，略過 |
| ASM-12 | rename 作用在連結本身：目標位置是連結時，被取代的是連結，所指檔案不變；來源是連結時，移動的也是連結本身 | POSIX `rename`：old 是符號連結時改名的是連結本身；new 是符號連結時移除的是連結本身。Windows 的回復以 `FILE_FLAG_OPEN_REPARSE_POINT` 開啟備份，再以 `FileRenameInformation` 改名 | Windows 接管時用 `MoveFileExW` 取代目標位置上的連結，文件沒有寫明不跟隨連結，依 pilot 的結果 | 有條件。三平台接管後目標都是一般檔案，所指檔案的內容、大小與修改時間不變；回復後連結的身分與內容都和接管前相同 |
| ASM-13 | Linux 與 macOS 的一般使用者可以建立符號連結；Windows 的標準使用者須開啟開發人員模式，並在建立時指定 `SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE`，否則須具備 `SeCreateSymbolicLinkPrivilege`。設計不依賴建立符號連結 | `CreateSymbolicLinkW` 文件：未提權的程序要建立符號連結，須先開啟開發人員模式並指定此旗標。「Create symbolic links」使用者權限（`SeCreateSymbolicLinkPrivilege`）預設只給 Administrators 群組 | rosamta 只在讀取與搬移時處理連結，不建立連結（ASM-11、ASM-12）。Windows 不論開發人員模式是否開啟，接管與回復的方式都相同 | 通過。Windows 開發人員模式關閉時建立被拒（`ERROR_PRIVILEGE_NOT_HELD`，1314），開啟時成功。兩種情況下 P3 的接管與回復都成功；關閉時，測試用的連結由管理員預先建立，再由標準使用者移入 |

ASM-11、ASM-12 的其他 pilot 案例：備份前若目標已換成一般檔案，備份會被拒絕，備份目錄不留檔案。回復前若本批寫入的檔案已被外部程式取代，回復會被拒絕，外部檔案與備份都保留（04 §3.3）。

### 7.5 發佈

| 編號 | 假設 | 依據 | 保證範圍與條件 | pilot 結果 |
| --- | --- | --- | --- | --- |
| ASM-14 | §2.1 的發佈目標只依賴作業系統內建的函式庫：Linux 為 static-pie，不依賴任何共享函式庫；Windows 只依賴系統 DLL；macOS 只依賴 `libSystem` | Apple QA1118：Apple 不支援靜態連結的執行檔，只保證動態連結的系統函式庫維持相容，所以 macOS 執行檔連結 `libSystem`，這是每台 macOS 都有的系統函式庫 | Windows 依賴 `kernel32`、`advapi32`、`ntdll` 與 API set `api-ms-win-core-synch-l1-2-0`。DC-004 驗收要求的「在只安裝作業系統與 git 的乾淨環境執行」還沒做，交給 06 | 有條件。四個發佈目標都建置成功，並以 `ldd`、`otool -L`、`dumpbin /dependents` 檢查依賴；toml_edit、MiniJinja 是純 Rust，不增加動態依賴 |

### 7.6 跨次執行的檔案身分

ASM-04 只在同一批次內比較檔案身分。狀態檔另外記錄目標父目錄的身分（§5.10），供下一次套用確認父目錄沒有被替換（04 §3.1），因此依賴下列假設。

| 編號 | 假設 | 依據 | 保證範圍與條件 | pilot 結果 |
| --- | --- | --- | --- | --- |
| ASM-15 | 目錄存在期間，它的檔案編號跨程序、跨重新開機都不變：Linux 與 macOS 的 `st_ino`，Windows 的 volume 序號與 128 位元 file ID。狀態檔不記錄 Linux 與 macOS 的 `st_dev` | `BY_HANDLE_FILE_INFORMATION` 文件：NTFS 上的檔案在刪除前保持同一個 file ID。POSIX `<sys/stat.h>` 只規定 `st_dev` 加 `st_ino` 在系統內唯一，沒有規定重新掛載後不變 | `st_dev` 由核心在掛載時配給，例如 btrfs subvolume 使用匿名裝置編號，重新開機後可能不同，所以不記錄。不比較 `st_dev` 時，不同檔案系統上的目錄可能編號相同；目錄刪除後，編號也可能被新目錄重複使用（ASM-04）。這兩種誤判都會把父目錄當成沒有被替換，但 §5.11 仍要求內容符合紀錄的實際基準才會覆寫或刪除，所以被改動的內容與 rosamta 上次寫入的相同。反過來，編號若意外改變，紀錄判為位置無法確認：啟用的輸出改按未受管理處理，清除時保留檔案，不會誤寫或誤刪 | 未驗證。CI 無法重新開機。本機 btrfs 的 home 裝置編號為 0:47，major 為 0，是匿名裝置。06 在實機上於重新開機前後各套用一次，確認沒有紀錄被判為位置無法確認 |

### 7.7 §6 新增的假設

§6 的演算法另外依賴下列行為，由 pilot P6 驗證（CI run 42785134928，§7.1）。假設涉及其他程序的（ASM-18、ASM-20），由另一個 pilot 程序執行外部操作；其餘在 `BeforeOperation` 同步點由測試程序自己改動目標。假設不成立時的後果寫在「保證範圍與條件」欄。

| 編號 | 假設 | 依據 | 保證範圍與條件 | pilot 結果 |
| --- | --- | --- | --- | --- |
| ASM-16 | 有不覆蓋既有項目的建立與改名：Linux 與 macOS 的 `linkat` 在新名稱已存在時以 `EEXIST` 失敗；不覆蓋的改名用 `renameat2(RENAME_NOREPLACE)`（Linux）與 `renameatx_np(RENAME_EXCL)`（macOS），目錄與檔案都適用；Windows 的 `MoveFileExW` 不指定 `MOVEFILE_REPLACE_EXISTING` 時，目的地已存在就失敗 | POSIX `link`：path2 已存在時以 `EEXIST` 失敗，連結也算存在。Linux `rename(2)`：`RENAME_NOREPLACE` 在 newpath 已存在時失敗，須檔案系統支援。macOS `rename(2)`：`RENAME_EXCL` 須檔案系統支援（`VOL_CAP_INT_RENAME_EXCL`）。`MoveFileExW` 文件：未指定該旗標時不取代既有檔案 | `linkat` 需要檔案系統支援 hard link；不支援時（例如 FAT 系列）建立會失敗，依執行失敗整批回復，不會覆寫。不覆蓋的改名用於初始化與 §6.3 刪除時的移回。不支援時初始化回報失敗；移回失敗時，被移開的項目留在暫存名稱下，回報它的位置，不刪除（§6.5）。pilot 沒有測試不支援的檔案系統 | 通過。三平台上，名稱已被一般檔案、目錄或連結占用時（Windows 測一般檔案與目錄），建立都失敗（Linux 與 macOS 為 `EEXIST`，Windows 為 `ERROR_ALREADY_EXISTS`），占用的項目與暫存檔都不變。目錄改名到空目錄、非空目錄或一般檔案也都失敗。對照組：Linux 與 macOS 的一般 `renameat` 會取代空目錄 |
| ASM-17 | Linux 的 `renameat2(RENAME_EXCHANGE)` 與 macOS 的 `renameatx_np(RENAME_SWAP)` 以一次操作交換兩個名稱，任何時間點兩個名稱都指向完整的檔案 | Linux `rename(2)`：`RENAME_EXCHANGE` 以原子方式交換 oldpath 與 newpath，兩者都須存在，Linux 3.15 起提供，須檔案系統支援。macOS `rename(2)`：`RENAME_SWAP` 交換來源與目的地，須檔案系統支援（`VOL_CAP_INT_RENAME_SWAP`） | 不支援時回傳 `EINVAL` 或 `ENOTSUP`，§6.3 改用 `renameat`，最後一次核對與取代之間留有空窗（ASM-07）。程序在交換後被終止時，目標是完整的新檔，舊檔留在暫存檔的名稱下，由 §6.5 清理。pilot 沒有測試不支援交換的檔案系統，退回 `renameat` 的路徑由 06 驗證 | 通過。Linux 與 macOS 交換後，兩個名稱的身分互換；目標是連結時，搬動的是連結本身，所指檔案不變；另一個名稱不存在時以 `ENOENT` 失敗。另一個程序反覆交換時讀取 10,000 次、終止 50 次，沒有一次找不到檔案或讀到不完整的內容。依 §6.3 實作的取代與刪除，在 `BeforeOperation` 把目標換成一般檔案、連結或目錄，或就地修改，都判定不符並放回原位，沒有留下暫存檔 |
| ASM-18 | Windows 上，以 `FILE_READ_DATA` 開啟、共用模式只有 `FILE_SHARE_READ` 的檔案 handle 存在期間，其他程序無法改名、刪除或寫入該檔案 | `CreateFileW` 文件：沒有 `FILE_SHARE_DELETE` 時，其他程序以 delete 存取權開啟會失敗；沒有 `FILE_SHARE_WRITE` 時，以寫入存取權開啟會失敗 | ASM-08 的檔案版本。ASM-08 發現只有屬性存取權的 handle 不參與共用檢查，所以須帶 `FILE_READ_DATA`。關閉 handle 到 `MoveFileExW` 之間的空窗不受保護（§6.3）。其他程序以 `MoveFileExW` 取代目標時，失敗的錯誤是 `ERROR_ACCESS_DENIED`，不是 sharing violation | 有條件。兩個 Windows job 中，取代與刪除持有目標期間，另一個程序的改名、刪除與寫入都以 `ERROR_SHARING_VIOLATION` 失敗，取代目標以 `ERROR_ACCESS_DENIED` 失敗，讀取成功；之後操作照計畫完成。對照組：只有屬性存取權的 handle 擋不住改名、刪除與寫入 |
| ASM-19 | Windows 上，`CreateDirectoryW` 可在建立時指定 DACL，之後在目錄中建立的檔案繼承它；`GetSecurityInfo`、`SetSecurityInfo` 可經由 handle 讀取並設定檔案的 DACL，包含是否繼承上層 | `CreateDirectoryW` 文件：`lpSecurityAttributes` 指定新目錄的安全描述元。`SetSecurityInfo` 文件：`PROTECTED_DACL_SECURITY_INFORMATION` 使 DACL 不繼承上層 | 讀取原檔的 DACL 須有 `READ_CONTROL`，設定暫存檔的 DACL 須有 `WRITE_DAC`，檔案擁有者兩者都有。不成立時，取代後的輸出改用目錄繼承的 ACL（同 ASM-02），程式目錄則沿用上層的 ACL | 通過。兩個 Windows job 中，以 `D:P` 加三個 `OICI` 項目建立的目錄，DACL 與指定的相同；其中新建的檔案只有這三個繼承來的項目。原檔的 DACL 不繼承上層，或含明確項目時，複製到暫存檔再以 `MoveFileExW` 取代，取代後的 SDDL 與原本完全相同。對照組：不複製時，明確項目與不繼承的設定都不見了，只剩目錄繼承的項目，與 ASM-02 相符 |
| ASM-20 | Linux 與 macOS 的 `flock(LOCK_EX \| LOCK_NB)`、`flock(LOCK_SH \| LOCK_NB)`，在其他程序持有衝突的鎖定時以 `EWOULDBLOCK` 失敗；Windows 的 `LockFileEx` 加 `LOCKFILE_FAIL_IMMEDIATELY`，在其他程序持有衝突的鎖定時以 `ERROR_LOCK_VIOLATION` 失敗，共享鎖定之間不衝突。兩者都在程序結束時釋放 | Linux `flock(2)`：鎖定屬於 open file description，所有相關的 fd 關閉時釋放。macOS `flock(2)`：`LOCK_NB` 時以 `EWOULDBLOCK` 失敗。`LockFileEx` 文件：不指定 `LOCKFILE_EXCLUSIVE_LOCK` 時為共享鎖定；程序結束時由作業系統釋放 | `flock` 不屬於 POSIX，但 Linux 與 macOS 都提供。網路檔案系統不在範圍內。不成立時，兩個 rosamta 程序可能同時套用，這超出 AS-5 的範圍，§6.3 的核對仍然有效 | Linux 與 macOS 通過，Windows 待 06 驗證。pilot P6 測的是獨占鎖定與 Windows 的共用模式 `0`：三平台上，持有鎖定時另一個程序都失敗（Linux 與 macOS 為 `EWOULDBLOCK`，Windows 為 `ERROR_SHARING_VIOLATION`）。Linux 與 macOS 在同一個程序內開啟再關閉同一個檔案的另一個 fd，鎖定仍在。持有者被終止後，第一次嘗試就取得鎖定；鎖定檔沒有被刪除。Windows 改用 `LockFileEx` 後，以及共享鎖定與 500 ms 重試，都還沒有 pilot 結果，由 06 驗證 |
| ASM-21 | Linux 與 macOS 上，以 `O_NONBLOCK` 開啟 FIFO 或裝置檔不會阻塞 | POSIX `open`：以 `O_RDONLY \| O_NONBLOCK` 開啟 FIFO 立即返回；支援非阻塞開啟的裝置檔也立即返回 | 只在判定類型與開檔之間被換成特殊檔案時才會遇到；開啟後以 handle 判定類型，不是一般檔案就不讀取（§6.3）。pilot 沒有測試裝置檔 | 通過。Linux 與 macOS 以 `O_NOFOLLOW \| O_NONBLOCK` 開啟 FIFO 都立即返回，以 handle 判定為其他類型。對照組：不加 `O_NONBLOCK` 時開啟會阻塞 |

### 7.8 初始化的 git clone 與撤回

§4.16 的 clone 與撤回依賴下列行為，由 pilot P7 驗證（§7.1）。clone 的測試以本機的 file:// repo 執行，不需要網路；替換由另一個 pilot 程序在 clone 開始前執行。

| 編號 | 假設 | 依據 | 保證範圍與條件 | pilot 結果 |
| --- | --- | --- | --- | --- |
| ASM-22 | 以 `git clone -- <url> .` clone 到工作目錄時，git 寫入工作目錄的實際位置。Linux 與 macOS 以 `fchdir` 進入持有的目錄後，路徑上的目錄被換成連結或其他目錄，不會改變 git 的寫入位置 | git-clone 文件只說明 `<directory>` 是 clone 的目的地，沒有說明如何解析，也沒有說明 clone 期間是否以絕對路徑操作 | 文件沒有保證，依 pilot 的結果。clone 開始後，git 以絕對路徑寫入：clone 進行中路徑上的目錄被換成連結時，之後的寫入可能經由連結落在 home 外；暫存目錄或上層在最後一次核對後被整個搬出 home 時，寫入跟著目錄到 home 外（同 ASM-06）。clone 後核對時路徑仍是改變後的狀態，兩者才會被發現；路徑在核對之前被還原時發現不了（§6.3）。本機實驗中，clone 進行中替換上層時，git 因找不到自己的 `.git/config` 而失敗，home 外沒有檔案，但這只是單次觀察，不當作保證。Windows 依 ASM-08 持有每一層，沒有這些情況。pilot 只用 file:// repo，HTTPS 與 SSH 由 06 驗證 | 有條件。git 2.56.0（Windows 為 2.56.0.windows.4）。clone 開始前替換父目錄或上一層：Linux 與 macOS 的換成連結、換成 home 內的其他目錄共 4 個案例，clone 都在持有的目錄，home 外與替代目錄都沒有改變；整個搬出 home 的 2 個案例，clone 寫入搬出去的目錄。6 個案例在 clone 後重新走訪都發現路徑改變。兩個 Windows job 中，6 種替換都被擋下（sharing violation），clone 照常完成。對照組：以路徑交給 git 時，Linux 與 macOS 換成連結的 2 個案例，整個 clone 寫到 home 外 |
| ASM-23 | 檔案的內容或屬性改變時，狀態變更時間（Linux、macOS 的 `st_ctime`，Windows 的 `ChangeTime`）跟著更新，包括程式改寫內容後把修改時間設回原值的情況。Linux 與 macOS 沒有設定 `st_ctime` 的系統呼叫 | POSIX `<sys/stat.h>`：`st_ctime` 是最後一次狀態改變的時間；`utimensat` 只能設定存取與修改時間，而且會更新 `st_ctime`。`FILE_BASIC_INFO` 文件：`ChangeTime` 是最後一次改變的時間，`SetFileInformationByHandle` 可以設定它 | 用於 §4.16 撤回前的比較。Windows 上，有 `FILE_WRITE_ATTRIBUTES` 的程式可以把 `ChangeTime` 與修改時間都設回原值，這種修改偵測不到；只有大小不變時才會發生 | 有條件。三平台上，改寫成同樣大小的內容、把修改時間設回原值後，狀態變更時間都改變。Linux 與 macOS 沒有設回的方法；兩個 Windows job 以 `SetFileInformationByHandle` 把 `ChangeTime` 設回原值都成功 |

### 7.9 文件出處

- POSIX.1-2024：[`utimensat`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/futimens.html)、[`rename`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/rename.html)、[`link`／`linkat`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/link.html)、[`open`／`openat`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/open.html)、[`unlink`／`unlinkat`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/unlink.html)、[`<sys/stat.h>`](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/sys_stat.h.html)
- Linux：[`rename(2)`](https://man7.org/linux/man-pages/man2/rename.2.html)、[`flock(2)`](https://man7.org/linux/man-pages/man2/flock.2.html)
- macOS：[`fsync(2)`](https://developer.apple.com/library/archive/documentation/System/Conceptual/ManPages_iPhoneOS/man2/fsync.2.html)、[`flock(2)`](https://developer.apple.com/library/archive/documentation/System/Conceptual/ManPages_iPhoneOS/man2/flock.2.html)、[`rename(2)`（xnu 原始碼）](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/man/man2/rename.2)、[QA1118 Statically linked binaries on Mac OS X](https://developer.apple.com/library/archive/qa/qa1118/_index.html)
- Windows：[`MoveFileExW`](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-movefileexw)、[`CreateFileW`](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew)、[`GetFinalPathNameByHandleW`](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getfinalpathnamebyhandlew)、[`FILE_ID_INFO`](https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_id_info)、[`BY_HANDLE_FILE_INFORMATION`](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/ns-fileapi-by_handle_file_information)、[`FILE_DISPOSITION_INFO`](https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_disposition_info)、[`FILE_BASIC_INFO`](https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_basic_info)、[`FILE_LINK_INFORMATION`](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/ns-ntifs-_file_link_information)、[`FILE_RENAME_INFORMATION`](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/ns-ntifs-_file_rename_information)、[`CreateSymbolicLinkW`](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-createsymboliclinkw)、[Create symbolic links 使用者權限](https://learn.microsoft.com/en-us/previous-versions/windows/it-pro/windows-10/security/threat-protection/security-policy-settings/create-symbolic-links)、[`CreateDirectoryW`](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createdirectoryw)、[`GetSecurityInfo`](https://learn.microsoft.com/en-us/windows/win32/api/aclapi/nf-aclapi-getsecurityinfo)、[`SetSecurityInfo`](https://learn.microsoft.com/en-us/windows/win32/api/aclapi/nf-aclapi-setsecurityinfo)
- git：[`git-clone`](https://git-scm.com/docs/git-clone)
- Rust：[`std::env::home_dir`](https://doc.rust-lang.org/std/env/fn.home_dir.html)

## 8. 可測試性設計

本節說明測試如何替換 rosamta 的外部依賴、在指定的時間點改動檔案，以及注入失敗。04 §5 的情境與 06 的測試，都以這些機制撰寫。

### 8.1 可替換的依賴

core 的行為只取決於下列依賴，每一項都由呼叫端傳入（§3.1），測試可以換成自己的版本：

| 依賴 | 正式執行 | 測試 |
| --- | --- | --- |
| `HostContext`：作業系統、主機名稱、home、環境變數 | 執行檔啟動時收集（§3.3、§6.1） | 直接建構，home 指向測試建立的暫存目錄 |
| 目前時間，用於批次編號（§5.1） | 系統時間 | 固定的時間，用來重現批次編號重複時加上 `-2` 的情況 |
| 檔案系統的四個 trait | platform 的實作 | core 的流程與同步點測試用 testkit 的 `MemFs`；驗證平台行為時用 platform 的實作。兩者都可以用 testkit 的 `FaultFs` 包裝來注入失敗（§8.3） |
| `SyncHook` | 什麼都不做的實作 | testkit 的 `SyncScript`，在指定的同步點執行注入（§8.2） |
| `GitClient` | 呼叫 `git`（§3.3） | 從本機的測試 repo clone，或回傳指定錯誤的假實作 |

執行檔的測試以子程序執行 rosamta，透過 `HOME`（Windows 為 `USERPROFILE`）與 `XDG_*` 環境變數把 home 與三個程式目錄指向暫存目錄（§6.1）。標準輸出與標準錯誤接到 pipe，所以不是終端機（IF-009）。

`rosamta-testkit` 保留存在記憶體中的 `MemFs`，兩種測試的分工如下：

- **`MemFs` 的用途**：它是 core 流程與同步點測試的快速替身，例如跨元件的契約、狀態機，以及在 `BeforeCapture`、`AfterOperation` 注入外部改動或讓 `confirm` 回報 `PathMoved`。開發與 CI 中，它和 `RecordingFs`、`FaultFs` 搭配使用，不必建立真實的目錄樹，測試跑得快，結果也不受主機環境影響。
- **`MemFs` 不取代的部分**：它不驗證真實作業系統的語意。真實檔案系統的原子性、符號連結、鎖定、權限與 DACL，以及平台系統呼叫的假設（ASM-01–ASM-24），一律由 `rosamta-platform` 在三平台的實際檔案系統上驗證：以同一套泛型的 conformance 測試套件確認 platform 的實作遵守 §4.10 的契約，再加上整合測試。`MemFs` 只是依契約寫的模型，用它通過的測試不能當作平台行為的證據。

純邏輯不需要檔案系統：§5.11 的判定以觀測與紀錄為輸入，單元測試直接建構觀測值；路徑正規化、設定檔與狀態檔的解析也一樣。

### 8.2 同步點

同步點是 core 呼叫 `SyncHook` 的位置，也就是測試接縫（test seam），用來在指定的時間點讓「外部程式」改動檔案。每次呼叫傳入同步點、操作種類，以及目標在 home 內的相對路徑：

| 同步點 | 位置 |
| --- | --- |
| `AfterPreflight` | 預檢通過，執行任何操作之前；每個批次一次 |
| `BeforeCapture` | §6.3 步驟 1、2 通過，開檔擷取快照、製作備份，或讀取狀態檔之前 |
| `AfterCapture` | 副本已寫好，與觀測的版本比較之前 |
| `BeforeOperation` | 最後一次核對通過，執行建立、取代、刪除、變更權限或建立目錄的系統呼叫之前；Windows 此時仍持有目錄與目標的 handle |
| `AfterOperation` | 系統呼叫完成，§6.3 步驟 4 的重檢之前 |
| `BeforeRecheck` | 所有項目都處理完，§6.6 步驟 3 之前 |
| `BeforeCommit` | §6.6 步驟 3 通過，提交狀態之前 |
| `BeforeCompletion` | 狀態已提交或無須提交，§6.6 步驟 5 之前 |
| `BeforeRollback` | 決定回復後，處理第一個項目之前 |

操作種類分成四組：狀態檔的載入、擷取、提交與回復；目標的擷取快照、製作備份、建立、取代、刪除、變更權限、建立目錄；回復時的刪除、取代、建立、變更權限與刪除目錄；管理與初始化的 manifest 與本機設定修改、來源副本的建立、來源目錄的移入。

`BeforeOperation` 必須落在最後一次核對與系統呼叫之間，`AfterOperation` 必須落在系統呼叫與 §6.3 步驟 4 之間，所以 `FsMutate` 的每個操作分成三次呼叫：第一次完成走訪與核對，回傳持有 handle 的物件；第二次執行系統呼叫，以及交換或移開後的核對；第三次再從 home 走訪，確認結果（§6.3）。介面見 §4.10。§6.3 所說的剩下的空窗，位於第二次呼叫的內部，同步點到不了。

同步點只放在 core，platform 不知道測試的存在。正式執行傳入什麼都不做的 `SyncHook`，每個同步點多一次函式呼叫，成本可以忽略。不用編譯期的 feature 開關：那樣測試的程式就不是發佈的程式。

testkit 的 `SyncScript` 讓測試以「同步點、操作種類、路徑、第幾次」指定時間點，並登記要執行的注入，例如以 `std::fs` 替換父目錄、就地修改目標或換入 FIFO。`SyncScript` 記錄每一個到達的同步點，以及每次注入是否成功：

- 登記的同步點沒有到達時，測試失敗。04 §5 說「未到達同步點時重測」；同步點是確定的，沒有到達表示測試寫錯，而不是運氣不好。
- 注入被平台擋下時，測試確認擋下的是這次注入，並核對原操作依計畫完成（04 §5）。Windows 上，改名或刪除被持有的目錄與檔案時回報 `ERROR_SHARING_VIOLATION`；以 `MoveFileExW` 取代被持有的目標時回報的是 `ERROR_ACCESS_DENIED`（ASM-18），`SyncScript` 把兩者都算作被擋下。

注入在同一個程序內執行。Windows 的共用模式作用在 handle 之間，與是否同一個程序無關；Linux 與 macOS 的改名與刪除也不區分程序，所以結果與真正的外部程式相同。需要另一個程序持續改動的壓力測試（如 pilot P1 的 300 輪），由 testkit 另外啟動子程序。

### 8.3 故障注入

testkit 的 `FaultFs` 包裝任一檔案系統實作，同樣實作四個 trait，把呼叫轉給被包裝的實作；`instance()` 回傳被包裝者的 `InstanceToken`，所以包裝後仍能通過 `WriteLock::bind`（§4.10）。符合條件（操作種類、路徑、第幾次）的呼叫改為回傳指定的錯誤，例如權限不足、空間不足或 I/O 錯誤。用途：

| 用途 | 注入方式 | 04 §5 情境 |
| --- | --- | --- |
| 中途寫入失敗 | 第 N 個目標的建立或取代回傳權限不足。另外以移除目錄寫入權限的方式實測一次，驗證平台的實際錯誤（FR-APL-002 的驗收方式） | A6 |
| 狀態提交失敗、提交後的寫入確認失敗 | 狀態檔的取代，或 §6.6 步驟 5 讀取狀態檔時回傳錯誤 | A6、A20、A23、A25 |
| 部分回復失敗 | 回復時某一項的操作回傳錯誤 | A6 |
| 空間不足 | 暫存檔或快照的寫入回傳 `ENOSPC`、`ERROR_DISK_FULL`；06 另以容量有限的檔案系統實測 | A8 |
| 停止管理的兩次寫入之間失敗 | manifest 的取代回傳錯誤 | A5 |
| 期望內容在寫入途中損毀 | 改動傳給被包裝實作的內容，使 `OpOutcome::written` 與期望的版本不同（§4.12） | A24 |

`FaultFs` 只模擬呼叫失敗與傳入內容的損毀。外部程式的改動用同步點（§8.2），因為它必須真的改變檔案系統，§6.3 的核對才有東西可以發現。程序中止（REL-001、REL-002、A6、A13）也不用 `FaultFs`：如同 pilot P2，執行檔的測試啟動 rosamta，在隨機的時間點終止它。

### 8.4 測試的位置

| 位置 | 內容 | 使用 testkit |
| --- | --- | --- |
| core 的單元測試（`#[cfg(test)]`） | 純邏輯：路徑正規化、位置鍵的比較、§5.11 的判定、設定檔、狀態檔與 journal 的解析、範本的引用分析 | 否 |
| core 的 integration test（`rosamta-core/tests/`） | 服務搭配真實的檔案系統：觀測與綁定、執行與回復，以及以同步點與故障注入撰寫的情境 | 是 |
| platform 的測試 | 每個 `ASM-NN` 的平台行為，延續 pilot 的測試 | 否 |
| 執行檔的測試（`rosamta/tests/`） | 子指令、輸出格式、exit code、程序中止 | 是，用來建立測試用的 home |

core 的單元測試不能使用 testkit。testkit 依賴 core；core 的單元測試若把 testkit 列為 dev-dependency，Cargo 會編出兩份 core，testkit 回傳的型別與受測的 core 型別不同，trait 的實作對不上。integration test 把 core 當成一般的函式庫連結，只有一份 core，所以注入故障的測試都放在 integration test 或執行檔的測試。

三平台的 CI 沿用 pilot 的設定：Linux 與 macOS 以一般使用者執行，Windows 另建標準使用者，並在開發人員模式開啟與關閉時各跑一次（§7.1）。

### 8.5 04 §5 情境與同步點

下表列出 04 §5 中指定了時間點的情境，以及對應的同步點（括號內為操作種類）。「預期」欄是依 §6 的處理方式，06 依此撰寫驗收條件；各情境共同的部分（回傳 `1`、回復其他可安全處理的項目、逐項回報）不重複寫出。

| 情境 | 04 §5 的時間點 | 同步點 | 預期 |
| --- | --- | --- | --- |
| A7 | clone 前，暫存目錄的上層被換成指向 home 外的連結 | `BeforeOperation`（`SourceClone`） | Windows 擋下替換，clone 照常完成；Linux 與 macOS 的 clone 寫入持有的暫存目錄，home 外與替代位置都沒有檔案，`recheck` 發現路徑改變，回報 `init.stale`（ASM-22） |
| A7 | clone 前，暫存目錄的上層被整個搬到 home 外 | `BeforeOperation`（`SourceClone`） | Windows 擋下；Linux 與 macOS 的 clone 寫入搬出去的目錄，`recheck` 發現，回報 `init.stale`，不刪除 home 外的檔案（SRS DC-002） |
| A7 | clone 前，暫存目錄的上層被整個搬到 home 外，之後 git 失敗 | `BeforeOperation`（`SourceClone`） | Windows 擋下；Linux 與 macOS 在清理暫存目錄之前 `recheck` 發現，回報 `init.stale` 並附 git 的錯誤，不刪除 home 外的檔案（§4.16） |
| A7 | 回報 `init.stale` 之後，保留的暫存目錄被搬回原位，再次初始化 | 不需要同步點：兩次執行之間搬回 | 回報 `init.staging-exists`，列出暫存目錄的位置；暫存目錄與其中的檔案都還在，沒有建立來源目錄與本機設定（§4.16） |
| A7 | 下載成功後、移入前，父目錄被換成指向 home 外的連結 | `BeforeOperation`（`SourceMoveIn`） | 同 A10 的第二列，回報 `init.stale`，不建立本機設定 |
| A7 | 本機設定寫入失敗、撤回來源目錄之前，其他程式在來源目錄新增或修改檔案 | `FaultFs` 使本機設定的寫入失敗，再於 `BeforeOperation`（`SourceWithdraw`）改動 | 清單不同，來源目錄移回正式位置，回報 `init.rollback-kept`，改動保留 |
| A7 | 撤回的清單比較通過後、刪除前 | `BeforeOperation`（`SourceRemove`）新增檔案或替換既有檔案 | 新增與替換的項目及其上層目錄保留，其他刪除，回報 `init.rollback-kept` |
| A10 | 預檢剛通過 | `AfterPreflight` | 走訪時父目錄的身分不符，不執行操作 |
| A10 | 最後一次路徑檢查通過，尚未寫入或刪除 | `BeforeOperation`（建立、取代、刪除） | Windows 擋下替換；Linux 與 macOS 的操作落在原目錄，步驟 4 發現後經由 handle 復原（ASM-06） |
| A10 | 回復的最後一次檢查通過，實際操作前 | `BeforeOperation`（回復的各操作） | 同上；該項保留並回報 |
| A14 | 重檢前 | `BeforeRecheck` | 提交前重檢不符，不提交狀態 |
| A14 | 最後一次目標重檢後，狀態替換前 | `BeforeCommit` | 狀態照常提交，完成確認發現不符，回復原狀態 |
| A15 | 最後一次確認位置為空後，實際建立前 | `BeforeOperation`（建立） | 不覆蓋的建立失敗，外部檔案保留 |
| A15 | 狀態提交前替換本批建立的檔案 | `BeforeCommit` | 完成確認發現身分不符，該檔案不動，回復原狀態 |
| A16 | 擷取快照或製作備份的最後一次路徑檢查後，開檔前替換父目錄 | `BeforeCapture`（擷取快照、製作備份） | Windows 擋下替換；Linux 與 macOS 經由持有的目錄讀到原檔，擷取後的步驟 4 發現路徑改變，不使用副本 |
| A16 | 擷取時改動原檔，到擷取或核對結束才改回 | `BeforeCapture` 改動，操作結束後改回 | 讀到的內容與觀測的版本不符 |
| A16 | 擷取時改動，擷取完成後、核對副本前改回 | `BeforeCapture` 改動，`AfterCapture` 改回 | 比較的是實際讀到的內容，仍然不符 |
| A16 | 回復前替換或破壞某項快照 | `BeforeRollback` | 快照的 SHA-256 不符，不使用；該項保留並回報 |
| A17 | 寫入完成後，第一次依路徑查驗身分前 | `AfterOperation`（建立、取代） | 步驟 4 發現身分不符，替換進來的檔案不動 |
| A17 | 最後一次目標重檢後，狀態替換前 | `BeforeCommit` | 完成確認發現不符 |
| A17 | 最後一次重檢後，判定完成前（不提交狀態） | `BeforeCompletion` | 完成確認發現不符 |
| A17 | 最後一次狀態重檢後，判定完成前移除紀錄 | `BeforeCompletion` | 完成確認發現狀態檔不是首次載入的版本，保留外部的改動 |
| A18 | 最後一次檢查後換入特殊檔案 | `BeforeOperation`（取代、刪除） | Windows 擋下替換；Linux 與 macOS 交換或移開後發現類型不符，移回原位保留 |
| A19 | 預檢後、重檢前就地修改 | `AfterPreflight` | 步驟 2 版本不符 |
| A19 | 最後一次內容核對後，實際清除或覆寫前 | `BeforeOperation`（取代、刪除） | Windows 擋下寫入（ASM-18）；Linux 與 macOS 交換或移開後發現版本不符，換回原位，保留修改 |
| A20 | 首次載入、擷取原狀態的最後一次路徑檢查後 | `BeforeCapture`（狀態檔的載入、擷取） | 同 A16 的第一列，替代位置的狀態檔不會被讀取 |
| A20 | 提交的最後一次路徑檢查後 | `BeforeOperation`（狀態檔的提交） | 同 A10 的第二列 |
| A20 | 提交後寫入確認失敗，回復的最後一次路徑檢查後 | `FaultFs` 使完成確認失敗，再於 `BeforeOperation`（狀態檔的回復）替換 | 同 A10 的第三列；回報原狀態是否已還原 |
| A21 | 回復重檢前就地修改 | `BeforeRollback` | 回復前的核對不符，保留修改 |
| A21 | 最後一次內容核對後，實際回復前 | `BeforeOperation`（回復的刪除、取代） | Windows 擋下；Linux 與 macOS 移開或交換後發現，換回原位，保留修改 |
| A22 | 完成清除後、重檢前 | `BeforeRecheck` | 提交前重檢發現目標存在 |
| A22 | 最後一次目標重檢後，狀態替換前 | `BeforeCommit` | 完成確認發現目標存在，外部檔案保留 |
| A22 | 回復最後一次確認路徑為空後，還原舊檔前 | `BeforeOperation`（回復的建立） | 不覆蓋的建立失敗，外部檔案保留，回報該路徑無法回復 |
| A23 | 提交的最後一次內容核對後，替換前 | `BeforeOperation`（狀態檔的提交） | Windows 擋下；Linux 與 macOS 交換後發現版本不符，換回原狀態檔 |
| A23 | 回復的最後一次內容核對後，回寫前 | `FaultFs` 使完成確認失敗，再於 `BeforeOperation`（狀態檔的回復）修改 | 同上，保留外部的修改，回報狀態無法回復 |
| A25 | 擷取原狀態時改寫，核對前改回 | `BeforeCapture`（狀態檔的擷取）改寫，`AfterCapture` 改回 | 同 A16 的第三列，不改動任何目標 |
| A25 | 提交後寫入確認失敗，以遭改動的副本回復 | `FaultFs` 使完成確認失敗，`BeforeRollback` 改動副本 | 副本的 SHA-256 不符，保留現況，回報狀態無法回復 |
| A26 | 最後一次目標重檢後，批次完成前（須寫入新狀態） | `BeforeCommit` 或 `BeforeCompletion` | 完成確認發現不符，回復原狀態 |
| A26 | 同上（全批免寫狀態） | `BeforeCompletion` | 完成確認發現不符 |

不依同步點的情境：A5 停止管理的兩次寫入之間以 `FaultFs` 注入失敗，程序中止則以執行檔的測試終止；A5 最後一個情境在 `AfterPreflight` 執行停止管理，依 §6.7 會因取不到鎖定而失敗。A7、A12 用 `BeforeOperation`（來源目錄的移入、來源副本的建立、manifest 與本機設定的修改）；A7 的「下載途中才被占用」由假的 `GitClient` 在 clone 期間建立檔案；表中 clone 前替換的兩列使用真的 git 與本機的 repo（同 pilot P7），假的 `GitClient` 無法驗證 git 的寫入位置。A24 在 `AfterPreflight` 與第一個項目的 `AfterOperation` 替換來源，預期是寫入的內容仍是預檢時的版本，執行期間沒有開啟來源檔。執行期參照是規劃時放進記憶體的 `DesiredContent`（§4.12），執行時不需要再取得，所以「無法取得已確認的內容」只剩寫入途中損毀一種情況，以 `FaultFs` 注入（§8.3），預期 `Executor` 發現寫入的版本不符，依執行失敗整批回復，不提交狀態。A6、A13 的程序中止與 A8 見 §8.3。

A16 第三列的預期依 §6.5 的快照方式而定：快照是邊讀邊計算的複製，核對的是讀到的位元組，所以「改回」不會讓錯誤的副本通過。若改用 hard link 當快照，副本就是原檔本身，改回之後副本是正確的版本，這一列的預期就不成立；這是 §6.5 不用 hard link 當快照的另一個理由。

## 9. CLI 與錯誤處理

本節定義執行檔 `rosamta` 的子指令、參數、輸出與 exit code（SRS §3.1.1、B-5）。執行檔只做三件事：把參數轉成 core 的請求，依 §6.7 決定是否取得鎖定，再把結果與診斷轉成文字或 JSON。判定的規則都在 core，執行檔不重做。

### 9.1 子指令

IF-001 的每項操作是 `rosamta` 的一個子指令。預覽、摘要與套用沿用 git 與 chezmoi 的 `diff`、`status`、`apply`（SRS §3.1.1）。

| 子指令 | SRS 的操作 | 鎖定（§6.7） | 呼叫 |
| --- | --- | --- | --- |
| `init [<repo>]` | 初始化 | 取得 | `InitializationService::initialize` |
| `diff` | 預覽 | 不取得 | `ApplyService::preview`，`diff` 為 `true` |
| `status` | 摘要 | 不取得 | `ApplyService::preview`，`diff` 為 `false` |
| `apply` | 套用 | 取得 | `ApplyService::apply` |
| `query refs <模組>`、`query refs <模組>.<欄位>` | 查詢（FR-QRY-001、FR-QRY-002） | 不取得 | `QueryService::find_outputs` |
| `query output <名稱或路徑>` | 查詢（FR-QRY-003） | 不取得 | `QueryService::describe_output` |
| `query value <模組>.<欄位>` | 查詢（FR-PRF-013） | 不取得 | `QueryService::describe_value` |
| `add <檔案>` | 納入 | 取得 | `ManifestService::add` |
| `modify <輸出>` | 修改屬性 | 取得 | `ManifestService::update` |
| `forget <輸出>` | 停止管理 | 取得 | `ManifestService::forget` |
| `list` | 列出輸出 | 不取得 | `QueryService::list_outputs` |
| `schema <種類>` | 格式說明（IF-005、IF-006） | 不取得，不讀取任何檔案 | `config::schema`、`config::builtin`（§9.9） |
| `help [<子指令>]` | 說明（IF-002） | 不取得，不讀取任何檔案 | — |

- 查詢的三種問題放在同一個子指令 `query` 之下，因為 IF-001 把查詢列為一項操作。
- 編輯來源（FR-MAN-027）延後（§1.2），沒有對應的子指令；`query output` 會列出範本或來源檔的路徑，使用者可以自行開啟。
- 另有 `--help` 與 `--version`，任何子指令都可以加上 `--help`。

### 9.2 參數與選項

**共通**：`--format <text 或 json>`，預設為 `text`，寫在子指令的前後都可以。每個子指令都接受，`json` 的格式見 §9.6。IF-004 只要求預覽、套用、摘要、查詢與列出輸出；其他子指令也提供，AI 助理才能以同一種方式讀取所有結果與診斷。`help`、`--help` 與 `--version` 例外：接受 `--format`，但一律以文字輸出。說明是給人讀的固定文字，IF-004 也沒有要求；程式要讀取設定檔的格式，使用 `schema`。

**處理方式**：`diff`、`status`、`apply` 與指定了 `<repo>` 的 `init` 接受下列選項，轉成 `Choices`（§4.12）。預覽也接受，因為 FR-DRF-003 要求預覽依本次指定的模式與處理方式，說明套用時的處理。

| 選項 | `Choices` | 需求 |
| --- | --- | --- |
| `--strict` | `strict` 為 `true` | FR-DRF-009 |
| `--overwrite <路徑>`（可重複）、`--overwrite-all` | `drift` 加入 `(Path, Overwrite)` 或 `(All, Overwrite)` | FR-DRF-005 |
| `--accept <路徑>`（可重複）、`--accept-all` | `drift` 加入 `(Path, Accept)` 或 `(All, Accept)` | FR-DRF-006 |
| `--delete-modified <路徑>`（可重複）、`--delete-modified-all` | `delete_modified` 加入 `Path` 或 `All` | FR-DRF-014 |

- `--overwrite-all` 與 `--accept-all` 同時出現是參數錯誤。同一個路徑同時被指定覆寫與接受，由 `Planner` 回報 `apply.choice-conflict`（§4.12）。`-all` 與指定路徑的不同處理同時出現時，指定路徑的優先，例如 `--accept-all --overwrite ~/.gitconfig` 只覆寫 `~/.gitconfig`，其他 drift 衝突都接受。
- `--strict` 可以和其他處理方式一起使用。有 drift 衝突時嚴格模式優先，不套用指定的處理（03 §12「嚴格模式與 exit code」）。
- 互動模式延後（§1.2），所以沒有啟用互動的選項；USE-002 的處理見 §12。

**初始化**：

| 參數 | `InitializationRequest` | 需求 |
| --- | --- | --- |
| `<repo>` | `repo`：HTTPS 或 SSH 位址，以 `RepoUrl::parse` 檢查後交給 git（§4.16） | IF-012 |
| `--source <目錄>` | `source` | FR-INI-005 |
| `--tag <標籤>`（可重複） | `tags` | FR-INI-006 |
| `--set <模組>.<欄位>=<值>`（可重複） | `values` | FR-INI-006 |
| `--no-apply` | `apply` 為 `None` | FR-INI-003 |
| 處理方式的選項 | `apply` 的 `choices` | FR-INI-011 |

沒有 `<repo>` 時不套用（§4.16），這時使用 `--no-apply` 或處理方式的選項是參數錯誤，使用者才不會誤以為選項有作用。

`--set` 的值依下列規則轉成 `RawValue`：

1. 第一個 `=` 之前是欄位，依 `FieldRef` 的格式檢查（§4.1）。
2. 之後的文字能完整解析成一個 TOML 值時，使用這個值，例如 `14`、`true`、`["~/bin"]`、`"#ff0000"`。解析結果是日期時間時，改用原文的字串。
3. 無法解析時，整段文字是字串，例如 `#ff0000`、`block`、`JetBrains Mono`。

要寫入字串 `14` 或 `true` 時，加上 TOML 的引號，例如 `--set 'prompt.style="true"'`。初始化不檢查欄位的型別（§4.16），無法依宣告轉換；這個規則讓常見的數字、色碼與名稱都不需要引號。

**管理**：

| 子指令 | 參數 | 轉成 |
| --- | --- | --- |
| `add` | `<檔案>`、`--name <名稱>` | `AddRequest` |
| `modify` | `--template <路徑>`、`--copy <路徑>`（兩者互斥） | `source` 為 `Set` |
| `modify` | `--target <路徑>`、`--target <平台>=<路徑>`（可重複；平台為 `linux`、`macos`、`windows`） | `target` 的 `(None, Set)` 或 `(Some(平台), Set)` |
| `modify` | `--ownership <full 或 create-only>`、`--permissions <權限>`（§5.4 的寫法）、`--takeover <true 或 false>` | 各屬性為 `Set` |
| `modify` | `--reset <屬性>`（可重複）：`source`、`target`、`target.linux`、`target.macos`、`target.windows`、`ownership`、`permissions`、`takeover` | 該屬性為 `Reset` |
| `forget` | `<輸出>` | — |

`modify` 沒有指定任何屬性，或同一個屬性同時被設定與 `--reset`，是參數錯誤。

**查詢**：`query refs` 的參數有 `.` 時是欄位，否則是模組（`RefQuery`）。`query output` 的參數符合輸出名稱的格式（§4.1）時是名稱，否則是路徑（`OutputKey`）；要以路徑查詢一個和輸出同名的檔案，寫成 `./<檔名>`。

**路徑參數**有兩種，轉換方式不同：

| 種類 | 參數 | 轉換 |
| --- | --- | --- |
| 檔案系統上的路徑 | `add` 的檔案、`query output` 的路徑、處理方式的路徑、`init --source` | 開頭是 `~` 或 `~/` 時換成 home，因為引號中的 `~` 不會被 shell 展開，Windows 的 shell 也不展開；相對路徑依目前的工作目錄轉成絕對路徑。處理方式的路徑再以 `HomePath::from_absolute` 轉成 `HomePath`（§6.1），診斷的位置為 `Origin::Argument`，內容是選項名稱與原文 |
| manifest 的寫法 | `modify` 的 `--target`、`--template`、`--copy` | 不轉換，交給 `RawPath::parse` 或 `SourceRelPath::parse` 檢查後原樣寫進 manifest。說明中的範例以單引號包住 `${APPDATA}`，避免被 shell 展開 |

路徑參數以 `OsString` 接收，不是 UTF-8 的路徑由 §6.1 的轉換回報。

**參數錯誤**：執行檔以 clap 的 `try_parse` 解析，錯誤訊息寫到標準錯誤，回傳 `1`。clap 預設以 `2` 結束，與 B-5 的「有保留的項目」衝突，所以由執行檔自行結束。此時還不確定 `--format` 的值，參數錯誤一律以文字輸出。`--help` 與 `--version` 寫到標準輸出，回傳 `0`。

### 9.3 執行檔的流程

1. 解析參數。`help`、`--help`、`--version` 與 `schema` 到此輸出並結束，不收集主機資訊，不讀取任何檔案（IF-002）。
2. 讀取 umask（§6.4），以 platform 收集 `HostContext`，以 `rosamta_platform::default_fs(home, umask)` 建立檔案系統的實作，並建立 `GitClient`；`SyncHook` 使用 `NoSync`。
3. 會寫入的子指令（`init`、`apply`、`add`、`modify`、`forget`）依序呼叫 `Layout::state_dir`、`WriteLock::acquire`、`WriteLock::bind` 與 `TempJournal::clean_stale`。其他子指令只把實作當作 `FsObserve` 與 `FsLockProbe` 傳給 `report_stale`。
4. 呼叫 core：
   - `diff`、`status`、`apply`：`ApplyRequest` 的 `started_at` 是執行檔取得的目前時間，core 不讀取時間（§8.1）。
   - `init`：`InitializationService::initialize`，第一次套用的請求同上。
   - `add`、`modify`、`forget`：以 `ConfigLoader::load_layout` 取得 `Layout`，建立 `StateStore` 與 `ManifestService`。不載入其他設定檔，因為其他設定檔的錯誤不影響管理指令（§4.8）。
   - `query`、`list`：`ConfigLoader::load_layout` → `load`；`is_complete()` 為 `false` 時到此結束（§4.9）。否則以 `ValueResolver::resolve`、`TemplateEngine` 與 `SourceLoader` 建立 `QueryService`。
5. 結果寫到標準輸出，診斷依加入的順序寫到標準錯誤（IF-008），再依 §9.7 結束。

### 9.4 標準輸出

文字輸出供人閱讀，同一個 major 版本內可以調整；要穩定格式的程式使用 `--format json`（MNT-003 只約束 JSON）。文字輸出遵守下列規則：

- 一個項目一行，欄位以空白對齊。home 內的路徑寫成 `~/` 開頭、以 `/` 分隔，與 manifest 的寫法相同。
- 動作、處理方式、結果與原因使用 §9.6 的英文字串，文字與 JSON 的用語因此相同。

`diff` 先列出計畫的每個項目，依計畫的順序（§4.12），再列出每個非「不變」項目的內容差異。drift 衝突在預設模式註明會略過；嚴格模式下有 drift 衝突時，第一行說明套用時不會寫入任何輸出（FR-DRF-003）：

```
strict mode: 1 drift conflict, apply would not write anything
delete     ~/.config/old/rc           old-rc     proceed
create     ~/.config/ghostty/config   ghostty    proceed
update     ~/.gitconfig               gitconfig  retain: drift-conflict
unchanged  ~/.config/nvim/init.lua    nvim       proceed
update     ~/.ssh/config              ssh-config proceed  mode 0644 -> 0600

--- /dev/null
+++ b/.config/ghostty/config
@@ -0,0 +1,2 @@
+background = #1a1b26
+foreground = #c0caf5
```

- 內容差異是 unified diff（IF-003），前後各 3 行的上下文。檔名相對於 home，加上 `a/`、`b/`，建立與刪除的一方是 `/dev/null`。含空白、引號或反斜線的標頭路徑以 Git 的 C 字串規則引號表示，讓 `patch` 能辨認完整檔名。擷取未上色的 unified diff 區段後，在 home 以 GNU `patch --binary -p1` 套用；`--binary` 可保留 CRLF。檔案結尾沒有換行時輸出 `\ No newline at end of file`，`patch` 的結果才會逐位元組相同。
- 任一方不是 UTF-8 或含 NUL 字元時，只輸出 `Binary files a/<路徑> and b/<路徑> differ`。
- 差異以 `similar` 計算，每個檔案設定 2 秒的逾時（`TextDiff::configure().timeout(Duration::from_secs(2))`）；任一方超過 16 MiB 時不計算。兩種情況都不輸出差異，改為一行 `diff skipped (timeout): <路徑>` 或 `diff skipped (too-large): <路徑>`，JSON 的 `diff_skipped` 為 `"timeout"` 或 `"too-large"`（§9.6）。差異很大的兩個大檔，`similar` 的計算時間會隨差異的大小增加，可能超過 USE-001 的 10 秒；設定檔通常遠小於這個上限。
- 權限的改變寫在項目的那一行（`mode 0644 -> 0600`），不寫進差異：`patch` 不處理權限。只有權限不同的項目沒有內容差異。
- 保留的項目也輸出差異，表示指定覆寫或接管時會寫入的內容。
- 差異中的檔案內容原樣輸出，不做跳脫，`patch` 才能重現。IF-009 約束的是 rosamta 自己加上的控制字元（§9.5）。

`status` 只列出動作不是「不變」的項目（FR-QRY-005），每行另加 `drift` 標記，不輸出差異。

`apply` 逐項列出結果、動作、目標與輸出名稱，保留的項目附原因，接管的項目附備份位置（FR-APL-005、FR-MAN-019），最後一行是各結果的數量：

```
done      delete  ~/.config/old/rc          old-rc
done      create  ~/.config/ghostty/config  ghostty
retained  update  ~/.gitconfig              gitconfig  drift-conflict
done      update  ~/.zshrc                  zshrc      backup: ~/.local/state/rosamta/backups/20261110T020304Z/.zshrc
3 done, 1 retained
```

執行錯誤時，各項目依 `ItemStatus` 列為 `failed`、`reverted`、`not-reverted` 或 `not-run`；錯誤原因與回復的結果寫到標準錯誤（§9.5）。

`list` 每個輸出一段：第一行是名稱、種類與是否啟用，之後每行一個屬性，依序為來源、目前平台的目標路徑、擁有程度、權限、接管與啟用它的條件（FR-MAN-026）。`query` 的三種結果、`add`、`modify`、`forget` 與 `init` 的格式相同：每個結果一段，第一行是主要對象，之後每行一個屬性。

### 9.5 標準錯誤與診斷

診斷依 `Diagnostics` 中的順序寫到標準錯誤，格式如下：

```
error[preflight.collision]: outputs "nvim" and "nvim-work" have the same target ~/.config/nvim/init.lua
  --> ~/.local/share/rosamta/manifest.toml:12:1
   = note: ~/.local/share/rosamta/manifest.toml:20:1: target of "nvim-work"
   = hint: change the target of one output, or enable only one of them on this host
```

- 第一行是嚴重程度（`error` 或 `warning`）、代碼與訊息；`-->` 是 `primary`，`note` 是 `related`，`hint` 是修正方式的提示（USE-003）。位置依 `Origin` 顯示：檔案為 `~/` 開頭的路徑加行與欄；內建資源為 `builtin:ghostty`；環境變數為 `environment XDG_STATE_HOME`；命令列參數為 `argument --overwrite '~/x'`。
- 訊息與說明使用英文。主要讀者中，自動化程式只看代碼與 exit code，AI 助理讀英文沒有困難；只維護一種語言，訊息與說明才不會在翻譯之間不一致。訊息的文字不屬於相容性的約束：同一個 major 版本內不變的是代碼（§4.1）與 JSON 的欄位（§9.6）。
- 代碼的前綴是發現問題的階段：

| 前綴 | 階段 | 定義 |
| --- | --- | --- |
| `config.`、`profile.`、`layout.` | 讀取與編輯設定檔、Profile 規則的 `id`、三個目錄的位置 | §4.3、§4.7 |
| `values.` | 覆寫層級的解析 | §4.4 |
| `template.` | 範本與原樣複製來源 | §4.5 |
| `preflight.`、`target.` | 預檢；`target.` 是目標路徑本身的問題 | §4.6 |
| `plan.`、`apply.`、`choices.` | 規劃、處理方式、模式檢查與批次的清理 | §4.12、§4.13、§4.15 |
| `exec.`、`recovery.` | 執行與回復 | §4.13、§4.14 |
| `manage.` | 納入、修改屬性、停止管理 | §4.8 |
| `query.` | 查詢 | §4.9 |
| `init.` | 初始化 | §4.16 |
| `lock.` | 鎖定 | §4.10 |
| `host.` | 啟動時的主機資訊 | §6.1 |

**執行錯誤與回復**：`Executor` 不以診斷回報執行錯誤（§4.15），由執行檔把 `ApplyReport` 轉成診斷：

- `failure` 轉成一個錯誤，代碼依 `ExecErrorKind`（§4.14），訊息含項目的輸出名稱與目標，以及作業系統的錯誤（FR-APL-003）。
- `recovery` 的 `failures` 是空的時，加上一行 `note`，說明所有輸出與狀態檔都已恢復成套用前的狀態（FR-APL-003）。否則每個未能回復的目標一個錯誤，代碼依 `RecoveryFailureKind`，附原因與接管備份的位置（FR-APL-004）；狀態檔未能回復時另加一個錯誤。

§4.10–§4.16 新增的代碼，訊息至少包含下列內容：

| 代碼 | 訊息包含 | 提示 |
| --- | --- | --- |
| `lock.busy` | 鎖定檔的路徑；已重試 500 ms | 等另一個 rosamta 程序結束後重試 |
| `lock.failed` | 狀態目錄或鎖定檔的路徑、作業系統的錯誤 | — |
| `host.home-invalid` | home 的值與原因：不存在、不是目錄、是根目錄、擁有者不是目前的使用者，或其他帳號可以寫入 | 以 `HOME`（Windows 為 `USERPROFILE`）指向屬於自己、權限不開放給其他帳號的目錄 |
| `target.ancestor-not-dir` | 輸出名稱、目標路徑，以及不是目錄的那一層的路徑與類型 | 移走或改名那一層的檔案，或把 `target` 改到其他位置 |
| `recovery.dir-not-empty` | 本批建立的目錄與其中其他程式放入的項目 | 確認那些項目後自行處理該目錄 |
| `lock.apply-in-progress` | 鎖定檔的路徑；說明另一個 rosamta 程序正在寫入，`txn/` 中的批次目錄可能屬於它 | 等該程序結束後再執行 |
| `plan.inspect-failed` | 目標路徑、作業系統的錯誤 | — |
| `plan.budget-exceeded` | 累計的位元組數、上限與最大的幾個輸出；載入原樣複製的來源時超過的，為該來源的路徑、大小與剩下的額度 | 停用不需要的大型輸出，或改用 `status` 不保留目前內容 |
| `template.fuel-exhausted`、`template.output-too-large` | 範本路徑、行號與上限 | 檢查迴圈的結束條件與輸出的大小 |
| `apply.strict-conflict` | 輸出名稱與目標路徑 | 以預設模式套用，或以 `--overwrite`、`--accept` 指定處理後再以嚴格模式套用 |
| `apply.choice-conflict` | 選項與路徑 | 以 `rosamta status` 查看 drift 衝突的路徑 |
| `choices.unknown-target` | 選項與路徑；說明計畫中沒有這個目標 | 檢查路徑是否打錯，以 `rosamta status` 查看計畫的目標 |
| `choices.no-conflict` | 選項與路徑；說明該目標沒有 drift 衝突，指定不會改變結果 | — |
| `profile.duplicate-rule-id` | `id` 與兩處的位置 | 把其中一條改成不同的 `id` |
| `layout.overlap` | 兩個目錄的路徑 | 以 `XDG_*` 或 `--source` 把目錄分開 |
| `apply.stale-batch` | 批次編號；說明發現上次留下的暫存檔，以及這次已清理或尚未清理。上次可能中途停止，也可能已正常結束、只是清理失敗，所以不說上次沒有正常結束 | 預覽與查詢時：執行任何會寫入的子指令來清理 |
| `apply.cleanup` | 未能刪除的路徑、作業系統的錯誤 | — |
| `recovery.journal-corrupt` | journal 的路徑與損毀的行號；說明列出的暫存檔都沒有刪除 | 確認後自行刪除 `txn/` 中的該目錄與其中列出的暫存檔 |
| `exec.*`、`recovery.*` | 見上方 | — |
| `init.clone-failed` | repo 的位址、git 的 exit status 與錯誤訊息（FR-INI-010） | — |
| `init.source-exists` | 來源目錄的位置 | 空目錄：先刪除它；否則以 `--source` 指定其他位置 |
| `init.staging-exists` | 每個暫存目錄的位置 | 確認內容後刪除它們，或以 `--source` 指定其他位置 |

**色彩**（IF-009）：只在該串流連接終端機（`std::io::IsTerminal`），而且沒有設定 `NO_COLOR` 時，為 `error`、`warning` 與差異的 `+`、`-` 行加上色彩。標準輸出與標準錯誤分別判斷。除此之外，rosamta 不輸出任何控制字元，包括游標控制與進度顯示。

**程式內部的錯誤**：執行檔設定 panic hook，在標準錯誤說明這是 rosamta 的錯誤，附上 panic 的訊息與位置，回傳 `1`（§9.7）。套用途中發生 panic 時，結果與程序被終止相同：每個輸出與狀態檔都是完整的舊版或新版（REL-001、REL-002），下一個取得鎖定的指令依 §6.5 清理。

### 9.6 結構化輸出

`--format json` 時：

- 標準輸出只有一個 JSON 文件，以換行結束。子指令失敗時同樣輸出。只有沒有產生結果時，`result` 才是 `null`，例如 `diff` 預檢失敗、取不到鎖定，或初始化在取得來源時失敗。`apply` 一定有 `outcome`：預檢或模式檢查失敗時，`outcome` 為 `preflight-failed` 或 `strict-blocked`，其他欄位為 `null` 或空陣列；回傳了套用回報時，即使 `outcome` 為 `rolled-back`、exit code 為 `1`，`result` 仍是完整的回報，包括逐項的 `items`、`failure` 與 `recovery`（FR-APL-003–005）。exit code 依 §9.7 由 `ApplyOutcome::exit_code()` 決定。`init` 的 `apply` 欄位相同。
- 標準錯誤的每個診斷是一行 JSON（JSON Lines），包括 §9.5 由執行錯誤轉成的診斷。錯誤與警告不出現在標準輸出（IF-008）。
- 參數錯誤，以及 `help`、`--help`、`--version`，以文字輸出（§9.2）。

```
{
  "json_version": 1,
  "command": "apply",
  "exit_code": 2,
  "result": { "batch": "20261110T020304Z", "outcome": "partial", "items": [ … ] }
}
```

`json_version` 只在 major 版本改變。診斷的欄位為 `severity`、`code`、`message`、`location`、`related`、`subjects`、`hint`；`location` 為 `{"origin", "path", "name", "line", "column"}`，`origin` 是 `source`、`home`、`builtin`、`environment` 或 `argument`。

各子指令的 `result`：

| 子指令 | `result` 的欄位 |
| --- | --- |
| `diff`、`status` | `strict`、`blocked`（`strict_blocked()`）、`items`。每個項目：`output`、`target`、`origin`（`enabled` 或 `cleanup`）、`action`、`disposition`、`reason`、`entry_kind`、`drift`、`mode`（`{"from", "to"}`，權限不變時為 `null`）；`diff` 另有 `diff`（unified diff 的文字）、`binary` 與 `diff_skipped`（`"timeout"`、`"too-large"`，有差異時為 `null`；不為 `null` 時 `diff` 也是 `null`） |
| `apply` | `batch`、`outcome`、`items`、`failure`、`recovery`。每個項目：`output`、`target`、`action`、`status`、`reason`、`entry_kind`、`backup`。`failure` 為 `{"code", "item", "path", "message", "os_error"}`；`recovery` 為 `{"state", "failures"}`，每個失敗為 `{"path", "reason", "backup"}` |
| `list` | `outputs`。每個輸出：`name`、`kind`、`enabled`、`enabled_by`（位置的清單）、`target`（`{"path"}`，或無法取得時 `{"unavailable"}` 附原因）、`source`（`{"template"}`、`{"builtin_template"}` 或 `{"copy"}`）、`ownership`、`permissions`、`takeover` |
| `query refs` | `outputs`、`undetermined`，每個為 `{"name", "target", "enabled"}` |
| `query output` | `outputs`，每個另有 `source` 與 `references`（`{"fields", "modules"}`） |
| `query value` | `field`、`declared_at`、`value`、`source`（`{"layer", "location", "rule"}`，`rule` 為 `{"id", "declared_at"}`，不是 Profile 層時為 `null`）、`overridden`。`rule.id` 在前方插入其他條件時不變；`rule.declared_at` 只是位置，會隨編輯改變 |
| `add`、`modify`、`forget` | `output`、`changes`（每個為 `{"path", "kind"}`）、`unchanged` |
| `init` | `source`、`source_created`、`changes`、`apply`（同 `apply` 的 `result`，沒有套用時為 `null`） |
| `schema` | `kind`、`keys`（每個為 `{"key", "type", "required", "default", "description"}`）、`example`；`schema builtin` 為 `modules`，每個欄位為 `{"name", "type", "required", "range", "default", "description"}` |

規則：

- 鍵用 snake_case。路徑是絕對路徑，使用平台的分隔字元，程式可以直接使用；`target` 也一樣。沒有值的欄位寫成 `null`，不省略，欄位的集合因此與情況無關。
- 欄位值（`RawValue`）以對應的 JSON 型別表示，日期時間為字串。
- enum 一律是下表的字串，與文字輸出相同（§4.12 要求每個 enum 值有固定的字串）：

| 型別 | 字串 |
| --- | --- |
| `Action` | `create`、`update`、`delete`、`unchanged` |
| `Disposition` | `proceed`、`takeover`、`overwrite`、`accept`、`delete`、`retain` |
| `RetainReason` | `drift-conflict`、`unmanaged`、`modified`、`unsupported-type`、`location-unconfirmed`、`reserved`、`forget-pending` |
| `EntryKind`（`entry_kind`，只用於 `unmanaged`、`unsupported-type`） | `regular`、`directory`、`symlink`、`fifo`、`device`、`socket`、`reparse-point` |
| `ItemStatus` | `done`、`retained`、`failed`、`reverted`、`not-reverted`、`not-run` |
| `ApplyOutcome` | `completed`、`partial`、`all-retained`、`preflight-failed`、`strict-blocked`、`rolled-back`、`rollback-failed` |
| `StateRecovery` | `untouched`、`restored`、`not-restored` |
| `RecoveryFailureKind` | 代碼 `recovery.changed`、`recovery.snapshot-mismatch`、`recovery.occupied`、`recovery.dir-not-empty`、`recovery.failed` |
| `ChangeKind` | `created`、`modified`、`removed` |
| `ListingKind` | `user`、`builtin`、`builtin-overridden`、`builtin-removed` |
| `Layer` | `builtin-default`、`user-module`、`profile`、`local` |

JSON 的型別定義在執行檔的 `output::json`（§9.10），由 core 的型別轉換而來；core 的型別不實作 `Serialize`。MNT-003 約束的欄位因此集中在一個 module，修改 core 的欄位名稱不會改變 JSON。第一版在執行檔的測試中保存每個子指令的 JSON 範例，作為 MNT-003 之後比對的基準（§1.2）。

### 9.7 exit code

| 子指令 | `0` | `2` | `1` |
| --- | --- | --- | --- |
| `apply` | `ApplyOutcome::Completed` | `Partial` | `AllRetained`、`PreflightFailed`、`StrictBlocked`、`RolledBack`、`RollbackFailed` |
| `init` | 有第一次套用時同 `apply`；沒有時，`Diagnostics` 沒有錯誤 | 第一次套用為 `Partial` | 初始化失敗；第一次套用為其他五種結果 |
| 其他子指令 | `Diagnostics` 沒有錯誤 | — | 有錯誤 |
| 所有子指令 | `--help`、`--version` | — | 參數錯誤、取不到鎖定、`XDG_*` 不合法（§5.1）、程式內部的錯誤 |

- 套用的對應來自 B-5 與 FR-APL-006–008，只寫在 core 的 `ApplyOutcome::exit_code()`，執行檔不另外對應。`outcome()` 的判定見 §4.14；`apply` 回傳 `Err` 時以 `ApplyOutcome::rejected` 取得結果。`apply` 回傳 `Ok` 時只看 `outcome()`；此時 `Diagnostics` 中只有清理的警告，不影響結果。
- 初始化的第一次套用以 `apply_with_layout` 回傳 `Err` 時，`InitializationResult::apply` 為 `None`，錯誤在 `Diagnostics` 中，所以回傳 `1`（FR-INI-011）。
- 預覽與摘要只回答「計畫是否產生」：有 drift 衝突，或嚴格模式下套用會被阻擋，仍回傳 `0`，由輸出的 `blocked` 與各項目說明。IF-007 規定套用以外的子指令只以成功與失敗區分；`2` 留給 B-5 的「有保留的項目」。
- `query refs` 有無法判定的輸出時回報錯誤，回傳 `1`，結果不會被當成完整的答案（FR-QRY-004、§4.9）。
- 警告不影響 exit code，例如 Profile 啟用了不存在的輸出（§5.7）。
- 程序被訊號終止時，exit status 由作業系統決定；殘留的檔案依 §6.5 處理。rosamta 不攔截中斷訊號。

### 9.8 不等待輸入與網路

- 沒有任何子指令讀取標準輸入（USE-001）。`std::io::stdin` 列在所有 crate 的 clippy `disallowed-methods` 中（§11）。輸出不經過分頁程式，因為分頁程式在終端機中會等待按鍵。
- 初始化呼叫 git 時，標準輸入接到空裝置，環境變數只保留 §4.16 的白名單，並設定 `GIT_TERMINAL_PROMPT=0`（§4.16）。另外設定 `GCM_INTERACTIVE=never` 與 `SSH_ASKPASS_REQUIRE=never`：Windows 的 Git Credential Manager 會開啟登入視窗，ssh 在沒有終端機時可能改用 askpass 程式，兩者都會等待使用者。ssh 在終端機中詢問金鑰密碼時讀的是終端機，不是標準輸入；rosamta 不覆寫使用者的 `core.sshCommand`，SSH 沿用使用者既有的設定（AS-4）。
- 除了初始化的 `GitClient`，執行檔與 core 都不建立網路連線（IF-013、§3.1）。執行檔也以 clippy 禁用 `std::net` 的型別（§11）。

### 9.9 說明與格式說明

**說明**（IF-002）：每個子指令的說明由 clap 產生，包含用途、參數與選項，另以 `after_long_help` 加上兩段固定的文字：`Exit status`（該子指令可能的 exit code，依 §9.7）與 `Examples`（至少一個範例）。說明是編進執行檔的文字，在 §9.3 第 1 步輸出，不需要來源目錄、主機資訊或網路。06 在沒有來源目錄與網路的環境，對每個子指令檢查這四項內容。

**格式說明**（IF-005）：`schema manifest`、`schema module`、`schema profile`、`schema local` 列出該檔案的每個鍵：名稱、TOML 型別、是否必填、預設值與說明，最後附一個範例檔。內容來自 `config::schema`（§4.3），`ConfigLoader` 也以同一份資料判定不認得的鍵並列出可用的鍵（FR-MAN-029）。說明與實際接受的鍵出自同一個來源，不會不一致；單元測試以 `ConfigLoader` 載入每個範例檔，確認沒有任何診斷（IF-005 的驗收條件）。

**內建模組的欄位**（IF-006）：`schema builtin [<模組>]` 列出 `config::builtin::modules()` 中每個欄位的名稱、型別、是否必填、範圍或格式、預設值與說明。預檢使用的是同一份宣告（FR-MOD-003），所以列出的內容與實際的檢查一致。

### 9.10 執行檔的 module 與外部 crate

| module | 責任 |
| --- | --- |
| `main` | 進入點：設定 panic hook，呼叫 `cli` 與 `run`，依 §9.7 結束 |
| `cli` | clap 的參數定義與說明文字（§9.9） |
| `args` | 參數轉成 core 的請求：路徑的轉換、`--set` 的值、名稱或路徑的判斷（§9.2） |
| `run` | §9.3 的流程，每個子指令一個函式；建立 platform 的實作與 core 的服務 |
| `output::text` | 文字的結果與診斷（§9.4、§9.5） |
| `output::json` | JSON 的型別與轉換（§9.6） |
| `output::diff` | unified diff（§9.4） |
| `term` | 判斷串流是否連接終端機、`NO_COLOR`（§9.5） |

| crate | 用途 | 選擇的理由 |
| --- | --- | --- |
| clap（derive） | 子指令、選項與說明 | `try_parse` 讓執行檔自行決定 exit code；參數可以取得 `OsString`；說明可以附加固定的段落（IF-002）。pico-args 等較小的套件要手寫說明，四項內容較難與參數保持一致 |
| similar | unified diff | 純 Rust，可輸出 `\ No newline at end of file`；diffy 也能產生 unified diff，但使用者較少 |
| serde、serde_json | JSON 輸出 | core 已依賴，用於狀態檔（§3.1） |

是否連接終端機使用標準函式庫的 `std::io::IsTerminal`，不另加套件。版本在實作開始時以 `=` 鎖定（§3.1）。

## 10. 設計模式的使用

設計模式是反覆出現的設計問題的解法（Valente Ch.6）。模式會增加類別與間接層，用在沒有對應問題的地方只會讓設計更難懂；Valente 稱之為 patternitis。本節只列出有具體問題要解決的模式，以及考慮過但不採用的模式。

### 10.1 使用的模式

| 模式 | 位置 | 解決的問題 | 不採用時的代價 |
| --- | --- | --- | --- |
| Adapter | platform 的 `unix`、`windows` 實作檔案系統的四個 trait；`git` 實作 `GitClient`（§3.3）。core 的 `TemplateEngine` 包裝 MiniJinja，`TomlEditor` 包裝 toml_edit（§4.5、§4.7） | 外部 API 的形狀與 core 需要的不同：rustix 與 windows-sys 是各平台的系統呼叫，core 要的是「依觀測綁定的操作」。轉換集中在一個 module，外部 API 不出現在其他地方 | core 直接呼叫系統 API 或 MiniJinja，換平台、換套件或升級時要修改每個呼叫端；core 也無法只編譯一份邏輯（§3.1） |
| Decorator | testkit 的 `FaultFs` 包裝任一檔案系統實作，把符合條件的呼叫改成失敗；`RecordingFs` 記錄每次呼叫（§8.3） | 測試要在指定的操作注入失敗，而不修改 platform 的實作。包裝後仍實作同樣的 trait，並轉交被包裝者的 `InstanceToken`，能通過 `WriteLock::bind`，core 不知道差別 | 在 platform 的實作中加入測試用的分支，發佈的程式就不是測試的程式（§8.2） |
| Test Seam（測試接縫） | `SyncHook`：core 在同步點呼叫 `reach`，傳入目前的位置；正式執行傳入什麼都不做的 `NoSync`（§8.2） | 測試要在 core 執行到某一步時改動檔案系統，而 core 不能知道測試的存在 | 以 feature 開關在 core 中加入測試程式碼，或以時間等待碰運氣，結果無法重現 |
| Facade | `ApplyService` 對執行檔只提供 `preview` 與 `apply`；`InitializationService` 只提供 `initialize`（§4.15、§4.16） | 預覽與套用要以相同的順序呼叫載入、解析、預檢與規劃，FR-PLN-006 才成立；初始化要重用同一個套用流程（FR-INI-011） | 每個子指令各自排列步驟，順序不一致時預覽與套用的結果不同 |
| Factory（靜態工廠方法） | platform 對外只提供 `default_fs(home, umask)`，回傳實作四個 trait 的型別，依 `#[cfg]` 選擇 `unix` 或 `windows`（§3.3） | 執行檔與 testkit 不必知道具體的型別，也不必寫 `#[cfg]` | 平台的選擇散在每個建立檔案系統實作的地方 |
| Command（GoF） | `FsOp` 以資料表示一個操作，交給 `FsMutate::prepare`；`Done` 記下已生效的操作與回復它需要的資料，`RecoveryManager` 依相反順序回復（§4.10、§4.13） | 回復必須知道本批做過哪些操作，以及每個操作要怎麼撤銷（§6.6 的回復表） | 回復要從計畫重新推算做過什麼，失敗發生在操作中途時無法確定 |

`SyncHook` 原本列為只有一個觀察者的 Observer。Observer 讓多個觀察者訂閱狀態的變化；`SyncHook` 沒有訂閱，也只有一個呼叫對象，用途是讓測試插入，所以改稱 Test Seam。Test Seam 與 Command 都不在 Valente Ch.6 介紹的模式中，Command 的名稱取自 GoF。回復快照的角色接近 Memento：`RecoveryManager` 保存操作前的內容，但不讓其他類別讀取。

### 10.2 以型別表示前置條件

這不是 GoF 的模式，而是本設計反覆使用的做法：把「必須先做某件事」寫成只有做了那件事才能取得的值，由編譯器檢查，不靠 review。

| 型別 | 只能由誰建立 | 保證 |
| --- | --- | --- |
| `WriteLock` | core 的 `WriteLock::acquire`（§4.10） | 建立狀態目錄與鎖定檔後才取得鎖定；預覽與查詢不執行鎖定流程（FR-PLN-004、FR-QRY-006） |
| `BindProof`、`BoundFs` | `WriteLock::bind`（§4.10） | 每個寫入方法都要求它；沒有鎖定，或鎖定屬於另一個實作時取不到 |
| `Reported`、`Checked<T>` | `Diagnostics::error`（§4.1） | 回傳失敗時至少已記錄一個錯誤 |
| `TemplateValues` | `PreflightChecker::check_inputs`（§4.5） | 交給範本的值都通過了型別檢查 |
| `DesiredContent` | `Planner`（§4.12） | 寫入的內容來自預檢時的那一次渲染或讀取（A24） |
| `StagedTemp` | `TempJournal::stage`（§4.13） | 每個暫存檔在建立前都已登記在 journal，中止後能依 journal 清理 |
| `ApprovedPlan` | `ApplyService`（§4.15） | `Executor` 只執行通過預檢與模式檢查的計畫。型別只保證計畫由 `apply` 建立；`apply` 有沒有先跑預檢，由 06 測試計畫的 CFG-06、A2、A4、A18、INI-03 驗證 |
| `RawPath`、`HomePath`、`SourceRelPath` 與名稱的 newtype | 各自的 `parse`、`expand` 與 `FromStr`（§4.1） | 路徑已依 §6.1 正規化，名稱符合 §5.3 的格式 |

`TemplateValues`、`DesiredContent`、`ApprovedPlan`、`StagedTemp` 的建構函式是 `pub(crate)`，Rust 無法進一步限制成只有某個 module 能呼叫，所以由 §11.3 的檢查補上。

### 10.3 考慮過但不採用的模式

| 模式 | 不採用的理由 |
| --- | --- |
| Singleton | `HostContext`、檔案系統的實作、目前時間都由呼叫端傳入（§8.1）。Valente 指出單例本質上是全域變數，會隱藏依賴，也讓測試難以替換 |
| Template Method | Rust 沒有實作繼承。共用的流程寫在 Facade 的函式中，變化的部分以 trait 物件傳入，即 Valente Ch.5 的「優先使用組合而非繼承」 |
| Visitor | 計畫的項目、設定值與診斷都以 enum 表示，以 `match` 處理每一種情況。新增一個值時，編譯器指出每個沒有處理它的 `match`，不需要 Visitor 的雙重分派 |
| Strategy | 規則的變化，例如 drift 的處理方式與嚴格模式，是 `Choices` 中的資料，由 `Planner` 依 §5.11 判定（§4.12）。處理方式只有固定的幾種，也不開放使用者擴充，寫成可替換的物件只會把判定分散到多個類別 |
| Builder | 請求型別的欄位少，而且都是必填或有明確的預設值，以結構直接建立即可 |

## 11. 設計原則檢核

本節依 Valente Ch.5 的設計原則檢查 §3、§4 與 §9：conceptual integrity、資訊隱藏、內聚、耦合與 SOLID。發現的問題已回頭修改相關章節，列在 §11.4；考慮過但不修改的，也在 §11.4 說明理由。

### 11.1 Conceptual integrity

Valente 以 conceptual integrity 指系統的一致性：同類的問題以同一種方式解決，使用者與開發者學會一處，就能預期其他地方。本設計遵守下列規則：

| 規則 | 範圍與例外 | 檢查方式 |
| --- | --- | --- |
| 使用者輸入的問題一律以 `Diagnostic` 回報；`FsError` 只在 core 內部，由使用它的類別轉成自己的代碼；執行錯誤記在 `ApplyReport`，由執行檔轉成診斷（§9.5）。panic 只表示程式本身的錯誤 | 內建資源的錯誤是程式的錯誤，以 panic 處理（§4.2） | review；core 啟用 clippy 的 `unwrap_used` 與 `expect_used`，維持內部不變量的 `expect` 須加 `allow` 並寫出理由 |
| 輸出、狀態檔、manifest、本機設定、來源副本與暫存目錄依觀測核對後寫入（§6.3） | git 寫入暫存目錄（§4.16）；取得鎖定時由 `FsLockAcquire` 準備狀態目錄與鎖定檔（§4.10） | 寫入方法要求 `&BindProof`，只能經由 `WriteLock::bind` 取得；core 禁用 `std::fs`（§11.3） |
| 前置條件以型別表示（§10.2） | — | 編譯器；建構函式的限制見 §11.3 |
| 每條規則只寫在一處：Profile 的判定在 `ProfileRule::matches`；覆寫層級在 `ValueResolver`；路徑的正規化在 `path`；位置的比較在 `LocationKey::relation`；§5.11 的判定在 `Planner`；讀取設定的順序在 `ConfigLoader::load_layout`；接受的鍵在 `config::schema`；套用的 exit code 在 `ApplyOutcome::exit_code()`，其他子指令的在執行檔（§9.7）；JSON 的欄位在 `output::json` | — | review；§11.3 的 module 依賴檢查讓其他 module 無法引用這些規則的內部 |
| 外部套件與平台 API 只出現在一個 module：TOML 在 `config` 與 `docedit`，MiniJinja 在 `template`，系統呼叫在 platform，參數解析在執行檔的 `cli` | `serde_json` 用在 `state` 的狀態檔與執行檔的 JSON 輸出，兩者的格式互不相關 | 各 crate 的 `Cargo.toml` 只列需要的套件（§3.1）；module 依賴檢查 |
| 主機資訊、環境變數、時間、檔案系統與 git 都由呼叫端傳入，core 不自行取得（§8.1） | — | clippy 的 `disallowed-methods`、`disallowed-types`（§11.3） |
| 命名一致：代碼為 `<階段>.<kebab-case>`（§9.5）；enum 的字串為 kebab-case，文字與 JSON 相同（§9.6）；home 內的路徑在文字中寫成 `~/`，在 JSON 中是絕對路徑；用語與 SRS §1.3 相同 | — | review；JSON 範例的比對（§9.6） |
| 依賴方向依 §3.2 的分層 | — | module 依賴檢查（§11.3） |

### 11.2 類別檢查表

用語依 Valente Ch.5：

- **內聚**：類別的方法與資料都服務同一個責任。
- **耦合**：類別依賴其他類別的程度。依賴穩定的公開介面是可接受的耦合；依賴其他類別的內部細節或全域狀態是不良的耦合。
- **SOLID**：單一責任（SRP）、介面隔離（ISP）、依賴反轉（DIP）、開放封閉（OCP）、Liskov 替換（LSP）。
- **Demeter 法則**：只呼叫直接取得的物件的方法，不經由它們深入其他物件。

本設計沒有實作繼承，介面只有 trait，「優先使用組合而非繼承」自然成立；LSP 只適用於 trait 的多個實作。表中「依賴」只列 workspace 內的類別與 trait，診斷與名稱等共用型別不列。

| 類別 | 內聚 | 依賴 | SOLID 與 Demeter | 結果 |
| --- | --- | --- | --- | --- |
| `ConfigLoader` | 所有方法都是「從設定檔得到 `EffectiveConfig`」 | `FsObserve`、`HostContext`、`Layout`、`config::schema` | SRP：改變的原因只有設定格式。OCP：新增鍵時改 `schema` 與讀取它的程式 | 修正後通過（D5） |
| `Layout` | 只計算位置 | `HostContext`、`RawPath` | — | 修正後通過（D3） |
| `ValueResolver` | 一個無狀態的函式 | `EffectiveConfig`、`LocalSettings`、`HostContext` | SRP | 通過 |
| `TemplateEngine`、`CompiledTemplate`、`SourceLoader` | 範本的編譯、引用分析與渲染；`SourceLoader` 讀取範本與原樣複製兩種來源 | `FsObserve`、`Layout`、`ModuleSet` | OCP：新增範本函式只改註冊表（§4.5）。DIP：經由 trait 讀檔 | 通過 |
| `PreflightChecker` | 三個階段都是寫入前的檢查，沒有狀態 | `AnalysisContext` 借用八種資料，`TargetSet`、`ApplyPlan` | Demeter：經由 `ctx` 讀取設定與值的內部 | 接受（A2） |
| `TomlEditor` | 只處理 TOML 文字，不知道設定的意義 | 無 | SRP | 通過 |
| `ManifestService` | 三個方法都修改 manifest | `FsMutate`、`WriteLock`、`TempJournal`、`Layout`、`StateStore`、`SyncHook`、`TomlEditor`、`parse_manifest` | `StateStore` 只有 `forget` 使用 | 接受（A4） |
| `QueryService` | 只有唯讀的查詢 | 建構時借用七項資料；只持有 `FsObserve` | — | 通過；建構方式見 A5 |
| `FsObserve`、`FsLockProbe`、`FsLockAcquire`、`FsMutate`（trait） | 依使用者分成唯讀、探測鎖定、取得鎖定與寫入 | — | ISP：唯讀的使用者只看到 `FsObserve`。LSP：platform、`FaultFs` 與 `RecordingFs` 遵守同一份後置條件（§4.10），包裝者轉交被包裝者的 `InstanceToken`；`FaultFs` 只能回傳實際可能發生的錯誤，`applied` 必須正確 | 修正後通過（D8） |
| `WriteLock`、`BoundFs` | 表示持有鎖定，並建立寫入的證明 | `FsLockAcquire`、`FsMutate`、`InstanceToken` | 封裝：欄位私有，只有 core 能建立 | 修正後通過（D8） |
| `StateStore` | 狀態檔的格式、載入與提交 | `FsObserve`、`BoundFs`、`Layout`、`SyncHook` | SRP：快照與回復在 `RecoveryManager` | 通過 |
| `Planner` | `targets` 與 `plan` 都從設定與觀測推出計畫 | `FsObserve`、`HostContext`、`Layout`、`PlanInput` 的八項資料 | 不接收 `AnalysisContext`，避免 `plan` 與 `preflight` 循環（§4.12） | 通過 |
| `RecoveryManager` | 本批的快照與回復 | `BoundFs`、`TempJournal`、`FsObserve`、`Layout`、`SyncHook`、`LoadedState` | 修正前回傳 `exec` 的型別，形成循環；修正前也負責跨批次的殘留清理 | 修正後通過（D4、D15） |
| `TempJournal` | 只登記與清理暫存檔，包括殘留的批次目錄，不知道是哪一種操作 | `BoundFs`、`FsObserve`、`FsLockProbe`、`HostContext`、`Layout` | SRP；不重做高層的操作，所以不依賴 `config`、`docedit`、`manage`；不讀快照，所以不依賴 `recovery` | 修正後通過（D6、D15） |
| `Executor` | 執行計畫、提交狀態、交給回復 | `FsMutate`、`WriteLock`、`StateStore`、`RecoveryManager`、`SyncHook`、`ApprovedPlan` | — | 通過 |
| `ApplyService` | Facade，只排列步驟，沒有自己的判定 | 依賴最多：`ConfigLoader`、`StateStore`、`ValueResolver`、`SourceLoader`、`Planner`、`PreflightChecker`、`Executor` | Facade 的出向依賴多是預期的，依賴的都是公開介面；入向依賴只有執行檔，`InitializationService` 經由 `ApplyUseCase` | 通過 |
| `InitializationService` | 準備來源目錄與本機設定，重用套用 | `FsMutate`、`WriteLock`、`TempJournal`、`GitClient`、`ApplyUseCase`、`ConfigLoader`、`TomlEditor` | DIP：git 經由 trait | 通過 |
| `GitClient`（trait） | 只有 clone | — | ISP、DIP | 通過 |
| 執行檔的 `run`、`output` | 組合 platform 與 core；轉換輸出 | core 與 platform 的公開介面 | 規則不在執行檔重做（§9） | 通過 |

### 11.3 檢查方式

**clippy**：CI 在三平台執行 `cargo clippy --workspace --all-targets -- -D warnings`。clippy 的設定以 crate 為單位，`rosamta-core/clippy.toml` 不會合併上層的設定，所以 core 的檔案要重複列出共通的項目。

| 範圍 | `disallowed-methods` | `disallowed-types` |
| --- | --- | --- |
| 所有 crate | `std::io::stdin`（USE-001、§9.8） | `std::net::TcpStream`、`std::net::TcpListener`、`std::net::UdpSocket`（IF-013） |
| core | `std::fs` 的函式（`read`、`read_to_string`、`write`、`metadata`、`symlink_metadata`、`read_dir`、`create_dir_all`、`remove_file`、`rename`、`canonicalize` 等）；`std::path::Path` 會存取檔案系統的方法（`exists`、`is_file`、`is_dir`、`metadata`、`read_dir`、`canonicalize`）；`std::env` 的 `var`、`var_os`、`vars`、`vars_os`、`home_dir`、`current_dir`；`std::time::SystemTime::now` | `std::fs::File`、`std::fs::OpenOptions`、`std::process::Command` |

core 另外啟用 `clippy::unwrap_used` 與 `clippy::expect_used`（§11.1）。

**module 依賴**：core 的 integration test（`rosamta-core/tests/architecture.rs`）讀取 `src/` 的原始碼檢查，隨 `cargo test` 在三平台執行，因此也是每個 commit 的檢查：

- module 之間的引用一律寫成 `crate::<module>`，`super::` 只用在同一個 module 內。測試收集每個 module 引用的 `crate::<module>`，與 §3.2 的「可依賴」比對；出現 `super::super` 也視為失敗。
- 唯讀的 module（`config`、`template`、`plan`、`preflight`、`query`）不得引用 `ports::FsMutate` 與 `ports::FsLockAcquire`（§3.2）。`FsLockAcquire::lock_exclusive` 只在 `ports` 的 `WriteLock::acquire` 呼叫。
- workspace 的測試（`only_platform_and_testkit_impl_lock_acquire`）掃描各 crate 的 `impl … for`，只有 platform 與 testkit 能實作 `FsLockAcquire` 與 `FsIdentity`（§4.10）。
- `pub(crate)` 無法限制成只有某個 module 能呼叫，所以測試另外確認四個建構函式的呼叫位置：`TemplateValues` 只在 `preflight`、`DesiredContent` 只在 `plan`、`ApprovedPlan` 只在 `apply`、`StagedTemp` 只在 `journal`。`FsMutate::raw_temp_name` 與 `remove_temp` 也只在 `journal` 呼叫。`#[cfg(test)]` 的單元測試檔不在此限，§5.11 的判定等單元測試要直接建立這些值（§8.1）。依 §4 的介面，這四個型別都只有上述的建立者（§4.5、§4.12、§4.14、§4.15）。

### 11.4 發現的問題與處理

修正的問題：

| 編號 | 問題 | 原則 | 處理 |
| --- | --- | --- | --- |
| D1 | `diag` 的 `Origin` 使用 `path` 的型別，§3.2 卻允許 `path` 依賴 `diag`；`host` 也允許依賴 `diag`。表格允許了循環 | 依賴方向、耦合 | `path` 與 `host` 本來就回傳自己的錯誤型別，改為不依賴 `diag`；`diag` 依賴 `path` 與 `name`（§3.2、uml P2） |
| D2 | 名稱型別與 `Permissions` 沒有指定 module。放在 `config` 時，第 0 層的 `diag` 與第 1 層的 `state` 都要依賴 `config` | 依賴方向 | 新增第 0 層的 `name` module（§3.2、§4.1） |
| D3 | `Layout::new` 接收 `config` 的 `LocalSettings`，第 0 層依賴第 1 層 | 依賴方向 | 改為接收本機設定的 `source`（§4.3） |
| D4 | `RecoveryManager` 回傳 `exec` 的 `ExecError`，而 `exec` 依賴 `recovery`，形成循環 | 依賴方向、耦合 | `RecoveryManager` 改回傳 `FsError`，由 `Executor` 加上項目轉成 `ExecError`（§4.13、§4.14） |
| D5 | `Layout::config_dir` → `load_local` → `Layout::new` 的順序，在 `ApplyService` 與執行檔的管理、查詢中重複 | 資訊隱藏、conceptual integrity | 新增 `ConfigLoader::load_layout`，順序只寫在一處（§4.3、§4.15、§9.3） |
| D6 | `clean_stale` 與 `report_stale` 接收完整的 `Layout`。初始化在決定來源目錄之前就要清理，執行檔因此要重做 §4.16 第 1 步；每個查詢也要先讀本機設定才能提示殘留 | 耦合 | 改為接收 `HostContext`，只用狀態目錄與設定目錄；新增 `Layout::txn_root`（§4.3、§4.13、§9.3） |
| D7 | 代碼 `docedit.mixed-line-endings` 以內部 module 的名稱當前綴，使用者看不到 `docedit` | conceptual integrity（命名） | 改為 `config.mixed-line-endings`，與 §9.5 的前綴規則一致（§4.7、§4.8、§4.16） |
| D8 | `FileSystem` 把唯讀、鎖定準備與寫入放在同一個 trait：唯讀的 `Planner`、`QueryService` 也看得到寫入方法，而 `ensure_private_dir` 與 `lock` 不要求鎖定就能呼叫；`WriteLock` 也沒有與建立它的實作綁定。原本列為接受的 A1 | ISP、封裝 | 拆成 `FsObserve`、`FsLockProbe`、`FsLockAcquire`、`FsMutate`；寫入方法改要求 `BindProof`；`WriteLock` 只由 core 的 `acquire` 建立，以 `InstanceToken` 與 `bind` 核對實作（§3.2、§4.10、§11.3；SDS W-1） |
| D9 | `GitClient` 定義在第 3 層的 `init`，由 platform 實作，platform 因此依賴第 3 層；`InitializationService` 依賴具體的 `ApplyService`，第一次套用又重新讀取剛寫入的本機設定；`SyncHook` 被歸為 Observer | 依賴方向、DIP、命名 | `GitClient` 移到 `ports`；新增 `ApplyUseCase::apply_with_layout`，初始化傳入已驗證的 `Layout`；`SyncHook` 改稱 Test Seam（§3.2、§4.15、§4.16、§10.1；SDS W-3） |
| D10 | 管理與初始化寫入來源目錄時，暫存檔沒有登記，中止後留在使用者的 git 工作樹中，`clean_stale` 只能以名稱掃描狀態目錄與設定目錄；暫存檔名稱也可以不經 journal 取得 | 資訊隱藏、conceptual integrity | 新增第 2 層的 `TempJournal`，作為 `StagedTemp` 唯一的發行者，套用、管理與初始化共用；journal 每行有 `dir_id`、嚴格的名稱與 CRC32。拒絕在 `clean_stale` 重做 `forget` 等高層操作：那會讓第 2 層依賴 `docedit` 與 `manage`，也讓 `apply` 修改來源目錄；中斷的停止管理改由 §4.12 的 `forget_pending` 列保留目標（§4.8、§4.11–§4.13、§6.5；SDS W-4） |
| D11 | `Layout`、`Resolved` 的欄位公開，其他 module 能以 struct literal 建立未檢查的值；欄位查詢以陣列索引表示 Profile 條件，插入條件後索引全變；`ApplyPlan::state()` 把內部的 `LoadedState` 交給 CLI；三值的 `ApplyOutcome` 混合了不同的失敗，exit code 的對應寫在執行檔；指定處理方式的路徑打錯時只有警告 | 封裝、Demeter、conceptual integrity | 欄位改為私有；Profile 規則新增可選的 `id` 並檢查重複，`ValueSource::rule` 改為 `RuleId`；移除 `ApplyPlan::state()`，改由 `ApprovedPlan::state_base()`（`pub(crate)`）提供；`ApplyOutcome` 改為七個值並由 core 提供 `exit_code()`；分開 `choices.unknown-target`（錯誤）與 `choices.no-conflict`（警告）（§4.3、§4.4、§4.12、§4.14、§5.7、§9.6、§9.7；SDS W-5） |
| D12 | 遠端位址以字串原樣交給 git：`https://<權杖>@host` 會把權杖寫進 `.git/config` 與診斷，以 `-` 開頭的 SSH 使用者名稱會被當成選項；git 子程序繼承全部環境變數，`GIT_DIR`、`GIT_SSH_COMMAND` 可改變它的行為；clone 時會執行遠端 `.gitattributes` 指定的 filter 程式 | 封裝、最小權限 | 新增 `ports` 的 `RepoUrl`，`GitClient` 只接收它；git 子程序先清除環境變數，再依平台的大小寫規則放回白名單；clone 改為 `--no-checkout`、寫入 `info/attributes`、`checkout` 三步（§4.16、§6.3；SDS W-6） |
| D13 | 渲染、讀檔與差異都沒有上限：沒有結束條件的範本會讓預覽停不下來，數百個大檔的期望內容與目前內容同時留在記憶體中，兩個差異很大的大檔讓 diff 計算超過 USE-001 的時間 | 資源界限 | 範本啟用 fuel、遞迴深度與 16 MiB 的 `LimitedWriter`；`read_file` 與 `Content::Keep` 要求上限；`SourceLoader::load` 載入原樣複製的來源時就計入 256 MiB 的 `PlanBudget`，`Planner::plan` 接著逐項累計；diff 每個檔案 2 秒逾時，JSON 以 `diff_skipped` 表示（§2.3、§4.5、§4.6、§4.10、§4.12、§9.4；SDS W-7） |
| D14 | home 只檢查是存在的絕對路徑，`HOME=/tmp` 時其他帳號能在其中預先放入連結；目標的上層是未受管理的檔案時，到執行 `CreateDir` 才失敗，前面的項目都要回復；回復本批建立的目錄時，若其他程式放入了檔案，目錄被保留卻不列為未能回復；新建上層目錄的權限沒有說明；Windows 的取代在關閉核對的 handle 後才改名 | 最小權限、fail-fast、資訊完整 | home 須屬於目前的使用者，不能是 world-writable 或根目錄（`host.home-invalid`）；預檢新增 `target.ancestor-not-dir`；回復新增 `RecoveryFailureKind::DirNotEmpty`；目錄權限列為已知限制；Windows 改用 `FileRenameInfoEx`，退回 `MoveFileExW`（§4.6、§4.12、§6.1、§6.3、§6.6、§7.2；SDS W-8） |
| D15 | `RecoveryManager` 同時負責本批的回復與跨批次的殘留清理。原本列為接受的 A3，理由是兩者都依賴批次目錄中快照的格式；但殘留的清理只依 journal 刪除暫存檔，再刪除整個批次目錄，快照跟著目錄刪除，用不到快照的格式 | SRP | `clean_stale`、`report_stale` 移到 `TempJournal`，套用、管理與初始化無論正常結束或中途停止，都用同一套核對與刪除規則；快照的格式留在 `recovery` 內部；`remove_temp` 只有 `journal` 呼叫（§3.2、§4.10、§4.13、§11.3；設計審查 B-12） |

接受、不修改的問題：

| 編號 | 問題 | 不修改的理由 |
| --- | --- | --- |
| A2 | `AnalysisContext` 借用八種資料，`PreflightChecker` 經由它讀取設定與值的內部（耦合面寬、Demeter） | 預檢的本質是檢查整批輸入的一致性，需要看到全部資料。呼叫者只有 `ApplyService`，借用都是唯讀的；依階段拆成不同的 context，會在三個型別重複大部分欄位 |
| A4 | `ManifestService` 持有 `StateStore`，只有 `forget` 使用（內聚） | 三個方法共用 manifest 的修改規則：以 `TomlEditor` 修改、以 `parse_manifest` 確認、依載入時的版本取代（§4.8）。把 `forget` 拆成另一個服務，就要重複這段規則 |
| A5 | `ApplyService` 自行載入設定，`QueryService` 卻在建構時接收已載入的資料，兩種服務的建構方式不同（conceptual integrity） | `ApplyService` 是 Facade：初始化在建立來源目錄之後要重新載入（§4.16），預覽與套用也必須以相同方式載入。查詢沒有這個需求；由執行檔載入一次，`query` 與 `list` 就能共用同一段流程（§9.3） |

## 12. 待定事項與交接的處理

本節處理 04 §6 的待定事項（§12.1），核對 03、04 交給 05 的每一項都有對應的章節（§12.2），再列出設計與 SRS 文字之間的落差（§12.3），以及 03、04 的流程在詳細設計階段如何定案（§12.4）。§12.3 的落差多數由本文件的審查確認；需要改 SRS 的，依審查修訂 SRS 並記在它的修訂紀錄，例如 1.7 版 FR-MAN-015 要求宣告的權限含擁有者的讀取位元。

### 12.1 04 §6 的待定事項

| 待定事項 | 處理 | 修訂 SRS |
| --- | --- | --- |
| 同路徑改名 | 紀錄依位置鍵移交給新輸出，見下文 | 不需要 |
| 預覽與套用的一致性 | 計畫的輸入都沒有改變時，預覽與套用的計畫相同；SRS 文字的落差見 §12.3 | 不修訂，由審查確認 |
| 來源更新與欄位查詢分期 | FR-DRF-008、FR-QRY-002 都納入第一版（§1.2），定案條件中的兩個延後前提都不成立 | 不需要 |
| 非嚴格模式的互動 | 互動模式延後（§1.2），沒有「已指定的處理方式」與「互動詢問」的優先序問題 | 不需要；USE-002 見 §12.3 |

**同路徑改名**：輸出改名，或移除一個輸出、另一個輸出使用同一個目標路徑時，§4.12 依位置鍵比對紀錄：位置鍵相同的紀錄就是新輸出的紀錄，不論名稱，套用後紀錄改成新的名稱；路徑與內容都沒變時也一樣（`RecordChange::Rename`）。項目被保留時，紀錄依 FR-APL-009 不改，仍是舊名稱，`forget` 以位置鍵找到它（§4.8）。目標碰撞只比較啟用輸出的目標（§4.6 的 `check_targets`），狀態檔的紀錄不參與，所以新宣告與舊紀錄不構成碰撞。這種情況不產生清除項目，舊檔依 §5.11 啟用輸出的五列處理：

- 舊檔沒有外部修改：檔案直接移交給新輸出。新期望相同時不變，不同時更新（第 3、4 列），不先刪除再建立。
- 舊檔有外部修改：drift 衝突（第 5 列），預設略過，保留檔案與紀錄，新輸出不覆寫它（04 §3.1）。使用者指定覆寫或接受時才處理（FR-DRF-005、FR-DRF-006）。
- 舊檔不存在：建立（第 1 列），舊紀錄由新輸出的紀錄取代（04 §3.1 末段、A15）。
- 紀錄的位置無法確認：依未受管理的既有檔案處理（§5.11），與 04 §3.1 相同。

FR-DRF-012 與 B-6 清除的是「已經沒有輸出管理的舊目標」。同路徑時，這個路徑仍由啟用的輸出管理，FR-DRF-012 的刪除不適用。B-6 的兩個目的仍然成立：使用者不必手動處理舊路徑；被修改的檔案預設保留，回報為保留，exit code 依 B-5。差別只在處理被修改的檔案時，使用者指定的是 drift 的覆寫或接受，不是 FR-DRF-014 的刪除。FR-DRF-012 驗收中「修改目標路徑」的情境，新舊路徑不同，不受影響。

### 12.2 交接項目的對照

03、04 要求詳細設計定義或驗證的項目，以及它們在 05 的位置。

| 出處 | 項目 | 05 |
| --- | --- | --- |
| 03 C3 | `ComparisonMetadata` 的結構 | §5.10 |
| 03 C3、C4，04 §2 | 期望內容或執行期參照與 `Executor` 的傳遞契約，原文不進入狀態檔 | §4.12 |
| 03 S6 末段 | 首次套用失敗時，不撤銷整個初始化 | §4.16 後置條件；初始化尚未完成時的撤回見 §4.16 第 5 步 |
| 03 §11 | IF-001 只實作交付範圍內的子指令；第一版延後依賴檢查 | §9.1；§1.2 |
| [03 §12 嚴格模式與 exit code](../03-preliminary-design/uml.md#嚴格模式與-exit-code) | 嚴格模式優先，列出每個衝突的名稱與路徑 | §4.12、§4.15 第 8 步、§9.2 |
| [03 §12 接管備份與回復快照](../03-preliminary-design/uml.md#接管備份與回復快照) | 接管備份的目錄、命名、保留期限，批次失敗後是否保留 | §5.12、§6.5 |
| [03 §12 兩份比較基準](../03-preliminary-design/uml.md#兩份比較基準) | 比較資料的格式與演算法，以三組案例驗證 | §5.10、§5.11 |
| [03 §12 並行與外部修改](../03-preliminary-design/uml.md#並行與外部修改) | 預檢後的外部修改；多個 rosamta 同時執行 | §6.3、§6.6；§6.7 |
| [03 §12 路徑安全](../03-preliminary-design/uml.md#路徑安全) | 路徑正規化、大小寫、指向 home 外的連結 | §6.1、§6.2 |
| [03 §12 停止管理與同位置新輸出](../03-preliminary-design/uml.md#停止管理與同位置新輸出) | 停止管理的內建輸出的持久化表示 | §5.13 |
| 04 §3.1 | 目標碰撞回報宣告位置；home 範圍；父目錄解析後超出 home | §4.6、§6.1、§6.2 |
| 04 §3.1 | 實際讀取的來源檔位於來源目錄內 | §4.5、§6.1 |
| 04 §3.1 | 同一路徑同時被當成一般檔案與目錄 | §4.6、§5.2、§6.2 |
| 04 §3.1 | 保留位置與各平台的路徑別名判定 | §5.2、§6.2 |
| 04 §3.1 | 如何記錄與比對位置 | §4.12、§5.10、§5.11 的「紀錄位置確認」、§6.2 |
| 04 §3.1 | 未修改的舊檔如何移交給新輸出 | §12.1 |
| 04 §3.1 末段 | 新輸出沿用只剩紀錄的路徑：建立不覆蓋，提交前確認 | §5.11 第 1 列、§6.3、§6.6 第 3、5 步 |
| 04 §3.2 | 兩份基準，不存輸出原文 | §5.10、§5.11 |
| 04 §3.3 | 期望內容、暫存檔、快照與接管備份的空間估算 | §6.6 的「空間」 |
| 04 §3.3 | 暫存檔、快照與備份的存取限制、保留與清理 | §5.12、§6.4、§6.5 |
| 04 §3.3 末段 | 重檢與實際操作的綁定 | §4.10、§6.3、§7.3 |
| 04 §3.3 末段 | 多程序互斥 | §6.7、ASM-20 |
| 04 §3.3 末段 | 檔案系統不支援替換時的診斷 | §6.3 的「剩下的空窗」、§4.10 的 `FsErrorKind::Unsupported` |
| 04 §3.3 末段 | 平台無法提供所需保護時，由團隊確認 | §12.3 |
| 04 §4 | 使用者設定格式與保留格式的編輯 | §2.2、§4.7、§5.3 |
| 04 §4 | 範本語言 | §2.3、§4.5 |
| 04 §4 | 實作語言與檔案操作，三平台實測 | §2.1、§7 |
| 04 §6 | 四項待定事項 | §12.1 |
| 04 §6 末段 | 設定格式；範本與執行介面 | §2.2、§5；§2.3、§4.5、§9 |
| 04 §6 末段 | 比較資料的格式與演算法 | §5.10、§5.11 |
| 04 §6 末段 | 備份的命名與保留規則 | §5.12、§6.5 |
| 04 §6 末段 | 保留路徑與平台別名判定 | §5.2、§6.2 |
| 04 §6 末段 | 檔案重檢與程序協調 | §6.3、§6.6、§6.7 |
| 04 §6 末段 | 已停止管理的內建輸出 | §5.13 |
| 04 §6 末段 | 以原型驗證來源讀取、寫入、連結接管與回復 | §7 |
| 04 §6 末段 | 06 納入 04 §5 的情境 | §8.5、§13 |

### 12.3 與 SRS 文字的落差

下列三項不是做不到，而是 SRS 的文字與設計之間有落差。DC-002 依審查在 SRS 寫明適用範圍（SRS 1.3、1.4 版），USE-002 在 SRS A.3 補註驗收方式（SRS 1.2 版），FR-PLN-006 不修訂 SRS。以下說明 05 的對應與解讀。

**DC-002 與平台的保護範圍**：04 §3.3 末段要求，平台無法提供所需的保護時，由團隊確認支援條件、失敗行為，以及是否修訂 SRS。05 有三處平台無法再收緊：

- ASM-06：Linux 與 macOS 上，持有目錄 fd 不能阻止其他程序搬移該目錄。外部程序在最後一次檢查後把原目錄整個搬到 home 外時，本批的寫入會短暫出現在搬出去的目錄中，§6.3 的步驟 4 發現後經由同一個 fd 復原。寫入不會落在替代的目錄或連結指向的位置。Windows 由 ASM-08 擋下搬移，沒有這個情況。
- 初始化的 git clone（ASM-22）：Linux 與 macOS 上，最後一次核對後暫存目錄或上層被搬到 home 外，或 clone 進行中路徑上的目錄被換成連結時，git 寫入的檔案可能在 home 外。clone 後核對時路徑仍是改變後的狀態，才會發現，回報失敗，不刪除可能在 home 外的檔案（§4.16、§6.3）；路徑在核對之前被還原時發現不了，home 外可能留下 git 寫入的檔案。clone 開始前的連結替換不受影響（pilot P7）。Windows 依 ASM-08 持有每一層，沒有這個情況。
- §6.3 的「剩下的空窗」：Windows 以 `FileRenameInfoEx` 取代時，在核對到改名完成之間，目標名稱仍可能被改走或換入另一個檔案；不支援 `FileRenameInfoEx` 的磁碟區，以及 Linux、macOS 不支援交換式改名的檔案系統，在最後一次核對與實際取代之間有一次系統呼叫的空窗。空窗內的替換或修改會被取代掉。這不改變寫入位置。

DC-002 的驗收（記錄初始化並套用時建立與修改的所有檔案）沒有外部程序介入，仍可通過。前兩處是 DC-002 在其他程式搬移或替換目錄時的行為，SRS 3.5 節的適用範圍與上述一致；06 依該節與 §8.5 的 A7、A10 設計測試情境。

**USE-002 的驗收條件**：需求本文成立：第一版沒有啟用互動的選項（§9.2），rosamta 永遠不進入互動模式，也就不會因標準輸入沒有連接終端機而失敗。驗收條件的第一步「啟用互動」卻無法執行。06 去掉這一步執行其餘部分：把標準輸入導向 `/dev/null`（Windows 為 `NUL`）後套用，有一個 drift 衝突，確認該項目被略過、其他項目照常套用、exit code 為 2；並以 USE-001 的測試確認沒有任何子指令詢問。SRS A.3 已補註這個驗收方式。

**FR-PLN-006 的前提**：需求的前提是「來源目錄、本機設定與目標路徑都沒有改變」，但計畫還依賴狀態檔、主機資訊（作業系統、主機名稱、環境變數、home）與本次的選項（§4.12 的 `PlanInput`）。預覽與套用執行相同的第 1–7 步、使用同一個 `Planner`（§4.15），選項轉成同一個 `Choices`（§9.2），所以這些輸入都沒有改變時，套用的項目與動作和預覽相同。驗收條件是「預覽後立即套用」，期間沒有任何輸入改變；05 把前提解讀成「計畫的所有輸入都沒有改變」，06 的驗收以相同的選項執行兩次。04 A2 在預覽後移除狀態檔、預期套用保留舊檔，本身就是狀態檔改變使計畫不同的例子。

**其他**：

- 新建上層目錄的權限：§6.3 建立不存在的上層目錄時，Linux 與 macOS 為 `0777` 去掉 umask，Windows 繼承上層的 DACL，第一版不能宣告目錄的權限。`~/.ssh/config` 這類輸出的檔案權限仍依 `permissions`（FR-MAN-015），但 `~/.ssh` 不存在時，建立出來的目錄不是私有的。SRS 沒有規定目錄的權限，這是已知的限制，使用者須先自行建立私有的上層目錄；之後的版本可以加入目錄權限的宣告，不影響既有的 manifest。
- IF-001：編輯來源（FR-MAN-027）延後，沒有對應的子指令（§9.1）。IF-001 的驗收只涵蓋「第一版提供的每項操作」，03 §11 也說明只有交付範圍內的功能才需要子指令，所以這不是落差。
- SRS A.3：§1.2 延後的 10 條 `conditional` 與 2 條 `optional` 需求，依 A.3 的規定記錄在 A.3 與修訂紀錄（SRS 1.2 版）。
- IF-009、REL-001、REL-002 與 B-2：SRS 1.6 版寫明 IF-009 不限制預覽差異中原樣列出的檔案內容（§9.4），3.6.1 節只保證程序被強制終止時的完整性（ASM-01），B-2 的回復例子改為檔案寫入失敗；範本在執行前的規劃階段產生，錯誤由預檢攔下（§4.15）。
- FR-MAN-015：SRS 1.7 版寫明宣告的權限須含擁有者的讀取位元 `0400`，不含時預檢失敗並指出該輸出。§5.4 的 `permissions` 依此檢查，回報 `config.invalid-value`。

### 12.4 03、04 的設計演進

| 出處與當時的考量 | 詳細設計 | 理由 |
| --- | --- | --- |
| 04 §3.1 原稿允許讀取解析後是一般檔案的來源連結 | 路徑中的目錄一律不得是連結；範本與原樣複製的來源檔本身也不得是連結（§6.1） | 預檢無法分辨使用者的連結與兩次檢查之間換入的連結。代價是 `~/.config` 是連結的使用者，`target` 要寫實際的位置 |
| 04 A14、A17 原稿要求最後一次重檢後的變更仍能在提交前阻擋 | 在 `BeforeCommit` 注入時，狀態照常提交，再由完成確認發現不符，回復原狀態（§6.6 第 5 步、§8.5） | 最後一次核對與提交之間仍可能有外部變更。完成確認失敗時，依 §6.6 核對後回復可安全處理的狀態與輸出，未能回復的項目另行回報 |
| 04 A16 第三列：擷取完成後改回原檔，仍須拒絕副本 | 這個預期依 §6.5 的複製快照成立（§8.5 末段） | 以 hard link 當快照時，改回後副本就是正確的版本；這是不用 hard link 當快照的理由之一 |
| [03 S6](../03-preliminary-design/uml.md#10-循序圖-s6新機器初始化)：初始化的失敗邊界 | 本機設定寫入失敗時，依核對結果安全撤回遠端來源；初始化成功後的首次套用失敗保留初始化結果（§4.16） | 初始化未完成與後續套用失敗分別處理 |
| 04 §3.1 原稿先判定與新輸出同位置的舊檔是否可清除 | 不產生清除項目，紀錄移交給新輸出（§12.1） | 同一路徑仍有輸出管理，依 drift 的規則處理，被修改的檔案同樣預設保留 |
| 04 A11 原稿把指向保留位置的舊清除紀錄也列為整批預檢失敗 | 啟用輸出與保留位置碰撞時擋下整批；清除項目指向保留位置時只保留該項與紀錄（§4.6、§4.12、§5.11） | 兩種情況都保護保留位置。啟用輸出的目標與保留位置碰撞，即使尚未規劃寫入，也屬預檢錯誤 |
| 04 §2：停止管理與套用之間的計畫版本檢查 | 不另外實作，由鎖定排除（§6.7） | 套用取得鎖定後才規劃，不沿用預覽的計畫 |
| 04 §3.3：回復須還原接管前的連結 | 備份是連結本身的 hard link，回復時改名回原位，不建立新的連結（§7.4） | Windows 標準使用者在未開啟開發人員模式時無法建立連結（ASM-13） |

## 13. 需求追溯與交接 06

本節把 SRS 第 3 節的每條需求對應到負責的類別或演算法（§13.1），把每個平台假設對應到 04 §5 的情境（§13.2），再列出交給 06 的事項（§13.3）。測試案例依 SRS 的驗收條件撰寫，對應的案例編號由 06 填入 SRS A.4；本節只說明設計中由誰負責，以及 04 §5 以外還須安排的測試。

### 13.1 需求與負責的設計

下表依 SRS 第 3 節的分組，列出全部 152 條需求；相鄰而且負責者相同的需求合併成一列。延後的 10 條 `conditional` 與 2 條 `optional` 需求（§1.2）在第一版沒有負責的設計，標為「延後」。117 條 `essential` 需求都有負責的類別或演算法。

**3.1 外部介面**

| 需求 | 負責的類別或演算法 | 05 |
| --- | --- | --- |
| IF-001 | 執行檔的子指令；編輯來源延後，見 §12.3 | §9.1 |
| IF-002 | clap 產生的說明加上 exit code 與範例，參數解析後就輸出 | §9.3 第 1 步、§9.9 |
| IF-003 | `diff` 的 unified diff | §9.4 |
| IF-004 | `--format json`，型別定義在執行檔的 `output::json` | §9.2、§9.6 |
| IF-005 | `schema` 子指令與 `config::schema`，`ConfigLoader` 用同一份資料判定不認得的鍵 | §4.3、§9.9 |
| IF-006 | `schema builtin` 與 `config::builtin`，預檢用同一份宣告 | §4.2、§9.9 |
| IF-007 | `Diagnostics::has_errors()` 決定套用以外的 exit code | §4.1、§9.7 |
| IF-008 | 結果寫到標準輸出，診斷寫到標準錯誤 | §9.3–§9.6 |
| IF-009 | 只在串流連接終端機時加上色彩 | §9.5 |
| IF-010 | TOML 設定檔：UTF-8、支援註解 | §2.2、§5.3 |
| IF-011 | platform 的 `host` 收集 `HostContext` | §3.3、§4.1 |
| IF-012 | `RepoUrl` 只接受 HTTPS 與 SSH 位址；`GitClient` 呼叫系統的 `git` | §2.1、§4.16、§9.2 |
| IF-013 | 只有 `GitClient` 對外連線；clippy 禁用 `std::net` | §3.1、§9.8、§11.3 |

**3.2.1 模組**

| 需求 | 負責的類別或演算法 | 05 |
| --- | --- | --- |
| FR-MOD-001 | 使用者模組的 `[modules.*]` 與 `[values.*]`，由 `ConfigLoader` 讀取 | §4.3、§5.5 |
| FR-MOD-002 | `ValueResolver` 為每個欄位決定一個值，所有範本以同一份值渲染；每次規劃都重新渲染 | §4.4、§4.5、§4.12 |
| FR-MOD-003 | 內建模組的欄位宣告 | §5.5、§5.6 |
| FR-MOD-004 | 使用者模組的欄位宣告，`PreflightChecker` 檢查值 | §4.6、§5.5 |

**3.2.2 範本**

| 需求 | 負責的類別或演算法 | 05 |
| --- | --- | --- |
| FR-TPL-001、FR-TPL-002 | 內建輸出與內建範本的清單；範本的 `program` 與 `format_version` | §5.6、§5.9 |
| FR-TPL-003 | `[builtin.*]` 覆寫 `template`，由 `ConfigLoader` 合併 | §4.3、§5.4 |
| FR-TPL-004、FR-TPL-005 | 模組的 `version` 與範本的 `requires`，由 `PreflightChecker` 比較 | §4.6、§5.5、§5.9 |
| FR-TPL-006 | `SourceLoader` 讀入原樣複製的位元組，不做轉換 | §4.5、§5.4 |
| FR-TPL-007、FR-TPL-008 | 範本函式 `rgb`、`rgb_unit` | §2.3、§4.5 |

**3.2.3 Manifest**

| 需求 | 負責的類別或演算法 | 05 |
| --- | --- | --- |
| FR-MAN-001–003 | manifest 的 `[outputs.*]`；範本可以引用任何模組，原樣複製不引用模組 | §4.3、§4.5、§5.4 |
| FR-MAN-004 | `ConfigLoader` 找出重複的每一處 | §4.3 |
| FR-MAN-005 | `SourceRelPath::parse` 以來源目錄為基準；讀取時拒絕路徑中的連結 | §4.1、§6.1 |
| FR-MAN-006 | 來源目錄只有三個名稱有固定意義 | §5.4 |
| FR-MAN-007–010 | `target` 的寫法與展開，`PreflightChecker` 檢查缺少與超出 home | §4.6、§5.4、§6.1 |
| FR-MAN-011 | `[builtin.*]` 以屬性為單位覆寫，由 `ConfigLoader` 合併 | §4.3、§5.4 |
| FR-MAN-012、FR-MAN-013 | `ownership`；`create-only` 的判定 | §5.4、§5.11 |
| FR-MAN-014 | 延後 | §1.2 |
| FR-MAN-015、FR-MAN-016 | `permissions`，須含擁有者的讀取位元；暫存檔的最終權限與 Windows 的 DACL；只在宣告時記錄 `mode` | §5.4、§5.10、§6.4 |
| FR-MAN-017 | 延後 | §1.2 |
| FR-MAN-018–020 | `takeover`；`Planner` 判定接管或保留，`Executor` 製作接管備份 | §4.12、§4.14、§5.4、§5.11、§5.12 |
| FR-MAN-021 | 未受管理的檔案符合期望時直接納管 | §4.12、§5.11 |
| FR-MAN-022 | 延後 | §1.2 |
| FR-MAN-023–025 | `ManifestService` 的 `add`、`update`、`forget` | §4.8、§5.4、§5.13 |
| FR-MAN-026 | `QueryService::list_outputs` | §4.9、§5.13、§9.4 |
| FR-MAN-027 | 延後 | §1.2 |
| FR-MAN-028 | TOML 純文字檔，可以加註解 | §2.2、§5.3 |
| FR-MAN-029 | `ConfigLoader` 回報語法錯誤與不認得的鍵的位置 | §4.3、§5.3 |
| FR-MAN-030 | `TomlEditor` 保留格式的編輯 | §2.2、§4.7、§5.3 |

**3.2.4 Profile**

| 需求 | 負責的類別或演算法 | 05 |
| --- | --- | --- |
| FR-PRF-001–003、FR-PRF-005、FR-PRF-007 | Profile 的條件，`ProfileRule::matches` 與 `Profile::enabled` | §4.2、§5.7 |
| FR-PRF-004 | 本機設定的 `tags` | §5.8 |
| FR-PRF-006 | `Planner` 只為啟用的輸出產生寫入的項目 | §4.2、§4.12 |
| FR-PRF-008 | 條件中的 `values`，屬於覆寫層級 3 | §4.4、§5.7 |
| FR-PRF-009–012 | `ValueResolver` 的四個覆寫層級與同層重複 | §4.4、§5.5、§5.8 |
| FR-PRF-013 | `QueryService::describe_value` | §4.9、§9.1 |

**3.2.5 套用計畫與預檢**

| 需求 | 負責的類別或演算法 | 05 |
| --- | --- | --- |
| FR-PLN-001 | `Planner` 為每個項目決定 `Action` | §4.12、§9.4 |
| FR-PLN-002 | §5.11 的「不變」不寫入；內容或權限不同才寫 | §4.14、§5.11 |
| FR-PLN-003 | `keep_current` 保留目前的內容，`diff` 輸出差異 | §4.12、§9.4 |
| FR-PLN-004 | 預覽不準備或取得鎖定，其他檔案變更要求 `&WriteLock` | §4.10、§4.15、§6.7 |
| FR-PLN-005 | 範本環境不註冊讀寫檔案或執行命令的函式 | §2.3、§4.5 |
| FR-PLN-006 | 預覽與套用共用 `Planner` 與 `Choices`；前提的解讀見 §12.3 | §4.12、§4.15、§12.3 |
| FR-PLN-007 | `PreflightChecker` 的三個階段，通過才建立 `ApprovedPlan` | §4.6、§4.15 |
| FR-PLN-008 | `PreflightChecker::check_inputs` 檢查值與必填 | §4.6、§5.5 |
| FR-PLN-009、FR-PLN-010 | 路徑正規化與位置鍵，`check_targets` 回報碰撞 | §4.6、§6.1、§6.2 |
| FR-PLN-011–014 | 延後 | §1.2 |

**3.2.6 套用與失敗回報**

| 需求 | 負責的類別或演算法 | 05 |
| --- | --- | --- |
| FR-APL-001 | `Executor` 依計畫執行，提交狀態 | §4.14、§6.6 |
| FR-APL-002 | `RecoveryManager` 以回復快照整批回復 | §4.13、§6.5、§6.6 |
| FR-APL-003、FR-APL-004 | `ApplyReport` 的 `failure` 與 `recovery`，轉成診斷 | §4.13、§4.14、§9.5 |
| FR-APL-005 | `ItemResult` 的逐項結果 | §4.14、§9.4 |
| FR-APL-006–008 | `ApplyReport::outcome()` 與 exit code 的對應 | §4.14、§4.15、§9.7 |
| FR-APL-009 | 保留的項目不改紀錄 | §4.14 |

**3.2.7 drift 與清除**

| 需求 | 負責的類別或演算法 | 05 |
| --- | --- | --- |
| FR-DRF-001、FR-DRF-002 | 兩份比較基準與 §5.11 的判定，`Planner` 標出 `drift` | §4.12、§5.10、§5.11 |
| FR-DRF-003 | 預覽依本次的 `Choices` 規劃，標出嚴格模式的阻擋 | §4.15、§9.2、§9.4 |
| FR-DRF-004–006 | `Choices` 的 drift 處理方式 | §4.12、§5.11、§9.2 |
| FR-DRF-007 | 接受時只更新紀錄；`Executor` 只寫入目標與狀態檔 | §4.12、§5.11 |
| FR-DRF-008 | 實際基準與期望基準分開記錄 | §5.10、§5.11 |
| FR-DRF-009 | `ApplyPlan::strict_blocked()`，套用在第 8 步阻擋 | §4.12、§4.15 |
| FR-DRF-010、FR-DRF-011 | 延後 | §1.2 |
| FR-DRF-012、FR-DRF-013、FR-DRF-015 | 沒有被啟用輸出比對到的紀錄產生清除項目，依 §5.11 的清除表處理 | §4.12、§5.11 |
| FR-DRF-014 | `Choices::delete_modified` | §4.12、§5.11、§9.2 |
| FR-DRF-016 | 清除項目只來自狀態檔的紀錄；沒有紀錄的目標只會保留或接管 | §4.12 |
| FR-DRF-017 | 延後 | §1.2 |

**3.2.8 查詢**

| 需求 | 負責的類別或演算法 | 05 |
| --- | --- | --- |
| FR-QRY-001–004 | `QueryService` 以範本的靜態引用分析回答，無法判定時不當成完整的答案 | §2.3、§4.9、§9.1 |
| FR-QRY-005 | `ApplyService` 的摘要模式 | §4.15、§9.4 |
| FR-QRY-006 | 查詢不取得鎖定，無法呼叫寫入的方法 | §4.9、§4.10、§6.7 |

**3.2.9 初始化**

| 需求 | 負責的類別或演算法 | 05 |
| --- | --- | --- |
| FR-INI-001–003 | `InitializationService` 準備來源目錄，依選項以 `ApplyService` 套用 | §4.16、§9.2 |
| FR-INI-004、FR-INI-005 | 本機設定的 `source` | §4.16、§5.1、§5.8 |
| FR-INI-006 | `--tag`、`--set`；git 不等待輸入 | §4.16、§9.2 |
| FR-INI-007 | 延後 | §1.2 |
| FR-INI-008 | 以 `TomlEditor` 只修改指定的值 | §4.16、§5.8 |
| FR-INI-009、FR-INI-010 | 先 clone 到暫存目錄，再以不覆蓋的改名移入；失敗時刪除暫存目錄 | §4.16、§6.3 |
| FR-INI-011 | 第一次套用就是 `ApplyService` 的 `apply_with_layout`，與一般套用共用流程 | §4.16、§9.7 |

**3.3–3.5 效能、邏輯資料與設計限制**

| 需求 | 負責的類別或演算法 | 05 |
| --- | --- | --- |
| PERF-001 | 狀態檔與比較基準的大小；06 量測（A8） | §5.10 |
| DATA-001 | 色碼型別的檢查與正規化 | §4.6、§5.5 |
| DATA-002–004 | 內建模組的欄位與預設值；選填欄位以 `none` 傳入範本 | §2.3、§4.5、§5.6 |
| DATA-005 | 設定目錄與狀態目錄在來源目錄以外；輸出不得寫入保留位置 | §4.6、§5.1、§5.2、§5.8 |
| DATA-006 | 狀態檔的紀錄 | §5.10 |
| DC-001 | 不建立符號連結；程式目錄都在 home 內 | §5.1、§7.4 |
| DC-002 | 程式目錄與目標都在 home 內；操作綁定與重檢；git clone 在持有的暫存目錄執行；Unix 的限制見 §12.3 | §4.6、§4.16、§5.1、§6.1、§6.3、§12.3 |
| DC-003 | 輸出以一般檔案的暫存檔寫入；接管與回復不建立連結 | §6.4、§6.5、§7.4 |
| DC-004 | 靜態連結的執行檔，內建資源編進執行檔 | §2.1、§4.2、§7.5 |

**3.6 軟體系統屬性**

| 需求 | 負責的類別或演算法 | 05 |
| --- | --- | --- |
| REL-001、REL-002 | 暫存檔加上一次操作的取代；中止的批次由下一個指令清理 | §6.3、§6.4、§6.5、§7.2 |
| REL-003、REL-004 | `StateStore` 的載入規則 | §4.11、§5.10 |
| USE-001 | 沒有子指令讀取標準輸入；clippy 禁用 `std::io::stdin` | §9.8、§11.3 |
| USE-002 | 沒有啟用互動的選項；驗收條件的處理見 §12.3 | §9.2、§12.3 |
| USE-003 | `SourceLoader` 回報範本的位置，`Diagnostic` 附修正提示 | §2.3、§4.1、§4.5、§9.5 |
| USE-004 | `PreflightChecker` 的三個階段都執行後才回報；有錯的輸出仍保留 `target` 檢查碰撞 | §4.3、§4.6、§4.15 |
| SEC-001 | 狀態檔只記錄比較基準 | §4.12、§5.10 |
| SEC-002 | 路徑中的連結一律拒絕；目標是連結時依未受管理處理 | §4.6、§4.12、§6.1、§6.3、§7.4 |
| SEC-003 | 接管備份是原檔的 hard link，或複製後設成原權限 | §5.12、§6.5 |
| MNT-001 | 範本可用的名稱只增不減，各有回歸測試 | §2.3、§4.5 |
| MNT-002 | 鎖定 toml_edit 的版本，升級時以回歸設定集檢查 | §2.2、§3.1、§5.5 |
| MNT-003 | 診斷代碼與 JSON 欄位集中在固定的字串與 `output::json` | §4.1、§9.6 |
| PORT-001 | 平台差異集中在 platform；三平台的 CI 與平台假設 | §3.1、§6.8、§7 |
| PORT-002 | 輸出是完整的一般檔案，讀取時不依賴 rosamta 或狀態檔 | §5.4、§6.4 |

### 13.2 平台假設與 04 §5 的情境

§7 的每個平台假設，都由下表的 04 §5 情境間接驗證：情境的預期結果成立，前提是假設成立。04 §5 沒有涵蓋的部分，列在「06 另外安排」。

| 假設 | 04 §5 的情境 | 06 另外安排 |
| --- | --- | --- |
| ASM-01、ASM-02 | A6：輸出與狀態檔替換期間強制終止程序 | — |
| ASM-03 | A13：其他帳號存取暫存檔、快照與備份 | — |
| ASM-04–ASM-10 | A7、A9、A10、A12、A16、A20：最後一次路徑檢查後替換父目錄 | — |
| ASM-11–ASM-13 | A3：連結的接管；A6：符號連結的回復；A16：製作接管備份 | Windows 在開發人員模式開啟與關閉時各執行一次（§8.4） |
| ASM-14 | 無 | DC-004：在只安裝作業系統與 git 的乾淨環境執行（§7.5） |
| ASM-15 | A3、A5：兩次套用之間替換父目錄 | 在實機上於重新開機前後各套用一次，沒有紀錄被判為位置無法確認（§7.6） |
| ASM-16 | A7：下載途中位置才被占用；A15、A22：不覆蓋的建立 | 不支援 hard link 或不覆蓋改名的檔案系統，包括刪除時移回失敗的處理（§6.5、§7.7） |
| ASM-17 | A18 最後一個情境、A19、A21、A23：Linux 與 macOS 交換後核對 | 不支援交換的檔案系統，退回 `renameat` 的路徑（§6.3） |
| ASM-18 | A18 最後一個情境、A19、A21、A23：Windows 持有目標時擋下外部操作 | — |
| ASM-19 | A13：Windows 上程式目錄的存取限制 | 原檔的 DACL 有明確的項目或不繼承上層時，取代後保有原本的 DACL（FR-MAN-016、§6.4） |
| ASM-20 | A5 最後一個情境：套用持有鎖定時停止管理 | 兩個會寫入的子指令同時執行，後者重試 500 ms 後失敗；不寫入的指令持有共享鎖定時，寫入的指令在重試內取得鎖定（§6.7） |
| ASM-21 | A18：無寫入端的 FIFO | 裝置檔（§7.7） |
| ASM-22 | A7：clone 前替換暫存目錄的上層（§8.5） | clone 進行中替換路徑上的目錄；HTTPS 與 SSH 的遠端（§7.8） |
| ASM-23 | A7：撤回來源目錄前改動其中的檔案（§8.5） | 改寫內容、大小不變並還原修改時間，Linux 與 macOS 上撤回仍保留該檔案 |
| ASM-24 | A6：輸出替換期間強制終止程序；A18 最後一個情境、A19：Windows 取代時持有目標 | exFAT 等不支援的磁碟區，退回 `MoveFileExW` 的路徑（§6.3、§7.2） |

### 13.3 交給 06 的事項

**驗收方式的解讀**（§12.3）：

- USE-002：去掉「啟用互動」，把標準輸入導向 `/dev/null`（Windows 為 `NUL`）後套用，有一個 drift 衝突，確認該項目被略過、其他項目照常套用、exit code 為 2；並以 USE-001 的測試確認沒有任何子指令詢問。
- FR-PLN-006：預覽與套用以相同的選項執行。

**平台與環境**：

- §13.2「06 另外安排」一欄的各項。
- PORT-001 正式支援的平台版本（§2.1、§7.1）。
- Windows 上 git 需要帳號密碼時，Git Credential Manager 與 ssh askpass 都不等待輸入（§9.8）。

**子指令的輸出**：

- IF-002：在沒有來源目錄與網路的環境，每個子指令的說明都包含用途、參數、exit code 與範例（§9.9）。
- IF-003：擷取 `diff` 未上色的 unified diff 區段，在測試 home 以 GNU `patch --binary -p1` 套用（§9.4）。

**基準與量測**：

- MNT-002 的回歸設定集與 MNT-003 的 JSON 範例在第一版建立，作為之後版本比對的基準（§1.2、§9.6）。
- A8：在參考機器上量測 PERF-001；空間不足另以容量有限的檔案系統實測（§8.3）。

**實作時建立**：§11.3 的 clippy 設定與 `rosamta-core/tests/architecture.rs`。兩者都隨每個 commit 執行，不是 06 的測試案例，但 IF-013、USE-001 與 §3.2 的依賴方向以它們為檢查方式。
