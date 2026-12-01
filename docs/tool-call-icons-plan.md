# 工具行图标：类别色 + 状态色 计划

> 目标：`ToolCallGroup` 的信息区（折叠标题 + 展开的每一行）不再只有 `[Tool] 文字 + 一个 6px 状态点`，
> 而是**左边一个彩色类别图标、右边一个状态标记**，颜色互相区分；同一套语言铺到后台任务组、
> 任务面板和 Tools 面板列表。
>
> 不用 emoji：`src/icons.ts` 开头已经把这笔账记下了——`📄` / `✕` 这类字形由各平台自己的
> 字体（Apple Color Emoji / Segoe UI Emoji / Noto Color Emoji）绘制，同一按钮在 macOS、
> Windows、Linux 上长得不一样，字号也会跳。Font Awesome 是内联 SVG，几何处处一致。
>
> 已定的三个方向（用户选择）：
> 1. 图标既分类别又分状态；
> 2. 新增 `--c-kind-*` 色相 token 家族（亮/暗各一套，三代调色板共用），同步改 `docs/DESIGN.md`；
> 3. 范围 = 工具卡 + 后台任务组 + 任务面板 / Tools 面板，全套统一。

---

## 0. 判据

| # | 问题 | 结论 |
|---|---|---|
| Q1 | 能用 emoji 吗？ | **不能**。`src/icons.ts:1-15` 已写明理由；emoji 也没有"颜色的语义"，同一 emoji 在不同平台是不同色号。 |
| Q2 | 不能只给现有文字上色吗？ | 不能。`docs/DESIGN.md` 的元数据规则是「never a pill, never a fill, never the accent」；一行里再出现一个有颜色的**词**，会和右侧状态色抢注意力，也扫不出来。图标是唯一能在 12px 行高里承载"颜色 + 语义"的槽位。 |
| Q3 | 现有 token 够不够？ | 不够。今天只有 `--c-accent(-text)` + `--c-danger` / `--c-success` / `--c-warning`，共 4 个色相，其中 3 个是**状态**语义（`docs/DESIGN.md` 的 *Accent and semantic states*）。九个类别至少需要再有 5-6 个色相（§2.2 实测：六个是本项目底色的上限）。 |
| Q4 | 前端知道这一行是哪个工具吗？ | **不知道**。`ToolCallEntry`（`src/types.ts:1`）没有工具名字段；行只有一句 `description`（例如 `read src/a.ts`），工具名只在**结算后**的 `outcome.tool` 里出现。要在行刚出现时就知道类别，必须让 Rust 把工具名随事件发出来。 |
| Q5 | 现有状态够用吗？ | 不够。`status` 只有 `running / done / error / skipped`：排队中的调用现在被画成"运行中"，被守卫拦下的调用被画成**红色失败**（`engine.rs:1440-1462` 发 `ok:false`，前端只知道"失败"），等待确认的调用没有任何状态。 |
| Q6 | 会不会破坏 "one accent"？ | 会碰到边界，必须先在规范里立规矩再加值。定性：**类别色是功能色**（编码"这一步动了什么"），和 `docs/DESIGN.md` 已经承认的 "attachment kind"（`FileMentionPopup.css:68` 的三色图标）是同一性质，不是装饰。 |

---

## 1. 现状（三层都缺一点）

| 层 | 位置 | 现状 |
|---|---|---|
| 数据 | `src-tauri/src/events.rs:164` `ToolCall { session_id, call_id, phase, ok, outcome, text }` | 没有工具名。`done` 的 `text` 是 `*run_shell*`，进度行的 `text` 是 `*file_actions · read src/a.ts*`，名字只存在于**文案前缀**里。 |
| 数据 | `src-tauri/src/llm_complete/engine.rs:1478` 每轮开始为每个调用发一条 `*{label}*` | 这是**行创建点**，一行在此刻就是 `running`——即使它排在 barrier 后面还没开始；`blocked` 的调用走另一条分支（`1440`），直接发 `done + ok:false`。 |
| 数据 | `src-tauri/src/llm_complete/engine.rs:1710` 重挂载快照行 | `"agent_name": &call.name`（原始工具名）。**注意**：实时行用的是 `t("app.agents.tool")`（"Tool"/"工具"），快照行用原始名——同一行刷新窗口前后文字不一样，这个不一致顺手修掉。 |
| 渲染 | `src/components/ToolCallGroup.tsx` | `StatusLight`（20-26 行）+ `AgentLabel`；行是 `grid-template-columns: auto 1fr 16px auto`，没有图标列。 |
| 渲染 | `src/components/ToolCallGroup.css:215-247` | `.tool-call-light--running/error/skipped` 三态；`.tool-call-entry-icon` 是 6px 固定槽。 |
| 渲染 | `src/components/BackgroundTaskGroup.tsx` + `.css:167` | 已经有 `.background-entry-icon`（`faSpinner` / `faXmark`，running 时 `--c-accent-text`）——同一件事的第二种画法，正是要统一的对象。 |
| 渲染 | `src/components/ToolsPanel.tsx:14` `AVAILABLE_TOOLS` | 6 个工具，行里只有名字和开关，没有图标。 |
| 渲染 | `src/components/AgentMissionPanel.css:221-250` | 状态 chip 用语义色（running=warning / completed=success / pending=accent）——**这是先例**，类别色要往它旁边站，不替换它。 |

