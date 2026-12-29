# 计划审阅弹窗：富文本编辑器内联 diff 高亮（红删 / 绿增）

> 用户：「单栏富文本编辑器 修改的地方高亮显示，删除显示 红色，增加显示 绿色」。
> 本文件是实施前的方案（`code-plan` 规则：先出 plan，确认后再实施）。

## 0. 判据（现状核查）

| 事实 | 依据 |
|---|---|
| 计划文件每次写入都把上一版留成 `<file>.bak.<n>`（`plan` 工具与 `plan_save_edit` 都走 `write_plan`），`revision = 备份数 + 1` | `src-tauri/src/plan.rs` `next_backup_path` / `backup_count` / `read_plan` / `write_plan` |
| `PlanView` 只有 `path / content / revision / lines / updated_at_ms`，**没有上一版内容** | `plan.rs:130`；TS `src/types/plan.ts:8` |
| 弹窗打开时前端调 `get_plan` 拿整份 `PlanView` 快照；`plan-updated` 事件后也会重新 `getPlan` | `ipc/plan.rs:41`；`src/App.tsx:3307` |
| 编辑器一次挂载渲染 `planMd.render(content)`，每块挂 `data-md-idx` 并记 `initialHtml` 快照；未改块按快路径原字节写回 | `src/components/PlanRichEditor.tsx` `useLayoutEffect`；`src/utils/htmlToMarkdown.ts::serializePlanBlocks` |
| `serializePlanBlocks` 以 `child.html === initialHtml[index]` 判"没改过" —— 往 DOM 里加高亮标记会让它误判，必须**净化后比较** | 同上 |
| 序列化器目前把 `del` 当作删除线 markdown（`~~…~~`）输出，必须按属性（`data-plan-diff="del"`）跳过 diff 删除标记，而不是按标签名 | `htmlToMarkdown.ts::renderInline` 的 `s/del/strike` 分支 |
| 分块/渲染纯函数现成：`splitMarkdownBlocks`、`renderMarkdownBlocks`（markdown-it token 流，node 下可直接测） | `src/utils/markdownBlocks.ts` |
| 颜色 token 已有（两套主题）：`--c-success / --c-success-soft / --c-success-text`、`--c-danger / --c-danger-soft` | `src/App.css:175-188` |
| vitest 环境是 node（无 DOM）：diff 算法做纯函数走 vitest，DOM 应用层用 `render-probe` 真浏览器验证 | `vitest.config.ts`；`.data/scripts/render-probe` |

## 1. 语义（推荐）

弹窗打开时，把**当前计划**与**上一版**（`.bak.<revision-1>`，即模型 / 你上一次提交写入的内容）做 diff，在单栏富文本编辑器里就地标出：

- **新增**文字 / 整块 → 绿色
- **删除**文字 / 整块 → 红色（带删除线，仍显示在原位，不可编辑）
- **改写** → 同一块内逐字符 diff，红绿并存
- 首版（没有上一版）→ 无高亮
- **第一次输入** → 全部高亮清除，回到纯编辑（未编辑就关闭：不算 dirty、不写盘）
- 高亮只是显示：`getMarkdown()` / `plan_save_edit` 的文本永远不含标记（净化逻辑保证）

## 2. 设计

### 2.1 后端：`PlanView.previous`

- `plan.rs::PlanView` 加 `#[serde(skip_serializing_if = "Option::is_none")] pub previous: Option<String>`。
- 新增 `previous_backup(file) -> Option<String>`：在 `plans/` 找 `<name>.bak.<n>` 中 **n 最大**的一份读出来（不靠 count 推断）；`revision <= 1` → `None`。`read_plan` 填上它。
- `write_plan` 返回的 view 自然也带 `previous`（无副作用），写盘 / 备份逻辑不变。
- TS `src/types/plan.ts` `PlanView` 加 `previous?: string`。
- 测试（`plan.rs` tests）：写 v1 → `previous == None`；写 v2 → `previous == v1`；`save_edit` 后 → `previous == 用户提交版`。

### 2.2 纯函数 diff：`src/utils/planDiff.ts`（新，vitest）

```ts
type DiffSegment = { kind: "equal" | "insert" | "delete"; text: string };
type BlockOp =
  | { kind: "equal"; index: number }
  | { kind: "changed"; index: number; segments: DiffSegment[] }
  | { kind: "added"; index: number }
  | { kind: "removed"; prevIndex: number; html: string };
```

