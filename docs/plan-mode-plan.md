# 计划模式（Plan mode）：内置技能 + 只读约束 + 计划文件审阅与反馈闭环

> 需求：「增加一个内置的 skill，plan 模式 —— 在此模式下只允许读取（文件 / 目录 / 记忆 / todos 等），
> 不允许写；plan 模式下必须理清用户的需求，给出 plan 文件（markdown 格式）；用户可以打开 plan 文件
> （遮罩弹窗）进行修改（类似于审阅模式），然后反馈修改的位置 / 内容给大模型，然后大模型优化 plan，
> 直到输出完整的 plan，实施方案。」
>
> 结论先说：这不是单写一段 skill 文本 —— skill 只约束"愿意听"的模型。要做成一个**模式**：
> ① 会话级开关 → 冻结进本轮 config；② 下发层只给只读工具 + 一个 `plan` 工具；
> ③ 分派层再拦一道（手写调用 / 子代理也拦得住）；④ 计划文件落 `.data/plans/<session>.md`，
> 由 `plan` 工具整篇覆写（唯一允许的写）；⑤ 前端遮罩弹窗编辑 → 后端算 unified diff →
> 作为一条 `[计划修改反馈]` 用户消息自动发出 → 模型重写整份计划，循环到用户点「开始实施」。

---

## 0. 判据（现状核查，带出处）

| # | 问题 | 结论 |
|---|---|---|
| Q1 | 已有"模式"开关的先例吗？ | 有：`self_evolution_mode`（`config.rs:674`）。它在 `chat_completion` 里被冻结进 `LlmTurn.config`（`llm_complete.rs:612`，`turn/mod.rs:104`），`build_turn_tools` / `execute_tool` / `agents/helper` 都从 `&AppConfig` 读它 —— `plan_mode` 走同一条路，不新增参数。 |
| Q2 | 工具是怎么下发的？ | `llm_complete/engine.rs:1112 build_turn_tools` → `tools::get_all_tools(&config.effective_tools(), …)`（`tools/schema.rs:43`）→ 追加 `skill_read` / `use_skill` / MCP / 插件 / `call_subagent` / `agent_admin` / `background_task` → 返回。调用点 `engine.rs:3515`。 |
| Q3 | 工具在哪里执行、哪里能拦？ | `use_skill` 在 `engine.rs:2426` 单独处理；其余都进 `run_tool_call`（`tool_call.rs:42`，先路由 background / `call_subagent` / `agent_admin` / MCP / mission 工具）→ `tools::execute_tool`（`tools/execute/mod.rs:319`，`file_actions` / `run_shell` 在 385/400 早返，其余 match）。子代理走 `agents/helper.rs` 的 `execute_tool`。所以**拦两处**：`run_tool_call` 顶部 + `execute_tool` 顶部。 |
| Q4 | 已有"只读动作"清单？ | 有：`tools/batch.rs:34` `READ_ONLY_FILE_ACTIONS = ["read","list","search","diff"]`；前端镜像 `src/toolKinds.ts` 的 `FILE_ACTION_KINDS`。直接复用同一份语义。 |
| Q5 | 理清需求有现成机制吗？ | 有：`todos` 的 `ask` 动作（`tools/todos.rs:651` 起，`TodoAskPanel` + `TurnGate`，1–8 道带选项的问题，阻塞本轮等用户答）。plan 模式把它作为**唯一**的需求澄清方式（允许 `todos` 的 `list` / `ask`）。 |
| Q6 | 遮罩弹窗的现成样式？ | 有：标题栏「Markdown 编辑」的全屏 overlay（`App.tsx:7498-7560`，`App.css:4125-4244`；左 textarea 右 `MarkdownPreview` 双栏，懒加载组件）。新弹窗复用同一布局语言，尺寸改成带 scrim 的居中弹窗（"遮罩弹窗"），桌面端双栏、窄屏单栏。 |
| Q7 | 会话级持久状态放哪？ | `session_meta` 表（建表 `db/mod.rs:298`，懒 `ALTER` 在 310/319/328）。已有 `get_session_model`（`db/history.rs:1717`）/`get_sub_workspace` 的读写模式，fork 时 `copy_*`（`db/history.rs:1566-1572`）；前端在会话切换时读（`App.tsx:3189`、`App.tsx:3210`）。加一列 `plan_mode INTEGER NOT NULL DEFAULT 0` + 三个 helper。 |
| Q8 | 自动发下一条消息怎么做？ | 有：`pendingAutoPrompts` 队列 + 消费 effect（`App.tsx:5665`），定时器恢复与 `ResumeStrip`（`App.tsx:7430`）都走它；`sendMessage(overrideText)` 识别为 autoResume（跳过 `@` 解析 / 跟随底部 / 拟人计数）。反馈消息与「开始实施」提示都排进这个队列。 |
| Q9 | 有"悄悄写盘"的地方会破功吗？ | 有：`record_turn_conclusion`（`engine.rs:1846`）在轮末把像结论的回答自动写进 `memory`；`run_chat_turn` 的 `orchestration_mode`（`engine.rs:3224`）会派子代理（子代理有写工具）。两处都要在 plan 模式下关掉。压缩摘要 / turn trace 是内部记账，不算"写"。 |
| Q10 | diff 用什么算？ | `diffy` crate 已在用：`file_actions.rs:1195 build_file_diff`（`diffy::DiffOptions::new().set_context_len(n).set_original_filename(..).set_modified_filename(..).create_patch(old,new)`），hunk 头天然带旧/新行号 —— 正好是"修改的位置"。 |
| Q11 | 后端→前端事件怎么加？ | `events.rs` 集中定义常量 + payload struct（如 `MARKDOWN_EDIT_OPEN` 549 行），`events::emit` 发出，前端 `listen<T>(...)`（如 `App.tsx:2938`）。 |
| Q12 | 内置文件落盘先例？ | 有：`manuals.rs:190` —— 内容在 Rust 里（`prompt.rs`），按指纹头刷新、不覆盖 `pinned`、备份 `.bak.N`。plan-mode 的技能正文照这个思路，但**模式指令来自二进制**，文件只是可见的副本。 |

