# 计划模式 v2：放开「写脚本 + 运行分析」+ 审阅弹窗同步滚动／光标对齐

> 两项需求一起排：
> 1. 「有时候在 plan 模式的时候，需要写脚本然后分析和统计，这个能力要放开」
> 2. 「打开计划稿子 markdown 与预览文件要同步滚动，并且光标展示位置一致」
>
> 分支：`feat/plan-mode`（延续上一轮，仍未提交）。A 先做（后端 + 提示词），B 后做（前端）。

---

## A. 计划模式：脚本例外（只读 + 两个窄口子）

### A.0 现状判据

| 问题 | 结论（证据） |
|---|---|
| plan 模式现在的允许表在哪 | `src-tauri/src/plan.rs:361 is_allowed` / `:379 refusal`；两道闸：`llm_complete/tool_call.rs:59`（顶部）与 `tools/execute/mod.rs:352` |
| 守卫有没有 workspace/session 上下文 | 没有：`is_allowed(name, args)` 只看 name+args；两个调用点**都有** `workspace_dir` 和 `session_id`（`tool_call.rs:40-44`、`execute_tool` 参数表），把上下文补进签名即可 |
| `run_shell` 的风险闸门怎么算分 | `generate_risk_report(&shell_type, &code, ..)` 只给 `code` 文本打分（`tools/execute/run_shell.rs:137`）；L6（<10 分）自动放行（`risk/mod.rs:88 is_auto_approvable`），≥90 直接拒（`REJECT_THRESHOLD`，`tools/mod.rs` 已 re-export） |
| `file_actions` 的 write 参数名 | `args["path"]` / `args["content"]`（`tools/file_actions.rs:352,367`）；`write_atomic` 自动建父目录（`workspace.rs:56`）；`.data/tmp` 下写不受 `ensure_mutation_target_allowed` 限制（`tools/paths.rs:235-305`） |
| 路径解析与包含检查能否复用 | 能：`tools::paths::resolve_input_path`（`pub(crate)`，`paths.rs:137`）+ `path_is_within_lenient`（`paths.rs:194`，现在 `pub(super)`，需提成 `pub(crate)`）；`workspace::validate_session_id`（`workspace.rs:244`） |
| 会话级 scratch 目录惯例 | `.data/tmp/agents/<sid>/`（`workspace.rs:266 session_exchange_root`）；删除会话时清 `exchange` + `todos` 目录（`db/history.rs:1300-1325`）；tmp 整棵树不进备份，子目录不被 composer 粘贴的 24h 清扫碰到 |
| 计划 payload 现在怎么拼 | `plan.rs:452 plan_mode_tools`：`get_all_tools(&plan_tool_ids())` → 逐个 `narrow_action` 裁 action 枚举 → push `plan` 工具；`plan_tool_ids()` 同时喂 `AppConfig::effective_tools()`（提示词门控：`.data/scripts` 脚本库块、self-evolution 块） |

### A.1 目标（用户可见）

- plan 模式允许：**用 `file_actions write` 把脚本写到 `.data/tmp/plan/<session_id>/`**，**用 `run_shell` 直接跑该目录里的一个脚本**（一次一条，无管道/重定向/串联/内联），读它的输出。
- 其余一律照旧禁止：项目文件写、memory/todos 写、MCP、插件、子代理、后台任务、serve、timer。
- 项目文件、`.data/plans/<sid>.md`（只能 `plan` 工具写）都不受影响。

### A.2 设计

**目录**（新增，`plan.rs` + `workspace.rs`）

- `workspace::plan_scripts_root(ws)` = `<ws>/.data/tmp/plan`；`workspace::session_plan_scripts_root(ws, sid)` = `…/plan/<sid>/`（`validate_session_id`）。
- 不预建目录（`write_atomic` 会建父目录）；删除会话时在 `db/history.rs` 清理清单里加一项 `("plan scripts", session_plan_scripts_root(..))`。

**守卫签名带上下文**（`plan.rs`）

```rust
pub fn is_allowed(name: &str, args: &Value, workspace: &Path, session_id: Option<&str>) -> bool
pub fn refusal(name: &str, args: &Value, workspace: &Path, session_id: Option<&str>) -> Option<String>
```

