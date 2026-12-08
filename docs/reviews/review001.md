# 代码评审报告 — Rabbit Chat Studio（Rust + React）

- 日期：2026-12-08
- 范围：`src-tauri/src/**`（108,585 行 / 169 个 `.rs`）与 `src/**`（43,358 行 / 90 个 `.ts(x)`）
- 关注点（按要求）：**抽象层划分**、**文件/模块耦合度**、**逻辑错误**
- 方法：静态阅读 + 依赖图量化 + 局部精读 + 全量校验（不是逐行读完 15 万行）

## 0. 本次实际跑过的校验

| 检查 | 结果 |
|---|---|
| `cargo test -p rabbit-chat-studio` | **835 passed, 0 failed, 2 ignored**（8.2s） |
| `npx tsc --noEmit` | **0 error** |
| `cargo clippy --workspace --all-targets` | 335 warnings（lib+test 目标重复计数；仅 `--lib` 也是 **304** 条），**无 correctness 级问题**。分布：`needless_borrow` 98、`let-binding has unit value` 42、`too_many_arguments` 31，其余为样式类 |
| IPC 契约：`generate_handler!` ↔ `src/**` 的 `invoke("…")` | **147 个命令 / 142 被调用 / 0 个“调用了但没注册”** — 完全对齐 |
| 事件契约：`events.rs` 常量 ↔ `src/**` 监听 | 60 个常量，**6 个在前端无任何监听**（见 C7） |
| 模块依赖图（`use crate::` 解析） | 存在 **一个 25 节点的强连通分量**（见 A2） |

> 结论先说：**这不是一份“代码很烂”的评审**。工程纪律（注释解释“为什么”、测试覆盖、路径沙箱、WAL、并发守卫）明显高于同类项目。真正的问题集中在**规模失控后的纵向切分**：单文件/单函数/单状态容器把已经想清楚的设计重新粘成了一个整体，以及**分层方向只写在文档里、没有任何机制保证**。

## 1. 结论摘要（按优先级）

| # | 级别 | 一句话 | 主要证据 |
|---|---|---|---|
| A1 | 🔴 P0 | 单个 settle 逻辑在 `App.tsx` 里有两份 90% 相同的实现 | `App.tsx:4773-4920` vs `5492-5635`，132/148 行逐字相同 |
| A2 | 🔴 P0 | 模块依赖图是一个 25 节点大环，文档里的 `llm_complete → agents → llm_client+tools` 方向没有任何机制约束 | `depgraph`：`db→tools/turn/llm_client`、`plugins→ipc`、`events→plugins`、`llm_client→turn` |
| A3 | 🔴 P0 | `plugins/bridge/catalog.rs` 直接调用 **110 个 `crate::ipc::<domain>::<fn>`**，IPC 层事实上变成了服务层 | `plugins/bridge/catalog.rs`（494 行） |
| A4 | 🟡 P1 | 31 个函数超过 7 个参数，最多 14 个；`ToolContext` 已经证明了解法但没推广 | clippy `too_many_arguments` |
| A5 | 🟡 P1 | 67 个 ≥120 行的函数、13 个 ≥300 行；`run_chat_turn` 1123 行 | `llm_complete/engine.rs:2267` |
| A6 | 🟡 P1 | `AppState` 是一个 465 处引用的服务定位器，所有模块直接 `.db/.config/.turns/.plugins` | `grep AppState` 465 |
| B1 | 🟡 P1 | 前端零单元测试；CI 既没有 `cargo test` 也没有 `tsc` 门禁 | `package.json` 无 test 脚本；`release.yml` |
| B2 | 🟢 P2 | `api.ts` 2051 行 / 172 个导出 / 136 次 `invoke`，已按 domain 分段但没拆文件 | `src/api.ts` |
| C1 | 🟡 P1 | 点 Stop 后，当前 segment 内剩余调用（`parallel_tools=false` 时是整段）仍会执行 | `engine.rs:1692-1725` |
| C2 | 🟡 P1 | 工具参数 JSON 非法时被静默降级成空对象，模型收到“缺参数”而不是“JSON 非法” | `tools/execute/mod.rs:297` |
| C3 | 🟡 P1 | 197 处 `.lock().unwrap()`：任一持锁 panic 会毒化全局状态并级联 panic | `grep '.lock().unwrap()'` |
| C4 | 🟡 P1 | 115/147 个命令是同步命令（跑在主线程），其中 `list_evolution_memory` 在主线程做迁移+全量扫描+分词 | `ipc/tools.rs:16` |
| C5 | 🟢 P2 | 会话摘要的覆盖边界只用“一条消息的前缀”校验，重复短消息可造成错位删减 | `context.rs:128` + `engine.rs:596` |
| C6 | 🟢 P2 | `FileLockRegistry.reads` 对只读会话只增不减 | `tools/file_locks.rs:89` |
| C7 | 🟢 P2 | 6 个事件被 emit 但前端无监听（仅插件总线可见），契约文档没写明这是有意为之 | `events.rs` |