---

## 1. 用户旅程（目标形态）

```
用户点输入栏「计划模式」toggle（本会话）
        │
        ▼
用户发需求 ──► 模型只读调研（file_actions/memory/todos list/history_recall/…）
        │
        ├─ 有歧义 ──► todos ask（1–8 道选择题）──► 用户答 ──► 继续
        │
        ▼
模型调用 plan 工具（整篇 markdown）──► 写 .data/plans/<sid>.md（旧版留 .bak.N）
        │                              并发 plan-updated
        ▼
输入区上方出现细条：`计划 · 第 1 版 · 42 行        打开计划`
        │
        ▼
用户点「打开计划」──► 遮罩弹窗（左 textarea / 右 MarkdownPreview）
        │  改完点「提交修改并反馈」
        ▼
后端比对 old→new：unified diff（行号 + 增删）写回文件，返回 diff
        │
        ▼
前端自动发出用户消息：[计划修改反馈] + diff（走 pendingAutoPrompts）
        │
        ▼
模型按 diff 调 plan 工具重写**整份**计划 ──► 回到「细条出现」（循环）
        │
        ▼
用户点「开始实施」──► 先保存弹窗里的改动 → 关闭本会话计划模式 →
                      自动发出 [开始实施] 提示 ──► 模型带着完整工具按计划实施
```

---

## 2. 设计决定（已拟定，供你审）

### 2.1 模式状态：会话级，存 `session_meta.plan_mode`

- `db/mod.rs`：在现有懒 `ALTER` 旁边加
  `ALTER TABLE session_meta ADD COLUMN plan_mode INTEGER NOT NULL DEFAULT 0`。
- `db/history.rs`：`get_session_plan_mode(db, sid) -> bool`、`set_session_plan_mode(db, sid, on)`、
  `copy_plan_mode(db, from, to)`（fork 时复制，位置同 `copy_session_model`，`db/history.rs:1570` 旁）。
- `AppConfig` 新增 `plan_mode: bool`（`#[serde(default, skip_serializing)]`）——**只活在冻结的本轮副本里**：
  `llm_complete.rs:612` 克隆 config 之后立刻
  `config.plan_mode = db::get_session_plan_mode(...)`；不落 `config.json`（`get_config` 看不到它，
  Settings 保存也不会写它），会话表才是唯一真相。
- fork（`ipc/history.rs::fork_session`）：除复制标志外，把 `.data/plans/<from>.md` 拷成 `<to>.md`（文件存在才拷）。

