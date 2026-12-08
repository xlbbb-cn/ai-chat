# 优化路线图 —— 合并 review001 / 002 / 003

- 输入：`review001.md`（结构+耦合+逻辑，18 条）、`review002.md`（抽象层第二轮，13 条）、`review003-message-bus.md`（消息层专项，6 条）
- 去重后 **35 条发现**，归并成 **32 个可独立合并的动作**，分 7 阶段（P0–P6）
- 同时对齐既有 `.data/plans/turn-lifecycle-stability.md`：那份计划**已落地**的部分本轮不再重复做（见 §6）

## 进度

**P0 安全带 —— 已完成**（提交 `eee3bf4` + `5214910`）

| 项 | 产物 | 验证 |
|---|---|---|
| PR 门禁 | `.github/workflows/ci.yml` — `frontend`（tsc + vitest）、`rust`（test + clippy correctness）、`contracts`（三张契约表） | 三个 job 的命令在本地全绿；`cargo test` 835 passed / 2 ignored（7.6s），clippy `--lib -D clippy::correctness` exit 0，`tsc` 0 error，`npm test` 57 断言（3s）。样式 warning 的条数随缓存命中在 300–308 之间浮动（被缓存的 path 依赖不重放 warning），所以**没有**把它做成硬门禁 |
| 契约表棘轮 | `scripts/ipc-check.py`、`scripts/event-drift.py`、`scripts/module-graph.py` + `scripts/baselines/{plugin-only-events,module-edges}.txt` | 147 注册 / 142 调用 / **0 漂移**；60 事件 / 6 声明 / **0 未声明**；150 条模块边 / **0 新增**（25 模块强连通已入基线）；三个 gate 都用故意破坏的输入验证过会 `exit 1`，恢复后回到 OK |
| 前端回归网 | `vitest.config.ts` + `src/{turnMarkers,pacing,toolKinds,historyRows,fileMention}.test.ts` | 57 断言全绿，`tsc --noEmit` 仍 0 error；测试覆盖的是 P4 拆 `App.tsx` 时要复用的那 5 个纯函数 |

这条棘轮的用法要记住：删边永远允许，**新增**模块边会让 CI 变红，直到有人跑 `--update-baseline` 并在提交信息里说明为什么 —— 那正是该问"这条依赖是不是有意的"的时刻。

**P1 止血 —— 第 1 项完成（AB1 语法闸门）**

`tools/risk.rs::syntax_gate_check` 现在只拒绝两件事：NUL 字节，和真正没有闭合的引号。`if`/`fi`、`for`/`done`、`{`/`}` 的子串计数删掉了 —— 计数不是解析。

| 变化 | 内容 |
|---|---|
| 保留 | NUL（载荷损坏）；未闭合引号（bash/pwsh 不会报错，而是停在续行提示上等输入，调用一直挂到超时 —— 这是唯一"会挂住"的形态） |
| 删除 | `matches("if ")`/`matches("fi")`、`matches("for ")`/`matches("done")`、`{`/`}` 计数。前者假阳性到 `echo "searching for the line"`，后者假阴性到"脚本里出现 fix，其 `fi` 就算配平" |
| 新增 | 引号扫描认识三件事：`#` 注释（按 bash 的"词首才算"规则，`a#b`、`$#`、`${#arr}` 都不算）、here-doc 正文（到终止行为止都是字面量）、转义（bash `\`、pwsh `` ` ``、`$'…'`） |
| 测试 | 5 个，其中 3 个新增：10 个"普通文本必须通过"、4 个"必须拒绝的会挂住形态"、4 个"控制流交给 shell" |

行为对比（同一批输入）：

| 输入 | 改前 | 改后 | 真实 shell |
|---|---|---|---|
| `echo "searching for the line"` | 拒绝 | 通过 | 正常 |
| `echo "hello" # don't` | 拒绝 | 通过 | 正常 |
| `python3 -c "... if x ..."` | 拒绝 | 通过 | 正常 |
| `if …; then …`（缺 `fi`） | 通过（`fix` 提供了 `fi`） | 通过 | 报错 + 非零退出 |
| `echo 'hello` | 拒绝 | 拒绝 | 挂起 |

验证：`cargo test` **838 passed**（835 + 3 新增）/ 2 ignored，clippy `--lib` exit 0，`risk.rs` 自身 warning 归零。

