# 计划模式审阅弹窗 v3：编辑器改为富文本编辑器（WYSIWYG）

> 用户：「更改计划，编辑器直接使用富文本编辑器」。
>
> 变更对象：`components/PlanReviewModal.tsx` 的编辑区。上一版刚做的「左 Markdown textarea + 右预览 + 同步滚动 / 光标块高亮」被**单栏富文本编辑器**取代。
> 不变：A 部分（plan 模式 scratch 脚本例外）已实现，不动；计划文件仍是 Markdown（`.data/plans/<sid>.md`），`plan_save_edit` 仍对 Markdown 算 unified diff 发回模型；`关闭 / 开始实施 / 提交修改并反馈`、Esc 二次确认、流式锁定等流程不动。

---

## 0. 现状判据（调研结论）

| 问题 | 结论（证据） |
|---|---|
| 仓库里有现成富文本编辑器 / contentEditable 方案吗 | 没有：`contentEditable` 只在 `ReplyBody.tsx:683` 的复制兜底出现；`node_modules` 里没有 tiptap / prosemirror / slate / quill / lexical / turndown |
| 能不能加依赖 | npm registry 可达（`npm view @tiptap/react` → 3.35.3），但 `package.json` 的依赖表是精挑的，能不加就不加 |
| 共享渲染器能直接拿来渲染可编辑文本吗 | 不能：`utils/messageMarkdown.ts::createMarkdown()` 的 fence 规则包了 `code-block-wrapper` + 复制按钮 + hljs 高亮（可编辑时是毒药），`disable(["link","autolink"])` 之后链接近 `<span>`，图片规则输出 `message-image` 按钮，`breaks: true` + `typographer: true`（`..` → `…`）——都需要一份「编辑器专用」的纯 markdown-it 实例 |
| 块切分能力 | 现成：`utils/markdownBlocks.ts` 的顶层 token 分组（`token.map` 给出行范围），已有不变式 `blocks.join("") === instance.render(source)`；再加一个「取每个顶层块的源文切片」即可 |
| **为什么不能整篇重新序列化** | `plan::save_edit`（`plan.rs`）对整篇 Markdown 做 `diffy` unified diff，作为 `[计划修改反馈]` 发给模型。WYSIWYG 若每次把整篇 HTML→Markdown，未改动的段落也可能换写法（`*` vs `-`、表格对齐、换行折叠…）→ diff 噪声淹没真正改动 → 模型按噪声重写计划。**必须做块级源文保留**（见 §2.1） |
| 测试环境 | `vitest.config.ts` 是 `environment: "node"`、无 jsdom → DOM 遍历只能靠 `render-probe` 实测（无头 Edge）；纯函数（转义、表格、列表、围栏、块切分）走 vitest |
| 上一版要撤掉的代码 | `components/PlanMarkdownPreview.tsx`、`utils/planScrollSync.ts` + `planScrollSync.test.ts`、`markdownBlocks.ts::renderMarkdownBlocksWithLines`（`MarkdownBlock`）、`messageMarkdown.ts::renderMarkdownBlocksWithLinesSafe`、`PlanReviewModal.tsx` 里的同步滚动 / 光标跟随代码、`PlanReviewModal.css` 的 `.plan-review-body` 双栏与 `.plan-md-block` |

---

## 1. 目标（用户可见）

- 弹窗里**只有一栏**：计划正文以格式化文本（标题、加粗/斜体、列表、引用、代码块、表格、分隔线）直接显示，**就地编辑**；不再有 Markdown 源文窗格、不再有同步滚动。
- 上方一条工具条：正文 / H1 / H2 / H3、**B**、*I*、~~S~~、行内代码、无序列表、有序列表、引用、代码块、分隔线、撤销、重做。
- 改完点「提交修改并反馈」/「开始实施」→ 仍然产出 **Markdown**（只改动的块被重写，其余字节不变）→ 后端的 diff / 反馈闭环完全照旧。

---

## 2. 设计

### 2.1 编辑器模型：一个 `contentEditable` 根 + 块级源文保留（核心）