### 2.2 只读执行：三层都上

**L1 下发层**（`engine.rs::build_turn_tools` 早退分支，`config.plan_mode` 时）：

- 不再调用 `get_all_tools(effective_tools)`，而是固定只读集（**不依赖 Tools 面板的选择**，
  否则用户没开 `file_actions` 时模式形同虚设）：
  - `file_actions`（`action` 枚举裁成 `read / list / search / diff`）
  - `memory`（枚举裁成 `get / list / search`）
  - `todos`（枚举裁成 `list / ask` —— `ask` 是需求澄清的正门）
  - `history_recall`、`session_activity`（裁成 `list / check / recent`）、`calculator`、`skill_read`
  - `use_skill`（有技能时，照旧）——加载技能说明不算写
  - **新增 `plan` 工具**（见 2.3）
- 不列 MCP 工具（整个 MCP 列表跳过）、插件工具、`call_subagent`、`agent_admin`、`mcp_self`、
  `background_task`、`run_shell`、`timer_*`。
- 文档字符串补一行 "Plan mode: read-only actions only."，移动端看不到别的写路径。

**L2 分派层**（真调用的兜底，手写 tool_call / 子代理 / 后台都能拦）：

- `plan::refusal(name, args) -> Option<String>` 一张表：
  - 允许：上列工具 + 上列动作；`use_skill` / `skill_read` / `calculator` / `history_recall`；
  - 拒绝：`file_actions` 的 `write/patch/mkdir/rename/move/delete`、`memory` 的 `add/delete/consolidate`、
    `todos` 的 `add/update_status/clear_completed/archive`、`session_activity` 的 `send`、
    `run_shell`、`timer_set/cancel`、`background_task`、`call_subagent`、`agent_admin`、`mcp_self`、
    `skill_merge`、`plugin` / `plugin_*`、任何 MCP 工具、以及**非 plan 模式下的** `plan` 工具。
  - 拒绝文案统一：`Error: plan mode is read-only — \`<name>\` … 只允许读（文件/目录/记忆/todos）与 plan 工具写计划文件；等用户确认后再实施。`
- 两处调用同一个函数：`run_tool_call` 顶部（`tool_call.rs:42` 之后）与 `execute_tool` 顶部
  （`tools/execute/mod.rs:319` 解析完参数之后）。`use_skill`（`engine.rs:2426`）放行。
- 背景路由条件 `config.background_tools && …` 加 `&& !config.plan_mode`（plan 模式没有后台任务）。

**L3 副作用收尾**：

- `record_turn_conclusion`：`config.plan_mode` 直接返回（不自动写 memory）。
- `run_chat_turn`：`config.plan_mode` 时 `orchestration_mode = Off`（不跑自动规划 / 子代理任务）。

### 2.3 `plan` 工具与计划文件

- 文件：`<workspace>/.data/plans/<session_id>.md`（`workspace::validate_session_id` 校验路径段，
  新 helper `plan::session_plan_path`；目录 `<workspace>/.data/plans` 新建 `plan_root` 并在
  `ensure_data_layout` 建好）。
- 版本：每次覆写前把旧内容备份成 `.bak.N`（同 `file_actions::next_backup_path` 的命名），
  **revision = 已有 `.bak.N` 数 + 1**；写用 `workspace::write_atomic`。
- `plan` 工具（schema 在 `plan.rs`）：
  - `content`（必填，string）：**完整**计划 Markdown（整篇，不是 diff）。
  - 返回：`Plan saved to .data/plans/<sid>.md (revision N, L lines). 用户会在弹窗里审阅/修改，修改会以
    [plan edit feedback] 的 diff 消息回来 —— 现在停下，简短告诉用户计划已就绪，等待反馈，不要实施。`
  - 写盘后 `events::emit(PLAN_UPDATED, PlanUpdated { session_id, path, revision, lines, updated_at_ms })`。
- 存在 `plan_mode` 时它是唯一允许的写；不在 plan 模式被拒绝（见 2.2 的拒绝表）。
- `tools/outcome.rs::call_label` 加一臂（`plan · N 行`，可选）；`src/toolKinds.ts` 的
  `TOOL_KINDS` 加 `plan: { kind: "plan", icon: faListCheck }`（"plan" 这一 kind 已存在）。

