# 代码评审报告（第二轮）— Rabbit Chat Studio

- 日期：2026-12-08（第二轮，接 `review001.md`）
- 关注点（本次要求）：**代码结构、抽象层、耦合度、逻辑健壮性**
- 方法：先复跑第一轮的度量脚本与校验，确认基线未变；再**只往第一轮明确说"没覆盖"的地方深挖**（`risk.rs`、`mcp.rs`、`plugins/bridge.rs`、`agents/*`、`db/logs.rs`、`serve.rs`、`SettingsPanel.tsx`、`App.tsx` 的状态布局），并用**可执行的复现**验证逻辑问题
- 与第一轮的关系：本报告**不重复** `review001.md` 的结论，只在 §5 给出「哪些仍成立 / 哪些降级 / 哪些已过时」

## 0. 本轮实际跑过的校验

| 检查 | 结果 |
|---|---|
| `cargo test -p rabbit-chat-studio --lib` | **835 passed, 0 failed, 2 ignored**（11.18s） |
| `npx tsc --noEmit` | **0 error**（27s） |
| 体量复核 | 169 `.rs` / 108,585 行；90 `.ts(x)` / 43,358 行 —— **与第一轮完全一致**，所以第一轮的行号结论仍然可用 |
| 关键计数复核 | 147 个 `#[tauri::command]`（33 个 `async`）、`AppState` 465 处、`.lock().unwrap()` 197 处、`Result<_, String>` 521 处、`use super::*` 23 个文件、`plugins → crate::ipc` 117 处 |
| 模块依赖图 | 仍是一个 25 节点强连通分量（`tools` 12 入 / 16 出，`events` 13 入，`workspace` 13 入） |
| **可执行复现** | 4 例（§2.1），全部当场跑出，不是静态推断 |

> 一句话：**工程纪律依旧高于同类项目，但"抽象存在却没人用"和"用字符串当状态"这两个模式，已经在四个不同的地方各自长出了第二份实现——其中两处已经从"代码不好看"变成了"用户能看见的错"。**

## 1. 结论摘要

> 编号用 **AB**（abstraction）/ **CP**（coupling）/ **RB**（robustness），与第一轮的 A/B/C 编号不冲突——§5 里的 `A1`、`C3` 等一律指**第一轮**的条目。

| # | 级别 | 一句话 | 主要证据 |
|---|---|---|---|
| AB1 | 🔴 P0 | **语法闸门用"子串计数"判 shell 语法**：普通命令被拒（含 `echo "… for …"`、`# don't`、甚至我用来搜代码的 grep 模式），而真正缺 `fi` 的脚本反而放行 | `risk.rs:283-395`，4 例实测（§2.1） |
| AB2 | 🔴 P0 | **工具调用的"成功/失败"被编码在返回文本里**，再由 5 处反向解析；`file_actions read` 返回原始文件内容 → 首行是 `Error` 的文件被当成失败 | `turn/guard.rs:248`、`outcome.rs:96/104/107`、`engine.rs:1836`、`helper.rs:1353`（§2.2） |
| CP3 | 🟡 P1 | **配置是"整文档覆盖 + 5 份手写合并"**，其中 1 份漏了 `selected_tools` → 改系统提示词会把工具开关写回去 | `SettingsPanel.tsx:455/501/537/571/735` vs `:448-454` 的注释（§3.3） |
| AB4 | 🟡 P1 | **MCP 没有 transport 抽象**：4 种传输 × 4 个操作手抄，尾部 4 行重复 5 次；重试/超时/取消只有 stdio 支路有 | `mcp.rs:1937/1958/1982/2004`、`:2461/2489/2513/2535`（§2.4） |
| AB5 | 🟡 P1 | **新增一个内置工具要改 8 个地方**；`trait Tool` 不存在，三份"工具清单"（16/24/7 条）无人校验 | `schema.rs`、`execute/mod.rs`、`risk.rs`、`outcome.rs`、`toolKinds.ts`、`ToolsPanel.tsx`、i18n×3、docs（§2.5） |
| AB3 | 🟡 P1 | **截断/裁剪 16 个实现、5 种语义**，同名不同约（`clip` 三个：一个"含省略号在预算内"，一个"省在预算外"）；`outcome.truncated` 靠 `contains("...[truncated ")` 识别 | §2.3 表 |
| AB6 | 🟡 P1 | `http.rs` 写明了"实例只在一处构建"，但 **7 处自行 `Client::builder()`**，其中 `agents/cloud.rs` 每次调用都新建连接池 | `http.rs:1-30` vs `cloud.rs:739/810`、`mcp.rs:1424/1713/1755`、`update.rs:80`（§3.6） |
| CP1 | 🟡 P1 | `tools`（26k 行/27 文件）**内部没有边界**：`pub(crate) use self::execute::*` + 各文件 `use super::*`（23 处） | `tools/mod.rs:38-41`（§3.1） |
| CP2 | 🟡 P1 | **前端没有数据层**：`getConfig` 6 文件 14 处、`saveConfig` 3 文件 9 处、56 处 effect 里直接取数、16 个组件各自 load/loading/error | §3.2 |
| CP4 | 🟡 P1 | **回合流水线有两套**：`App.tsx` 内联 ≈900 行 + `BackgroundTurnDriver` 1021 行；第一轮 A1 的 0.90 相似块仍在 | §3.4 |
| CP5 | 🟢 P2 | 6 个 `ref` 是 `state` 的影子（`sessionIdRef` 写 4 次 / `pendingInjectionsRef` 8 次），漏写即"静默读到旧会话" | §3.5 |
| RB1 | 🟡 P1 | MCP 取消是 100ms 轮询；超时不发 `notifications/cancelled`；**响应匹配只看 `id`，不看是不是 `result`**：stdio 支路把 server→client 请求静默丢掉，SSE 支路还会把 id 撞上的**请求**当成响应返回 | `mcp.rs:1288`、`:1661`、`:2395`（§4.1） |
| RB2 | 🟢 P2 | 521 处 `Result<_, String>`，无错误类型；`blocked_reason_code` 是"把 code 编进文案再解析回来" | `turn/guard.rs:297`（§4.2） |