## 2. 量化画像

### 2.1 体积分布

| 层 | 文件 | 行数 | 说明 |
|---|---|---|---|
| Rust 后端 | 169 | 108,585 | 其中测试 1,003 个 `#[test]/#[tokio::test]` 属性（本机 `cargo test --lib --list` 列出 837 个，其余被平台/feature `cfg` 门控），7 个 `tests.rs` 共 7,580 行 |
| 前端 | 90 | 43,358 | 36 个 `.tsx` 组件，**0 个测试文件** |
| `tools` 模块 | 27 | 26,464 | 12 个模块依赖它，它依赖 16 个模块 → 重力井 |
| `agents` 模块 | 15 | 15,402 | |
| `utils`（独立 crate） | 39 | 12,735 | 边界干净，`use crate::utils` 几乎为零 |

### 2.2 最大的文件（前 12）

| 文件 | 行数 | 实际承担了几件事 |
|---|---|---|
| `src/App.tsx` | 7,812 | 会话状态、回合编排、composer、附件、mention、面板路由、通知、标题栏…… **88 个 `useState` / 58 个 `useEffect` / 71 个 `useCallback` / 47 个 import** |
| `src-tauri/src/tools/memory.rs` | 6,939 | 文件格式、jieba+stemmer 检索/排序、prompt 渲染、记忆→技能归并、噪声清扫、面板命令、tool handler |
| `src-tauri/src/lib.rs` | 3,616 | `AppConfig`（约 300 行）+ `AppState` + 启动 `run()`（944 行）+ 菜单 + 工作区切换 + 备份 + 测试 |
| `llm_complete/engine.rs` | 3,461 | prompt 组装、消息构建、ReAct 主循环、工具轮次、压缩、目标循环 |
| `src-tauri/src/mcp.rs` | 2,892 | 传输、schema 适配、名字哈希、日志环形缓冲、进程生命周期 |
| `src/api.ts` | 2,051 | 全部 17 个后端域的客户端 + 13 个事件订阅器 |
| `src/components/ChatMessage.tsx` | 2,194 | markdown 分块渲染 + 图表卡片 + 工具行 + 通知卡 |
| `src/components/SettingsPanel.tsx` | 2,103 | 单组件 1,883 行 |
| `src/components/AgentsPanel.tsx` | 1,811 | 单组件 1,509 行 |
| `src/types.ts` | 1,799 | 35 个文件 import 的共享类型袋 |
| `agents/mbus.rs` | 2,320 | |
| `plugins/bridge.rs` | 2,020 | |

### 2.3 函数级

`≥120 行` **67 个**，`≥300 行` **13 个**。最长的几个：

| 位置 | 行数 |
|---|---|
| `llm_complete/engine.rs:2267 run_chat_turn` | **1,123** |
| `lib.rs:2312 run` | 944 |
| `agents/helper.rs:553 run_llm_agent_body` | 906 |
| `tools/file_actions.rs:132 handle_file_actions` | 684 |
| `tools/schema.rs:43 get_all_tools` | 584 |
| `llm_complete/engine.rs:43 build_prompt_bundle` | 491 |
| `tools/memory.rs:3786 handle_memory_tool` | 462 |
| `evolution_maintenance.rs:398 run_inner` | 461 |
| `llm_complete/engine.rs:1511 run_tool_round` | 440 |

> 这里的模式是一致的：**“把一段流程写成一条长函数，用注释分段”**。注释质量非常高，但注释不能替代函数边界——它不能被单独测试、不能被单独替换、diff 时无法局部评审。

## 3. 抽象层与耦合（A 组）

### A1 🔴 `App.tsx` 里同一段回合收尾逻辑有两份实现（已验证 90% 相同）

- 第一份：`src/App.tsx:4773-4920`（首轮 `onDone/onError`）
- 第二份：`src/App.tsx:5492-5635`（continuation 轮）
- 逐行比对：**148 行 vs 144 行，132 行完全相同（ratio 0.90）**，差异只有 6 处：