### 2.4 内置技能 `plan-mode`

- 正文在 Rust：`prompt.rs::plan_mode_skill()`（skill 形态：frontmatter 的 name/description + 正文），
  内容是模型要遵守的**工作流**：
  1. **先理清需求**：只读调研（文件/目录/记忆/todos list/history_recall/session_activity）；
     有实质歧义就调 `todos` 的 `ask`（1–8 题，给选项，一题一个决定）；能自己查到的不要问；
  2. **写计划文件**：调 `plan` 工具交整篇 markdown —— 目标、已核实的事实（路径 + 行号）、
     编号步骤（改哪里、怎么验证）、风险与待定项、验收清单；每步要具体到"不用再决策"；
     聊天里只说一两句，计划正文在文件里；
  3. **按反馈修订**：用户的编辑以 `[计划修改反馈]` + unified diff 回来 → 把 diff 当需求变更，
     整合成**新的完整计划**再调 `plan`（不交 diff）；保留用户没碰的部分；
  4. **确认后才实施**：只有用户点「开始实施」或明说要实施，模式关闭、写工具回来，先读计划文件再逐步执行；
  5. **红线**：不要尝试写文件/跑 shell/改 memory/todos/派子代理 —— 计划模式下它们被拒绝。
- 注入点：`build_prompt_bundle`（`engine.rs:55`）在 `config.plan_mode` 时把 `plan_mode_skill()`
  追加进 `system_content`（放在 skills 列表之后、self-evolution 之前；带 `.data/plans/<sid>.md` 路径）。
  **不进 `activated_skills`**（不写 `loaded_skills`）——否则退出模式后指令还会被钉在上下文里。
- 文本稳定（同一模式下的每一轮字节一致），不破坏前缀缓存。
- 另：把同一份定义首次落盘到 `<workspace>/.data/skills/plan-mode/skill.md`（只创建、不覆盖，
  `skills.status` 里是新条目=默认不启用），技法照 `manuals.rs`。**模式不依赖这份文件**
  （文件被删/被改，模式仍用二进制里的正文）。见 §5 待拍板 1。

### 2.5 前端遮罩弹窗与反馈闭环

新 IPC（`ipc/plan.rs`，转发到 `plan.rs`；`ipc/mod.rs` + `lib.rs` 的 handler 表登记）：

| 命令 | 入参 | 返回 |
|---|---|---|
| `get_session_plan_mode` | `session_id` | `bool` |
| `set_session_plan_mode` | `session_id, enabled` | `bool` |
| `get_plan` | `session_id` | `Option<PlanView{path,content,revision,lines,updated_at_ms}>` |
| `plan_save_edit` | `session_id, content` | `PlanEditOutcome{changed,path,revision,lines,diff,diff_truncated}` |

- `plan_save_edit`：读盘上旧内容 → 若 `old == new` 则 `changed:false`（不写盘、不产生消息）；
  否则先算 unified diff（`diffy`，上下文 **3** 行，头标 `old (第 N 版)` / `new (用户修改)`），
  超长截断（上限配置，见 §5 待拍板 3）并在尾部注明"diff 已截断，模型应读计划文件取全文"，
  然后备份旧版 + 写新内容，返回 outcome。
- `plan-updated` 事件（`events.rs::PLAN_UPDATED = "plan-updated"`，payload `PlanUpdated`）：
  模型每次 `plan` 写盘都会发，前端刷新细条（模态打开期间不自动改用户的编辑框）。

前端文件：

- `src/types/plan.ts`（`PlanView` / `PlanEditOutcome` / `PlanUpdated`）+ `src/types.ts` barrel 一行。
- `src/api/plan.ts`（4 个 invoke 包装）+ `src/api.ts` barrel 一行。
- `src/components/PlanReviewModal.tsx` + `PlanReviewModal.css`：
  - 遮罩 = `rgba(128,128,128,.65)` + `backdrop-filter: blur(var(--glass-blur-scrim))`；
    卡片 = `--c-surface` + 1px `--c-border-i` + 4px 圆角、无阴影、不透明（`interface-design.md` → Overlays and popups）。
    宽度 `min(1080px, 92vw)`、高度 `min(78vh, …)`，`Portal` 挂 body；
  - 头部：标题（`计划 · 第 N 版`）、路径（mono、省略号）、右对齐动作组：
    `关闭`（次按钮）、`开始实施`（tinted action）、`提交修改并反馈`（**唯一 accent** 的主按钮）；
  - 主体：双栏 —— 左 `textarea`（等宽，同 markdown editor 的 `.markdown-editor-textarea` 样式），
    右 `MarkdownPreview`（懒加载）；`< 980px` 折成单栏；Esc 关闭（有未提交改动时先不关，提示）；
  - 状态行：保存中 / 已保存 / 无改动 / 失败信息；本轮仍在流式时禁用提交与实施并给出一行原因；
  - props：`{ view, busy, onSubmit(content), onImplement(content), onClose }`（IPC 与发送在 App）。