- 调用点：`tool_call.rs` 顶部 `refusal(name, parsed, workspace_dir, Some(session_id))`；`execute_tool` 顶部 `refusal(name, &args, &workspace_dir, session_id)`；`plan.rs` 测试同步改。

**规则表**（`is_allowed` 新增两项，其余不变）

| 调用 | 判定 |
|---|---|
| `file_actions` `read/list/search/diff` | 照旧允许 |
| `file_actions` `write` | 仅当 `args["path"]` 经 `resolve_input_path(workspace, ..)` 解析后**落在** `.data/tmp/plan/<sid>/` 内（`path_is_within_lenient`）。`..` 逃逸、项目文件、别的会话目录都拒绝 |
| `run_shell` | 见下（`plan_shell_error(args, workspace, session_id) -> Option<String>`，返回的文案直接用于 refusal） |
| 其他 | 不变 |

`plan_shell_error` 的校验顺序：

1. `run_type` 只允许 `direct`（缺省即 direct）；`action` 只能是 start/缺省；`run_in_background` 不能为 `true`（serve / 后台一律拒）。
2. `code` 必须单行；整串先禁 `; | > < $ ` ( ) { } #` 与换行；`&` 只允许出现在开头的 pwsh 调用符位置。
3. 按空白 + 引号切 token，只接受下面几种「单个脚本调用」形态（扩展名必须匹配）：
   - `python|python3|py <path>.py [args]`
   - `node <path>.js|.mjs|.cjs [args]`
   - `pwsh|powershell -File <path>.ps1 [args]`
   - `bash|sh <path>.sh [args]`（非 Windows build）
   - Windows build（`RUN_SHELL_TYPE == "pwsh"`）：`& <path>.ps1 [args]`
4. `<path>` 解析后必须在 `.data/tmp/plan/<sid>/` 内且**文件已存在**；参数 token 不得含 shell 元字符。
5. 正文风险线：读脚本正文（≤ 512 KiB）→ `generate_risk_report(RUN_SHELL_TYPE, body, ..)`（`tools/mod.rs` 的 surface 里把 `generate_risk_report` 加进 re-export）→ **`risk_score >= REJECT_THRESHOLD`（90）直接拒绝**，把命中的规则列给模型让它改写。只取分数，不看语法结论（正文可能是 python/node，不是 build shell 的脚本）。

`refusal()` 文案更新：列出两条例外（scratch 写 + 单脚本运行）以及仍然禁止的东西。

**下发的 payload**（`plan_mode_tools`）

- 构建 ids 改为 `plan_tool_ids() + ["run_shell"]`；**`plan_tool_ids()` / `effective_tools()` 不变**（不把 run_shell 算进提示词门控：`.data/scripts` 脚本库块、self-evolution 块维持不出现，因为库脚本不在 scratch 里、跑不了）。
- `file_actions`：`narrow_action` 的 enum = `READ_ONLY_FILE_ACTIONS + ["write"]`，描述追加「Plan mode: `write` 仅限 `.data/tmp/plan/<session_id>/`（脚本/分析输出）——别处拒绝」。
- `run_shell`：新增 `narrow_plan_run_shell(tool, session_id)`：描述整段换成 plan 模式版（先 `file_actions write` 写脚本，再 `run_shell` 直接跑一次：`python ./.data/tmp/plan/<sid>/x.py`、`node …x.mjs`、`& …x.ps1`；不能管道/重定向/串联/`-c` 内联/serve/后台），`parameters.run_type.enum = ["direct"]`，删掉 `action` / `serve_id` / `run_in_background` 三个属性。

**内置技能正文**（`plan.rs` `SKILL_BODY`，~523-557 行）

- 开头「no `run_shell`」→「no `run_shell` except ONE scratch script at a time」；「What you CAN call」加 `file_actions write`（仅 scratch）与 `run_shell`（仅单脚本调用）。
- 工作流里加一段 **Analysis scripts**：统计/计数这类问题（文件太多/太大读不过来）→ 写小脚本到 `.data/tmp/plan/<session_id>/`（`.py`/`.mjs`/`.ps1`）→ `run_shell` 直接跑一次读打印输出 → 关键数字 + 脚本路径写进计划（实施阶段还能复跑）；scratch 不是项目内容；覆盖已写过的脚本前先 `read`（`file_actions` 既有规则，报错会给出前 40 行提示）。
- 本工作区已落盘的 `.data/skills/plan-mode/skill.md` 是旧正文：实施时删掉重生成一次（`ensure_builtin_skill` 是「只创建不覆盖」，代码逻辑不改）。