| 差异 | 首轮 | continuation |
|---|---|---|
| `setPendingRetryMessageId` | `userMsg.id` | `null` |
| `hasRunningToolCallRef` | 显式复位 | 无 |
| `chatCompletion(…, embeddedAgentIds, …)` | `embeddedAgentIds` | `undefined` |
| `useCallback` 依赖数组 | 含 `input`/`backupExporting`/`embeddedAgents` | 含 `pendingRetryMessageId` |

这些差异**目前都是有意的**（`embeddedAgentIds` 只在首轮发送，`api.ts:1188-1193` 有明确契约），问题正在于此：**读者无法从代码判断哪个差异是关键契约、哪个是历史漂移**。下一次改 settle 逻辑（例如新增“落库失败要提示”）必须记得改两处，否则用户会遇到“首轮正常、续写丢字段”。

- 现成解法就在仓库里：`src/backgroundTurns.ts` 已经用 `DriverHost` 接口把后台回合抽成了不依赖 React 的类，并用注释明确写了“`settleInFlight` 放在 `toolKinds.ts` 是为了让驱动和前台遵守同一套规则”。前台缺的正是同一个抽象。
- 建议：抽出 `ForegroundTurnDriver`（或 `useTurnController`），让首轮/续写/重试/恢复共用同一条 `settle` 路径；差异用显式参数（`isContinuation: boolean`、`embeddedAgentIds?: string[]`）表达。
- 验收：`App.tsx` 行数下降 ≥1,200；新增的 settle 分支只有一处；`git grep -c 'notifyTurnSettled'` = 1。

### A2 🔴 模块依赖图是一个 25 节点大环 —— “依赖方向”只存在于文档

`docs/agents/architecture.md` 写明：`llm_complete → agents → llm_client + tools`，且 “never the reverse”。实际解析 `use crate::` 后：

```mermaid
graph LR
  subgraph 允许方向
    LC[llm_complete] --> AG[agents]
    AG --> LCL[llm_client]
    AG --> TO[tools]
  end
  subgraph 实际存在的反向/旁路
    DB[db] --> TO
    DB --> LCI[llm_client]
    DB --> TU[turn]
    PL[plugins] --> IPC[ipc]
    EV[events] --> PL
    EV --> LCI
    LCL --> TU
    TU --> LC
    TO --> AG
    TO --> PL
    TO --> MCP[mcp]
    TO --> EVA[evolution_maintenance]
  end
```

强连通分量包含 25 个模块（`agents, db, doc_mentions, env, events, evolution_maintenance, figures, http, image_compress, ipc, llm_client, llm_complete, manuals, mcp, model_metadata, notify, open_target, pdf_mentions, plugins, prompt, security, tools, turn, update, workspace_files`）。

单条边多数都“有理由”，但合起来意味着：

1. **任何模块都可能在编译期依赖任何模块**，改一个结构体可能触发 10 万行重编译（改 `AppConfig` 字段的影响面就是全仓）；
2. 想单独测试/替换某一层（例如做一个“无插件”的 headless 构建）不可行，因为 `events → plugins` 是硬依赖；
3. 文档成为唯一的边界声明，而文档不会拦下 PR。

具体可疑边（按影响排序）：

| 边 | 位置 | 为什么要紧 |
|---|---|---|
| `plugins → ipc`（110 个函数） | `plugins/bridge/catalog.rs` | 见 A3，插件 ABI 被绑死在 Tauri 命令签名上 |
| `db → tools` | `db/history.rs:836` `crate::tools::timer::cancel_for_session` | 持久化层删除会话时顺手取消定时器；撤掉 `tools` 就无法测试 `history` |
| `events → plugins` | `events.rs:39,53` | 每个事件（含**每个 chat token**）都要进插件总线：`try_state` + 2 次全局 `Mutex` |
| `llm_client → turn` | `llm_client.rs:439` `Option<&dyn crate::turn::TurnProgressSink>` | 传输层反向依赖回合层；trait 缓解了耦合，但方向仍反了（应把 sink trait 定义在 `llm_client` 或独立 contracts 里） |

- 建议（低成本、见效快）：把 `depgraph` 变成一个 CI 脚本，白名单列出允许的模块边（例如只允许 `tools → {db, events, util, workspace}` 这些），新增越界边直接失败。脚本 `.data/tmp/depgraph.py` 已经能产出这张图，固化进 `scripts/` 即可。
- 中期：把真正的“契约”抽成一个薄 crate（`contracts`: `AppConfig`、`ChatMessage`、`ToolContext`、`TurnProgressSink`、事件常量），让 `llm_client`/`tools`/`agents` 都依赖它而不是互相依赖。这会一次性砍掉大半个环。