- `src/App.tsx`：
  - state：`planMode`、`planView: PlanView | null`、`planReviewOpen`、`planBusy`；
  - 会话切换 effect（挨着 `App.tsx:3210` 的 sub-workspace effect）：`getSessionPlanMode` + `getPlan`；
  - 轮次结束（`streaming` 假）重取 `getPlan`；`listen<PlanUpdated>("plan-updated")` 命中当前会话即刷新；
  - 输入栏 `composer-controls`（`App.tsx:8359`）在 `ModelSelect` 左边加模式按钮：
    `aria-pressed`，icon（`faListCheck`）+ 文字；激活态用 accent 文本；title 说明只读约束；
    streaming 时仍可切（只影响下一轮，本轮 config 已冻结）—— title 里写明；
  - 细条（放 `input-area` 里、`ResumeStrip`（`App.tsx:8107`）旁边）：有 `planView` 时显示
    `计划 · 第 N 版 · L 行` + 「打开计划」；配方沿用 `.resume-strip`（hairline、12.5px muted、无填充）；
  - `submitPlanEdit(content)`：`planSaveEdit` → 刷新 `planView` → 关弹窗 → 若 `changed && diff`，
    往 `pendingAutoPrompts` 排一条（i18n 文案 + diff），聊天记录里就是一条用户消息；
  - `implementPlan(content)`：`planSaveEdit`（保存未提交改动）→ `setSessionPlanMode(false)` →
    `setPlanMode(false)` → 关弹窗 → 排 `[开始实施]` 提示（含计划路径与版号）；
  - 模板（`en.ts` / `zh-CN.ts` 两份都要加）：`app.planMode.toggle / toggleTitle / strip / open /
    modalTitle / submit / submitTitle / submitDisabled / implement / implementTitle / unchanged /
    loadFailed / saving / feedbackMessage / implementPrompt / streamingLock / aria`。
- `src/toolKinds.ts`：`TOOL_KINDS.plan` 一行（见 2.3）。

### 2.6 明确的边界（不做的事）

- 模式默认关；**每会话独立**，不写 `config.json`，不影响其它会话与任何普通流程。
- 计划文件不进备份（与 `todos` 同属会话级产物；`backup.rs` 的 `workspace_backup_dirs` 不动）。
- 内部记账（压缩摘要写 `session_summaries`、turn trace、`interaction_log`）不受只读约束 —— 那是
  本轮机制自身的状态，不是对工作区的写。
- 不改 `CHANGELOG.md`（由 commit message 生成）；新功能按你的偏好提交在 `feat/plan-mode` 分支。

---

## 3. 批次（可分别验收）

### 批次 1 · Rust 核心（`src-tauri/`）

