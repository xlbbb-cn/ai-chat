# 消息渲染性能优化方案（transcript render performance）

> 状态：**已实施**（2026-12-12，见 §6）。调查日期 2026-12-11，基线 v3.15.1（已安装版本即当前源码，
> 已包含 `0b3ec9a perf(transcript): repaint only the tail block`，所以「整段 innerHTML 重写」
> 这一层问题已经不存在，卡顿的来源在别处）。

## 1. 现象与结论先行

**现象**：一条回复文字很多时，整个窗口卡顿（不只是这条消息，滚动、输入、悬浮都有迟滞）。

**结论**：单次刷新在 JS 侧并不贵，贵在 **每帧的合成与绘制**，以及 **每次刷新多出来的
强制布局**。量化（headless Edge，无 GPU、无亚克力，36k 字符回复，60 次刷新）：

| 阶段 | 中位 | p90 | 最大 |
|---|---|---|---|
| React commit（App 整体 + 这一行） | 1.4 ms | 2.8 ms | 55.7 ms |
| 布局 effect：DOM 写（只写尾块） | 0.6 | 1.1 | 27.3 |
| └ 路径高亮（整条回复扫一遍） | 1.1 | 2.3 | 5.0 |
| └ 逐字 reveal 的 span 包裹 | 1.3 | 2.7 | 5.2 |
| 强制布局（`scrollHeight` / `offsetHeight`） | 1.4 | 4.3 | **69.6** |
| 到下一帧 rAF | 7.5 | 15.6 | 43 |

三个数字解释卡顿：

1. **每条回复 3 649 个元素、6 382 个文本节点**。36k 字符的回复在真实 app 里还有
   `text-rendering: optimizeLegibility` + `filter: blur()` 逐字动画；在亚克力 + GPU 合成
   的 WebView2 里，一帧内的文字栅格化与图层合成成本是 headless 的数倍。这是「整窗卡」
   而不是「这条消息卡」的根因：合成线程被这条回复的层占满，其余 UI 一起等。
2. **每次刷新至少两次强制布局**（见 §3.3），最大 70 ms —— 单这一项就吃掉 4 帧。
3. **路径高亮每次刷新都从整条回复的根开始扫**（`highlightFilePaths(el)`），与回复长度
   成线性关系；到 36k 时它已与 DOM 写本身同量级。

## 2. 不做的事（已经是对的，别改回去）

- `ChatMessage` 已 `memo`，未变化的行不重渲染（`App.tsx:7156` 的 `prev.map` 保对象身份）。
- 回复体已按块增量写（`utils/replyBlocks.ts`），闭合的块保留节点。
- 流式文本已节流到 110 ms 一次 commit（`utils/messageStream.ts` 的 `useStreamedText`）。
- 子代理面板 / 工具行已 400 ms 批量刷新。

## 3. 方案（按收益/风险排序）

### 3.1 合成层：让长回复不再「整段都是活动图层」 ★★★ 最大收益

`.stream-char` 的动画是 `opacity + filter: blur(0.22em → 0)`。`filter` 动画让每个 span
成为独立合成层，而一条 36k 回复在 110 ms 内到达的字符可被包进最多 120 个 span；它们
在 200 ms 内都带模糊。再加上 `text-rendering: optimizeLegibility` 对每个层做字距调整。

改法（`src/components/ChatMessage.css`，`ChatMessage.tsx` 不动）：

- 动画改为 **只动 `opacity`**（`keyframes message-stream-char` 去掉 `filter`），把「由虚到实」
  的观感用更短的淡入 + 已有的 stagger 保留。视觉差异：少了 0.22em 的轻微虚化，逐字节奏不变。
- 动画结束后 **移除 `will-change`/层提示**（当前没写 `will-change`，所以无需处理）。
- `.message-content` 的 `text-rendering: optimizeLegibility` 改为 `geometricPrecision`？
  —— **不改**。`optimizeLegibility` 在 14px 正文上对 CJK 的作用是 kerning/liga；真正贵的是
  它作用在 *动画层* 上。去掉 `filter` 后它就不再贵。保留。

接口规范检查：`prefers-reduced-motion` 下 `animation: none` 已存在；去掉 `filter` 不改任何
token，不涉及 `docs/agents/interface-design.md` 的禁用项（它禁止的是自造 hex / 自造 blur 值，
这里是删除一个效果）。需要确认一点：**逐字 blur 是否属于设计上要保留的「materialise」观感**
（`ChatMessage.css:378` 的注释写的是 "softly out of focus, then resolves"）。如果设计上
必须保留，退一步：只在 **本次 commit 新到达的那一组** 上做 blur，之前的 span 一律只淡入。

### 3.2 路径高亮：只扫新写入的块 ★★★ 低风险，收益随长度线性