### A.3 测试（`plan.rs` 单测）

- `plan_scratch_write_is_confined`：scratch 内允许；`../` 逃逸、项目文件、别的 sid 目录拒绝。
- `plan_shell_allows_only_scratch_script_invocations`（表驱动）：允许 `python …/a.py`、`node …/a.mjs --n 10`、`& …/a.ps1`、`pwsh -File …/a.ps1`；拒绝 `python -c "…"`、`python 其他.py`、`…a.py; rm …`、管道/重定向、换行、`serve`、`run_in_background: true`、不存在的文件、扩展名不匹配。
- `plan_script_body_over_reject_threshold_is_refused`。
- `plan_mode_payload_opens_only_scratch_scripting`：payload 里 run_shell 存在且 `run_type.enum == ["direct"]`、无 `action/serve_id/run_in_background`；`file_actions` enum 含 `write`；`plan_tool_ids()` 仍不含 `run_shell`。
- 既有 `plan_mode_refusal_table` 适配新签名。

### A.4 文档

`docs/agents/turn-policy.md`（Plan mode 段：两条例外、正文风险线、scratch 目录与删除清理）、`architecture.md`、`AGENTS.md`（「Always true」里「the only write is the plan file」改成含 scratch 例外）、`modules.md`、`change-log.md` 一行、`docs/wiki/{en,zh}/tools-overview.md` 的 Plan mode 段。

---

## B. 审阅弹窗：同步滚动 + 光标位置一致

### B.0 现状判据

| 问题 | 结论（证据） |
|---|---|
| 弹窗右侧预览是什么 | `PlanReviewModal.tsx:196` 用 `components/MarkdownPreview.tsx`（react-markdown + remark-gfm/math + rehype-katex），**不暴露源码行号** |
| 有没有现成的「按顶层块渲染」带行号 | `utils/markdownBlocks.ts::renderMarkdownBlocks(md, source)`：按 markdown-it 顶层 token 分组渲染，`group[0].map = [startLine, endLine]`（0 基）现成可用；不变式 `blocks.join("") === instance.render(source)` |
| 渲染器 | 聊天正文用 `utils/messageMarkdown.ts` 的 `createMarkdown()`（hljs 高亮、KaTeX、禁链接/图片处理）+ `useKatexReady()`；`md` 单例已导出 |
| 弹窗结构 | `PlanReviewModal.tsx`：左 `<textarea className="plan-review-textarea">`（无 ref、无 onScroll/onSelect），右 `.plan-review-preview`（无 ref） |

### B.1 预览带源码行锚点

- `utils/markdownBlocks.ts` 新增 `renderMarkdownBlocksWithLines(instance, source): { line: number; html: string }[]`：复用现有分组逻辑；`line = group[0].map?.[0] + 1`（无 map 时沿用上一块的行号，首块回退 1）。补一条不变式测试（`map(b => b.html).join("") === instance.render(source)`）。
- 新组件 `components/PlanMarkdownPreview.tsx`：用共享 `md` + `useKatexReady()`，`useMemo` 出 blocks，渲染

  ```tsx
  <div className="md-preview plan-review-md">
    {blocks.map(b => <div key={b.line} className="plan-md-block" data-src-line={b.line}
                        data-caret={b.line === caretBlockLine ? "true" : undefined}
                        dangerouslySetInnerHTML={{ __html: b.html }} />)}
  </div>
  ```

- `PlanReviewModal.tsx` 右侧换成 `PlanMarkdownPreview`（`MarkdownPreview.tsx` 不动：聊天与标题栏的 Markdown 编辑器还在用）。
- 样式进 `PlanReviewModal.css`：`.plan-review-md` 复用 `.md-preview` 排版；`.plan-md-block[data-caret="true"] { box-shadow: inset 2px 0 0 var(--c-accent-text); }`（不占布局，不跳动）。

### B.2 同步滚动（锚点 + 行号插值，双向）

新纯函数 `src/utils/planScrollSync.ts`（可 vitest）：