| 文件 | 改动 |
|---|---|
| `src-tauri/src/plan.rs`（新） | `PLAN_TOOL_NAME`；`plan_root` / `session_plan_path` / `read_plan` / `write_plan`（备份+.bak.N）；`edit_feedback(old,new,context,max_chars) -> Option<PlanDiff>`（diffy）；`PlanView` / `PlanEditOutcome` / `PlanDiff`；`handle_plan_tool(app,args,workspace,session_id)`（写盘 + emit `plan-updated`）；`prompt_block(workspace, session_id)`；`skill_markdown()`（frontmatter+正文）；`ensure_builtin_skill(workspace)`；`refusal(name,args) -> Option<String>`（§2.2 L2 的表）；`plan_mode_tools(memory_hint) -> Vec<Value>`（固定只读集 + 裁 action 枚举 + `plan` 工具 schema）；单测。 |
| `src-tauri/src/config.rs` | `AppConfig` 加 `#[serde(default, skip_serializing)] pub plan_mode: bool`（默认 false，注释写明 runtime-only）；若采纳待拍板 3：`plan_feedback_max_chars: Option<u32>`、`plan_diff_context_lines: Option<u32>` 两个设置项。 |
| `src-tauri/src/db/mod.rs` | `session_meta` 懒 `ALTER … plan_mode INTEGER NOT NULL DEFAULT 0`；`verify_schema` 视需要补列。 |
| `src-tauri/src/db/history.rs` | `get_session_plan_mode` / `set_session_plan_mode` / `copy_plan_mode`；fork 事务里调 `copy_plan_mode`。 |
| `src-tauri/src/workspace.rs` | `plans_root` / `session_plan_path` 一族（或放在 `plan.rs`，只用 `data_root`）；`ensure_data_layout` 建 `plans` 目录；`validate_session_id` 复用。 |
| `src-tauri/src/events.rs` | `PLAN_UPDATED` 常量 + `PlanUpdated` payload struct。 |
| `src-tauri/src/llm_complete.rs` | `chat_completion` 克隆 config 后按 `session_meta.plan_mode` 设 `config.plan_mode`。 |
| `src-tauri/src/llm_complete/engine.rs` | `build_prompt_bundle`：`config.plan_mode` 时追加 `plan::prompt_block(...)`；`build_turn_tools`：`config.plan_mode` 早退分支（`plan_mode_tools` + `skill_read`/`use_skill`；不碰 MCP/plugin/子代理/agent_admin/background）；`run_chat_turn`：`plan_mode` 强制 `OrchestrationMode::Off`；`record_turn_conclusion`：`plan_mode` 直接返回。 |
| `src-tauri/src/llm_complete/tool_call.rs` | `run_tool_call` 顶部按 `config.plan_mode` 调 `plan::refusal`；background 路由条件加 `&& !config.plan_mode`。 |
| `src-tauri/src/tools/execute/mod.rs` | `execute_tool` 顶部同样拦一道；加 `"plan"` 分支（要求 `config.plan_mode`）→ `plan::handle_plan_tool`。 |
| `src-tauri/src/tools/outcome.rs` | `call_label` 的 `plan` 行（`plan · N 行`，可选）。 |
| `src-tauri/src/ipc/plan.rs`（新） + `ipc/mod.rs` + `lib.rs` | 4 个命令（§2.5 表）与 handler 注册；`ipc/history.rs::fork_session` 里复制计划文件。 |
| `src-tauri/src/lib.rs` | `mod plan;` + 启动时 `plan::ensure_builtin_skill`（放 `ensure_workspace_data_layout` 旁，best-effort 记日志）。 |

测试（同批写，随 `cargo test` 跑）：

- `plan_path_rejects_traversal_and_bad_ids`；
- `write_plan_backs_up_and_bumps_revision`（两次写 → 第二版 revision=2，`.bak.1` 是旧文）；
- `edit_feedback_marks_positions_and_content`（改/增/删 → diff 含 `@@` 行号与 `+`/`-` 行；相同内容 → None；超限截断带提示）；
- `plan_mode_refusal_table`（覆盖 §2.2 L2 的允许/拒绝两列，含 MCP 名 `f_<hash>_x`、`plugin_x`、非 plan 模式的 `plan`）；
- `plan_mode_payload_is_read_only_and_has_the_plan_tool`（含 `run_shell`/`self_evolution`/agents 的 config 下仍只出只读集 + `plan`；`file_actions.action.enum` 只有 4 个只读值）；
- db 侧：`session_plan_mode_defaults_off_and_round_trips`、`fork_copies_plan_mode`。

### 批次 2 · 前端（`src/`）