- **编辑器专用渲染器** `utils/planEditorMarkdown.ts::createPlanMarkdown()`：`new MarkdownIt({ html: false, linkify: false, typographer: false, breaks: false })`，**不挂** KaTeX / hljs / 图片规则，**禁用** `link` / `autolink` / `image`（`[t](u)`、`![a](s)`、`$…$` 在编辑器里就是字面文本，见 §2.6 决策 2）。表格、删除线、标题、列表、引用、围栏代码保留默认规则。
- **打开**：`root.innerHTML = planMd.render(view.content)`（整篇一次渲染）；同时 `splitMarkdownBlocks(planMd, view.content)`（新增，`markdownBlocks.ts`）按顶层 token 的 `map` 行范围切回**每个顶层块的原始 Markdown 文本** `blocks: string[]`。给 `root.children[i]` 挂 `data-md-idx="i"`，并把初始 `outerHTML` 记入 `initialHtml[i]`。`blocks.length === root.children.length`（同一份 token 流，测试断言）。
- **编辑**：浏览器原生 contentEditable（Enter 拆块、Backspace 合并、原生撤销栈）。
  - 打开/聚焦时 `document.execCommand("defaultParagraphSeparator", false, "p")`（Enter 产 `<p>` 而不是 `<div>`）。
  - `onPaste`：`preventDefault` 后 `insertText`（纯文本，不带入外部 HTML；多行按 `\n` 插）。`onDrop`：`preventDefault`。
  - Enter 在 `h1..h6` 末尾：`preventDefault`，在该标题后插入 `<p><br></p>` 并把光标放进去（否则 Chrome 会再造一个标题）。
  - Tab / Shift+Tab 在列表项内：`indent` / `outdent`（`execCommand`）。
- **保存**（`serializePlan(root, blocks, initialHtml) -> string`）：
  1. 顺序遍历 `root.children`；
  2. 若孩子带 `data-md-idx=i` 且其规范化 `outerHTML`（去掉 `data-*` 与选区痕迹）等于 `initialHtml[i]` → **原样输出 `blocks[i]`**（字节不变，0 diff）；
  3. 否则（该块被改过 / 用户新插的块）→ `domBlockToMarkdown(el)`（§2.2）；
  4. 块之间以空行连接，末尾补 `\n`。
- **dirty / 提交**：首次 `input` 起 `dirty = true`（不必每次击键整篇序列化）；提交/实施时 `const md = serializePlan(...)` 交给既有 `onSubmit(md)` / `onImplement(md)`（`PlanReviewModal` 的对外契约不变；后端 `plan_save_edit` 若判定 unchanged 会回 `unchanged` 提示）。取消/关闭的二次确认照旧。

### 2.2 DOM → Markdown（`utils/htmlToMarkdown.ts`）

两层，**纯函数那半走 vitest**：

- `domBlockToMarkdown(el: Element): string` —— 薄 DOM 遍历，把元素读成中间的 `MdNode` 树（`element` 名 + 属性 + children / `text`）。
- `renderMdBlock(node): string` —— 纯函数：`MdNode → markdown`。覆盖编辑器渲染器能产出的标签：

| HTML | Markdown |
|---|---|
| `h1..h6` | `#`…`######` |
| `p` / `div` / 裸文本 | 段落（`div` 视作段落；块内多个 `p` 各自成段） |
| `strong` / `b` | `**…**` |
| `em` / `i` | `*…*` |
| `s` / `del` / `strike` | `~~…~~` |
| `code`（行内） | `` `…` ``（内容含反引号 → 双反引号包裹） |
| `br` | 换行 |
| `ul` / `ol` + `li`（嵌套） | `- ` / `1. ` 逐级 2 空格缩进 |
| `blockquote` | `> `（嵌套累加） |
| `pre`（含/不含 `code`） | 围栏代码块，语言取 `language-xx`；正文含 ``` 时自动加长围栏 |
| `table`（`thead/tbody/tr/th/td`） | GFM 表格（`|` 转义，分隔行 `| --- |`） |
| `hr` | `---` |

- `escapeMarkdownText(text)`：转义 `\ * _ \` [ ] < >` 和行首的 `#`、`- `、`+ `、`> `、`1. ` 等（仅作用于被改过的块 → 不制造全局噪声）。
- 未知标签：取文本内容（不丢字）。