---

## 2. 设计：两条颜色通道，各管一件事

```
[◧ 图标]  [类别名]  description …                   ●  ← 状态标记
   ↑ 类别：字形 + 色相（--c-kind-*）                    ↑ 状态：点/字形 + 语义色
```

- **左边图标**答"这一步动了什么"：读文件 / 写文件 / 搜索 / 终端 / 自己的知识库（记忆 + 技能）/ 待办计时 / 子代理 / 外部工具。
- **右边标记**答"它现在怎么样、怎么结束的"：排队 / 待确认 / 运行 / 完成 / 失败 / 被拦 / 取消 / 跳过。

两条通道分开的关键理由：类别是**静态**信息（10 行的组里有一半行类别相同，颜色成列对齐，一眼看出"这个回合全在读文件"），状态是**动态**信息（随事件变化）。合到一个图标上，两种信息会互相覆盖。

### 2.1 类别表（唯一映射点：新增 `src/toolKinds.ts`）

九个类别，**七个色相**：色相按"这一族动了什么"分组，具体工具靠字形分辨（字形本身已经很清楚，硬塞第八个色相反而谁都认不出——见 §2.2 的测量）。

| kind | 色相 token | 图标（Font Awesome） | 匹配规则（`tool` + `action`） |
|---|---|---|---|
| `read` | `--c-kind-read` | `faFileLines`；`list` → `faFolderOpen`；`diff` → `faCodeBranch` | `file_actions` + `read/list/diff`（**只读动作**，与 `tools/batch.rs` 的 `READ_ONLY_FILE_ACTIONS` 同源） |
| `write` | `--c-kind-write` | `faFilePen`；`patch` → `faPenToSquare`；`delete` → `faTrash`；其余 → `faFileArrowDown` | `file_actions` + `write/patch/rename/move/mkdir/delete` |
| `search` | `--c-kind-search` | `faMagnifyingGlass` | `file_actions` + `search`；任何名字含 `search` 的工具 |
| `exec` | `--c-kind-exec` | `faTerminal`（**新引入**） | `run_shell`、`run_cmd`、`background_task`、serve 进程 |
| `knowledge` | `--c-kind-knowledge` | `faBrain`；`experience` → `faBoxOpen`；`use_skill` → `faWandMagicSparkles`；`skill_read` → `faBookOpen`；`skill_merge` → `faScroll` | `memory`、`experience`、`use_skill`、`skill_read`、`skill_merge`（都是"助手自己的知识库"） |
| `plan` | `--c-kind-plan` | `faListCheck`；timer → `faStopwatch`；calculator → `faCalculator`（**新引入**） | `todos` / `todo_*`、`timer_*`、`calculator` |
| `agent` | `--c-kind-agent` | `faRobot` | `call_subagent`、`add_task` / `update_task_status` / `get_active_tasks` / `mark_mission_accomplished`、`kind` 为 `agent/planner/selector/aggregator` 的行 |
| `external` | `--c-kind-exec`（**同族共用**） | `faPlug`；plugin → `faScrewdriverWrench` | MCP 工具（`mcp_<hash>_<tool>`）、`mcp_self`、`plugin` / `plugin_*` |
| `other` | `--c-muted` | `faCircle` | 兜底（未来工具、`Unknown tool`） |

规则落成纯函数，无 JSX：

```ts
// src/toolKinds.ts
export interface ToolKind { kind: ToolKindId; icon: IconDefinition; }
export function toolKind(tool?: string, action?: string, rowKind?: ToolCallEntry["kind"]): ToolKind;
export function toolKindLabelKey(kind: ToolKindId): MessageKey;   // toolGroup.kind.*
```

MCP 名字是**每个服务器生成的**（`mcp_<hash>_<tool>`），所以顺序必须是：先匹配显式表 → 再匹配前缀（`mcp_`、`plugin_`、`todo_`、`timer_`）→ 再兜底。这条顺序写成单测，别靠"以后有人记得"。