## 2. 主题一：抽象层 —— "抽象存在，但没有被采纳"

本轮最有价值的观察不是"缺抽象"，而是**这四种能力仓库里都已经有正确答案，却又各自长出了野生副本**：

| 能力 | 已有的规范抽象 | 野生副本 |
|---|---|---|
| 工具环境参数 | `ToolContext`（`execute/mod.rs:12`） | `execute_tool` 仍 12 个位置参数；`agents/*` 从未采用（第一轮 A4） |
| 文本截断 | `util.rs::truncate_chars / truncate_with_ellipsis / truncate_with_trailing_ellipsis` | **13 个**其它实现（§2.3） |
| HTTP 客户端实例 | `http.rs::build_http_client / build_stream_client / build_agent_client`（且注释写明"不要在每个调用点新建"） | **7 处** `Client::builder()`（§3.6） |
| 工具结果的成败 | 应该是返回值的一部分 | 文本前缀 `"Error"` + 结尾 `"Exit code: N"`，再解析回来（§2.2） |

这个清单本身就是本轮的核心结论：**问题不在"没想到"，在"没有机制让新代码必须走那条路"。**

### 2.1 AB1 🔴 语法闸门：用 `str::matches` 当词法分析器（4 例实测）

`tools/risk.rs:268 syntax_gate_check`，被 `risk.rs:705 generate_risk_report` 调用，`tools/execute/run_shell.rs:143` 在**执行前**直接把它当硬拦截。判据只有三条：

```rust
// risk.rs:349-366
let if_count  = code.matches("if ").count();      // 子串计数
let fi_count  = code.matches("fi").count();       // "fix"、"config"、"profile" 里的 fi 也算
if if_count > fi_count { /* unclosed_if */ }

let for_count  = code.matches("for ").count();    // 英文散文、Python、注释里的 for 全算
let done_count = code.matches("done").count();    // "abandoned"、"done_" 里的 done 也算
if for_count > done_count { /* unclosed_for */ }
```
引号检查（`:283-340`）同样只看 `'` / `"` 的奇偶，不认注释、不认 heredoc、不认转义。

**本轮实测（全部当场跑出，输出为真实回显）：**

```text
1) $ echo "searching for the line"
   Error: Syntax gate blocked — Unclosed for loop: 1 'for' but only 0 'done'

2) $ echo "hello" # don't
   Error: Syntax gate blocked — Unclosed single quote (line 1 col 19)

3) $ if [ 1 = 1 ]; then
     echo inside
   # fix this later
   → 闸门放行；bash 自己在运行时失败：
   /bin/bash: -c: line 5: syntax error: unexpected end of file from `if' command on line 2
   Exit code: 2

4) $ grep -n 'matches("if ")…' src-tauri/src/tools/risk.rs
   Error: Syntax gate blocked — Unclosed if statement: 2 'if' but only 1 'fi'
```

第 4 例最能说明严重性：**我用 grep 搜这段代码，因为搜索模式里含有 `if ` 而被拦住**。写这份报告时被拦了 4 次，每次都要改写命令。

影响面：
- 任何含英文 `for ` 的字符串/注释/heredoc（Python、awk、日志文本、`--message "for the user"`）都被拒；
- 任何含一个撇号的注释（`# don't`, `# 用户's`）都被拒；
- 拒之前**不做风险评估**：报告里 `risk_level: "REJECTED", "Invalid syntax, refuse to rate"`，所以"被拦"和"高危"在审计日志里长得一样；
- 反向漏判：真正缺 `fi` 的脚本只要能凑出一个 `fi` 子串（`fix` / `config`）就放行。