`highlightFilePaths(el)` 现在每次 HTML 变化都对整个 `.message-content` 建 TreeWalker。
`writeReplyBlocks` 已经知道 **哪些块是新写的**（`mountedBlocksRef` 的 `blocks` 与上一次比较）。

改法（`src/utils/replyBlocks.ts` + `ChatMessage.tsx`）：

- `writeReplyBlocks` / `writeReplyTail` 返回值增加 `written: HTMLElement[]`（本次被替换或
  新增的顶层块的元素）；`writeReplyBulk` 返回全部块。
- `ChatMessage.tsx` 的 `highlightFilePaths(el)` 改为对每个 `written` 块调用；`hydrateLocalImages`
  同理（它本身是 `querySelectorAll`，便宜，但也没必要全扫）。
- 已写块里的 `.file-path-token[data-pending]` 的「降级」回调仍用 `root.querySelectorAll`，
  保持不变（它只在 IPC 回包时跑一次）。

注意 `highlightFilePaths` 的 idempotence 依赖「已包裹的 span 被 `closest` 跳过」，所以对
新块重复调用是安全的；对旧块不再调用也不会漏（旧块文本不会再变——markdown 的行导向性
是 `markdownBlocks.ts` 已经依赖的不变量）。

### 3.3 强制布局：把每次刷新的 2–3 次同步布局压到 1 次 ★★

每次 token 的 App commit 之后：

1. `App.tsx:1631` 的 tail-follow effect（依赖 `[messages]`）写 `el.scrollTop = el.scrollHeight`
   → 读 `scrollHeight` 强制布局；随后 `syncScrollEdges()` 再读 `scrollHeight/clientHeight`。
2. `ChatMessage.tsx:723` 的 `el.textContent` 不是布局读取，没问题。
3. `App.tsx:1645` 的 `onScroll` 在程序滚动后触发，又读三次几何量。

改法（`src/App.tsx`）：

- tail-follow effect 改为 **rAF 合并**：在 effect 里只置一个 `needsFollowRef`，由一个 rAF
  回调统一做「写 scrollTop → 读一次几何 → 切换两个 shade class」。程序滚动触发的 `scroll`
  事件里，`programmaticScrollRef` 已经过滤掉一次，但 `syncScrollEdges` 仍会被 `onScroll` 再
  跑一遍——让 `onScroll` 也走同一个 rAF（合并同一帧内的多次 scroll 事件）。
- 用 `ResizeObserver` 监听 `.messages` 的内容尺寸变化代替「每次 messages 变化都读」——
  这样只有真正改变高度的刷新才触发几何读取，纯横向变化（几乎不会有）不读。

收益：每次刷新从 2–3 次强制布局降到 ≤1 次，且发生在 rAF 里（样式/布局已经脏的那一次，
几乎免费）。

### 3.4 离屏行不参与布局：`content-visibility: auto` ★★ 中风险，需实测

`.messages` 是 `overflow-y: auto` 的 flex 列，所有历史行都在 DOM 里完整布局。一条 36k 回复
高约 20 屏，滚到上面时它依然整段参与布局与绘制。

改法（`src/components/ChatMessage.css`）：

```css
.chat-message-shell {
  content-visibility: auto;
  contain-intrinsic-size: auto 80px;
}
```

- `auto` 让 Chromium 跳过离屏行的布局与绘制；`contain-intrinsic-size: auto 80px` 用
  「记住的真实尺寸」避免滚动条跳动（`auto` 关键字 = 首次量过后记住真实高度）。
- 风险：**正在流式的那一行不能用**——它每 110 ms 变高，`content-visibility: auto` 在可见时
  等同 `visible`，所以其实安全；但 `contain-intrinsic-size` 在它首次离屏再回屏时会先用
  估算值，再校正，可能有一帧跳动。对 `message.streaming` 的行不加（用 `.chat-message-shell.live`
  或 `:not()` 排除）。
- 另一个风险：`content-visibility` 使元素成为 **尺寸包含块**（`contain: size layout paint`
  当离屏时），`position: fixed` 的后代（mention popup 用 Portal，不在此树内）不受影响；
  但 PDF 导出的 `cloneNode` 不受影响。需要在 light/dark × palette × glass 矩阵下目检一次。

### 3.5 逐字 reveal：包 span 的 TreeWalker 只走尾块 ★ 低风险

`ChatMessage.tsx:899` 的 `createTreeWalker(el, SHOW_TEXT)` 每次刷新遍历整条回复的 6k 文本
节点以找到 `activeFrom` 之后的节点。可以：从 `schedule.base` 反推它所在的块（每个
`MountedBubble` 记录自己的文本起止偏移），只在该块及之后的块里走。实现略复杂，收益 ~1 ms/次；
**放在 3.2 之后看还需不需要**。