### 2.2 色相 token（6 个新 token × 亮/暗 = 12 个值）

`src/App.css`：`:root`（亮）与 `[data-theme="dark"]`（暗）各一段，**不进三代调色板块**（见 2.5 的例外条款）。下表是**已经用 §6.1 的脚本解过**的一组值（OKLCH 定色，再转 sRGB），可以直接抄；**契约仍是 token 名，不是这些 hex**——将来加类别时重跑脚本。

| token | 色相（OKLCH h） | 语义 | 亮色 | 暗色 |
|---|---|---|---|---|
| `--c-kind-read` | 265° indigo | 只读 | `#254CBA` | `#A9C4FC` |
| `--c-kind-write` | 340° magenta | 改写 | `#931A77` | `#F8A5DD` |
| `--c-kind-search` | 195° teal-cyan | 查找 | `#0B7F7F` | `#25C2C2` |
| `--c-kind-exec` | 88° brass | 进程 | `#6D540A` | `#E4C062` |
| `--c-kind-knowledge` | 300° orchid | 记忆 / 技能 | `#6A34AB` | `#B699EB` |
| `--c-kind-plan` | 160° green | 待办 / 计时 | `#0C6944` | `#78DCA9` |
| `--c-kind-agent` | 222° blue | 子代理 / planner | `#2F62D8` | `#86A8F7` |

**计划里原本写的是"两个零成本复用"（`agent`→accent、`external`→卡片 rule），浏览器实测把两条都推翻了**，这是本次实施最实质的修正：

- `agent` 不能复用 `--c-accent-text`：调色板可以换 accent，而马卡龙是玫瑰粉 `#D6346B`——它跟 `--c-kind-write` 只差 **ΔE 0.021**，子代理行会被读成"写文件"。类别色不能随调色板漂移，所以 `agent` 单独取值（222°）。
- `external` 没有色相可给：剩下的空档全被占，而它原来复用的 `--c-card-tool-rule` 在默认暗色下与自身只差 **ΔE 0.022**——字形会消失在自己旁边那条 2px 竖线里。结论是让它**与 `exec` 共用色相**（两者都是"离开应用自身状态"：shell 进程、后台任务、MCP 服务器、插件），靠 `faPlug` / `faScrewdriverWrench` 与 `External` 标签区分。九类七色，色相是族、字形是具名工具、标签是兜底。

`other` 仍然复用 `--c-muted`——兜底类别本来就该是"无色"。

**这条教训写进了规范**：`docs/DESIGN.md` 的 *Tool-kind hues* 明确"调色板永不重染类别色"，并把 `kind-ink-check.py` 的检查项扩到"类别色 vs 状态色（`--c-danger` / `--c-warning` / `--c-success` / `--c-muted` / `--c-card-tool-rule`）≥ ΔE 0.05"——只测类别色互相之间的距离抓不到这两条。

避开语义色是本表的硬约束：danger `8°`、warning `40°`、success `138°`、accent `222°`，上表的色相各自离它们 ≥ 25°。

**这组值已经量过**（`./.data/scripts/kind-ink-check.py`，WCAG + OKLab ΔE，卡片底 `--c-card-tool` 取三个调色板的合成值：亮 `#EEF3FA`/`#F1EEDF`/`#E7F5EC`，暗 `#212731`/`#312C23`/`#362E33`）：

| 主题 | 六个类别色互相比 | 最差对比度（三种卡片底） | 离最近的语义色 |
|---|---|---|---|
| 亮 | 最小 ΔE **0.073**（agent ↔ read） | `4.14:1`（search，cream 底 `#F1EEDF`） | `0.091`（search ↔ card-rule） |
| 暗 | 最小 ΔE **0.070**（agent ↔ knowledge） | `5.47:1`（knowledge，macaron 暗底 `#362E33`） | `0.062`（read ↔ card-rule） |

`agent` 现在是全表最紧的一对（0.073 / 0.070），仍在 0.06 之上；它是七色方案的代价，也是"类别色永不作为唯一信号"这条规则的由来——同一个行上还有 `faRobot` 字形和 `Sub-agent` 标签。

两个复用色也过线：`--c-accent-text` 亮 4.14 / 暗 3.56，`--c-card-tool-rule` 亮 5.03。

**为什么是六个不是七个**：一开始按 `read/write/search/shell/memory/skill/plan` 分了七色，脚本一跑就散了——`skill`(168°) 与 `search`(192°) 在固定明度下 ΔE 只有 `0.041`（12px 下就是同一块颜色），而允许明度自由浮动去凑 ΔE，又会得到"一行里深褐、一行淡黄绿"的参差。把 `memory` 与 `skill` 合并成 `knowledge`（本来就是同一批"自己的知识库"工具）之后，ΔE 才稳定在 0.10 左右。这条经验写进 §2.6，将来加类别先算再画。