| 文件 | 改动 |
|---|---|
| `src/types/plan.ts`（新）+ `src/types.ts` | 三个类型 + barrel 一行。 |
| `src/api/plan.ts`（新）+ `src/api.ts` | 4 个包装 + barrel 一行。 |
| `src/components/PlanReviewModal.tsx` / `.css`（新） | §2.5 的遮罩弹窗；样式只用 token（无 literal 颜色 / blur）。 |
| `src/App.tsx` | state + 会话切换/轮末/事件三处刷新 + toggle 按钮（`composer-controls`）+ 细条（`input-area`）+ 两个 handler（排 `pendingAutoPrompts`）+ `lazy()` 挂载 `PlanReviewModal`。 |
| `src/App.css` | `.plan-strip`（挨着 `.resume-strip`，同配方）+ 模式按钮的激活态。 |
| `src/i18n/messages/{en,zh-CN}.ts` | `app.planMode.*` 全套；两条模板 `feedbackMessage` / `implementPrompt`。 |
| `src/toolKinds.ts` | `plan` 行的 kind/icon。 |

前端测试（vitest，纯函数才进）：若把反馈消息拼装抽成 `src/planFeedback.ts`（模板 + 参数 → 字符串）则补
`src/planFeedback.test.ts`（含 diff 截断提示）；否则不新增。

### 批次 3 · 文档

- `docs/agents/modules.md`：新文件归位（`plan.rs`、`ipc/plan.rs`、`PlanReviewModal`、`api/plan.ts`）。
- `docs/agents/turn-policy.md`：新增一小节「Plan mode —— 只读工具集、`plan` 工具、`todos ask` 澄清、拒绝表」。
- `docs/agents/architecture.md`：`.data/plans/` 运行时布局 + `plan-updated` 事件 + `ipc/plan`。
- `docs/agents/interface-design.md`：Composer 区补模式按钮；Overlays 区补 "Plan review overlay"。
- `docs/agents/change-log.md`：顶部一行（日期 · 改动 · 模块 · Why）。
- `docs/wiki/{zh,en}/{tools-overview,interface-and-chat}.md`：各一小段（模式按钮 + 弹窗 + 只读）。
- `AGENTS.md`：若只读规则算"Always true"，在 Always true 添一行指向 turn-policy（否则只动 docs map 不改）。

---

## 4. 验证

1. `cargo check --manifest-path src-tauri/Cargo.toml`（先按 `rust-verification-gate` 的坑检查：
   `tauri dev` 占着 `target/` 会 LNK1104）。
2. `cargo test --manifest-path src-tauri/Cargo.toml`（新增的 plan/db 用例全绿；既有 1179+ 不回归）。
3. `npx tsc --noEmit && npx vite build`（**不要** `npm run build`，它先跑 `sync-version:git-tag`）。
4. `npm test`（vitest；新增用例）。
5. 手工演练：新会话开计划模式 → 提一个有歧义的需求 → 确认收到 `todos ask` 表单 →
   答完拿到 `plan` 工具写出的 `.data/plans/<sid>.md` + 细条 → 打开弹窗改两处 → 提交 →
   聊天里出现 `[计划修改反馈]` + diff → 模型重写整份计划（revision 2）→
   再开弹窗点「开始实施」→ 模式自动关闭、写工具恢复、模型按计划改代码 →
   顺带验：plan 模式下 `run_shell`/写文件/`memory add`/`todos add` 均被拒（工具列表与分派两层），
   非 plan 模式下 `plan` 工具被拒。

---

## 5. 待你拍板（4 个）

1. **内置技能要不要落盘一份到 `.data/skills/plan-mode/skill.md`？**
   推荐：**要**（只创建不覆盖、默认不启用、面板可见；模式指令本身来自二进制，不依赖它）。
   备选：只在二进制里，技能面板看不到。
2. **只读工具集**：推荐**固定只读集**（file_actions/memory/todos/history_recall/session_activity/calculator/skill_read/use_skill + plan），
   不看 Tools 面板；备选：Tools 面板已启用工具 ∩ 只读（没开 file_actions 时模式没有文件可读）。
3. **两个默认值是否做成 Settings → 高级 的配置项**（遵守你「默认值进配置」的偏好）：
   `plan_feedback_max_chars`（默认 12000）、`plan_diff_context_lines`（默认 3）；
   备选：作为 `plan.rs` 常量并在文档里注明。另：`run_shell`/MCP/子代理在 plan 模式一律禁用（推荐，已写入 2.2）。
4. **「开始实施」的行为**：推荐**保存改动 + 关模式 + 自动发出实施提示**（一键到底）；
   备选：只把提示词填进输入框，等用户自己按发送。

确认（或改完这份文件）之后，我按 §3 的批次在 `feat/plan-mode` 分支上实施。