```ts
export interface BlockAnchor { line: number; top: number; height: number }
export function previewYForLine(anchors: BlockAnchor[], line: number, lineCount: number): number
export function lineForPreviewY(anchors: BlockAnchor[], y: number, lineCount: number): number
```

- `previewYForLine`：找最后一个 `a.line <= line` 的锚点 a 与下一锚点 b，按 `(line - a.line)/(b.line - a.line)` 在 `a.top → b.top` 间线性插值；末块按行比例在 `a.height` 内插；钳制到首尾。
- `lineForPreviewY`：反向（按 `y` 定位锚点段，按 top 比例插回浮点行号）。
- 弹窗内：
  - `taRef` / `previewRef` / `anchorsRef`；`useLayoutEffect`（依赖 `draft` 渲染出的 blocks）量 `preview.querySelectorAll("[data-src-line]")` 的 `offsetTop`/`offsetHeight`；行高 `lineHeight` 与 `paddingTop` 取 `getComputedStyle(ta)`。
  - `ta.onScroll` → rAF 合并 → `line = (ta.scrollTop - padTop)/lineHeight + 1` → `preview.scrollTop = previewYForLine(anchors, line, lineCount)`。
  - `preview.onScroll` → `line = lineForPreviewY(anchors, preview.scrollTop, lineCount)` → `ta.scrollTop = padTop + (line - 1) * lineHeight`。
  - **防回环**：`driverRef = "editor" | "preview" | null`；写对侧 `scrollTop` 前置 `"editor"`/`"preview"`，对侧 `onScroll` 看到不是自己驱动就忽略；`rAF` 里清空（50 ms 计时器兜底）。卸载时取消 rAF。

### B.3 光标位置一致

- textarea 加 `onSelect`（键盘移动、点击、输入后光标移动都会触发）：`caretLine = 1 + draft.slice(0, ta.selectionStart) 里的 '\n' 数`。
- 把预览滚到与编辑框同一视口比例：`frac = clamp((padTop + (caretLine-1)*lineHeight - ta.scrollTop) / ta.clientHeight, 0, 1)`；`preview.scrollTop = previewYForLine(anchors, caretLine, lineCount) - frac * preview.clientHeight`（只滚预览，不动编辑框；同样走 driverRef）。用户手动滚预览时不改光标/不拉回。
- 高亮光标所在块：`caretBlockLine = 最后一个 anchor.line ≤ caretLine`（state `caretLine` 驱动 `data-caret`），左侧 2px accent 竖线。

### B.4 验证

- vitest：`planScrollSync.test.ts`（插值/反插/首尾/空锚点）、`markdownBlocks` 带行号不变式。
- `tsc --noEmit`、`vite build`。
- `render-probe` 探针页真实测一次（skills/frontend-build-and-probe）：设 textarea.scrollTop → 断言 preview.scrollTop 跟着变；反方向同理；设 `selectionStart` 到第 N 行并派发 `select` → 断言 preview 滚到对应块、`[data-caret="true"]` 落在正确 `[data-src-line]` 上。

---

## 顺序

1. A-后端：`plan.rs`（守卫签名 + 规则 + payload + 正文 + 测试）→ `tools/paths.rs` 提可见性 → `tools/mod.rs` re-export → `tool_call.rs` / `execute/mod.rs` 传参 → `workspace.rs` 两个 root → `db/history.rs` 删除清理。
2. A-文档 + 重生成 `.data/skills/plan-mode/skill.md`。
3. `cargo test` 全量。
4. B-前端：`markdownBlocks` 带行号 → `PlanMarkdownPreview` → `planScrollSync` → 弹窗接线（scroll/select/anchors/高亮）→ CSS → 单测 → tsc/vitest/build → 探针实测。

## 待确认（4 点，默认按推荐）

1. **脚本正文风险线**：`>= 90` 硬拒，`40–89` 不弹确认（推荐，保持守卫无交互）。更严可改成 40–89 也拒或弹确认。
2. **预览渲染器**：弹窗预览从 react-markdown 换成 markdown-it（和聊天正文一致，才有行号锚点）；代码块会带 hljs 高亮 + 复制条，渲染细节与之前略不同。
3. **滚动同步粒度**：块锚点 + 行号插值（推荐）而非纯百分比。
4. **光标位置一致**：同视口比例对齐 + 光标块左侧 2px 强调线（不想要高亮线可去掉）。