### 2.3 状态表（`ToolCallEntry.status` 从 4 态扩到 8 态）

| 状态 | 右侧标记 | 颜色 | 来源 |
|---|---|---|---|
| `queued` | 空心环 1px（6px） | `--c-border-i` | **新**：轮次开始时 Rust 为每个调用发 `phase:"queued"` |
| `waiting` | 空心环 1px + 2.4s 呼吸 | `--c-warning` | **新**：`confirm-required`（带 `call_id`）→ `waiting`；`confirm-closed` → 回到 `running` |
| `running` | 实心点 + 1.6s 呼吸 | `--c-success` | 现有（`engine.rs` 的 segment 开始 → `phase:"start"`；今天这一态被提前到轮次开始） |
| `done` | 什么都不画 | — | 现有（安静是默认） |
| `error` | 实心点 + 微光 | `--c-danger` | 现有，**语义收窄**：只有真的返回错误才是 error |
| `blocked` | `faTriangleExclamation` 10px | `--c-warning` | **新**：守卫/预算拦下（`engine.rs:1440-1462` 那条分支，事件加 `blocked: true`）——今天被画成红色失败 |
| `cancelled` | `faBan` 10px（**新引入**） | `--c-muted` | **新**：用户停止回合 / 取消后台任务时**正在跑**的行 |
| `skipped` | 实心点 45% | `--c-muted` | 现有：从没开始的行 |

规则一句话：**点表示过程（未开始/等待/进行/完成），字形表示终止原因（失败/被拦/取消）**；颜色只在同一种标记内部比较，所以色相相近不会误读。

连带改动（不改这些就是 bug）：

- `hasRunning`（`ToolCallGroup.tsx:103`）与 `App.tsx` 里所有 `status === "running"` 的"结清兄弟行"判断，都要按**在飞集合** `queued | waiting | running` 判断。
- 折叠标题的 `runningCount`（`ToolCallGroup.tsx:115`）变成在飞数；`waiting > 0` 时补一句 `toolGroup.waitingApproval`。
- `backgroundTurns.ts` 的快照映射要把新状态透传（否则重挂载后 `waiting/blocked` 退回成 `running/error`）。

### 2.4 折叠标题的信息条（"更多颜色"最直接的落点）

折叠态第 1 行在 `tool-call-group-count` 左边加一条**类别条**：把这一组里出现过的类别去重后，按首次出现顺序画最多 4 个 12px 图标（各自的 kind 色），多出来的显示 `+n`（`--c-muted`）。

效果：不用展开就知道这个回合干的是"读 + 搜 + 跑命令"，颜色直接给出答案。它复用 2.1 的映射，没有新增数据。

### 2.5 与 `docs/DESIGN.md` 的关系（必须同时改规范）

DESIGN.md 现在写的是：

> Semantic colours are functional (status, risk level, **attachment kind**) and are the only sanctioned exception to "one accent". Never use them decoratively.

补丁（§5 给出成文文本）：

1. 在 *Accent and semantic states* 下新增 **Tool-kind hues** 小节：6 个 `--c-kind-*`，理由是"类别编码，等价于 attachment kind"，并写明它**不能**用于装饰、填充、边框、按钮，只用于 12-16px 的图标墨色。
2. **例外条款**：`--c-kind-*` 定义在 `:root` / `[data-theme="dark"]` **两处**，原则上不随 `data-palette` 变化（功能色不应因调色板而换意思）；只有当某个调色板的卡片底（`--c-card-tool`）让某个色相的对比度低于 3:1 时，才允许在该调色板块里覆盖**那一个** token，并在注释里写下测量值。按 §2.2 的取值三种底全部过线，所以这一条目前用不上——它留在规范里是给**以后新增类别**的护栏（macaron 的卡片底是绿调 `#E7F5EC`，将来若加一个浅绿类别就会撞）。
3. *Non-negotiables* 第一条（"One accent colour"）加一句指向：语义色 + 类别色是仅有的两个例外，两者都只做**功能编码**。
4. `docs/agents/interface-design.md` 的 "Non-negotiables" 列表同步一句。

### 2.6 加类别的纪律 + 退化方案

**先算再画**：任何新类别先进 `src/toolKinds.ts` 的映射表，然后跑 `kind-ink-check.py`；ΔE 不达标就并进已有色相（用字形区分），不要新开色相。§2.2 已经用这条纪律否掉了第七个色相。

若某个已有色相在实机上仍分不开（用户反馈"两个图标颜色一样"），按顺序退化，**不改结构**：

