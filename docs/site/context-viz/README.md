# 上下文压缩 · 可视化

一个单页 HTML + Three.js（WebGL）页面，把 `llm_complete` 的上下文压缩管线画成立体流程：
**① 触发 → ② 切分 → ③ 摘要与验收 → ④ 落地与取回**。数字一半是**真实测量**（`.data/chat.db` 的 `api_requests` 14 天聚合），一半是**直接从 Rust 源码抽的常量**。

站点位置：`docs/site/context-viz/`（随 `docs/site/` 一起发布到 GitHub Pages，`pages.yml` 不改），线上地址 <https://xlbbb-cn.github.io/ai-chat/context-viz/index.html>；入口在 Wiki 页「提示词与上下文」的 [可交互可视化](../wiki/prompts-and-context.html) 一节（源：`docs/wiki/zh/prompts-and-context.md`）。

## 打开

双击 `docs/site/context-viz/index.html` 即可（`file://` 直接可用，不需要服务器、不需要联网）。

| 文件 | 作用 |
|---|---|
| `index.html` | 页面骨架 + 样式（HUD 面板、舞台按钮、图例、tooltip） |
| `app.js` | 3D 场景 + 四个阶段 + 交互（水位/工具输出滑块、闸门场景、grep/read 复算） |
| `store.js` | 数据：`window.__STORE__`（22 个 `CONTEXT_*` 常量、7 段标题、4 个稳定段、11 个未决词、14 天 `api_requests` 聚合、`session_summaries` 计数） |
| `three.bundle.js` | three 0.187 的 IIFE 打包（与 memory-viz 同一份，本地，无 CDN） |

## 四个阶段（底部按钮 / 键盘 1–4 / 空格自动巡演）

1. **① 触发** — 上下文窗口 = 一只立着的「水位罐」，两条阈值环 `0.8`（响应后压缩）/ `0.9`（预测式预检），顶上是溢出线。
   拖面板里的滑块（20–110%）看四条路径（预测式预检 / 响应后 / 溢出→反应式保留 6 条 / 换模型）哪条亮。
   面板还有真实分布：`prompt` 大小的五档直方图 + **缓存代价**条形图（未命中是谁：append 81.7%、cold、truncated=压缩后重填、tools…）。
2. **② 切分** — prompt 被铺成一条「带子」（宽度 ∝ token）：pinned（system+skills+摘要）→ 可压缩历史 → todo → 每轮脚手架 → 最后一条用户消息。
   拖滑块（「最近一条工具输出 1.5k–60k token」）→ 按源码公式 `budget = max(6 000, (总量−静态头)/3)` 现场算 `keep_recent`（上限 12、最少 2）→ 保留窗（绿）/ older（橙）/ 边界竖线 / 3 个边界锚点金点跟着动，并做 `is_clean_split_boundary` 的对齐。
3. **③ 摘要与验收** — 老区 → `cap_transcript`（96k 字符，保头保尾）→ 摘要核心（7 个段 = `SUMMARY_SECTION_TITLES`）→ 六道闸门（finish_reason / ≥80 字符 / ≥5 段 / 未决项没丢 / 稳定段没丢 / 编造标识符 ≤2）→ 出口：金色摘要块（`clip_summary` 8k 保头保尾）或蓝色机械账本（`merge_summary_lines` 120 行保头保尾）。
   点 5 个场景（合格 / 编造 3 个标识符 / 未决项被写成已完成 / 丢了稳定段 / length 截断）看闸门逐个亮绿/红——闸门逻辑是 `accept_summary` 的 JS 复刻，跑在固定的 DEMO transcript 上。
4. **④ 落地与取回** — 重建后的顺序（`rebuild_context_messages`：pinned → 摘要消息（四条 framing 行）→ todo → 每轮脚手架 → 保留窗）；被压的消息沉到下面的「history 地窖」。
   面板给 `session_summaries` 的覆盖点（`covered_messages` / `boundary_text`）实测、`history_recall` 的上限（1.5k/6k/20/40）。
   点查询 chip（`retry.rs` / `cargo test` / `30 秒` / `jitter`）→ 在归档里 `grep`，点一行 = `read(id)` 返回原文，3D 里一道束把那条拉上来。

## 数据是真的，动画是示意