**注意**：改的是库代码，正在运行的 app 仍是旧二进制 —— 重启应用才生效。

**P1 止血 —— 第 2 项完成（CP3 配置回滚）**

配置的每次保存都是"读整份 → 改 → 写整份"，而三个界面各自持有一份不同时刻读到的副本。原先只有 Settings 在写之前重读，而且五处各写一遍"保留别人的字段"，其中 `applyPromptEditor` 漏了 `selected_tools`；工具面板则根本不重读。

- 新增 `src/configSave.ts`：`CONFIG_FIELDS_OWNED_ELSEWHERE`（`workspace_dir` / `chat_background` / `selected_tools`）把"谁拥有什么"收成一处。`mergeConfigSave(mine, persisted, overrides)` 给拥有**多数**字段的表单用，`patchConfigSave(owned, persisted)` 给只拥有**一两个**字段的面板用 —— 共同点是都不写"早先读到的副本"
- SettingsPanel 的 5 处合并收敛成 `mergeConfigSave`，`applyPromptEditor` 因此自动补回 `selected_tools`
- ToolsPanel 的 3 处（勾选工具 / 自动接受 / 并行设置）改成先 `getConfig()` 再 `patchConfigSave`，并把结果写回本地状态，后续操作都基于最新文档
- 新增 7 条断言，其中一条由导出的列表驱动：**给列表加一个字段而忘了在合并函数里处理，测试直接红**，不必等用户丢设置才发现

范围内的发现（比报告里写的大）：CP3 原记作"Settings 里 5 份合并、1 份漏字段"，实际是**两个写者都不安全** —— ToolsPanel 拿着挂载时读到的副本整份写回，等于把"在 Settings 改过系统提示词、再回去勾一个工具"这条路径上的提示词回滚掉。

验证：`npm test` **64 passed**（57 + 7 新增），`npx tsc --noEmit` 0 error；全仓只剩 `App.tsx:5830` 一处整份写入，它在同一函数里先 `getConfig()` 再写，符合规则。

**P1 止血 —— 第 3 项完成（C1 Stop 段内不生效）**

取消标志原本只在**段之间**轮询。而 `parallel_tools = false`（或并发设成 1）时整轮就是**一个段**：模型发 10 个 `run_shell`，用户点 Stop 之后剩下的照跑，`run_shell` 又没有总超时 —— "Stop 之后还跑了三分钟"是可达的。

- `engine.rs` 顺序分支：每个调用前查 `turn_cancelled`，命中即 `break`
- 并发分支：每个 chunk 前查一次（已经在飞的几个跑完，后面的不再启动）
- 没启动的调用在 `results` 里保持 `None`，settle 循环读到就 `break`，不发伪造的 `tool` 消息。这条是安全的：取消后主循环在下一个请求边界 `break`，这一轮不会再发请求，所以不存在"半答的 tool_call 对"
- 前端不用改：`stopStreaming()` 已经用 `settleInFlight(e, "cancelled")` 把在飞的行收成 `cancelled`、`queued` 收成 `skipped`，并把 `status: "stopped"` 写进持久化的 assistant 行

验证：`cargo test --lib` **838 passed** / 2 ignored，clippy `-D clippy::correctness` exit 0。

**这条路径没有自动化测试**，写在这里免得下轮误以为漏了：`run_tool_round` 需要真实的 `AppHandle` + `AppState`，而 crate 既没启用 `tauri/test` 也没有 mock harness。要测"取消发生在两个调用之间"，得先把调用执行抽成可注入的 runner，或者搭 mock app 的集成测试（与 P5 的 `run_chat_turn` 集成测试同批）。现在的证据是编译、838 条既有测试、以及代码路径推演。

**P1 止血 —— 第 4 项完成（C2 非法 JSON 参数）**

`execute_tool` 原来是 `serde_json::from_str(args).unwrap_or_default()`：非法 JSON 变成 `Value::Null`，之后每个 handler 用 `args["path"].as_str().unwrap_or("")` 判空，于是模型收到 `Error: 'path' is required` —— 它明明写过 path，被告知缺参数，就去补一个不缺的东西。