1. 先并色相：`read/write` 合并成一个 indigo、用字形区分（最常出现的一对，`faFileLines` 与 `faFilePen` 本身已经很清楚）；
2. 再不行就把 `other` 一起收进 `--c-muted`，让彩色只留给真正高频的四类；
3. 最终退路：类别只保留 accent / muted 两档（回到单色图标），状态通道照旧。

---

## 3. Rust 改动（4 个接缝，都是加字段）

### R1 `src-tauri/src/events.rs`

`ToolCall`（164 行）加三个可选字段，沿用现有 `skip_serializing_if` 风格；`phase` 的取值域扩到 `queued | start | progress | done`：

```rust
#[serde(skip_serializing_if = "Option::is_none")] pub tool: Option<String>,
#[serde(skip_serializing_if = "Option::is_none")] pub action: Option<String>,   // file_actions 的 action
#[serde(skip_serializing_if = "Option::is_none")] pub blocked: Option<bool>,    // 守卫/预算拦下
```

测试 `events.rs:509 tool_call_omits_the_legacy_optional_fields` 继续成立（三个新字段都可缺省），另加一条"带 tool 时序列化出 `tool`/`action`"的用例。

`ConfirmClosed`（`events.rs:209`）**只有 `request_id`**，没有 `call_id`——前端必须自己在 `confirm-required` 时记下 `request_id → call_id` 的映射，否则 `waiting` 无法回退。

### R2 `src-tauri/src/tools/mod.rs`

新增一个开行函数（`emit_tool_call_progress` 保持原签名不动，40 多个工具不用逐个改）：

```rust
pub(crate) fn emit_tool_call_open(
    app: &AppHandle, session_id: Option<&str>, call_id: &str,
    name: &str, action: Option<&str>, label: &str, blocked: bool,
)
```

- `blocked: false` → `phase:"queued"`，`text: *{label}*`；
- `blocked: true` → 直接 `phase:"done", ok:false, blocked:true`（今天这条分支在 `engine.rs:1440` 手写 JSON，收进这里，事件与快照行同一个出口）。

`emit_tool_call_done`（`tools/mod.rs:130`）加 `tool` / `action` 两个键。

### R3 `src-tauri/src/llm_complete/engine.rs`

1. 计划循环（`1440-1495`）：`blocked` 分支改调 `emit_tool_call_open(..., blocked: true)`；可执行分支改调 `emit_tool_call_open(..., blocked: false)`，即**这一行不再天生是 running**。
2. `_ => { let ... }` 之后、segment 循环（`1536`）里，对每个 segment 的 `runnable` 先发 `phase:"start"`（新函数 `emit_tool_call_start`，或给 `emit_tool_call_open` 一个 `phase` 参数）。这一个事件把 `queued` 变成 `running`，也让"排队"在并行轮次里诚实。
3. 结算行（`1700-1723`）：`row` 里补 `"tool": &call.name`，`file_actions` 再补 `"action"`；`blocked` 时补 `"blocked": true`。顺手把 `agent_name` 的一致性交给前端（§4 F3：`kind === "tool"` 时忽略 `agent_name`，用类别名渲染），Rust 不再承担这句话。

### R4 子代理行

`agent-task-tool`（`src/types.ts:1235`）已经有 `tool`，直接喂 2.1 的映射；`agent-task-start` 的 `agent_name` 决定它是 `agent` 类别。**`planner` / `selector` / `aggregator` 行**没有工具名，统一按 `agent` 类别渲染（`faRobot`）。

---

## 4. 前端改动（7 个文件）

### F1 `src/types.ts`

```ts
export type ToolCallStatus =
  | "queued" | "waiting" | "running" | "done"
  | "error" | "blocked" | "cancelled" | "skipped";

export interface ToolCallEntry {
  ...
  status: ToolCallStatus;
  /** 原始工具名与动作，用来取类别图标；老行没有，走 other 兜底。 */
  tool?: string;
  action?: string;
}
```

### F2 `src/toolKinds.ts`（新文件，纯函数）

§2.1 的映射 + `toolKindLabelKey()`。**不 import CSS、不 import React**，方便以后加单测。

### F3 `src/components/ToolCallGroup.tsx`

1. `StatusLight` → `StatusMark`，覆盖 8 态（`aria-hidden`，状态由 `title` + 文案承担）。
2. 行里新增第一列：`<span className={`tool-call-entry-kind tool-kind--${kind}`}>{icon}</span>`；`[Tool]` 那段在 `kind === "tool"` 时改成类别名（`t(toolKindLabelKey(kind))`），顺带修掉"实时行 Tool / 刷新后 run_shell"的不一致。
3. 折叠预览行同样加图标（这是"信息区更彩色"最显眼的一处）。
4. 折叠标题加类别条（§2.4）。
5. 在飞判断统一走 `isActive(status)` 小谓词。

