# 标题栏 Markdown 编辑器共用单栏富文本编辑器（`RichMarkdownEditor`）

> 用户：「plan 使用的单栏富文本编辑器，让标题栏菜单中的 markdown 编辑器公用此编辑」
> 确认：按推荐实施（组件名 `RichMarkdownEditor`；`MarkdownPreview` 保留，因侧栏面板仍在用）。

## 1. 现状（判据）

| 问题 | 现状 |
|---|---|
| 标题栏 Markdown 编辑器长什么样 | `App.tsx` 的 `.markdown-editor-overlay`：header（标题 / 路径 / Export PDF / 取消 / 保存）+ 双栏 body —— 左 `textarea.markdown-editor-textarea`（受控 `markdownDraft`），右 `.markdown-editor-preview`（`<MarkdownPreview content={markdownDraft} />`）；`< 980px` 折单栏（`App.css`） |
| 打开 / 保存 / 导出 | 菜单事件 `markdown-edit-open`（`window.rs`）→ `markdownPath` + `markdownDraft` + `markdownEditorOpen`；保存 `saveMarkdownFile(markdownPath, markdownDraft)`；PDF 导出 `bodyHtml: markdownPreviewRef.current?.innerHTML` |
| 计划审阅的编辑器 | `components/PlanRichEditor.tsx`：contentEditable 单栏 + 一行工具条 + `getMarkdown()`（块级源文保留）+ 可选上一版 diff 高亮；`.plan-rt*` 样式写在 `PlanReviewModal.css` |
| `MarkdownPreview` 还有谁用 | `AgentsPanel` / `SettingsPanel` / `SkillsPanel` / `UpdatePanel` 的 prompt 预览 → 组件不能删 |
| `.md-preview` 排版 | 在 `MarkdownPreview.css`；编辑器文档（`.plan-rt-doc.md-preview`）靠它 → 保留并在编辑器里直接 import |

## 2. 改动

### 2.1 组件泛化（改名）

- `components/PlanRichEditor.tsx` → **`components/RichMarkdownEditor.tsx`**
  - 导出 `RichMarkdownEditor` + `RichMarkdownEditorHandle`（`getMarkdown()` + 新增 `getHtml()`）。
  - props：`content`、`previous?`、`onEdit?`（变可选）、`onDiffChange?`、`ariaLabel`、`ref`。
  - import `./MarkdownPreview.css`（`.md-preview` 排版）与 `./RichMarkdownEditor.css`。
- `.plan-rt*` 与 diff 上色（`.plan-rt-add/-del/-del-block/-block-add/-block-changed`）从 `PlanReviewModal.css` 抽到 **`components/RichMarkdownEditor.css`**（类名不变，`planDiffMarks.ts` 不动）；`PlanReviewModal.css` 只留弹窗外壳。
- `PlanReviewModal.tsx` 改 import 与 JSX（`PlanRichEditor` → `RichMarkdownEditor`，共 7 处引用）。

### 2.2 标题栏 Markdown 编辑器（`App.tsx`）

- 懒加载组件：`MarkdownPreview` → `RichMarkdownEditor`；新增 `import type { RichMarkdownEditorHandle }`。
- state：`markdownDraft` 仍是「打开时的快照」（编辑器只在挂载时读 `content`）；新增
  - `markdownEditorKey`（每次 `markdown-edit-open` 自增 → 编辑器重挂载，切换/重读文件生效）；
  - `markdownHasContent`（Export PDF 的 enable 闸门；打开时与 `onEdit` 时用 `getMarkdown()` 更新）；
  - `markdownEditorRef: RefObject<RichMarkdownEditorHandle>`（替掉 `markdownPreviewRef`）。
- body：`<div className="markdown-editor-body">` 里换成 `<Suspense><RichMarkdownEditor key ref content={markdownDraft} onEdit={handleMarkdownEditorEdit} ariaLabel={t("app.markdownEditorAria")} /></Suspense>`。
- 保存：`saveMarkdownFile(markdownPath, editorRef.current?.getMarkdown() ?? markdownDraft)`。
- Export PDF：`bodyHtml: editorRef.current?.getHtml() ?? ""`；闸门改 `markdownHasContent`（注释：编辑器文档即打印源）。
- 保留：header 三个动作、菜单事件、`save_markdown_file`、PDF 打印路线。
- `App.css`：`.markdown-editor-body` 从 2 列 grid 改单列 flex；删 `.markdown-editor-column` / `.markdown-editor-textarea*` / `.markdown-editor-preview*`；给内嵌 `.plan-rt` 加 `--c-surface` 卡面（1px `--c-border-i`、4px radius）；980px 媒体查询只保留 header 折行。
- i18n：en / zh-CN 删 `markdownPlaceholder`（`markdownColumn` / `previewColumn` / `markdownPreviewEmpty` 仍被侧栏面板使用，保留）。

### 2.3 注释与文档

- 注释改名：`htmlToMarkdown.ts` / `markdownBlocks.ts` / `planDiffMarks.ts` 里的 `PlanRichEditor` 引用。
- `docs/agents/interface-design.md`：Markdown editor 段（单栏富文本、与计划审阅共用、PDF 打印「编辑器文档」）、Plan review overlay 段的组件名。
- `docs/agents/modules.md`、`docs/agents/turn-policy.md`、`docs/agents/architecture.md`（懒加载块名、Markdown 编辑器描述、Plan mode 段）。
- `docs/agents/change-log.md`：一行。

## 3. 文件清单

| 动作 | 文件 |
|---|---|
| 移 | `src/components/PlanRichEditor.tsx` → `src/components/RichMarkdownEditor.tsx` |
| 新 | `src/components/RichMarkdownEditor.css` |
| 改 | `src/components/PlanReviewModal.tsx`、`src/components/PlanReviewModal.css`、`src/App.tsx`、`src/App.css`、`src/i18n/messages/{en.ts,zh-CN.ts}`、`src/utils/{htmlToMarkdown.ts,markdownBlocks.ts,planDiffMarks.ts}` |
| 文档 | `docs/agents/{interface-design.md,modules.md,turn-policy.md,architecture.md,change-log.md}`、本文件 |

## 4. 验证

- `tsc --noEmit`；`vitest run`；`node node_modules/vite/bin/vite.js build`。
- `render-probe`：改名后的 `RichMarkdownEditor` 挂载、工具条按钮数、改一段后 `getMarkdown()` 只变该块、`getHtml()` 返回文档 HTML（与前一轮 PlanRichEditor 的探针一致）。