修法（按成本从低到高，建议直接做 ①）：
1. **删掉 `if/fi`、`for/done`、`{}` 三段**。真正的 shell 语法错误本来就会以非零退出返回，而 `format_process_output` 已经把 `Exit code: N` 写进结果（`process.rs:209-214`），信息一点没丢；
2. 保留 NUL 与引号平衡，但引号要做状态机（跳过 `#` 之后、跳过 `\` 转义、识别 `<<'EOF'` 边界）；
3. 想真判语法：`bash -n` / `pwsh -NoProfile -Command { … }` 走子进程，别猜。

验收：上面 4 例必须 ①②④ 通过、③ 被拒；补 6 个 fixture（含 heredoc + 撇号 + `for` 散文）。

### 2.2 AB2 🔴 工具的成败是"文本协议"：一次读取被记成失败

现在的约定（`turn/guard.rs:248`，并且有测试）：

```rust
pub fn tool_output_is_error(output: &str) -> bool {
    let text = output.trim_start();
    text.starts_with("Error") || text.starts_with("MCP tool error")
}
```

有 **5 个消费者**把这段文本再读一遍：

| 消费者 | 用途 |
|---|---|
| `llm_complete/engine.rs:1836` | `settled_ok = !counts_as_failure(..)` → transcript 行是否显示为失败 |
| `agents/helper.rs:1353` | 子代理任务行的失败计数 |
| `tools/outcome.rs:107` | 行的 `error` 字段 / `outcome.error` |
| `tools/file_locks.rs:214` | 写成功后是否记录"已写" |
| `tools/execute/run_shell.rs:397` | 是否追加"把脚本存进脚本库"的提示 |

问题是：**并不是所有工具的输出都以 `Error` 开头表示失败**。

- `file_actions read`（`file_actions.rs:194-215`）返回**原始文件内容**，没有任何前缀。读取任何首行以 `Error` 开头的文件（`error.log`、issue 记录、抓下来的 stderr 存档、别人的 bug 报告 md）→ `tool_output_is_error` 为真 → 行被标红、`settled_ok=false`。
- `run_shell`（`process.rs:196-213`）把 stdout 原样放在最前。`grep -h Error app.log`、`cat error.log`、`python check.py`（脚本自己打印 `Error: …` 但退出码 0）——读者看到的是一条失败的 transcript 行。

反向也一样：非零退出没有被结构化记录，而是拼成文本 `"\nExit code: 5"`（`process.rs:209`），再由 `outcome.rs:104 exit_code_of(result)` **把这段文字解析回来**；`outcome.rs:96` 判断"是否被截断"也是 `result.contains("...[truncated ")`。

```mermaid
flowchart LR
  H["工具 handler"] -- "String" --> D[dispatcher]
  D -- "String" --> G["turn_guard::tool_output_is_error<br/>starts_with(&quot;Error&quot;)"]
  D -- "String" --> O["outcome::measure<br/>exit_code_of / contains(&quot;...[truncated &quot;)"]
  D -- "String" --> L["file_locks<br/>写成功?"]
  D -- "String" --> M["model context"]
  G --> UI["transcript 行的红/绿"]
  O --> UI
  H -. "本该是结构化字段" .-> X["ToolResult { text, is_error, exit_code, truncated }"]