### 3.6 把流式那一行从 App 的 commit 里隔离出去 ★★ 结构性，放最后

`App.tsx` 是 7.5k 行、59 个 hook 的单一组件，`messages` 是它的 state，所以每个 110 ms
commit 都要重跑整个 App 函数体并协调 `messages.map` 之外的那 ~150 个 JSX 节点。目前
这些子树多数是 `memo` 过的或 props 稳定的，commit 中位 1.4 ms —— **不是主因**。只有当
3.1–3.4 做完仍有可见卡顿时再考虑：把 `messages` + 流式回调搬进一个 `Transcript` 组件
（自己的 state），App 只持有 `sessionId`。这是较大的重构，本方案不包含。

## 4. 验证方式

1. **量化**：`.data/scripts/perf-probe.ps1`（36k 回复、60 次刷新；和 `blocks-probe.ps1` 同一套 CDP
   驱动）在改动前后各跑一次，比较 `commitMs` / `forcedLayoutMs` / `frameToRafMs` 的 p90 与 max。
2. **真实窗口**：release 构建下开一条 30k+ 回复（本工作区 `71f2e345…` 会话里有一条 33.8k 的），
   流式期间滚轮滚动、在输入框打字，目测是否仍卡。亚克力 standard + 深浅两套各看一次。
3. **规范**：`npx tsc --noEmit && npx vite build`；接口矩阵 light/dark × 3 palette × 4 glass
   目检（3.1 改了一个动画，3.4 改了包含性）。
4. **回归**：`& ./.data/scripts/blocks-probe.ps1`（块写入与整写一致性不受 3.2 影响，但 3.2 改了
   `replyBlocks.ts` 的返回类型，需要跑）。

## 6. 实施结果（2026-12-12）

| 步 | 结果 |
|---|---|
| 3.2 高亮只扫新写入的块 | **已做**。路径高亮中位 2.0 → 0.4 ms，p90 3.4 → 0.8 ms，60 次合计 127 → 35 ms（36k 回复）；DOM、305 个路径 chip 与改前相同。 |
| 3.5 reveal 只走尾块 | **已做**（与 3.2 共用 `writtenReplyBlocks`）。耗时没变（中位约 2.4 ms，成本在创建 span），但等价性已验证：60 次 flush 每一次包进 `.stream-char` 的字符完全相同。 |
| 3.1 去掉 blur（方案 a） | **已做**。`filter: blur` 从 keyframes 里去掉，只动 opacity。 |
| 3.3 强制布局合并 | **没做，实测否定了前提**。每次 flush 只有 **1 次**强制布局：`scrollHeight` 这一次读取占了 249 ms 总量里的 248.5 ms，后面的读取都在干净的布局上。挪进 rAF 只是把同一次布局换个位置，不会变少。 |
| 3.4 `content-visibility: auto` | **没做，实测看不到收益，且有裁切风险**。预填 24 条 8k 回复后流式，强制布局中位 2.0 → 2.2 ms（p90 在噪声内）。它带来的 paint 收益在 headless 里量不出来；而 `content-visibility: auto` 始终带 paint containment，会把溢出消息壳的内容裁掉（推理卡标题的负边距、导出/打印读取的子树）。要上需要在真实窗口里做 glass 矩阵目检。 |

方案里原有一个估计被实测纠正：流式过程中**没有**中途整段重写（36k 回复 60 次刷新 = 1 次首绘 + 59 次尾块写入），改前改后超过 16 ms 的都只有首绘和 settle 那两次。单次刷新的 JS 工作合计只有几毫秒，所以「整窗卡顿」的剩余部分只能来自合成层（3.1），这一层需要在真实窗口里确认。

探针已从 `.data/tmp` 迁到 `.data/scripts/perf-probe.ps1`（用法见其文件头）。

## 5. 实施顺序与预计改动

| 步 | 文件 | 改动量 | 风险 |
|---|---|---|---|
| 3.2 路径高亮只扫新块 | `utils/replyBlocks.ts`、`components/ChatMessage.tsx` | ~40 行 | 低 |
| 3.3 强制布局合并 | `App.tsx`（tail-follow + onScroll + RO） | ~40 行 | 低–中（滚动跟随是用户可感知行为） |
| 3.1 去掉 blur 动画 | `components/ChatMessage.css` | ~10 行 | 视觉，需确认 |
| 3.4 content-visibility | `components/ChatMessage.css` | ~8 行 | 中，需矩阵目检 |
| 3.5 reveal 只走尾块 | `components/ChatMessage.tsx` | ~30 行 | 可选 |

每一步单独提交（英文主题 + 中文正文），`AGENTS.md` 的 Change log 各加一行。
