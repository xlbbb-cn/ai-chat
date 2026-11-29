# 提示词优化评审：缓存、预算与去重

评审对象：本仓库面向模型的全部提示词面 —— 每轮系统提示的策略块（`llm_complete/engine.rs`）、自演进块
（`skills.rs`）、工具 schema 描述（`tools/schema.rs`、`plugins/tool.rs`、`tools/*.rs`）、子智能体静态提示
（`agents/helper.rs`、`agents/mission.rs`）、一次性调用（planner / selector / supervisor / 摘要 / 演进维护）
和手册正文（`manuals.rs` 派生文件）。

前提约束（本轮的第一优先级）：**命中前缀缓存**。一次 re-prefill 的代价约是 cache hit 的 10 倍，所以
"稳定但略长"优于"短但每轮变"；任何放进提示词中间的动态内容，代价不只是它自己，而是它**之后**的全部内容。

上一份评审 `docs/prompt-sinking-review.md` 处理的是"哪些话该由代码判定"，本轮处理的是"哪些话该删、该挪、该只在需要时才出现"。

---

## 0. 结论

1. **最大的提示词面是工具 schema，不是系统提示。** schema 的 description 文本实测 **≈19.6k 字符**（约 5k tokens），
   每轮策略块常规模式 **≈4.1k**、自演进模式再 +3.6k。基线请求 ≈24k 字符。
2. **最有效的一步不是删字，是排序。** 改动前，`<agent-selection>`、declined 提示、explicit-invocation 三段按轮变化的文本
   都拼在系统提示里，而系统提示后面还有技能上下文、会话摘要和整段历史 —— 它们每轮都跟着作废，缓存收益为零。
3. 收益排序：**把 per-turn 文本搬到 tail（一次修好全部缓存）> 子智能体按工具裁剪（−2.5k/任务）> schema 去重（−3k/请求）> 字句级瘦身**。

---

## 1. 实测预算

| 面 | 位置 | 字符 |
|---|---|---|
| 工具 schema description | `schema.rs` 10.3k + `plugins/tool.rs` 2.4k + `mcp_self.rs` 1.9k + `experience.rs` 1.2k + `mbus`/`skill_admin`/`agent_admin` 2.1k + `engine.rs` 1.3k | **≈19.6k** |
| 每轮策略块 | batching 343 / skills 列表 / scripts 列表（可变）/ figures 指针 / env 100 / agents 871 / memory 424 / timer 550 / todos 1551 | ≈4.1k |
| 自演进主体 | `skills.rs` + manuals 指针 302 | ≈3.9k |
| 一次性调用 | planner 3.0k / selector 1.1k / supervisor 1.0k / 摘要 1.6k / 演进维护 8.4k | 按次 |

---

## 2. 发现

### A 类：缓存（本轮最高优先）

| # | 现状 | 处理 |
|---|---|---|
| A1 | `<agent-selection>`（`engine.rs`，agents 块内）每轮随选择器变化 | 移出系统提示，作为 `CONTEXT_TURN_MARKER` 尾块 |
| A2 | "This request was judged to need no sub-agents" 每轮可能变化 | 同上（`render_agent_pick` 的 declined 分支） |
| A3 | explicit-invocation 语法说明按"最新用户消息是否包含 `{tool:}`"开关 | 同上，尾块里按需出现 |
| A4 | `advertised_agents` 被选择器**收窄**成当轮选中的那几个 → agents 块每轮变化 | 改为稳定花名册（全部启用，按 `id` 排序）；picks 走 A1 |
| A5 | scripts 列表、技能列表、手册指针的稳定性 | 已确定（`scripts::list` 排序、`skill_ids` 保序、pointer 常量），无需改 |

结论：系统提示（+ 技能上下文 + 摘要 + 历史）现在只随**配置/工作区/会话**变化，不随轮变化。

### B 类：去重与瘦身