### 2.3 工具条与编辑器组件（`components/PlanRichEditor.tsx`）

- 结构：`.plan-rt-toolbar`（一行，34px，tokens）+ `.plan-rt-doc`（`contentEditable` 的滚动容器，内层挂 `.md-preview` 排版类——`MarkdownPreview.css` 的排版规则直接复用）。
- 工具条按钮（每个 `onMouseDown` `preventDefault()` 以保住选区；`aria-pressed` 取自 `document.queryCommandState`）：
  - 块级下拉/按钮：正文（`formatBlock p`）、H1、H2、H3（`formatBlock h1/h2/h3`）
  - 行内：粗体 `bold`、斜体 `italic`、删除线 `strikeThrough`、行内代码（`insertHTML <code>` 或包 `<code>` 的 `Range` 操作）
  - 列表：无序 `insertUnorderedList`、有序 `insertOrderedList`
  - 块：引用 `formatBlock blockquote`、代码块 `formatBlock pre`、分隔线 `insertHorizontalRule`
  - 撤销 / 重做 `undo` / `redo`
  - 统一 `execCommand("styleWithCSS", false, false)`，让语义标签（`<b>/<i>/<h2>/<ul>…`）而不是内联样式出现——序列化器才认得。
- 图标：`icons.ts` 目前没有格式化图标（只有 faLink/faMinus/faRotateLeft/faRotateRight）→ 补一小批 free-solid：`faBold`、`faItalic`、`faStrikethrough`、`faCode`、`faListUl`、`faListOl`、`faQuoteLeft`、`faMinus`（分隔线复用）、`faRotateLeft`/`faRotateRight`（已有），标题用文字 `H1 H2 H3` / `正文`。每个按钮带 i18n `title`/`aria-label`（`app.planMode.rt.*`，en + zh-CN 两份）。
- 组件对外：`forwardRef`（或 `ref` 对象 prop）暴露 `getMarkdown(): string`；props：`content: string`（开启时的 Markdown，只在挂载时读一次）、`onFirstEdit: () => void`、`ariaLabel`。

### 2.4 `PlanReviewModal.tsx` 改动

- 删：`draft` 的 textarea 双栏、`PlanMarkdownPreview`、`caretLine` / `measureAnchors` / `anchorsRef` / `driverRef` / `onEditorScroll` / `onPreviewScroll` / `syncPreviewToCaret`、`useKatexReady`。
- 留：`view` 快照、`busy`、`discardArmed`（Esc / 遮罩二次确认，但有编辑就进入确认）、`working`、`notice`、页脚、头部三个按钮、Esc 监听。
- 换：body 变成 `<PlanRichEditor ref={editorRef} content={view.content} onFirstEdit={…} />`；`dirty` 由 `onFirstEdit` 置位；`run("submit" | "implement")` 改用 `editorRef.current?.getMarkdown() ?? view.content`。
- `PlanReviewModal.css`：`.plan-review-body` 双栏 grid 改单栏上下（工具条 + 文档）；删 `.plan-review-md` / `.plan-md-block` / `.plan-review-textarea` / `.plan-review-preview*`；加 `.plan-rt-toolbar`（一行，hairline 下边框，按钮 `.plan-rt-btn`，激活态 `--c-accent-text`，无 accent 填充）、`.plan-rt-doc`（`overflow:auto; padding: 10px 12px; .md-preview` 排版）。 980px 以下不再需要单列断点。

### 2.5 删除/调整的旧代码