### F4 `src/components/ToolCallGroup.css`

- `.tool-call-entry` 网格从 `auto 1fr 16px auto` → `13px auto 1fr 16px auto`（图标列 13px，右侧 16px 状态槽不动；实测行高不变）。
- `.tool-call-entry-kind`：`font-size: 10px; line-height: 1;`（实测字形 12.5×10，与首行文字垂直居中差 0.4px），颜色由 `.tool-kind--*` 给。
- `.tool-kind--read/write/search/exec/knowledge/plan` → `color: var(--c-kind-read|write|search|exec|knowledge|plan)`；`.tool-kind--agent` → `--c-accent-text`；`.tool-kind--external` → `--c-card-tool-rule`；`.tool-kind--other` → `--c-muted`。
- `.tool-call-light--queued/waiting/blocked/cancelled` 四条；`waiting` 的呼吸动画进 `@media (prefers-reduced-motion: reduce)` 的关闭列表（现有那条）。
- 呼吸是**氛围动画**（沿用现有 `1.6s ease-in-out`，与运行中的点同拍），状态过渡仍一律 `var(--t-dur) var(--t-ease)`；因为氛围动画不写进 `--t-*`，`waiting` 用 `2.4s` 只为了和 `running` 的点打散节奏，不再引入第三种曲线。

### F5 `src/App.tsx`（`"tool-call"` 监听，2939-3050）

- payload 类型补 `tool/action/blocked`，行创建时带上；
- `phase === "queued"` → 建行 `status:"queued"`；`phase === "start"` → 建/改 `running` 并写 `started_at`（计时从真正开始算，今天的 `waitingOutput` 秒数会因此变准）；
- `phase === "done"` 且 `blocked` → `status:"blocked"`；否则 `ok===false` → `error`；
- `confirm-required`（`App.tsx:2229` 已有监听）顺手把对应 `call_id` 的行改 `waiting`，并记 `request_id → call_id`；`confirm-closed` 回退 `running`；
- 用户停止回合 / 后台取消的收尾处，全部走 `toolKinds.ts` 的 `settleInFlight(entry, ending)`（前台 `App.tsx` 与后台驱动 `backgroundTurns.ts` 共用同一个函数）：`running`/`waiting` 跟回合走 —— 答案到达 → `done`、回合失败 → `error`、用户停止 → `cancelled`；`queued` 一律 `skipped`（它从未开始，而**回合结束后不该还有"在飞"的行**，否则折叠标题会永远显示"进行中"）。子代理行任何情况都是 `skipped`。

### F6 `src/components/BackgroundTaskGroup.tsx` + `.css`

`task.tool` 已经存在（`types.ts:120`），直接取类别图标；`.background-entry-icon` 从 `faSpinner + accent` 改成 **kind 图标 + kind 色**，运行态交给右侧点；`cancelled` 状态补 `faBan`。

### F7 面板两处

- `ToolsPanel.tsx`：`AVAILABLE_TOOLS` 增加 `icon: IconDefinition`（`faFileLines` / `faTerminal` / `faCalculator` / `faBrain` / `faListCheck` / `faStopwatch`），行首 13px 图标用各自的 kind 色。注意这里底是侧栏 `--c-surface`，不是卡片色，6 种底一起验。
- `AgentMissionPanel.tsx`：`.mission-monitor-agent` 前加 `faRobot`（`--c-accent-text`），任务行同理；**状态 chip 保持现有语义色不动**（它已经是规范内的先例）。

---

## 5. i18n 与规范补丁

### i18n（`en.ts` / `zh-CN.ts` / `zh-TW.ts` 三份同步，`MessageKey` 由 `en.ts` 推导，缺键编译期就红）

```ts
toolGroup: {
  kind: {
    read: "File read", write: "File write", search: "Search", exec: "Shell",
    knowledge: "Knowledge", plan: "Plan", agent: "Sub-agent",
    external: "External", other: "Tool",
  },
  state: {
    queued: "Queued", waiting: "Waiting for approval",
    blocked: "Not executed", cancelled: "Cancelled",
  },
  waitingApproval: "{count} waiting for approval",
}
```

zh-CN 用「读文件 / 写文件 / 搜索 / 终端 / 知识库 / 计划 / 子代理 / 外部 / 工具」，zh-TW 同步（讀檔／寫檔／搜尋／終端機／知識庫／計畫／子代理／外部／工具）。