| # | 现状 | 处理 |
|---|---|---|
| B4 | `[WAIT_EVT]` 规则在 `WAIT_EVT_TIMER` / `WAIT_EVT_PLAIN` 常量、TODOS 块、goal-loop nudge 三处各说一遍 | TODOS 块只留一句指向 nudge，全文只保留在 nudge |
| B1 | `plugin` 描述把 7 个 action 逐条讲了一遍，与 `action` 参数的 enum 描述逐字重复 | 描述只留链路语义 + "start with `list`, the `action` parameter says the rest"，约 −0.9k |
| B2 | `file_actions` 描述 2.4k 复述 `tools/paths.rs` 已硬拒的路径边界 | 实测否：tool 描述本身只有两行（`./...` 写法、外部路径被拒），2.4k 全是各参数的**点处**说明。不改 |
| B3 | `memory` 描述 2.2k 与 MEMORY 策略块重复 scope 语义 | 已落地：策略块删掉 scope 映射与 evolution 提示（schema 每轮都发同一套），只留只有它能说的那句"定论就在结束前 add" |
| B5 | planner 提示词用散文和 JSON 骨架各讲一遍字段 | 实测否：散文讲**何时**用 `cwd` / `images` / `params`（决策规则），骨架讲形状，职能不同。不改 |

### C 类：该下沉但仍靠提示词兜底

| # | 现状 | 判定 |
|---|---|---|
| C1 | `patch` 消费 `file_locks` 的读记录（`file_actions.rs` 的 `has_read` + 40 行 `head_preview` + 补记读记录让重试通过） | **已存在**，上一轮评审的 B3 已落地，本轮核实 |
| C2 | `mcp_self write` / `agent_admin save` 不校验对应手册本会话读过（`has_read` 全仓只有 `patch` 一处在用） | 已落地：`manuals::require_read` + `file_locks.has_read`，在两个分发点各拦一次，未读就返回 "read `.data/manuals/…` first"；`skill_merge` 属维护回合、提示词已写死规则，且它自己就是唯一改 `skill.md` 的路径，不加门 |
| C3 | 手册共享的 `PYTHON_SECTION`（3.4k）+ `PLUGIN_PORTABILITY_SECTION`（2.0k）被复制进 3 本手册 | 已落地：抽成 `python-and-portability.md`（`Manual::PythonPortability`，不进入 pointer 块、随三本手册一起 seed），三本手册改为一行指针 |

---

## 3. 不改的部分（明确判断）

- planner / selector / supervisor / 摘要 / 演进维护：一次性调用，按质量而非预算取舍，字数是投资。
- 提示词保持英文：回复语言由用户消息决定，与提示词语言无关；改成中文只会给非中文模型白增 token。
- 手册 pointer 的"按需读"设计：常驻成本为零，是这套提示词体系里最省的一块。

---

## 4. 进度

| 项 | 状态 |
|---|---|
| A1–A4 + `CONTEXT_TURN_MARKER` | 已落地 |
| B4（`[WAIT_EVT]` 去重） | 已落地 |
| B1（`plugin` 描述去重） | 已落地 |
| 子智能体按工具裁剪自演进块（§3 之外的一条，见下） | 已落地 |
| B3（`memory` 块去重） | 已落地 |
| B2 / B5 | 实测后判定不改（见 §2） |
| C2（手册读取门） | 已落地：`mcp_self write`、`agent_admin save` |
| C3（共享 Python 段拆分） | 已落地：`python-and-portability.md` |
| 单测 | `render_agent_pick`（tail 渲染）、`self_evolution_prompt`（按工具裁剪）、`authoring_gate_needs_a_read_in_this_session`（读取门）、`the_shared_language_manual_is_seeded_beside_the_authoring_ones`（共享段拆分） |

**额外一条（本轮实测发现）**：`skills::self_evolution_prompt` 对每个子智能体无条件追加经验包（1.2k）+
evolution memory + trust calibration（1.3k），无论该 agent 有没有 `memory` / `experience` 工具；而 `memory`
策略块本身是按工具开关的。现在签名收 `tools: &[String]`，缺工具就整段不出现，`experience store described
below` 这类悬空指针也跟着消失——只带 `file_actions` + `run_shell` 的子智能体每次任务省 ≈2.5k 字符。

验收：`cargo check` + `cargo test --manifest-path src-tauri/Cargo.toml`。
缓存效果无单测可断言（取决于 provider），但结构上可断言：同一配置两次组装的系统提示字节一致，
per-turn 文本只出现在 tail。