- `store.js` 由 `.data/scripts/context-viz-data.cjs` 生成：
  - **常量**（22 个）：`CONTEXT_COMPRESSION_THRESHOLD 0.8`、`CONTEXT_PRECHECK_RATIO 0.9`、`CONTEXT_KEEP_RECENT_MESSAGES 12`、`CONTEXT_KEEP_MIN_TOKENS 6_000`、`CONTEXT_KEEP_SHRINK_DIVISOR 3`、`CONTEXT_REACTIVE_KEEP_RECENT_MESSAGES 6`、`CONTEXT_SWITCH_MIN_NEW_MESSAGES 2`、`CONTEXT_MIN_COMPRESS_MESSAGES 4`、`CONTEXT_BOUNDARY_ANCHORS 3`、`CONTEXT_SUMMARY_*`、`CONTEXT_MAX_COMPRESSIONS_PER_TURN 2` 等（从 `src-tauri/src/llm_complete.rs` / `context.rs` 正则抽出）＋ `SUMMARY_SECTION_TITLES` / `STABLE_SECTION_TITLES` / `UNRESOLVED_MARKERS`（从 `context.rs` 抽出）＋ `history_recall.rs` 的五个上限。
  - **实测聚合**（14 天窗口，只出聚合数字，**不含任何会话 id 或消息正文**）：`api_requests` 的 rounds / sessions / prompt / cached / uncached / hit、按 `prefix_break` 归一后的 8 类未命中分桶（append · cold · truncated · tools · system@idx · user@idx · skills@idx · assistant@idx）、prompt 的五档直方图与 p50/p90/max、`session_summaries` 行数 / `covered_messages` 合计 / 摘要长度。
- ② 的切分是**浏览器侧复算**：`deeper_keep_recent`（1/3 预算、6000 下限、12 上限、最少 2）＋ `is_clean_split_boundary`（不在 tool / tool_calls 上切）。TAPE 的消息序列是示意用的 50k 级 prompt（33 条历史 + pinned + tail）。
- ③ 的闸门是 `accept_summary` 的逐条复刻（顺序一致：finish_reason → 长度 → 段数 → 未决 → 稳定段 → 标识符落地，含 `summary_section_count` / `mentions_unresolved` / `summary_identifiers` / `looks_like_a_literal` / `identifier_grounded`）；DEMO transcript 与五个摘要场景是合成的，不是真实会话。
- ④ 的 `grep` / `read` 跑在同一段 DEMO 归档上（6 条，id 102–107），仅示意 `history_recall` 的用法与上限。

## 重新生成数据

```powershell
node ./.data/scripts/context-viz-data.cjs         # → 重写 store.js
node ./.data/scripts/context-viz-data.cjs --days 30
```

## 依据的源码

- `src-tauri/src/llm_complete.rs` — `CONTEXT_COMPRESSION_THRESHOLD`、`CONTEXT_PRECHECK_RATIO`、`CONTEXT_KEEP_RECENT_MESSAGES`、`CONTEXT_KEEP_MIN_TOKENS`、`CONTEXT_KEEP_SHRINK_DIVISOR`、`CONTEXT_REACTIVE_KEEP_RECENT_MESSAGES`、`CONTEXT_MAX_COMPRESSIONS_PER_TURN`、`CONTEXT_MIN_COMPRESS_MESSAGES`、`CONTEXT_BOUNDARY_ANCHORS`、`CONTEXT_SWITCH_MIN_NEW_MESSAGES`、`CONTEXT_SUMMARY_MAX_LINES/MAX_CHARS/MIN_CHARS/INPUT_CHARS/MIN_SECTIONS`、`CONTEXT_LEDGER_*`、五个 `CONTEXT_*_MARKER`
- `src-tauri/src/llm_complete/context.rs` — `deeper_keep_recent`（361）、`compress_prepare`（403）、`split_context_for_compression`（~440）、`is_clean_split_boundary`（223）、`summary_section_count`（755）、`accept_summary`（923）、`ungrounded_identifiers`（896）、`clip_summary`（965）、`merge_summary_lines`（270）、`cap_transcript`（625）、`SUMMARY_SECTION_TITLES` / `STABLE_SECTION_TITLES` / `UNRESOLVED_MARKERS` / `CONTEXT_SUMMARY_MAX_UNGROUNDED_IDENTIFIERS`、`SUMMARY_REQUEST_PREFIX_BREAK = "summary"`
- `src-tauri/src/tools/history_recall.rs` — `MESSAGE_CHARS 1_500`、`OUTPUT_CHARS 6_000`、`MAX_MATCHES 20`、`SCAN_ROWS 2_000`、`SNIPPET_CHARS 160`、`MAX_RANGE 40`
- `src-tauri/src/llm_complete/engine.rs` — 四条触发路径的调用点（预检 `CONTEXT_PRECHECK_RATIO` / 响应后 `CONTEXT_COMPRESSION_THRESHOLD` / 反应式溢出 / `compress_for_switch` 换模型）