### `docs/DESIGN.md` 增补（放在 *Accent and semantic states* 之后）

```md
### Tool-kind hues

A tool row answers two questions with two channels: the leading glyph and its
hue say *what ran* (`--c-kind-*`), the trailing mark says *how it ended*
(semantic tokens). Kind hues are functional — the same licence as
"attachment kind" above — and may only ink a 12–16px icon: never a fill, a
border, a label, a button or an empty-state ornament.

| Token | Light | Dark | Role |
|---|---|---|---|
| `--c-kind-read` | `#254CBA` | `#A9C4FC` | `file_actions` read-only (read / list / diff) |
| `--c-kind-write` | `#931A77` | `#F8A5DD` | `file_actions` mutating (write / patch / delete / move / mkdir) |
| `--c-kind-search` | `#0B7F7F` | `#25C2C2` | a lookup |
| `--c-kind-exec` | `#6D540A` | `#E4C062` | a process (`run_shell`, background work) |
| `--c-kind-knowledge` | `#6A34AB` | `#B699EB` | memory, experience and skill stores |
| `--c-kind-plan` | `#0C6944` | `#78DCA9` | todos, timers, calculator |
| `--c-kind-agent` | `#2F62D8` | `#86A8F7` | a sub-agent or the planner |

`external` (MCP, plugins) shares `--c-kind-exec` and is told apart by its glyph:
every hue left for it collided, and reusing `--c-card-tool-rule` put it at ΔE
0.022 from that palette's own card rule.

Measured with `./.data/scripts/kind-ink-check.py`: minimum contrast `4.14:1`
against the three palettes' tool-card fills, minimum pairwise OKLab ΔE `0.070`
(a new kind hue that lands below 3:1 or ΔE 0.06 means it must join an existing
hue and be told apart by its glyph instead).

