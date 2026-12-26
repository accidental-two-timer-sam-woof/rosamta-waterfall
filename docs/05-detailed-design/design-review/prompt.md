# AI 設計審查的 prompt

HW5 Part B 的設計審查。AI 只當審查者，每一項建議由團隊決定接受或拒絕，結果記在 [review-log.md](review-log.md)，完整輸出在 [transcript.md](transcript.md)。

## 執行設定

同一份 prompt 分別交給兩個模型，各自獨立審查，彼此看不到對方的結果。兩者都在全新的 session 中執行，不載入使用者層級的指示檔、hooks、plugins 與 MCP server，只看得到這個 repo。

| 項目 | 審查者 A | 審查者 B |
| --- | --- | --- |
| 審查基準 | `main` 的 commit `6972bed` | 同左 |
| 工具 | Claude Code 2.1.332，headless 模式（`claude -p`） | Codex CLI 0.167.0，`codex exec` |
| 模型 | `claude-opus-5-5`，effort `high` | `gpt-6.2-sol`，reasoning effort `medium` |
| 權限 | 只有 `Read`、`Grep`、`Glob` | sandbox `read-only`：可執行讀取用的指令，不能寫入 |
| 隔離 | `CLAUDE_CODE_DISABLE_CLAUDE_MDS=1`、`--setting-sources project`、`--strict-mcp-config` | `CODEX_HOME` 指向只含登入資訊的空目錄、`--ignore-rules` |

```sh
# 審查者 A
CLAUDE_CODE_DISABLE_CLAUDE_MDS=1 claude -p "$(cat prompt.txt)" \
  --setting-sources project --strict-mcp-config \
  --tools "Read,Grep,Glob" --model opus --effort high \
  --no-session-persistence --output-format stream-json --verbose

# 審查者 B
CODEX_HOME=<只含 auth.json 的目錄> codex exec "$(cat prompt.txt)" \
  --ignore-rules --ephemeral --sandbox read-only \
  -m gpt-6.2-sol -c model_reasoning_effort=medium --json
```

兩份輸出的編號都是 B-01 起。紀錄中以 A-01、B-01 區分審查者 A 與 B。

隔離的限制：審查者 B 仍自行讀取了使用者層級的寫作風格 skill（`~/.agents/skills/technical-writing/SKILL.md`，不在 `CODEX_HOME` 內），見 transcript 的第一個指令。它只規範行文，不含設計或審查的指示。

## Prompt

下方是送出的完整 prompt，一字未改：

```text
You are reviewing the design of rosamta, a cross-platform dotfile manager written in Rust.
You are a reviewer, not the author: do not modify any file. You only have read access.

Scope (commit 6972bed):
- Modules, layers and allowed dependencies: docs/05-detailed-design/detailed-design.md §3.2
- Class diagram (Mermaid): docs/05-detailed-design/sds/02-component-overview.mmd and 01-architecture.mmd
- Recorded design decisions: detailed-design.md §10 (patterns) and §11 (principle check,
  including the issues already fixed in §11.4)
- Code: crates/core/src and crates/platform/src. Many function bodies are todo!();
  review interfaces and dependency directions, not missing logic.

Review the design for coupling, cohesion, information hiding and each of the five SOLID
principles. Give DIP and LSP as much attention as SRP. If a recorded decision already
covers an issue, report it only if you think the decision is wrong, and say why.

For each issue, output one numbered entry (B-01, B-02, ...):
1. Element: module / type / trait / function, with file path
2. Principle: coupling | cohesion | information hiding | SRP | OCP | LSP | ISP | DIP
3. Why it matters: the concrete consequence for this project
4. Concrete change: new signature, type, or dependency direction
5. Regression test: one Rust unit test (name + what it asserts) that fails if the problem returns
6. Confidence: high | medium | low

List every issue you find, up to 15, most important first. Do not pad the list;
if you find fewer, say so. Answer in Traditional Chinese; keep identifiers in English.
```