- 抽成纯函数 `parse_tool_arguments`，三种输入分开说：空串（provider 对无参调用发 `""`）→ `{}`；解析失败 → 解析器原话 + 收到的原文（截 300 字符）；解析成功但不是对象 → `must be a JSON object, got an array`
- `tool_call.rs` 的交互日志不再把非法参数记成 `null`，改为保留原文 —— `null` 恰好藏掉了唯一值得回看的情况

验证：`cargo test --lib` **839 passed**（838 + 1 新增），clippy exit 0；新测试覆盖空串、纯空白、合法对象、缺右括号、数组。

**P1 止血 —— 第 5 项完成（MB2 消息落库静默）**

Mission 面板的读路径**只有** sqlite：7 个事件全部只触发重查 `list_mission_bus_messages`，不追加 payload。所以 `record_message` 里 `let _ = save_bus_message_row(...)` 一旦失败，就是"子代理收到了、面板里没有、日志里也没有"。

- 三条静默路径都改成往 agent 日志写一条 `WARN`：取不到 app state、锁毒化、insert 失败，带 session_id / bus_id / message_id 和真实错误
- **没有加计数器**：现在没有任何界面消费它，加了只是再挖一个看不见的坑；WARN 落在 Mission 面板本来就会显示的 agent 日志里，这是唯一有人会看的地方

验证：`cargo test --lib` 839 passed，clippy exit 0。同样没有单元测试（`record_message` 需要 AppHandle）。

**P1 全部完成 —— 5 项 / 5 个提交。** `cargo test` 835 → 839，`npm test` 0 → 64，`tsc` 保持 0 error。

**P2 —— 已完成（`ToolResult`，一处抽象打通四处）**

工具的成功/失败原先由**结果文本的第一个词**决定（`starts_with("Error")`），而有两个工具返回的**就是载荷本身**：`file_actions read` 返回文件内容，`run_shell` 返回 stdout。读一个首行是 `Error: connection refused` 的日志会被记成一次**失败**调用 —— transcript 里一行红的，子代理那边还扣一次失败预算。

- 新增 `tools/result.rs`：`ToolResult { text, is_error, exit_code, truncated }`，四个构造器把话说清楚 —— `output`（成功）、`error`（失败）、`process`（退出码即判决）、`report`（尚未改造的报告式工具，沿用 `Error:` 约定，且只在这一处判断）
- `file_actions` 按"内容动作 / 报告动作"拆开：`read` 走 `read_action -> ToolResult`，其余保持报告式。在此之前，读到一个以 `Error` 开头的文件与真失败共用同一条通道，无法区分
- `format_process_output` / `run_command*` / `run_shell::handle` 全程携带真实退出码；`maybe_save_script_hint` 改用 `failed()` —— 非零退出的脚本不再被建议"保存到脚本库"
- `outcome::measure` 读字段而不是读文本：`exit_code` 不再从 `Exit code: N` 尾巴解析；`truncated` 不再靠 `contains("...[truncated ")`（那条标记只有 `truncate_tool_output` 会写，另外几个截断实现写的标记它认不出）
- `counts_as_failure` 从 `turn_guard` 移到 `ToolResult` 上 —— 规则跟着类型走；`turn_guard::counts_as_failure(&str, bool)` 和 `outcome::exit_code_of` 删除
- 8 个调用点（engine / helper / tool_call / background / evolution_maintenance / memory）携带 `ToolResult`，需要文本的地方读 `.text`

验证：`cargo test --lib` **839 passed** / 2 ignored；`cargo clippy --lib` 0 correctness；三张契约表全绿（模块边 **0 新增**）；`npm test` 64 passed、`tsc` 0 error。新增 `test_tool_result_verdict_is_not_read_from_the_text`：以 `Error` 开头的**成功**内容不产生 error 行、同样文本的真失败会产生、非零退出即失败、取消的回合不扣预算、截断标记来自预算而不是文本搜索。

代价：clippy warning 307 → **308** —— 函数拆成两个多参数函数，多一条 `too_many_arguments`；正解是 P5 的 `ToolEnv`（A4）。

**没有一起改的**：`file_locks.rs:214` 仍用 `Error:` 前缀判断"写入是否成功"，但它只跑在 `write` / `patch` 的报告式返回上，前缀在那里是准确的；`agents/cli.rs` 的 `output:` 字段属于另一条（CLI 子代理）通路。两者都记在 P6 的打磨批里。

## 0. 排序原则（为什么不是"按严重度排"）