- `inlineDiff(prevText, curText): DiffSegment[]` —— 先剥公共前后缀，再 token 级 LCS（token 正则：单个 CJK / 英文单词 / 空白串 / 其余单字符）；中段超上限（约 4000 token）退化为整段 delete+insert 防卡顿；连续同类 op 合并。
- `blockPlainText(blockMarkdown): string` —— 用 `planMd.parse` 收集 `inline` 子 token 的 `content`、`code_inline`、`softbreak`（`\n`）……与浏览器 `textContent` 对齐（`<br>` 不计、`<pre><code>` 相等、列表符是 CSS `::before` 不计）。
- `planBlockOps(prevBlocks, curBlocks): BlockOp[]`（下标按**当前**块）：
  1. 对块原文 `trim()` 后跑 LCS，相等的块对齐为 `equal`；
  2. LCS 间隙里的 prev / cur 块按顺序两两配对，`inlineDiff` 的 equal 字数 / 较长串长度 ≥ **0.45** 判为同一块被改 → `changed`；剩下的 → `added` / `removed`（`removed.html = planMd.render(prevBlock)`）。
  3. `changed` 但文本完全相同（只是 markdown 格式变了）→ segments 全 equal，前端按块标记。
- `src/utils/planDiff.test.ts`：相同 → 全 equal；尾部追加块 → added；删块 → removed；改一句 → changed 且红绿 segment；重排 → LCS 保留公共块；CJK / 英文混排；纯格式变化。

### 2.3 DOM 应用层：`src/utils/planDiffMarks.ts`（新，薄）

- `applyDiffMarks(root, ops)`（在编辑器挂载、`initialHtml` 快照**之后**调用）：
  - `added` → 该块加 class `plan-rt-block-add`（整块浅绿底 + 左 3px 绿条）。
  - `changed` → 块内 `TreeWalker` 建文本节点偏移表 → 把 segment 边界换算 `(node, offset)` → **从后往前**：
    - `insert` → `Range.extractContents()` 包进 `<span class="plan-rt-add" data-plan-diff="add">` 插回；
    - `delete` → 在边界插 `<del class="plan-rt-del" data-plan-diff="del" contenteditable="false">删掉的文本</del>`；
    - 无非 equal segment 时 → 加 `plan-rt-block-changed`（淡绿左边线）。
  - `removed` → 插不可编辑 ghost 块 `<div class="plan-rt-del-block" data-plan-diff="del" contenteditable="false">`（内含上一版该块渲染出的 HTML，红色删除线），位置在下一个当前块之前，末尾的追加在最后。
- `clearDiffMarks(root)`：展开 `[data-plan-diff="add"]`、删除所有 `[data-plan-diff="del"]`（行内 + ghost 块）、去掉块上的两个 class；返回"是否清过东西"。
- `normalizeBlockHtml(el)`：克隆 → 同样净化 → `outerHTML`（给 `serializePlan` 净化比较用）。

### 2.4 序列化器配合：`htmlToMarkdown.ts`

- 纯 `MdNode` 层按属性跳过：`renderInline` 在 switch 之前判 `attrs["data-plan-diff"] === "del"` → 整棵跳过；`renderFlow` 的块循环同样跳过。`add` 的 `<span>` 走既有 `default`（展开子节点）。
- `serializePlan(root, blocks, initialHtml, original)`：
  - 过滤顶层 `data-plan-diff="del"` 的 ghost 块（不是文档内容）；
  - 每块用 `normalizeBlockHtml(child)` 与 `initialHtml[index]` 比较 —— 带高亮但没改过的块命中快路径，仍按原始 markdown 字节写回（高亮不产生 diff 噪声）；改过的块 `domBlockToMarkdown` 天然忽略 del / 展开 add。
- `planRichText.test.ts` 补纯测试：`renderMdBlock` 跳过 `data-plan-diff="del"`（含 `del` 标签），展开 `data-plan-diff="add"` 的 span。

### 2.5 编辑器与弹窗