### A3 🔴 IPC 层被插件桥当成服务层：110 个 `crate::ipc::*` 直接调用

`plugins/bridge/catalog.rs:12` 自己就写明了这一点：

> `(crate::ipc::<domain>::<name>)`, reached through `app.state::<AppState>()`

统计：`plugins/` 里对 `crate::ipc::<domain>::<fn>` 的引用共 **110 个不同函数**，覆盖 `agents / app / chat / figures / history / mcp / plugins / skills / tools / update / workspace` 等几乎所有域。典型调用：

- `plugins/bridge.rs:1056,1091,1370` → `crate::ipc::history::update_session_meta`
- `plugins/bridge.rs:1098,1377` → `crate::ipc::history::save_history`
- `plugins/bridge.rs:1428` → `crate::ipc::chat::stop_chat_completion`
- `plugins/bridge/catalog.rs:220-229` → `list_agent_missions` / `list_deliverables` / `app_export_pdf` …

后果：

1. **插件 ABI = Tauri 命令签名**。给 `save_history` 加一个参数（前端同步改一处即可），插件侧的 IPC 会静默失配；且因为这些是 `#[tauri::command] fn`，它们接受 `State<'_, AppState>`，签名不可能为插件演进。
2. `ipc/` 的“只做转发”契约被反转：原本 `ipc → domain`，现在 `plugins → ipc → domain`，等于给命令层加了第二个调用者，命令层再也不能自由重构。
3. 语义错位：`save_history` 是给 webview 用的写入口（`Result<i64, String>`、可选字段全开），却被当成 domain API 用；`catalog.rs` 里还要再做一层 JSON 包装。

- 建议（P0，机械但收益最大）：
  1. 先把被插件用到、且**包含真实逻辑**的少数函数下沉：`history::save_history` / `update_session_meta` / `stop_chat_completion` → `db::history::*` / `turn::commands::*`，`ipc/*` 只保留一行转发；
  2. 再把 `catalog.rs` 的 110 个入口改为调用这些 domain 函数；
  3. 给插件协议单独的 `plugins/bridge/api.rs`（真正的 ABI 层），它只依赖 domain，不依赖 `ipc`。
- 验收：`grep -r 'crate::ipc' plugins/ | wc -l` → 0；`depgraph` 中 `plugins → ipc` 边消失。

### A4 🟡 参数膨胀：31 个 >7 参数函数，最多 14 个

clippy `too_many_arguments`（`--lib`）：

| 位置 | 参数个数 |
|---|---|
| `agents/helper.rs:553` / `agents/execution.rs:8` | 14 |
| `agents/execution.rs:86,1093` | 13 |
| `agents/execution.rs:347,434` / `ipc/history.rs:28` / `llm_client.rs:704,1801` / `tools/execute/mod.rs:269` | 12 |
| `llm_complete.rs:352` | 11 |
| `agents/execution.rs:625` / `agents/mission.rs:584` / `agents/planning.rs:1152,1284` / `db/logs.rs:1586` / `ipc/chat.rs:14` / `llm_client.rs:1841` / `llm_complete.rs:433` / `tools/execute/mod.rs:23` | 10 |

`execute_tool` 的 12 个参数（`tools/execute/mod.rs:269`）几乎全是“环境”：`app / workspace_dir / config / protected_skill_root / mission_id / session_id / call_id / active_skill_dirs / cancel / working_dir`。仓里已经有正确解法：`ToolContext`（同文件 `:12`）就是为了这个而生的，但只在内部用，`execute_tool` 仍暴露 12 个位置参数；`agents/*` 则完全没采用。

- 建议：把 `ToolContext` 提升为 `ToolEnv`（`app, state, config, workspace, session, mission, call_id, skills, cancel, working_dir`），`execute_tool(env, name, args)`；`agents` 侧同理给 `AgentEnv`。预期一次减掉 30 个 clippy warning 和大量重复的 `&config` 传参。

### A5 🟡 函数级“上帝函数”

见 2.3。最该拆的三处：

1. `run_chat_turn`（1,123 行）→ `prepare_turn` / `orchestrate_phase` / `round_loop` / `settle_turn`；
2. `lib.rs:run()`（944 行）→ `boot::{setup_window, register_menu, restore_workspace, start_services}`；
3. `handle_file_actions`（684 行）→ 按 action 分派到 `actions::{read, write, patch, delete, move, list, diff}`（每个已是独立语义）。

### A6 🟡 `AppState` = 服务定位器（465 处引用）