They are declared in `:root` + `[data-theme="dark"]` only: a functional hue may
not change meaning with the palette. A palette block overrides **one** of them
only when its `--c-card-tool` drops that ink below 3:1, and says so in a
comment with the measured ratio.
```

同时更新 *Non-negotiables* 第一条与 `docs/agents/interface-design.md` 的
"One accent colour" 条目各一句。

---

## 6. 校验

### 6.1 色相/对比度：已量过一次，新增类别必须重量

脚本已经写好：`./.data/scripts/kind-ink-check.py`（工作区脚本库，不入库）。它直接解析 `src/App.css` 的 token 块（连 `rgba` 也按各调色板的 `--c-bg` 合成），对每个 `--c-kind-*` 与三种卡片底（`--c-card-tool` × default/cream/macaron）算 WCAG 对比度，并对同主题的墨色两两算 OKLab ΔE；不达标时退出码 1，可以直接当提交前的闸门。§2.2 的值就是它解出来的。

判据：**对比度 ≥ 3:1**（非文本图形阈值）；**同主题内 ΔE ≥ 0.06**（12px 下可分辨的经验值）。任何一条不达标 → 调亮/暗值，仍不达标 → 按 §2.6 退化。

§2.2 的六个值已经在六种底（3 调色板 × 亮/暗）上跑过一遍，全部通过（最低对比度 `4.14:1`，最小 ΔE `0.099`），所以 B1 只是把这组值抄进 `App.css` 再跑一次确认。真正要用脚本的是**以后**：任何新增类别、任何调整，都要重跑，别靠肉眼判断。

### 6.2 命令

```sh
npx tsc --noEmit && npx vite build                     # 前端
cargo check --manifest-path src-tauri/Cargo.toml       # Rust
cargo test  --manifest-path src-tauri/Cargo.toml       # 事件序列化、batch、engine 相关单测
```

不要用 `npm run build`（它要求 git tag）。`CHANGELOG.md` 由 `scripts/gen-changelog.cjs` 生成，不手改。

### 6.3 手测矩阵（一次回合内可全部看到）

| 场景 | 期望 |
|---|---|
| 一轮并发 3 个 `file_actions read` | 3 行都先 `queued`（空心环），segment 开始后依次转 `running`，完成后标记消失 |
| `file_actions write` 排在 read 后 | 因为它是 barrier，第一段跑完后它仍显示 `queued` 而不是 `running` |
| `run_shell` 需要确认 | 行先 `running`，弹确认时转 `waiting`（琥珀环呼吸），批准后回 `running`，拒绝后 `cancelled` |
| `run_shell` 失败 | 右侧红点 + 红色错误行，保持现状 |
| 守卫拦下（tool budget / disabled） | 行是 `blocked`（琥珀 ⚠），**不是**红色失败；标题的失败计数不含它 |
| 用户中途停止 | 正在跑的行 `cancelled`（`faBan`），队列里没开始的行 `skipped`（回合结束不该留着"在飞"的行） |
| 折叠态 | 标题条出现去重类别图标（≤4 + `+n`），预览行前有类别图标 |
| 刷新窗口 / 重开会话 | 类别图标与状态全部保留（快照行带 `tool`；老库没有 → `other` 图标，其余逐字不变） |
| 6 种主题组合 | 图标墨色在 `default/cream/macaron` × 亮/暗下都读得出；`data-glass` 三档不变（图标不在玻璃面上） |

---

## 7. 分批开工

| 批 | 内容 | 独立可验收 | 风险 |
|---|---|---|---|
| **B1** | R1+R2+R3 的 `tool` 字段 + F1+F2+F3 的图标列与类别色 + F4 的 `.tool-kind--*` + App.css 的 6 个 token + §5 规范补丁 | 每行左侧出现彩色类别图标，颜色正确，多平台一致 | 低。纯新增字段，老库/老事件照旧 |
| **B2** | 状态 8 态：R3 的 `queued`/`start`/`blocked` + F5 的事件接线 + F4 的状态标记 + 在飞集合统一 | 排队、待确认、被拦、取消四种"新真相"都能看见 | 中。需要把 `status === "running"` 的**所有**判断改干净，漏一处就会串行/串号 |
| **B3** | 折叠标题类别条 + F6 后台任务组 + F7 面板两处 | 全套统一 | 低 |
| **B4** | 类别名的历史一致性（`kind === "tool"` 用类别名）+ i18n 三份 + 文案校对 | 刷新前后文字一致 | 低 |

每批都要跑 §6.2 的三条命令；B1 之前先跑 §6.1 定稿色值。

---

## 8. 明确不做

- 不用 emoji、不用图片、不引入第二套图标库（Font Awesome 已是唯一来源，`src/icons.ts` 逐名导出保证 tree-shaking）。
- 不让类别色碰填充、边框、按钮、空状态装饰——只做 12–16px 图标墨色。
- 不改状态 chip 的语义色（`AgentMissionPanel` 那套已经是规范内先例）。
- 不在 Rust 里拼任何人类可读文案（"读文件"），Rust 只发 `tool` / `action` / `blocked` 这类结构化事实。
- 不把工具输出塞进事件；预览仍走 `outcome.preview` 的 800 字符上限。
- 不动 `tool-call-outcome-plan.md` 已经落地的指标行与展开输出。

---

## 9. 实施状态（B1–B4 已落地）

改动落在：`src-tauri/src/{events.rs,tools/mod.rs,tools/outcome.rs,turn/guard.rs,llm_complete/engine.rs}`、
`src/{toolKinds.ts(新),types.ts,icons.ts,App.css,App.tsx,backgroundTurns.ts}`、
`src/components/{ToolCallGroup.tsx,ToolCallGroup.css,BackgroundTaskGroup.tsx,BackgroundTaskGroup.css,ToolsPanel.tsx,AgentMissionPanel.tsx}`、
三份 `src/i18n/messages/*`、`docs/DESIGN.md`、`docs/agents/interface-design.md`。

与计划的**唯一偏离**：§2.2 的两个"零成本复用"被实测推翻（见 §2.2 的实测段落），
改成 `--c-kind-agent` 独立取值、`external` 与 `exec` 共用色相。

校验（这条 run 的全部证据）：

| 项 | 命令 | 结果 |
|---|---|---|
| 类型 | `npx tsc --noEmit` | 通过 |
| 构建 | `npx vite build` | 通过 |
| Rust | `cargo test`（src-tauri） | 全绿（顺手修了 `outcome.rs` 里写死 `pwsh` 的平台断言） |
| 颜色 | `python ./.data/scripts/kind-ink-check.py src/App.css` | `result: ok`（对比度 ≥ 4.14:1，类别色 ΔE ≥ 0.070，离状态色 ≥ 0.062） |
| 布局/状态 | Playwright + 常驻 harness（`.data/harness/tool-group.html`，3 调色板 × 亮暗 + 320px 窄列共 7 个面板） | 逐行量过：网格无重叠、无溢出、行高不变、字形 12.5×10 且与文字居中差 0.4px；八个状态各自的标记与动画符合 §2.3 表；**并在此抓到 §2.2 的调色板撞色** |

**仍未做**：真机 webview（Tauri）里跑一轮真实对话——Playwright 用的是 Chromium + Vite，
`--c-card-tool` 的合成底、动画与字体度量在 WebKitGTK 上可能有 1–2px 差异。
`AgentMissionPanel` / `ToolsPanel` 的图标未进 harness（需要整份 config），只做了编译与代码审阅。