```

- 修法：`pub struct ToolResult { pub text: String, pub is_error: bool, pub exit_code: Option<i32>, pub truncated: bool }`，由 dispatcher 填充，5 个消费者读字段；`run_shell` 用 `output.status.code()` 而不是重新解析自己的输出。
- 收益：一次把 A6（截断状态）、C3（错误分类）和"读文件被标红"一起解决；`execute_tool` 的 27 个 arm 是机械改造。
- 验收：新增测试"读取首行为 `Error: …` 的文件不算失败"、"退出码 5 的 run_shell 行是失败"；`grep -c 'starts_with("Error")'` → 0。

### 2.3 AB3 🟡 截断：16 个实现、5 种语义、同名不同约

好消息先说：**所有实现都按字符边界切**（`byte_index_for_chars` / `floor_boundary` / `ceil_boundary`），中文不会被切成乱码或 panic —— 这一点比多数项目做得好，第一轮没提，值得记下来。

问题在语义：

| 语义 | 实现 | 备注 |
|---|---|---|
| A. 省略号占预算（总长 ≤ max） | `util::truncate_with_ellipsis`、`evolution_maintenance::clip` | 注释写明"包括尾部的 `…` 一共不超过 max" |
| B. 省略号在预算外（总长 = max + 1…2） | `util::truncate_with_trailing_ellipsis`、`outcome::clip`、`mcp_self::clip`、`plugins::instance::truncate`、`plugins::tool::truncate_block` | 同一个名字 `clip`，两种约定 |
| C. 无标记直接切 | `util::truncate_chars`、`llm_client::truncate_text`、`agents::mission::truncate_for_summary` | |
| D. 头 + 标记 + 尾（按字节预算） | `db::logs::cap_payload` | 唯一实现"两端保留"的 |
| E. 业务性上限 | `cap_result_text`(`agents/cloud`)、`cap_tool_result`(`agents/mbus`)、`cap_transcript`(`llm_complete/context`)、`cap_result`(`plugins/mod`)、`truncate_tool_output`(`execute/mod`) | 各自定义"什么算太长" |

后果不止是重复：
- `outcome.truncated` 只认 `truncate_tool_output` 的标记文本（`"...[truncated "`），所以经过 `mcp_self::clip` / `plugins::cap_result` / `agents::cloud::cap_result_text` 截断的行**不会显示"已截断"**；
- 同一轮对话里，模型看到的截断提示词（"`…[N chars cut from the log]`" / `"…"` / 无）取决于哪个模块先碰到它。

修法：一个 `util::clip(text, ClipPolicy { budget, unit: Chars|Bytes, tail, marker })`；先机械替换掉 A/B/C 三类的 8 个副本（行为可逐一对齐原实现），D/E 类保留但内部调用它。

### 2.4 AB4 🟡 MCP：4 种传输 × 4 个操作，手抄矩阵

`mcp.rs` 支持 `Stdio / Sse / Http / StreamHttp`（`McpTransport`），但**没有 transport trait**，于是每个操作都写四遍：

| 操作 | stdio | sse | http | stream-http |
|---|---|---|---|---|
| `initialize` | `stdio_init:1306` | `SseSession::connect:1418` | （内联） | `StreamHttpSession::new:1753` |
| `tools/list` | `get_tools_stdio_in:1937` | `get_tools_sse:1958` | `get_tools_http:1982` | `get_tools_stream_http:2004` |
| `tools/call` | `invoke_tool_stdio_in:2461` | `invoke_tool_sse:2489` | `invoke_tool_http:2513` | `invoke_tool_stream_http:2535` |

`Ok(extract_tool_result(&resp["result"]))` 这 4 行在 5 处逐字重复；`invoke_mcp_tool:2248` 与 `invoke_mcp_tool_in:2404` 又是同一逻辑的两份（pool 版 / owner 版）。

代价是具体的：**只有 stdio 支路拿到了 `STDIO_REQUEST_TIMEOUT_SECS = 10`、`ensure_stdio_process_in` 的进程保活和 `wait_cancelled`；HTTP/SSE 支路没有等价物**。想加一条"每个 MCP 调用都记审计日志并支持取消"，要改 4 个地方（实际上 `log_mcp_call_result` 被放在外层，算一次成功；但超时/取消没有）。

修法：
```rust
trait McpTransport {
    async fn request(&mut self, method: &str, params: Value) -> Result<Value, String>;
    async fn shutdown(&mut self);
}
```
4 个 impl，`get_tools` / `invoke_tool` 各写一次，取消/超时/日志放外层一次。

### 2.5 AB5 🟡 新增一个内置工具的"注册清单"是 8 处

`grep 'trait Tool'` = 0，所以没有单一定义点。加一个工具（比如把 `knowledge_graph` 接回来）至少要动：

| # | 文件 | 内容 |
|---|---|---|
| 1 | `tools/schema.rs`（584 行的 `get_all_tools`） | JSON schema 字面量 |
| 2 | `tools/execute/mod.rs` | 分派 arm（27 个） |
| 3 | `tools/risk.rs` | 风险等级 / 白黑名单 |
| 4 | `tools/outcome.rs` | `measure` 的 per-tool arm |
| 5 | `src/toolKinds.ts` | `TOOL_KINDS` 的 kind + 图标（24 条） |
| 6 | `src/components/ToolsPanel.tsx` | `AVAILABLE_TOOLS` 开关 + i18n key（7 条） |
| 7 | `src/i18n/messages/{en,zh-CN,zh-TW}.ts` | 名称 + 描述 ×3 |
| 8 | `docs/agents/modules.md` | 工具族说明 |

三份"工具清单"条数不同且互不校验：schema **16** 条、`TOOL_KINDS` **24** 条、`AVAILABLE_TOOLS` **7** 条。它们各自合理（有 action 级、有历史别名），但**没有任何东西保证"新工具不会漏在某一份里"**——这和第一轮 B5（事件名手抄）是同一个病。

修法（先做便宜的）：
1. 一张 `tools/registry.rs: &[ToolSpec]`（`name / level / kind / i18n_key / schema / dispatch`），`get_all_tools` 与 `execute_tool` 都从它取；
2. 前端 `toolKinds.ts` 的默认值由 `scripts/gen-tool-kinds.py` 生成；
3. CI 加一条"schema 的 name 集合 ⊆ TOOL_KINDS keys"的校验（比生成整个文件容易落地）。

## 3. 主题二：模块边界与耦合

### 3.1 CP1 🟡 `tools` 拆了文件，没拆模块

`tools/mod.rs` 只有 264 行，但它做了两件事让 27 个文件重新变成一个命名空间：

```rust
// tools/mod.rs:38-41
pub(crate) use self::execute::*;      // 整个 execute 摊平进 tools::
pub(crate) use self::schema::*;
```
```rust
// 每个子文件的开头（全仓 23 处 `use super::*`）
use super::*;
```

于是 `tools::` 里任何一件东西对所有子文件都可见，**不需要 import**。这就是为什么 `tools` 有 12 个入边、16 个出边（第一轮的重力井），也是 `memory.rs` 能长到 6,939 行还不需要暴露 API 的原因：它没有"对外"和"对内"之分。

修法（低风险，编译器帮你找漏）：删掉两行 glob 再导出 → `cargo check` 会报出一串真实跨界调用 → 逐个改成显式 `use self::xxx::Yyy`。这一步不改任何行为，但会让"谁依赖谁"第一次出现在代码里。

### 3.2 CP2 🟡 前端没有数据层，配置因此有三份真相

```mermaid
flowchart TB
  subgraph 读者
    App["App.tsx（自身 3 处 getConfig）"]
    Set["SettingsPanel（5 处 getConfig + 5 处 saveConfig）"]
    Tools["ToolsPanel（1 + 3）"]
    Ag["AgentsPanel"]
    Notify["notify.tsx"]
    PM["plugin-manager.tsx"]
  end
  Disk[("config.json")]
  App -->|getConfig| Disk
  Set -->|getConfig / saveConfig 整文档| Disk
  Tools -->|saveConfig 整文档| Disk
  Ag -->|getConfig| Disk
  Notify -->|getConfig| Disk
  PM -->|getConfig| Disk