| 模块 | 引用数 |
|---|---|
| `ipc`（19 文件） | 124 |
| `tools`（27 文件） | 55 |
| `lib.rs` | 44 |
| `mcp.rs` | 37 |
| `agents` | 31 |
| `turn` / `llm_complete` | 27 / 27 |
| `db` | 22 |

每个函数 `fn f(state: &AppState)` 之后就直接 `state.db.lock()` / `state.config.lock()` / `state.turns` / `state.plugins` / `state.logger` / `state.confirm`。这让“某个函数到底依赖哪些能力”完全不可见，也是 A2 那个大环的成因。

- 建议（渐进式，不必一次到位）：
  1. 先加窄访问器 `AppState::{config(), db(), workspace_dir(), logger()}`，禁止 `.config.lock()` 这类跨两层访问散落在业务代码里；
  2. 再给真正需要隔离的域定义端口 trait（`trait Clock`, `trait Db`, `trait EventSink`），先用在 `memory`（最需要单测的部分）；
  3. 不要一开始就拆 `AppState` 结构体——它被 465 处引用，一次性重构风险远大于收益。

## 4. 前端（B 组）

### B1 🟡 前端零测试 + CI 不跑任何测试

- `package.json` 没有 `test` 脚本，`src/**` 下没有任何 `*.test.ts(x)` / `*.spec.ts(x)`。
- `.github/workflows/release.yml` 的步骤里只有 `npm ci` + tauri build，**没有 `cargo test`，也没有 `npx tsc --noEmit` 作为门禁**；Pages workflow 只跑目录生成。
- 也就是说：835 个后端测试和 `tsc` 只在你本地手动跑的时候才存在。

- 建议：`vitest` + 先补 5 个纯函数测试（`turnMarkers.ts` / `toolKinds.ts` / `pacing.ts` / `historyRows.ts` / `fileMention.ts` 都不依赖 DOM，成本极低），然后在 `release.yml` 里加 `cargo test -p rabbit-chat-studio` 与 `npx tsc --noEmit`（两者本地都已 <90s）。

### B2 🟢 `api.ts` / `types.ts` 是“单文件总入口”

- `api.ts`：2,051 行、**172 个导出**、136 次 `invoke`、13 个 `listen`，内部已有 `// ─── 域 ───` 分段（第 681/701/887/918/942/957/966/1046/1596/1628/1788/1852/1878/1998 行）。
- `types.ts`：1,799 行，**35 个文件** import。
- 好消息：命令面**当前完全对齐**（147 注册 / 142 调用 / 0 漂移），说明手工维护还没出错。

- 建议：按已有的分段机械拆成 `src/api/{history,tools,agents,plugins,workspace,update,mcp,...}.ts` + `index.ts` re-export（行为零变化，评审可逐文件）；`types.ts` 按 `Message | Config | Agent | Plugin | Tool | Event` 拆成 `src/types/*.ts`。
- 更强的做法：用 `tauri-specta` 或一个小脚本从 `generate_handler!` + `#[tauri::command]` 生成 `commands.ts`/`events.ts` 常量与类型，把“手工对齐”变成“编译期对齐”。我这次用的两个校验脚本（`ipc_check` / `event_drift`）就是最小可行版本，建议直接固化进 `scripts/` 并挂 CI。

### B3 🟢 “第一行非 `[System]` 文本”逻辑写了三遍

```
src/App.tsx:4787
src/App.tsx:5504
src/backgroundTurns.ts:939
```

三处一模一样：

```ts
.split("\n").find((line) => line.trim() && !line.trim().startsWith("[System]")) ?? ""
```

这三处都在“通知卡片用什么当标题”的路径上——属于用户可见行为，却没有任何共享函数。建议放进 `src/turnMarkers.ts`（该文件已经在承担“后端控制标记 ↔ 前端”的职责），命名为 `notificationTitle(text)`。

### B4 🟢 组件级上帝组件

`SettingsPanel` 单组件 **1,883 行**、`AgentsPanel` **1,509 行**、`ChatMessageRow` **934 行**、`PluginManagerPanel` **1,093 行**。这些不是“文件大”，而是**一个组件内切换 5-10 个 tab 的全部渲染与状态**。拆分方向明确：每个 tab 一个子组件 + 一个 `useSettingsDraft()` hook。


### B5 🟢 事件名/Rust 常量之间没有编译期联系

`api.ts` 里的 `listen("chat-done", …)`、`"agent-task-token"` 等全是字面量，对应 `events.rs` 的 `CHAT_DONE`/`AGENT_TASK_TOKEN`。当前 60 个常量里有 6 个在前端**没有任何监听**（见 C7）。这类漂移靠人眼发现不了。