按 P0/P1/P2 严重度排会得到一份错误的顺序，因为：

1. **先装安全带，再动手术。** 后面 30 多天全是重构，而仓库今天**没有任何 PR 门禁**（`release.yml` 只在打 tag 时跑 `tauri build`，`cargo test` 从未在任何 workflow 里出现过；`tsc` 靠 `beforeBuildCommand: npm run build` 顺带跑，出错是"发布失败"而不是"PR 红"）。
2. **先修"今天就在错"的，再修"结构不好看"的。** AB1 语法闸门、CP3 配置回滚、C1 Stop 失效、MB2 消息静默丢失 —— 这五条都是用户在正常操作里撞得到的，加起来不到 4 天。
3. **一处抽象打通五处 → 优先。** `ToolResult` 一个结构体能同时消掉 AB2、C2、AB3 的截断检测、`outcome` 的文本反解、`file_locks` 的写入判定。杠杆比最高的单点。
4. **大文件拆分必须排在抽象之后**，否则同样的地方要拆两遍（App.tsx 拆完又因为 settle 统一再改一次）。
5. **高扇出重构最后做**（`AppState` 465 处、`plugins→ipc` 117 处），且必须有棘轮（新越界边直接失败）兜着。

## 1. 阶段总览

```mermaid
graph LR
  P0["P0 安全带<br/>1.5 人日"] --> P1["P1 止血<br/>4 人日"]
  P0 --> P3["P3 机械收敛<br/>4 人日"]
  P1 --> P2["P2 ToolResult<br/>3 人日"]
  P2 --> P4["P4 回合驱动<br/>6 人日"]
  P2 --> P5["P5 分层拆解<br/>12 人日"]
  P3 --> P5
  P4 --> P6["P6 棘轮收紧<br/>持续"]
  P5 --> P6
```

| 阶段 | 主题 | 动作数 | 估时 | 风险 | 一句话收益 |
|---|---|---|---|---|---|
| P0 | 安全带 | 3 | 1.5d | 极低 | 之后每一步都有回归网 |
| P1 | 止血 | 5 | 4d | 低 | 用户/模型今天就撞得到的错消失 |
| P2 | `ToolResult` | 4 | 3d | 中低 | 消灭"文本即状态"，一次修 4 处 |
| P3 | 机械收敛 | 6 | 4d | 低 | 重复实现清空，纯函数化 |
| P4 | 回合驱动收口 | 3 | 6d | 中 | `App.tsx` 去掉两套流水线 |
| P5 | 分层拆解 | 5 | 12d | 中高 | 三个最大文件有结构，MCP 有 trait |
| P6 | 棘轮与打磨 | 6 | 持续 | 低 | 不再退化 |

**32 个动作合计约 25–40 人日**（一个人全职 5–8 周）。

## 2. P0 安全带（1.5 人日，先做）

| # | 动作 | 细节 | 验收 |
|---|---|---|---|
| 1 | **CI 门禁** | 新增 `.github/workflows/check.yml`，触发 `pull_request` + `push`(main)：`cargo test -p rabbit-chat-studio`、`npx tsc --noEmit`、`cargo clippy --lib -- -D clippy::correctness` | 故意写坏一个断言 → PR 红 |
| 2 | **度量脚本固化** | 把 `.data/tmp/` 里的 `depgraph.py` / `rs_longfns.py` / `ipc_check.py` / `event_drift.py` / `ts_struct.py` / `refs.py` / `topic_divergence.rs` 迁进 `scripts/`，各带 `@description/@usage` 头 | `python3 scripts/depgraph.py` 三条命令可跑 |
| 3 | **前端测试网** | `vitest` + 5 个纯函数测试：`turnMarkers` / `toolKinds` / `pacing` / `historyRows` / `fileMention`（都不依赖 DOM） | `npm test` 通过；P4 拆 App.tsx 前必须有 |

> 只用半天也有价值：没有第 1 项，P1–P5 全是"改完不知道坏没坏"。

## 3. P1 止血 —— 今天就在错的（4 人日）