```

- `getConfig` 14 处（6 个文件）、`saveConfig` 9 处（3 个文件）；
- 56 处 `useEffect` 里直接调 `api.listXxx/getXxx`，16 个组件文件各自实现 load/loading/error/refresh；
- 唯一共享的失效通知是手工回调（`onConfigSaved`）。

这不是"要不要上 react-query"的品味问题，它直接产生了 3.3 的 bug。

### 3.3 CP3 🟡 配置：整文档覆盖 + 5 份手写合并，其中 1 份漏字段

`save_config` 的签名就是整份文档（`ipc/config.rs:19` → `lib.rs::apply_config`）：无 patch、无 revision、无 CAS、无字段归属。而 `SettingsPanel.tsx` 里有 **5 份**同样的"重读 + 保留别人字段 + 写回"：

| 行 | 场景 | 保留的"别人的字段" |
|---|---|---|
| 455 | Save Changes | `workspace_dir`、`chat_background`、`conversation_id_header`、`custom_headers`、`model_catalog`、**`selected_tools`** |
| 501 | 切换语言 | 同上（含 `selected_tools`） |
| 537 | 会话删除后 VACUUM | 同上（含 `selected_tools`） |
| 571 | 记录交互开关 | 同上（含 `selected_tools`） |
| **735** | **保存系统提示词** | `workspace_dir`、`chat_background`、`conversation_id_header`、`custom_headers`、`system_message`、`model_catalog` — **没有 `selected_tools`** |

而 455 上面的注释把规则写得很清楚：

> `selected_tools` is owned by the tools panel and `workspace_dir` by the titlebar switcher — neither belongs to this form. Re-read both before saving so that toggling a tool or switching workspace while this panel was open is never rolled back by "Save Changes".

**可复现的操作序列**：打开设置 → 到工具面板勾选一个工具（它会立刻 `saveConfig`）→ 回到设置改系统提示词 → 保存 → **工具开关被回滚**（735 用的是面板内存里的旧 `config.selected_tools`）。Rust 侧 `enforce_self_evolution_tools` 只能兜住自进化强制开的那两个工具。

另外 `getConfig` 在**读**的时候就会改文档（`lib.rs:413-423`：`strip_retired_tools` / `enforce_self_evolution_tools` / `normalize_removed_palette` / `voice.normalize`），所以 read-modify-write 不是幂等往返 —— 任何"读一份存一份"的路径都在悄悄改写用户配置。

修法：
1. Rust 增加 `set_config_patch(patch: serde_json::Value) -> AppConfig`（JSON Merge Patch）或按组的窄命令（`set_selected_tools`、`set_workspace_dir`、`set_prompt`），返回新配置；
2. 前端把 5 份合并收敛成一个 `saveOwned(mine, OWNED_KEYS)`；
3. 短期止血：给 735 补上 `selected_tools: persisted.selected_tools ?? []`，并加一条注释指向 455 的规则 —— 但这只是把 5 份里的一份补对，第 6 份仍会漏。

验收：上面那条操作序列做成一个手测项；Rust 侧加一条"两个 `save_config` 之间 workspace 变化不被回滚"的测试。

### 3.4 CP4 🟡 回合流水线两份实现（第一轮 A1 的放大版）

| | 前台 | 后台 |
|---|---|---|
| 位置 | `App.tsx:4703-4920`（首轮）、`:5422-5635`（续写） | `backgroundTurns.ts`（`BackgroundTurnDriver`，1021 行） |
| token 聚合 | `onToken` 内联 | `onToken` + `emit`/`emitSoon` 33ms 节流 |
| 工具行合并 | `onToolCall` 内联 | `onToolCall` + `setToolCalls` |
| 结算 | `settleInFlight` + 手写字段 | `settle(...)` + 手写字段 |

共享的只有 `settleInFlight`、`turnMarkers`。第一轮的重复块仍在：`4773-4920` vs `5492-5635`，**148 vs 144 行、132 行逐字相同（0.90）**。

`turnBookkeeping.ts`（本轮新增的模块）已经证明这条路能走：纯函数、无 Tauri 依赖、有"对象同一性避免每 10s 全窗口重渲"这种只有认真写才会有的细节。前台缺的就是同一个东西。

### 3.5 CP5 🟢 6 个 `ref` 是 `state` 的影子

| ref | 对应 state | 写入次数 |
|---|---|---|
| `pendingInjectionsRef` | `pendingInjections` | 8 |
| `sessionIdRef` | `sessionId` | 4 |
| `initiativeStateRef` | `initiativeState` | 3 |
| `workspaceFilesRef` | `workspaceFiles` | 2 |
| `slashSkillsRef` | `slashSkills` | 1 |
| `streamingRef` | `streaming` | 1 |

这是绕过 stale closure 的标准补丁，代价是"任何一次漏写就是静默读到旧值"。`sessionIdRef` 尤其危险：它决定"这条消息追加到哪个会话"。修法不必大动：把"当前会话/当前回合"收进一个 `useSyncExternalStore` 的 store，其余靠 effect 里的最新闭包。

### 3.6 AB6 🟡 `http.rs` 的规则在 7 处被绕过

`http.rs` 的模块注释写得非常好（"policy 是用途的属性，不是调用者的属性；不要在调用点新建变体"），并且解释了为什么流式客户端没有 total timeout。但：

| 位置 | 情况 |
|---|---|
| `agents/cloud.rs:739` | 每次 probe 新建 client（新连接池） |
| `agents/cloud.rs:810` | 每次请求新建 client（新连接池） |
| `mcp.rs:1424/1713/1755` | SSE / HTTP / StreamHTTP 各自新建 |
| `update.rs:80` | 与 `build_http_client` 几乎一致的第四份 |
| `agents/planning.rs:659` | 自带 timeout 的变体 |

`http.rs` 自己记录过这个 bug 的代价（"a conversation that starts a new turn every few seconds re-handshook against the gateway each time"）——同样的代价现在还在 cloud agent 和 MCP HTTP 上付着。修法：`http.rs` 加第三个 policy（`build_oneshot_client(timeout)`，按 timeout 缓存），7 处换成它。

## 4. 主题三：逻辑健壮性（其余新发现）

### 4.1 RB1 🟡 MCP 的取消、超时与协议完整性

- **取消是轮询**：`wait_cancelled`（`mcp.rs:2395`）每 100ms 轮询一次 `AtomicBool`；`llm_client` 里同类逻辑用 `tokio::time::timeout(CANCEL_POLL_INTERVAL, …)` 也是轮询——可以接受，但与 `turn/` 里 `Drop` 守卫那种"事件驱动"的写法不是一个质量档。
- **超时不发 `notifications/cancelled`**：`stdio_read_response:1265` 超时后直接返回 `"MCP stdio timeout"`，服务器端仍在算；下一次请求读 stdout 时会靠 id 匹配跳过旧响应（能自愈），但服务器的 CPU 白烧。
- **响应匹配只看 `id`，不看帧类型**：MCP 允许服务器发起 `sampling/createMessage`、`roots/list`、`elicitation/create`（这些帧也带 `method`，而且**带自己的 `id`**）。
  - stdio 支路（`mcp.rs:1288`）对"任何带 `method` 的帧"直接 `continue` → server→client 请求被静默丢弃，服务器一直等一个永不到来的回包，客户端这边只看到超时；
  - SSE / stream-HTTP 支路（`mcp.rs:1661`）只跳过"有 `method` 且**没有** `id`"的通知 → 服务器**请求**会继续走到 `parsed["id"] == Some(expected_id)`。两边的 id 都从 1 开始数，撞上的概率不低：**那一刻客户端会把服务器的一个请求当成自己的响应返回**。
  - 一行修法：匹配前加 `if parsed.get("result").is_none() && parsed.get("error").is_none() { continue; }`，即只接受响应帧；server→client 请求至少记一条 `append_mcp_log`，让挂起可诊断。
- **固定 10s**：`STDIO_REQUEST_TIMEOUT_SECS = 10` 对"浏览器自动化/长任务"类 MCP 服务器明显偏短，且只有 stdio 支路有；`tools/call` 的隔离路径能传 `timeout`，共享池路径不能。

### 4.2 RB2 🟢 `Result<T, String>` 与"把 code 编进文案"

521 处 `Result<_, String>`，全仓只有 `utils/pdf2md-rs` 有一个真正的 `enum Error`。所以跨 IPC 边界没有任何机器可读的错误分类，前端只能看文案。仓里已经有一个"绕过去"的例子：

```rust
// turn/guard.rs:297 —— 为了给 UI 一个可翻译的短原因，
// 把 code 编进给模型看的中文/英文文案，再从文案前缀解析回来
pub fn blocked_reason_code(notice: &str) -> &'static str {
    if notice.starts_with("Error: TOOL DISABLED") { "disabled" } else { "budget" }
}
```

这段代码本身写得克制（注释解释了为什么放在一起），但它是症状：**没有一个地方能让"给模型的文案"和"给 UI 的 code"并存**。最小改法：IPC 错误改成 `{ code: &'static str, message: String }`（或 `Err(ToolError)`），前端按 `code` 分支、按 `message` 显示。

## 5. 第一轮结论的状态更新

| 第一轮 | 状态 | 说明 |
|---|---|---|
| A1 `App.tsx` 两份 settle | **仍成立** | 复跑 0.90 / 132 行；行号未变（4773-4920 vs 5492-5635）。新增 `turnBookkeeping.ts` 说明方向对，但前台还没收敛 |
| A2 25 节点大环 | **仍成立** | 本轮补了机制解释：`tools/mod.rs` 的 glob 再导出（§3.1）是环得以维持的"合法化"手段 |
| A3 `plugins → ipc` 110 处 | **降级 P0 → P1** | 关键新信息：`plugins/bridge/catalog.rs` 是**生成文件**（`scripts/gen-plugin-catalog.py`），且 `every_command_has_a_level` 测试兜底 —— 第一轮担心的"手抄漂移"不成立。剩下的真实风险只有"插件 ABI = webview 命令签名"的语义耦合（`save_history` 的可选字段全开、`Result<i64, String>`）。这从 P0 变成"结构债"，不必抢在 A1/A2 前面做 |
| A4 参数膨胀 | 仍成立 | 31 个 `too_many_arguments` 未变 |
| A5 上帝函数 | 仍成立 | `run_chat_turn` 1123 行未变 |
| A6 `AppState` 服务定位器 | 仍成立 | 465 处引用未变 |
| B1 前端零测试 + CI 无门禁 | 仍成立 | `package.json` 仍无 test 脚本 |
| C1 Stop 只在段边界生效 | **仍成立** | `engine.rs:1724-1727` 的顺序分支内仍无 `turn_cancelled` 检查 |
| C2 非法 JSON 降级为空对象 | **仍成立** | `tools/execute/mod.rs:297` 未改 |
| C3 197 处 `.lock().unwrap()` | 仍成立 | 计数一致 |
| C4 115/147 同步命令 | 略好转 | 现 147 命令 / 33 async（第一轮 115 同步） |
| C7 6 个事件无监听 | 未复核 | 本轮未重跑 `event_drift.py`，报告不据此为据 |

## 6. 本轮确认"不是问题"的（写下来，免得下一轮重查）

- **`turn/` 是全仓最好的抽象**：`TurnRegistry` 有 `admission()` / `Refusal` / `StartRefused` / `TakeoverEffect` 枚举、`TurnEndGuard: Drop`、`Liveness` 判定 abandoned + `reclaim`。参数化边界清晰，测试覆盖失败路径。**这也是回答"该怎么拆 App.tsx"的模板**：把规则抽成枚举返回值，而不是散在 `if` 里。
- **`http.rs`** 的 policy 分层与 `OnceLock` 缓存，加上"为什么不给 total timeout"的注释，是标准答案（问题是采纳率，见 §3.6）。
- **`db/logs.rs`**：retention / payload prune / orphan prune 都在（`prune_orphan_session_rows`、`cap_payload` 按字符边界切、`MARKER_RESERVE` 防二次截断）。没有无界增长问题。
- **`tools/serve.rs`**：turn 结束时 `shutdown_session` 按 session 杀掉本回合的 serve 进程 + `verify_trees_exited` 复核 pid + 一次升级重杀 + `exit NOT confirmed` 记日志。这是我原本准备怀疑"后台进程泄漏"的地方，结果比预期严谨。
- **`tools/paths.rs` / `file_locks.rs`**：第一轮已核，本轮又看了 `record_read`/`note_write`/`forget` 的语义，无新问题（C6 的 LRU 建议仍有效）。
- **TS 侧**：`any` 用量 **0**；i18n 有 `MessageKey` 编译期校验；`toolKinds.ts` 无 React 依赖（可测）；`turnBookkeeping.mergeRunningSessions` 用对象同一性避免每 10s 全窗口重渲。
- **事件订阅集中在 `api.ts`**（只有 `AgentMissionPanel` 7 处、`PluginManagerPanel` 2 处裸 `listen`），比第一轮描述的更整齐。

## 7. 建议路线（按"投入/收益"排序）

| 顺序 | 动作 | 投入 | 收益 | 验收 |
|---|---|---|---|---|
| 1 | 删掉语法闸门的 `if/fi`、`for/done`、`{}` 计数；引号检查改成状态机 | 0.5 天 | **立刻**消除一类阻断（§2.1 的 4 例） | 4 个 fixture + 6 个新增用例 |
| 2 | `ToolResult { text, is_error, exit_code, truncated }`，5 个消费者改读字段 | 1-2 天 | 消灭"文本即状态"；顺带修掉"读文件被标红"和 `truncated` 漏标 | §2.2 的两个测试 |
| 3 | `set_config_patch` + 5 份合并收敛成 1 份 | 1 天 | 止住设置回滚 | §3.3 的操作序列 |
| 4 | `McpTransport` trait（4 个 impl） | 2-3 天 | 超时/取消/审计一次性到位 | HTTP/SSE 支路有与 stdio 等价的超时测试 |
| 5 | 前台 `ForegroundTurnDriver`（把 `BackgroundTurnDriver` 提到前台） | 3-5 天 | 第一轮 A1 的根治；`App.tsx` ≤3,000 行 | `git grep -c notifyTurnSettled` = 1 |
| 6 | 去 `tools/mod.rs` 的 glob 再导出 | 0.5 天 | `tools` 第一次出现内部边界 | `cargo check` 通过且无新增 `use super::*` |
| 7 | 工具注册表 `ToolSpec` + "三份清单一致"的 CI 校验 | 2-3 天 | 新工具不再漏注册 | CI 在故意删一条时失败 |

第 1、2 项加起来不到三天，且都不改架构 —— 建议先把这两项当一次独立提交，因为它们修的是**现在就在发生的错**（阻断执行 / 虚假失败），而不是未来的可维护性。

## 8. 本轮没有覆盖的（诚实边界）

- 没有跑 UI（Webview），前端结论来自静态阅读 + 度量脚本；A3 的操作序列是**推演**，未在真机点过（代码路径是确定的，但建议手测确认）。
- 没有逐行读 `agents/mbus.rs`（2320 行）与 `agents/planning.rs`（1759 行）的全部逻辑；只看了抽象面（`MissionBus` 的 impl 块 900 行、`handle_tool` 200 行）与它的持久化耦合（`record_message` 直接拿 `AppHandle` 写库）。
- 没有评估 `src-tauri/src/utils/` 下三个独立 crate 的内部质量。
- 没有做性能测量；§3.6 的"新连接池"是静态结论（代码每次调用都 `Client::builder()`），未计时。
- `event_drift` / `ipc_check` 本轮未重跑（第一轮结论未受影响）。

## 附：本轮新增的度量脚本

| 脚本 | 作用 |
|---|---|
| `.data/tmp/r2/ts_struct.py` | 每个 TS 文件的 hook 密度（useState/useEffect/useRef）、Props 字段数、effect 内取数次数、裸 `listen` 数 |
| `.data/tmp/r2/refs.py` | 找出"ref 是 state 影子"的配对及写入次数 |
| `.data/tmp/dup_check.py`（复用） | 两段代码的逐行相似度 |
| `.data/tmp/depgraph.py`（复用） | 模块扇入/扇出、强连通分量、TS 循环依赖 |

建议把 `ts_struct.py` / `refs.py` 固化进 `scripts/`，作为"前端结构不退化"的基线（就像第一轮建议把 `depgraph.py` 挂 CI 那样）。