## 5. 逻辑问题与风险（C 组）

> 说明：`cargo clippy` 的 correctness 组是 deny 级别，本次全绿；Rust 的类型/lifetime 也挡住了“锁跨 await”这一类经典错误（`std::sync::MutexGuard` 不是 `Send`，async 命令签名就编译不过）。下面都是**能编译、测试也过，但行为与意图有偏差**的问题。

### C1 🟡 Stop 只在一个 segment 的**边界**生效，段内剩余调用照常执行

`llm_complete/engine.rs`：

```rust
1692  for segment in segments {
1693      if turn_cancelled.load(Ordering::SeqCst) { break; }
...
1724      if runnable.len() == 1 || max_parallel == 1 {
1725          for &index in &runnable {          // ← 循环内不再检查 cancel
1726              … run_tool_call(…).await
1772      for chunk in runnable.chunks(max_parallel) { … join_all(…) }   // ← 同上
```

`run_tool_call`（`tool_call.rs:34`）开头也没有 cancel 短路。因此：

- `parallel_tools = false`（并发 1）时，一段 10 个 `run_shell`/`file_actions read` 的 round，用户点 Stop 后仍会把 10 个全部跑完才退出；
- 并发模式下最多多跑 `max_parallel`（默认 4）个。

工具调用可能很慢（`run_shell` 无总超时），所以“Stop 之后还跑了三分钟”是可能发生的。
建议：在每个调用前检查 `turn_cancelled`，命中则把该调用标记为 cancelled（并**仍然补一条 tool 消息**，因为 OpenAI 兼容端点要求每个 `tool_call_id` 都有对应 `tool` 消息——现有 settle 循环里的 `break` 已经处理了“不伪造”的部分，需要沿用它）。

### C2 🟡 非法 JSON 参数被静默降级

`tools/execute/mod.rs:297`：

```rust
let args: Value = serde_json::from_str(args_str).unwrap_or_default();   // → Value::Null
```

之后各 handler 用 `args["path"].as_str().unwrap_or("")` 判空，于是模型收到的是：

> `Error: 'path' is required for file_actions.`

而不是“你发的参数不是合法 JSON（第 3 行少了引号）”。模型会去补参数，越补越偏。同一模式在 `llm_complete/tool_call.rs:281` 记录交互日志时也出现（`from_str::<Value>(args).unwrap_or_default()`），会静默写入 `null`。

建议：`from_str` 失败时直接返回 `format!("Error: tool arguments are not valid JSON: {err}. Received: {preview}")`，并在 interaction log 里保留原始字符串。

### C3 🟡 197 处 `.lock().unwrap()`：一次 panic 会级联成全应用不可用

- `grep -c '\.lock()\.unwrap()'` = **197**（`.lock()` 总数 505）。
- 集中在 `lib.rs`(28)、`plugins/bridge.rs`(17)、`tools/timer.rs`(14)、`backup.rs`(12)、`plugins/instance.rs`(11)、`mcp.rs`(11)。
- `std::sync::Mutex` 的毒化是永久性的：任何一个持锁路径 panic（例如 `format!` 分配失败、`unwrap` 在锁内、Tauri 回调里 panic），之后**每一次** `.lock().unwrap()` 都 panic。表现是“某个面板点一次就崩，重启才好”。
- 仓里已经混用了两种风格：`state.logger.lock()` 用 `if let Ok(…)`，`state.config.lock().unwrap()` 直接炸。同一份状态两种策略，行为不可预期。

建议（二选一，全局统一）：
- 保守：`fn lock<T>(m: &Mutex<T>) -> MutexGuard<T> { m.lock().unwrap_or_else(PoisonError::into_inner) }`，197 处机械替换；
- 彻底：换成 `parking_lot::Mutex`（无中毒，`lock()` 直接返回 guard），顺便减少 `io::Error` 包装噪音。

### C4 🟡 115/147 个命令是同步命令 —— 跑在主线程上

Tauri 2 的语义：`#[tauri::command] fn …`（无 `async`）**在主线程执行**；`async fn` 才丢到 async runtime。当前 147 个命令里 **115 个是同步的**。

多数是廉价 setter，没问题；但下面这些在主线程做真实工作：

- `ipc/tools.rs:16 list_evolution_memory` → `memory::list_evolution_memory`：`persist_evolution_migration(&workspace_dir)`（全目录扫描，可能写文件）＋ `ranked_evolution_entries`（解析全部条目 + jieba 分词 + 打分）。当前 148 条记忆是毫秒级，但这是**每次打开记忆面板都跑一遍全量**。
- `ipc/history.rs:62 list_history_sessions`：SQL `LIKE` 全表扫。
- `ipc/history.rs:70 load_session_messages`：整段会话（含 base64 附件）。