- 删 `src/components/PlanMarkdownPreview.tsx`。
- 删 `src/utils/planScrollSync.ts`、`src/utils/planScrollSync.test.ts`。
- `src/utils/markdownBlocks.ts`：删 `MarkdownBlock` / `renderMarkdownBlocksWithLines`；加 `splitMarkdownBlocks(instance, source): string[]`（顶层 token `map` 的行区间切片，测试：与 `renderMarkdownBlocks` 一一对应、拼回去等于源文）。
- `src/utils/messageMarkdown.ts`：删 `renderMarkdownBlocksWithLinesSafe`。
- 新建：`src/utils/planEditorMarkdown.ts`、`src/utils/htmlToMarkdown.ts`、`src/components/PlanRichEditor.tsx`、`src/utils/planRichText.test.ts`。
- `src/icons.ts`：补 §2.3 的图标。
- i18n：`en.ts` / `zh-CN.ts` 加 `app.planMode.rt.*`（工具条：正文/标题 1-3/粗体/斜体/删除线/行内代码/无序列表/有序列表/引用/代码块/分隔线/撤销/重做 + 编辑器 aria 标签）。

### 2.6 待确认（4 点，默认按推荐）

1. **实现路线**：**A（推荐）** 手写 contentEditable 富文本编辑器——不新增依赖，markdown-it 渲染 + 自己的 DOM→Markdown 序列化 + 块级源文保留（diff 最小）；**B** 加 TipTap / ProseMirror / Lexical 依赖（编辑体验更稳，但 +几百 KB 依赖、其 markdown 序列化同样有表格/公式缺口，块级源文保留仍要自己做）。按 A 实施。
2. **链接 / 图片 / 公式**：**v1 保持 Markdown 字面**（`[t](u)`、`![a](s)`、`$…$` 在编辑器里是可直接改的文字，不渲染成 `<a>` / `<img>` / KaTeX）——round-trip 无损、无额外 UI；若你要可点链接 / 排版公式，需要再加链接编辑与公式的"编辑态显示源码、失焦渲染"逻辑。
3. **表格**：v1 渲染 GFM 表格、单元格文字可改、结构保持（不加增删行列按钮）；要完整表格编辑再说。
4. **工具条形态**：文字 + 图标混合（H1/H2/H3/正文用文字，其余 FontAwesome 图标），一行；不加"一键清格式"。

---

## 3. 顺序

1. 纯函数层：`planEditorMarkdown.ts`（实例）、`splitMarkdownBlocks`（`markdownBlocks.ts`）、`htmlToMarkdown.ts`（`renderMdBlock` + `escapeMarkdownText`）→ `planRichText.test.ts`（vitest）。
2. `PlanRichEditor.tsx` + 工具条 + `icons.ts` + i18n + CSS。
3. `PlanReviewModal.tsx` 接线（`getMarkdown()` → `onSubmit/onImplement`；dirty；Esc 确认）。
4. 删旧：`PlanMarkdownPreview.tsx`、`planScrollSync.*`、`renderMarkdownBlocksWithLines*`、旧 CSS。
5. 文档：`turn-policy.md`（review loop 段：双栏/同步滚动 → 富文本编辑器 + 块级源文保留）、`architecture.md`、`interface-design.md`（Plan review overlay 段）、`modules.md`、wiki `tools-overview` en/zh、`change-log.md` 一行。
6. 验证：`tsc --noEmit`、`vitest run`、`vite build`；`render-probe` 探针（`.data/tmp/plan-modal-probe.*`）实测：
   - 打开 → `.plan-rt-doc` 里是格式化富文本（h1/ul/pre/table 都在），工具条渲染；
   - 改一段文字 → `getMarkdown()` 只有该块改变（其余块与 `view.content` 对应块字节相同）；
   - 工具条粗体 / H2 / 列表 / 代码块后的 markdown 能被 `createPlanMarkdown()` 再解析回同样的结构；
   - 粘贴纯文本 / Undo 生效；
   - 点「提交修改并反馈」→ `plan_save_edit` 返回的 diff 只含被改块（后端不变，走既有探针或手工）。
7. 手工：打开计划 → 就地改 → 提交 → 确认反馈消息里的 diff 只含改动。