- `PlanRichEditor` props 加 `previous?: string | null`：挂载时在快照之后，若 `previous && previous !== content` → `splitMarkdownBlocks(planMd, previous/content)` → `planBlockOps` → `applyDiffMarks`，记 `diffShownRef = true`。
- `onInput`：`diffShownRef` 为真 → `clearDiffMarks(root)`（只清一次）→ 继续正常 `markEdited()`。
- `getMarkdown()` 不变（净化已在 `serializePlan` 内）。
- `PlanReviewModal`：把 `view.previous ?? null` 传给编辑器；footer 提示在有高亮时显示图例 `app.planMode.diffLegend`（"绿色 = 新增 · 红色 = 删除（相对上一版；开始编辑后消失）"），首次输入后恢复原提示。i18n en / zh-CN 各加一条。
- `types/plan.ts`：`PlanView.previous?: string`。

### 2.6 CSS（`PlanReviewModal.css`，只用 token）

- `.plan-rt-add { background: var(--c-success-soft); color: var(--c-success-text); border-radius: 2px; padding: 0 1px; }`
- `.plan-rt-del { color: var(--c-danger); background: var(--c-danger-soft); text-decoration: line-through; border-radius: 2px; padding: 0 1px; }`
- `.plan-rt-del-block { color: var(--c-danger); background: var(--c-danger-soft); text-decoration: line-through; opacity: .85; border-left: 3px solid var(--c-danger); margin: 8px -8px; padding: 2px 8px; }`
- `.plan-rt-block-add { background: color-mix(in srgb, var(--c-success-soft) 70%, transparent); box-shadow: inset 3px 0 0 var(--c-success); padding-left: 8px; margin-left: -8px; }`
- `.plan-rt-block-changed { box-shadow: inset 3px 0 0 var(--c-success); padding-left: 8px; margin-left: -8px; }`
- 负 margin + 内阴影与现有 `.plan-md-block` 一致，不引起换行；深色主题用 `--c-success-soft` / `--c-danger-soft`（已有两套值）。

## 3. 文件清单

| 动作 | 文件 |
|---|---|
| 改 | `src-tauri/src/plan.rs`（`PlanView.previous` + `previous_backup` + 测试）、`src/types/plan.ts` |
| 新 | `src/utils/planDiff.ts`、`src/utils/planDiff.test.ts`、`src/utils/planDiffMarks.ts` |
| 改 | `src/utils/htmlToMarkdown.ts`（跳过 `data-plan-diff="del"`、`serializePlan` 净化比较 + 过滤 ghost）、`src/utils/planRichText.test.ts` |
| 改 | `src/components/PlanRichEditor.tsx`（`previous` 入参、挂载后应用、首次输入清除）、`src/components/PlanReviewModal.tsx`（传参 + 图例）、`src/components/PlanReviewModal.css` |
| 改 | `src/i18n/messages/en.ts`、`zh-CN.ts`（`app.planMode.diffLegend`） |
| 文档 | `docs/agents/{turn-policy,interface-design,architecture,modules,change-log}.md`、`docs/wiki/{en,zh}/tools-overview.md` |

## 4. 实施顺序与验证

1. 后端 `previous`（`plan.rs` + `types/plan.ts`）→ `cargo test --manifest-path src-tauri/Cargo.toml plan::`。
2. 纯函数 `planDiff.ts` + 测试；`htmlToMarkdown.ts` 净化 + 测试。
3. `planDiffMarks.ts` + `PlanRichEditor` / `PlanReviewModal` 接线 + i18n + CSS。
4. 文档 + change-log。
5. 验证：`cargo test --lib`、`tsc --noEmit`、`vitest run`、`vite build`、`render-probe` 真浏览器：红/绿标记出现（看 `getComputedStyle` 颜色/线型）、`getMarkdown()` 仍 === 打开时的原文、输入一个字后标记清空、ghost 块文字不进 markdown。

## 5. 待确认（3 点，默认按推荐）

1. **基线**：相对**上一版**（`.bak.<revision-1>`，推荐）—— 打开就能看到模型/你上次提交之后的改动，首版无高亮；另一个选项是"与打开时的内容实时对比（反映你自己的编辑）"，要在每次输入重算并保持光标，复杂度和风险高得多。
2. **输入后清除**（推荐，纯审阅用）还是保留到关闭（后者在 `del` 附近编辑容易出岔子；即使保留，submit 的 markdown 仍会净化）。
3. v1 **不加**"显示/隐藏改动"开关（关闭重开即可再看）；需要的话再加。