而且它们都走 `Mutex<Connection>`：主线程等一个正在被后台 `spawn_blocking`（压缩/清理）持有的连接，UI 就会卡住。有意思的是**该做的事已经做了**——`app_export_backup`（`lib.rs:296`）用 `spawn_backup_export`、`app_import_backup`（`:303`）用 `spawn_blocking`、删除会话后的 VACUUM 也异步——说明模式是清楚的，只是**没有推广，也没有一条规则**。

建议：定一条规则（“命令体内出现 SQL / 目录遍历 / 文件 >1MB，必须 `async` 或 `#[tauri::command(async)]`”），并按此审计上表 + `db/logs.rs` 的读取命令。`list_evolution_memory` 还可加一层缓存（`entry_cache` 已存在，但 `persist_evolution_migration` 每次都在跑）。

### C5 🟢 摘要覆盖边界只校验“一条消息的前缀”

`context.rs:128 summary_trim_count` 只有在 `boundary_message_text.starts_with(saved.boundary_text)` 时才返回 `Some(covered)`，`engine.rs:596` 取的是 `history[covered-1]`。

设计是安全的（校验失败就丢弃摘要、回放全量），但只有一个校验点：如果历史里出现**重复的短消息**（用户连发“继续”、“ok”），`covered` 差 1 时 `history[covered-1]` 可能前缀相同 → 通过校验 →`history = &history[count..]` 多丢/少丢一条。后果是“丢一条用户消息”而不是崩，但很难查。
建议：把 boundary 从“单条前缀”升级为“最后两条的 (index, 前缀) 对”，或直接存被覆盖区间的**消息条数 + 首尾两条前缀**。

### C6 🟢 `FileLockRegistry.reads` 在只读会话里只增不减

`tools/file_locks.rs`：`record_read` 插入 `(session, path)`；`note_write` 只删**本 session 本条 path**；`forget` 只在 delete/move 时调用。

一个只浏览不写的会话（`file_actions read` 扫 5,000 个文件）会留下 5,000 条 `Instant` 记录直到进程退出。注释里说“bounded by sessions × paths actually touched”，确实是“有界但可能很大”。
建议：`record_read` 里按 session 做 LRU（每 session 保留最近 N=512 条），或复用 `per_conversation` 那种“超过阈值就 retain”的策略。

### C7 🟢 6 个事件被 emit，但没有任何 webview 监听

`events.rs` 里 60 个常量，我在 `src/**` 全量搜索字面量后，以下 6 个**只在 Rust 侧被 emit**：

| 常量 | emit 位置 | 前端 |
|---|---|---|
| `RISK_ASSESSMENT` | `tools/execute/run_shell.rs:181` | 无（风险数据同时内嵌在 `confirm-required` payload 里） |
| `SYNTAX_ERROR` | `tools/execute/run_shell.rs:133` | 无 |
| `PLUGIN_LOG` | `plugins/mod.rs:812` | 无（面板走 `plugin-state`？） |
| `PLUGIN_IPC` | `plugins/bridge.rs:664` | 无 |
| `AGENT_PLANNER_TOKEN` | `agents/supervisor.rs:367` | 无（前端只监听 `agent-planner-state` / `agent-planner-action`） |
| `EVOLUTION_MAINTENANCE_TOKEN` | `evolution_maintenance.rs:578` | 无（只监听 `evolution-maintenance-state`） |

这些很可能**是给插件总线用的**（`events::emit` 同时喂 `plugins::bridge::publish`），也可能只是历史遗留。问题是：`events.rs` 的文档把事件名说成 webview ↔ backend 的契约，没写“哪些只面向插件”。
建议：给常量加分层标注（`// webview` / `// plugins`），并让 B5 的生成脚本校验“标注为 webview 的事件必须有监听”。`AGENT_PLANNER_TOKEN` 特别值得确认——规划器的流式 token 若无人消费，等于每次规划都在为主线程之外白做序列化。

### C8 ✅ 已核对“不是问题”的几处（避免下轮重复怀疑）