| # | 编号 | 问题 | 今天怎么撞到 | 量级 |
|---|---|---|---|---|
| 4 | **AB1** | 语法闸门用 `matches("for ")`/`matches("fi")` 判 shell 语法 | 含英文 ` for ` 的命令、含撇号的注释、含 `if ` 的 grep 模式全被拒（5 次实测） | 0.5d |
| 5 | **CP3** | 配置整文档覆盖，5 份手写合并其中 1 份漏 `selected_tools` | 改系统提示词 → 工具开关被回滚 | 1d |
| 6 | **C1** | Stop 只在 segment 边界生效 | 点 Stop 后一段 10 个 `run_shell` 照跑完 | 0.5d |
| 7 | **C2** | 非法 JSON 参数静默降级成 `{}` | 模型收到"缺 path"而不是"JSON 非法"，越补越偏 | 0.2d（止血版） |
| 8 | **MB2** | `let _ =` + 三处静默 → 消息落库失败无人知 | Mission 面板少一条，日志里没有 | 0.2d |

**AB1 的具体删法**（只删不猜）：去掉 `risk.rs:349-395` 的 if/fi、for/done、`{}` 三段计数；引号检查改成状态机（跳 `#` 注释、`\` 转义、`<<'EOF'`）；真语法错误交给 shell 自己的非零退出 + 既有 `Exit code: N`。验收：4 个已有的复现输入 + 2 个真错误，共 6 个 fixture。

**CP3 的两条路**：① 短期 —— 5 份合并收敛成 `saveOwned(mine, OWNED_KEYS)`，补 735 的漏字段；② 正解 —— Rust 加 `set_config_patch`（JSON Merge Patch）并返回新配置，前端不再提交整文档。建议先 ① 止血，② 进 P6。

## 4. P2 一处抽象打通五处（3 人日）

| # | 编号 | 动作 |
|---|---|---|
| 9 | **AB2** | `struct ToolResult { text, is_error, exit_code, truncated }`，dispatcher 填，5 个消费者改读字段 |
| 10 | AB3 | `truncated` 变成字段，不再靠 `result.contains("...[truncated ")`（`outcome.rs:96` 只认其中一种标记） |
| 11 | — | `outcome.rs:104 exit_code_of` 的文本反解删除（`run_shell` 已有 `output.status.code()`） |
| 12 | — | `file_locks.rs:214` 的写入判定改读 `is_error` |

**为什么排这里**：它同时是 P4（settle 里要读 outcome）和 P5（工具注册表）的前置；再晚做，前面两步都要为它返工。

**验收**：`starts_with("Error")` 归零；新增 3 个测试 —— 读取首行 `Error` 的文件不算失败、非法 JSON 返回结构化错误、非零退出 `exit_code` 有值。

## 5. P3 机械收敛（4 人日，每项独立可评审）

| # | 编号 | 动作 | 收益 |
|---|---|---|---|
| 13 | **MB3** | 抽 `Topic`/`Filter`，两份 MQTT 实现合一 | 修掉今天可达的 bug：`Build/Web` 与 `build/web` 永不相遇（实测 4 处分叉） |
| 14 | **Ring<T>**（6 处） | 有界环抽一个类型 | 6 处各 5 行 → 1 行 |
| 15 | **C3** | `lock_recover()` 统一 197 处 `.lock().unwrap()` | 一次 panic 不再级联成全应用不可用 |
| 16 | **MB4** | `PendingRequest` 加 `Drop` 里 expire | 5 行，堵住"取消 256 次后插件总线永久饱和"的潜在硬故障 |
| 17 | **AB6** | 7 处 `Client::builder()` 收回 `http.rs` | 连接池/代理/UA 只在一处定义 |
| 18 | **CP1** | 去掉 `tools/mod.rs:38-41` 的 `use ...::*` | `tools` 第一次有内部边界，编译器指出真实跨界 |

## 6. P4 回合驱动收口（6 人日）

| # | 编号 | 动作 |
|---|---|---|
| 19 | **CP4** | 前台把 `BackgroundTurnDriver` 的模式搬过来：`ForegroundTurnDriver` |
| 20 | **A1** | 两份 0.90 相同的 settle（`App.tsx:4773-4920` vs `5492-5635`）合成一条路径 |
| 21 | **CP5** | 6 个 `ref` 影子（`sessionIdRef` 4 写、`pendingInjectionsRef` 8 写）随驱动一起消失 |

**注意**：这条的**行为风险已被 turn-lifecycle 计划降掉了**（`open_turns` 账本 + 终态单写权 + `StartOutcome` 类型化已落地），所以它现在是**可维护性**问题而不是正确性问题 —— 这正是它排在 P1/P2 之后的原因。

**验收**：`git grep -c notifyTurnSettled` = 1；`App.tsx` ≤ 5,000 行；`ref` 影子 ≤ 1。

## 7. P5 分层拆解（12 人日）

| # | 编号 | 动作 | 前置 |
|---|---|---|---|
| 22 | **A5** | `tools/memory.rs` 6,939 → `memory/{model,store,rank,render,consolidate,sweep,tool}.rs`；`run_chat_turn` 1,123 行拆 4 段 | P2 |
| 23 | **AB4** | `trait McpTransport`，4 传输各一个 impl，超时/取消/审计提到外层 | — |
| 24 | **AB5** | 工具注册表：先做"三份清单（16/24/7）互相覆盖"的 CI 校验，再谈 `trait Tool` | P2 |
| 25 | **A4** | `ToolEnv`/`AgentEnv` 消化 31 个 `too_many_arguments` | P2 |
| 26 | **MB1** | 消息投递回执：`take_inbox` 改 peek + commit，任务成功才提交 | 先写设计（会动 supervisor/mission 语义） |

## 8. P6 棘轮与打磨（持续）

| # | 编号 | 动作 |
|---|---|---|
| 27 | **A3** | `plugins→ipc` 117 处下沉：3 个真逻辑函数先搬，再改 `catalog.rs` 的引用，最后 `plugins/bridge/api.rs` 成为 ABI 层 |
| 28 | **A6** | `AppState` 先加窄访问器（`config()/db()/logger()`），禁止业务代码直接 `.config.lock()`；**不**拆结构体 |
| 29 | **A2** | `depgraph` 白名单进 CI，只允许"不新增越界边"，逐季收紧 |
| 30 | **RB2** | IPC 错误从 `String` 改成 `{ code, message }` —— 现成先例是 `StartOutcome`/`Refusal`（turn-lifecycle P1 已证明可行） |
| 31 | **B2** | `api.ts`(2,051)/`types.ts`(1,799) 按域拆文件，行为零变化 |
| 32 | 打磨批 | C4 同步命令审计、C5 摘要边界、C6 `reads` LRU、C7 事件分层标注、B3 三处重复、B4 上帝组件、B5 事件名生成、MB5 锁策略对齐、MB6 seq 透出 |

## 9. 三条时间线

| 档位 | 覆盖 | 结果 |
|---|---|---|
| **3 天** | P0 + P1 | 用户可见的 5 个错清掉，从此有 CI 门禁。ROI 最高的一档 |
| **2 周** | P0–P3（约 12 人日） | 可见错误全清 + 机械债清空 + `ToolResult` 落地。**推荐给任何团队** |
| **一个季度** | 全部 | `App.tsx` ≤5,000、`memory.rs` 6 文件、`tools` 有边界、MCP 有 trait、插件 ABI 不再依赖 ipc |

**只有一天**：上午 AB1（半天），下午开 CI（半天）。

## 10. 明确不做（附理由）

| 不做 | 理由（证据） |
|---|---|
| 统一 MQTT broker | 三套背压是三种产品决策（丢帧计数 / `Err` 给模型 / pending 256），`MissionBus::publish` 300 行里约 60% 是 pair-budget/escalation 策略，`PluginBus` 明写"永不落库"、`MissionBus` 每 mission 一个 —— 合并必丢保证（review003 §5/§6） |
| 一次性拆 `AppState` | 465 处引用，风险远大于收益；只加访问器 |
| 全局换 `parking_lot` | `lock_recover` 已达同样效果且 diff 更小；换库留作可选后续 |
| 全量上 `tauri-specta` | 先做 `ipc_check` 棘轮（已有脚本），生成器是第二步 |
| 给 `MissionBus` 加"至少一次"投递 | 会动 supervisor/mission 语义，必须先写设计；边改边试会破坏 mission 稳定性 |
| 顺手拆 `api.ts`/`types.ts` | 机械但污染 diff，单独一批做 |

## 11. 基线 → 目标

| 指标 | 基线（本轮实测） | 目标 |
|---|---|---|
| `cargo test --lib` | 835 passed | ≥ 870 |
| `npx tsc --noEmit` | 0 error | 0 |
| `cargo clippy --lib` warning | 304（无 correctness） | ≤ 250 |
| `.lock().unwrap()` | 197 | 0 |
| `App.tsx` | 7,812 行 | ≤ 5,000 |
| `tools/memory.rs` | 6,939 行 | ≤ 900 × 6 文件 |
| `tools/mod.rs` glob 再导出 | 2 | 0 |
| 前端测试文件 | 0 | ≥ 5 |
| CI job（PR） | 0 | 4 |
| topic 实现份数 | 2（语义分叉） | 1 |

## 11. P3 进度（机械收敛）

已完成 3 项：

| 项 | 提交 | 结果 |
|---|---|---|
| MB3 topic 语法归一 | `ca058ef` | 两份实现合一（−138/+27），四处语义分叉消失，其中"大小写"那条是可达 bug |
| MB4 `PendingRequest` RAII | `e4d91d1` | `Drop` 里 expire；防御性（本轮找不到可达的 drop 路径，理由写在提交里） |
| AB6 MCP 客户端收回 | `5106ec1` | 第四个 policy `build_mcp_client`；`http_post_jsonrpc` 不再每次工具调用重握手 |

**降级不做：`Ring<T>`。** 8 处环（`mbus` ×2、`plugins/bus`、`plugins/bridge`、`plugins/mod` ×2、`mcp` ×2、`session_activity`）逐处检查过，全部是
`if len >= MAX { pop_front() } push_back`，**没有一处有 bug**；抽出来只是外观统一，却要改
`mcp`/`plugins`/`mbus` 的热路径类型。按本轮自己的判据——差异是"参数"才抽，"契约"不抽——
这属于参数化重复 3 行，收益低于动热路径的风险。（`image_compress` 的淘汰是按字节预算，
本来就不是同一个模式，别并进来。）

**已完成（本轮）**

| 项 | 结果 |
|---|---|
| C3 `lock_recover` | **230 处**全部改走 `util::lock_recover`：毒化即恢复并 `clear_poison`（一次毒化只警告一次，不会每次取锁刷屏）。`cargo check` 零错误零告警；模块边 +13，全部是 `X -> util`，`util` 是叶子，强连通分量仍是 25 个模块 |
| AB6 剩余 | `cloud.rs` ×2 / `update.rs` ×1 改用共享 client，期限挪到 `RequestBuilder`；`update.rs` 的 `build_client()` 整个删掉；模块边无变化 |

> 计数更正：评审里写的 "197 处" 是 `rg` 的单行计数。另有 33 处链式调用被折成
> `.lock()` / `.unwrap()` 两行，两个模式一开始都够不到（第一版转换器还因此漏报）。
> 真实总数 **230**。

**最后一项 `d5697b1`**

| 项 | 结果 |
|---|---|
| CP1 `tools` 的对外面 | 两行 glob（`execute::*` / `schema::*`）换成显式清单。编译器把外部引用点列了一遍：真实对外面只有 **15 个名字**，比预想窄得多 —— 说明"顺手泄漏"的实际影响面一直很小，但**边界本身**此前并不存在。其中 `parse_tool_arguments` / `advertises_background` 只被 `tools/tests.rs` 用到，属测试面而非 crate 面，让测试走真实路径（`super::execute::` / `super::schema::`）后清单更短 |

**P3 完成。** 6 项：5 项落地，1 项（`Ring<T>`）逐处检查后判为不做。累计 5 个提交，
`cargo test` 839 → **843**、clippy warning 308 → **303**、模块边 163（+13，全部指向
`util` 这个叶子，没有新增环）。

**P4 的两个前置已就位**：前端纯函数测试（P0 的 vitest）与 `ToolResult`（P2）。P4 要改的
`App.tsx` settle 段用的正是 `outcome` 字段，先做 P2 的顺序在这里兑现。

## 12. 与 turn-lifecycle 计划的关系（不要重复做）

已落地、本轮**不重复**：
- 三份真相的行为面（`open_turns` 账本、终态单写权 `TurnConflict::Complete`、启动 `reap_interrupted`）
- `chat_completion` 返回 `StartOutcome`（**这就是 RB2 想要的类型化错误的现成模板**）
- per-session 确认/提问门控、30s reconcile sweep

因此：A1/CP4 由"正确性问题"降为"可维护性问题"（排 P4）；turn 相关唯一遗留是 **C1**（排 P1）。