- **插件总线的锁顺序**：`plugins/bridge.rs` 里恒为 `policies → instances`（`:695→:709`、`:616→:617`），`plugins/mod.rs`/`manager.rs` 的 `instances.lock().await` 是**另一个** tokio Mutex（实例进程池），不构成 inversion。
- **确认队列**：`ConfirmState::gate` + `per_conversation`（`lib.rs:1248`）按会话串行化，`Arc::strong_count` 剪枝只在 >32 时触发，不会剪掉正在等待的 gate。
- **路径沙箱**：`tools/paths.rs` 同时处理 `RootDir/Prefix` 拒绝、`..` 逐段回退、`canonicalize_lenient` 跟随符号链接父目录——并且有测试。
- **文件锁**：`with_write_guard` 排序加锁 + 段内做陈旧检查，并有“反序 move 不死锁”“并发只有一个成功”的测试。
- **事件 emit 无字面量**：`grep 'events::emit([^,]*, "'` = 0。
- **交互日志**：`with_interaction_db`（`llm_complete.rs:22`）在关闭记录时**先 return 再取锁**，热路径没有多余锁。

## 6. 建议的重构路线

### P0（1-2 个迭代，收益最大、风险最低）

1. **抽 `ForegroundTurnDriver`**（A1）：先只抽 `onDone/onError` 的 settle 段，行为保持，靠对比测试锁住；`App.tsx` 目标 ≤6,000 行。
2. **斩断 `plugins → ipc`**（A3）：下沉 3 个真逻辑函数（`save_history` / `update_session_meta` / `stop_chat_completion`），再改 `catalog.rs` 的 110 处引用；目标是插件 ABI 有自己的 `plugins/bridge/api.rs`。
3. **CI 门禁**（B1）：`cargo test -p rabbit-chat-studio` + `npx tsc --noEmit` + `scripts/depgraph.py`（模块越界边白名单）+ `scripts/ipc_check.py`。

### P1（结构性，分文件做，每步可独立评审）

4. **拆 `tools/memory.rs`**（6,939 → `memory/{model,store,rank,render,consolidate,sweep,tool}.rs`）。这是全仓最值得拆的一个文件：检索/排序/渲染/归并/清扫彼此只有数据依赖，拆完可单测。
5. **拆 `App.tsx`**：`useTurnController`（回合）+ `useComposerState`（草稿/附件/mention）+ `useSidebarState` + `<AppShell>`；目标 88 个 `useState` 至少一半下沉。
6. **`ToolEnv` / `AgentEnv`**（A4）：消化 31 个 `too_many_arguments`。
7. **同步命令审计**（C4）：按“命令体内有 SQL/目录遍历”这条规则，把命中的改成 `async` + `spawn_blocking`。
8. **锁策略统一**（C3）：`lock_recover` 或换 `parking_lot`。

### P2（护栏与打磨）

9. `db → tools` 解耦（`db/history.rs:836` 改成“删除后发出 `session-deleted` 事件，由 `tools::timer` 自己订阅”）。
10. `events.ts` / `commands.ts` 代码生成（tauri-specta 或脚本），并把事件按“webview / plugins”标注（C7）。
11. `types.ts` / `api.ts` 按域拆文件（B2）。
12. `summary_trim_count` 的边界升级为两条消息（C5）；`record_read` 加 LRU（C6）。

## 7. 本次评审没有覆盖的部分（诚实边界）

- 没有逐行读完 `db/logs.rs`(1,647)、`agents/mbus.rs`(2,320)、`plugins/bridge.rs`(2,020)、`mcp.rs`(2,892)、`image_compress.rs`(821) 的全部逻辑；对这些文件只做了结构、依赖和抽样的并发/错误处理检查。
- 没有跑实际 UI（Webview）验证；前端结论来自静态阅读与依赖图。
- 没有评估 `src-tauri/src/utils/` 下三个独立 crate（`pdf2md-rs` / `knowledge-graph` / `model-catalog`）的内部质量。
- 没有做性能基准，除了 clippy 与体积/扇入扇出统计。
- 建议下一轮把「A1/A3 + C1/C2」作为一次专项，并给 `run_chat_turn` / `handle_file_actions` 补集成测试（当前这两个最长函数的测试都在外部模块，内部路径覆盖不直观）。

## 附：本次用到的度量脚本（都在 `.data/tmp/`，建议固化进 `scripts/`）

| 脚本 | 作用 |
|---|---|
| `depgraph.py` | Rust/TS 依赖图、扇入扇出、强连通分量、TS 循环依赖 |
| `rs_longfns.py` | Rust 函数长度（按顶层 item 边界精确计算） |
| `ipc_check.py` | `generate_handler!` ↔ `invoke()` 命令面对齐 |
| `event_drift.py` | `events.rs` 常量 ↔ 前端监听覆盖 |
| `lockorder.py` | 锁获取顺序启发式扫描（对多行链式调用不敏感，结论以人工复核为准） |
