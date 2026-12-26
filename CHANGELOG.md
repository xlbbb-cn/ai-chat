# Changelog

本文件由 `scripts/gen-changelog.cjs` 从两个 tag 之间的提交信息生成，请勿手工编辑：

```bash
npm run changelog -- --from <上一个 tag> --to <本次 tag> --details --write
```

条目按 Conventional Commits 的类型分组，作用域加粗；工作区里提交标题是英文、正文是中文，
所以带 `--details` 时是中英对照。

只保留最近 20 个版本；更早的版本见 [Releases](https://github.com/xlbbb-cn/ai-chat/releases)。

## [v3.17.1](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.17.1) — 2026-12-26

### 新增

- **ui**: move the sleep-lock mark to the right end of the titlebar, icon only ([`25cca34`](https://github.com/xlbbb-cn/ai-chat/commit/25cca347f529093ad7aaf066fea3a6343ca7ce82))
  - src/components/TitleBar.tsx：睡眠锁定标记只渲染 `faBolt`，文字不再可见；状态文本（`已阻止休眠` / `已阻止休眠 · 本轮 mm:ss`，随每秒 `now` 刷新）移到 `aria-label`，`title` 为 `状态 · app.timers.sleepLockHint`。文字逻辑抽成 `sleepLockState`，未增删 i18n 键。
  - src/App.css：`.sleep-lock-badge` 改为 22×22 图标章（4px 圆角、hairline `--c-border` + `--c-surface` 底、闪电 10px `--c-success` 居中），`margin-left: auto` 使其靠右（`.titlebar-drag` 最后一个子元素，紧邻 `⋯` 菜单，bar gap 6px），`flex: 0 0 auto` 窄窗不收缩；删掉胶囊的 padding/gap/font-size/transition；同步修正 `.titlebar-title` / `.titlebar-workspace-wrap` / `.titlebar-workspace` 里过时的注释。
  - docs/agents/interface-design.md：Window chrome 表左簇行去掉 sleep badge、`Git branch mark, control` 行改写、新增 `Sleep-lock mark` 行；新增 `PATCH v2.8` 取舍表。
- **ui**: add the git branch mark and new-workspace action to the titlebar ([`1fbdadf`](https://github.com/xlbbb-cn/ai-chat/commit/1fbdadfbc6bce62c16ba803ef9a5ff5e828ceec5))
  - src-tauri/src/git.rs、src-tauri/src/ipc/workspace.rs、src-tauri/src/lib.rs：新增工作区 git 事实与分支切换。`head()` 直接读 `<gitdir>/HEAD`（向上找 `.git`，`gitdir:` 指针覆盖 worktree/submodule；`ref: refs/heads/x` 取分支名，40/64 位 hex 取前 7 位短 hash + `detached`），不 spawn git、不弹控制台、git 未安装也可用；`branches()` 用 `for-each-ref --format=%(HEAD)%09%(refname:short) refs/heads`，`switch()` 用 `git switch -- <branch>`（`platform::no_window` + `GIT_TERMINAL_PROMPT=0`，失败回传 git 原文）。`workspace_git_head` 非仓库返回 `Ok(None)`；`workspace_git_switch` 在 `state.turns.any()` 时拒绝，与 `set_workspace_dir` 同一条守卫；三个命令都 async + `spawn_blocking` 并登记进 `generate_handler!`。模块内 5 个单测（HEAD 解析、向上查找、`gitdir:` 指针、真实 `git init` 的列表/切换/游离/拒绝）。
  - scripts/gen-plugin-catalog.py、src-tauri/src/plugins/bridge/catalog.rs：`workspace_git_switch` 进 WRITE 名单并重新 `--emit`（顺带写回 `get_review_queue_count`、`list_skill_usage` 两条既有的 doc summary 漂移）。scripts/baselines/module-edges.txt 只按排序手工补 `git -> platform` 与 `ipc -> git` 两条——树上本就有约 20 条既有未入基线的新边，没有跑 `--update-baseline` 把它们一并纳入。
  - src/api/workspace.ts、src/types/workspace.ts、src/i18n/messages/en.ts、src/i18n/messages/zh-CN.ts：`GitHead` / `GitBranch` 类型与 `getWorkspaceGitHead` / `getWorkspaceGitBranches` / `switchWorkspaceGitBranch`，新增 10 个文案键（新建工作区三项；分支提示、游离提示、当前标记、加载、空态等）。
  - src/components/TitleBar.tsx、src/App.css：工作区菜单新增 `新建工作区…`，原生保存对话框命名+选位置，路径交给现有 `switchWorkspace` → `prepare_workspace` 负责建目录与 `.data`。工作区指示器右侧渲染分支标记（`faCodeBranch` + 名字；非 git 仓库不渲染任何东西），点击开本地分支弹层（复用工作区菜单框架与折叠动画），当前分支行 `disabled` 但不降透明度，仅流式或切换中禁用 + 55%；选定即 `git switch`，失败原文弹窗并重读 HEAD。HEAD 在工作区变化、回合起止、窗口聚焦、开菜单时重读，`headReadSeq` 防止旧响应覆盖新值。
  - docs/agents/interface-design.md、docs/agents/modules.md、docs/agents/architecture.md、docs/agents/change-log.md：Window chrome 表加 git 分支标记与分支弹层两行、记 PATCH v2.7 与拒绝的诱惑；模块图加 `src/git.rs`；架构文档补 git 分支标记条目；change-log 顶部一行。
- **ui**: add internal volume shading to the home rabbit face ([`b25c65f`](https://github.com/xlbbb-cn/ai-chat/commit/b25c65fe93e5d1ed9f286ca36966b05bae297b07))
  - RabbitFace.tsx 新增可选 sculpted 参数（默认 false）：在头部椭圆内、眼睛图层下方绘制左上受光/右下背光的球面径向明暗与两道内缘明暗弧，渐变 id 用 useId 隔离；轮廓、位置、四种状态色（currentColor）和眼睛 --c-bg 镂空均不变，不加外投影/外发光/滤镜。
  - App.tsx 首页普通与可点击两个分支传 sculpted；notify.tsx 不传，桌面通知卡的兔头保持扁平。
  - App.css 在明/暗 token 区新增 --rabbit-vol-* 颜色 token，并在 .rabbit-hop 作用域配置 stop-color 规则，token 之外无字面色值。
  - interface-design.md 与 change-log.md 记录 mark 内部体积明暗这一例外及其范围（不动托盘与其它标记）。
- **ui**: lay out the inspector's tool input and output as JSON ([`38f6438`](https://github.com/xlbbb-cn/ai-chat/commit/38f643875f7b62651d64a963e72dfc85fbbf90da))
  - utils/payloadFormat.ts（新）：`formatPayload` 把一次调用的参数/结果按 JSON 排版——一行一成员，字符串里的 `\n` / `\t` / `\"` / `\\` / `\uXXXX` 解码成实际字符（脚本、命令、写入的文件正文因此按行显示），`\r` 丢弃以免 CRLF 变双换行；用字符级走查而不是 `JSON.parse`，所以被后端 2000/4000 字符截断、尾部带 `…` 的载荷同样能排版，且只在「能解析的 JSON」或「以 `…` 结尾且形如 JSON 对象/数组」时才动手，普通文本结果与恰好以 `{` 开头的代码片段不动
  - InspectorPanel.tsx：去掉原来的 `prettyInput`（`JSON.stringify` 保留 `\n` 转义，截断后 `JSON.parse` 失败直接退回一行原文），输入与输出都走 `formatPayload`；顺带整理组件注释
  - utils/payloadFormat.test.ts（新）：8 个用例——缩进、`\n` 解码、嵌套数组与空容器、转义解码、截断载荷、非 JSON 文本与代码片段原样返回
  - docs：modules.md 加 `utils/payloadFormat.ts` 一行，change-log 对应行同步
- **ui**: add the right-dock inspector for one tool call ([`869d190`](https://github.com/xlbbb-cn/ai-chat/commit/869d19066cd1997732d3de20c72f40612d2a346c))
  - tools/outcome.rs, types/chat.ts：`ToolOutcome` 增 `input`（参数 JSON，2000 字符截断）与 `output`（结果头部，4000 字符截断），`measure` 用现有 `args`/`result` 直接填充，`for_transcript` 只清 `preview`/`last_line`，二者不受交互记录开关影响（开关默认关闭，否则面板永远「未记录」）；新增 1 个测试并扩充记录开关测试
  - InspectorPanel.tsx/.css（新）：右 dock 显示一次调用的输入与输出，JSON 可解析时缩进，Escape 关闭，复用 `.panel-header`/`.close-btn`
  - ToolCallGroup.tsx/.css, ChatMessage.tsx, App.tsx, App.css：展开行成为可点目标（Enter/Space 可达，行内输出折叠与取消按钮 stopPropagation 保留），选中行高亮；`.messages` 包进 `.transcript-region`，右面板绝对定位其中（高度等于 message 区，不占工具栏与输入区），复用 `SIDEBAR_SPRING` + 镜像 `RIGHT_PANEL_HIDDEN`；历史页条目的解析优先取 transcript 里的实时条目，否则用点击时的快照，会话切换即关闭
  - utils/format.ts, icons.ts, i18n：`formatDuration` 移出 ToolCallGroup 两处共用，加 `faAnglesRight` 与 `inspector.*` 文案
  - docs：interface-design.md PATCH v2.6、modules.md、change-log 同步
- **timer**: schedule a timer at a local wall-clock time ([`cbf8238`](https://github.com/xlbbb-cn/ai-chat/commit/cbf8238df7ee3059b9740f2407862abf5e67ebe6))
  - tools/timer.rs, schema.rs, execute: `timer_set` 新增 `at`（`HH:MM[:SS]` = 今天该时刻、已过顺延到明天；`YYYY-MM-DD HH:MM[:SS]`，本地时区、DST 空档报错），与 `delay_seconds` 二选一，`resolve_fire_at` 的报错列出 WALL_CLOCK_FORMS，`schedule_at` 接管调度、`schedule` 退化为薄封装，幂等与 1 s–30 天窗口不变；新增 6 个单测
  - prompt.rs, llm_complete/engine.rs：`clock_note` 的开关由 `&VoiceConfig` 改为 `enabled: bool`，选中 `timer` 工具时即使语音层关闭也注入时钟（`at` 必须对着 `Now:` 行算）；TIMER 提示补 `at` 用法
  - 前端 App.tsx, utils/time.ts, i18n：新增 `formatFireAt`，定时器 chip 的 title 前置绝对触发时间（`app.timers.firesAt`）
  - docs：wiki en/zh、architecture.md 与 change-log 同步
- **llm**: make a compressed context recoverable and gate the summary ([`e9b1953`](https://github.com/xlbbb-cn/ai-chat/commit/e9b1953ba5c642a4e7a1f02ecb2595e4107229b8))
  - llm_complete/context.rs：新增 `compress_prepare`（只读拆分 + 表决）—— 被拒或没有可压缩内容时 `all_messages` 逐字节不变：原来两条退回路径都会 `rebuild_context_messages`，把 todo 块和每轮脚手架挪到保留窗之前，等于 白白付一次冷重填
  - llm_complete/context.rs：`merge_summary_lines` 超 `CONTEXT_SUMMARY_MAX_LINES` 时保头保尾并插 `[… N lines omitted …]`（原来 `split_off` 丢头部——原始意图、 最初完成的工作都在那里，同文件 `cap_transcript` / `clip_summary` 早就保头）
  - llm_complete/context.rs：`accept_summary` 改收 `SummarySource { transcript, previous }`，在形状检查之上加三道确定性检查：未决工作被写成已完成 （`mentions_unresolved` 两边对比）、上一版摘要的四个 `STABLE_SECTION_TITLES` 被丢、`ungrounded_identifiers` 编造标识符超过 2 个（反引号内、snake_case、 文件名、多段路径都要在 transcript 里出现过）
  - llm_complete/context.rs：摘要提示词加两条硬规则（不得引入 transcript 没有的 路径/符号/结论；未完成的事必须仍写成未完成）；上一版摘要从「merge it — do not lose its information」改成「incremental UPDATE, not a rewrite」框架，要求前 四段原样保留、只重写 6-7 段——递归改写摘要会逐次漂移
  - llm_complete/context.rs：`log_summary_request` 把摘要请求写进自己的 `api_requests` 行（`prefix_break = "summary"`）；`db/monitor.rs` 的 context in use / 最新 model 与 `security.rs::user_injection_report` 用 `COALESCE(prefix_break,'') <> 'summary'` 排除它（否则摘要 prompt 会被当成 「当前上下文用量」，注入报告的 delta 链也会被它打断）；`ContextCompressor` 新增 `session_id` 用于归属
  - llm_complete.rs：新增 `CONTEXT_SUMMARY_RECALL_NOTE`（第四代摘要 framing 行）， `render_summary_message_body` 写入、`extract_summary_body` 逐代剥离——老行 仍可解析
  - tools/history_recall.rs（新）：只读工具 `history_recall`——`grep`（文本或正则， 返回 `#id [role] 时间戳` + 一行上下文）/ `read`（id 或 id 区间原文）；每条 语句都钉死 `session_id = ?1`，看不到别的会话；输出刻意限长（单次 6K 字符、 单条 1.5K、区间 ≤40 条），因为取回结果会作为不缓存的尾部输入追加
  - tools/{mod.rs,execute/mod.rs,schema.rs}：注册 + 分发 + schema 描述； config.rs `effective_tools` 恒定追加 `history_recall`（像 `plugin` 一样）， 压缩自己会发生，回查的路必须不问自来；`src/toolKinds.ts` 给 read 色 + 放大镜
  - docs/agents/{architecture.md,turn-policy.md,modules.md,change-log.md} 与 wiki en/zh（prompts-and-context、interface-and-chat、tools-overview）：压缩 段落按代码对齐（7 段 / min 5 / 保留窗由 `deeper_keep_recent` 决定 / 子代理在 `agents/mission.rs`）、验收门三查、摘要请求入日志、取证工具与指针行

### 修复

- **ui**: glide the home rabbit's gaze from its current position ([`590f0cb`](https://github.com/xlbbb-cn/ai-chat/commit/590f0cb60cdb452baf5fb6eea9b9e219bcbe0725))
  - rabbitIdle.ts 新增纯函数 rabbitGazeDurationMs / rabbitGazeAt（inout/out 缓动）与 rabbitPointerGazePlan：随机看位移按距离取 200–440ms 缓入缓出，指针大幅切换（>2.5 单位）用 180–300ms 缓入缓出、小幅跟手用 100–180ms 缓出。
  - useRabbitIdle.ts 记录最后写入 DOM 的位置 pos，所有位移从当前 pos 插值到新目标（不再用 look * p 从 (0,0) 起算）；合并为单一自停 rAF 循环推进位置 tween、随机看阶段（去程→800ms 停留→回程）和微笑 cross-fade。指针打断、离开窗口、blur、微笑打断看动作全部改为平滑过渡，仅卸载/换脸清理立即 place(0,0)；重复触发微笑只顺延停留、不闪变。
  - rabbitIdle.test.ts 新增 7 个测试覆盖左→右首帧不跳、中点过中心、单调不回跳、夹紧边界、零位移完成与指针重定向连续收敛。
  - interface-design.md 与 change-log.md 同步视线 tween 契约；托盘图标仍按设计整帧切换，未改动。
- **ui**: render the thinking body and tool rows a transcript page loads ([`b8739ed`](https://github.com/xlbbb-cn/ai-chat/commit/b8739eddb8f8cca680c56c39f5fa19395c53eacf))
  - ChatMessage.tsx：`storedReasoning` 改 `message.reasoning_content || embeddedThought.reasoningContent || null`。`embeddedThought.reasoningContent` 在没有内嵌 `<details>` 块时是空串而不是 nullish，`??` 被空串短路，转写页按行 id 取回的思考正文（`loadedReasoning`）永远渲染不出来（卡片在、正文空白）
  - ToolCallGroup.tsx：列表 key 改 `entry.task_id || \`stub-${index}\``。digest 桩条目的 `task_id` 全是空串，重复 key 让真实列表到达时协调到错误的行，残留空壳 stub 并出现重复行，折叠再展开才恢复
- **memory**: gate two test-only entry points behind cfg(test) ([`7007669`](https://github.com/xlbbb-cn/ai-chat/commit/700766982ae0a2f06bf5a25bc5162036e71f015e))
  - gate.rs / review.rs：`check_evolution_candidate` 与 `clear_review_queue` 在生产构建里已无调用点（写路径直接调 `check_evolution_candidate_excluding`，维护流程改用 `remove_reviews` 只删已展示条目），加 `#[cfg(test)]` 归位为测试专用入口，并订正 review.rs 里那句失效的「维护结束时调用」注释。
  - mod.rs：gate.rs 唯一的 `pub` 项被 `cfg(test)` 掉后，`pub use gate::*;` 在非测试构建成了空重导出（unused_imports），拆成 `#[cfg(test)] pub use gate::*;` 与 `#[cfg(not(test))] pub(in crate::tools::memory) use gate::*;` 两行互斥，两种构建都零警告，没有用 `#[allow(...)]` 压警告。

### 重构

- **ui**: remove the 1px token-usage bar above the composer ([`b7dd241`](https://github.com/xlbbb-cn/ai-chat/commit/b7dd241c922393676057c07a3e8a90c7863a5a02))
  - src/App.tsx：删掉 `.usage-panel` 的 progressbar 块（`role="progressbar"` / `usage-panel-fill` / `usage-panel-sweep` 与其 `aria-*`），token 用量统计原样保留：`chat-usage` 监听、`usage` 累计、`usageReady`、`turnStats` 与回答页脚的统计都不动，同一批数字改挂到 `.input-area` 的 `data-context-usage` / `data-cache-hit` / `data-context-pending` / `data-context-label` 上（界面不画线，数字仍可观测，`noUnusedLocals` 也仍满足）；顺带把 5 处还提「用量条」的注释改成对应说法。
  - src/App.css：删 `.usage-panel` / `.usage-panel-fill(.danger)` / `.usage-panel-sweep` / `@keyframes usage-panel-sweep` 与只为它们存在的 `prefers-reduced-motion` 块；`.input-area` 的 `border-top: 1px solid transparent` 保留（维持高度、无 1px 位移），`.input-area` / `position: relative` / `.mention-progress` 三处注释不再描述用量条。
  - src/components/MonitorPanel.css：2px 轨道注释去掉与输入栏 1px 边条的对比。
  - docs/wiki（en/zh 各四篇）：interface-and-chat / prompts-and-context / quick-start / mcp-servers 改述为「界面不再画用量条，比例仍随每次请求回报」，interface-and-chat 故障表里「用量条一直扫动」那行删掉；docs/agents/change-log.md 记一行。

### 文档

- **wiki**: document the git branch mark, new workspace and sleep-lock mark ([`25b9717`](https://github.com/xlbbb-cn/ai-chat/commit/25b97179c39340e804d77b3e46187501b0fdac9d))
  - docs/wiki/{zh,en}/workspace-and-data.md：工作区切换菜单补「新建工作区…」（系统保存对话框命名+选位置，创建目录连同 `.data/` 并切换）；补 Git 仓库分支标记（右侧分支名/游离短哈希、点击开本地分支列表并 `git switch`、dirty 时 git 原样报错、非仓库不显示、流式/切换中灰显）。
  - docs/wiki/{zh,en}/interface-and-chat.md：窗口布局左簇说明加分支标记；睡眠锁定激活时右端（`⋯` 左侧）的细线闪电方章与悬停状态。
- **site**: add the context-compression 3D visualisation page ([`88f295f`](https://github.com/xlbbb-cn/ai-chat/commit/88f295ff939fa309b36fe7817afbc2243ce2bc78))
  - ① 触发 — 上下文窗口 = 立着的水位罐，0.8（响应后压缩）/ 0.9（预测式预检）阈值环 + 溢出线；拖水位滑块看四条路径（预检 / 响应后 / 溢出→反应式保留 6 条 / 换模型）哪条亮；面板给 14 天 prompt 五档直方图 + 未命中 8 类分桶（append 81.7% / cold / truncated / tools / system@idx / user@idx / skills@idx / assistant@idx）。
  - ② 切分 — prompt 铺成一条「带子」（宽度 ∝ token）：pinned → 摘要 → 历史 → todo → tail → 最后用户消息；拖「最近一条工具输出 1.5k–60k token」滑块，按源码公式 budget = max(6 000, (总量−静态头)/3) 现场算 deeper_keep_recent（上限 12、最少 2）并做 is_clean_split_boundary 对齐；older 橙 / 保留窗绿 / 边界竖线 / 3 个锚点金点跟着动。
  - ③ 摘要与验收 — 老区 → cap_transcript 96k → 摘要核心（7 段 SUMMARY_SECTION_TITLES）→ 六道闸门 → 出口：金色摘要块（clip_summary 8k）或机械账本（merge_summary_lines 120 行）；5 个场景 chip 是 accept_summary 的 JS 复刻（合格 / 编造 3 个标识符 / 未决项被写成已完成 / 增量丢稳定段 / length 截断），点下去闸门逐条绿/红，结论文字与 Rust 一致。
  - ④ 落地与取回 — rebuild_context_messages 后的顺序（pinned → 摘要消息（四条 framing）→ todo → 每轮脚手架 → 保留窗），被压的沉到 history 地窖；面板给 session_summaries 覆盖点实测、history_recall 四个上限；查询 chip 做 grep、点一行做 read，3D 里一道束把那条拉上来。
  - docs/wiki/{zh,en}/prompts-and-context.md：在「自动压缩 / Automatic compression」开头加「先看长相 / See it first」引用块，链到页面绝对 URL（同一份 md 也进 GitHub wiki，相对路径在那边 404）；页面标题区加返回该 wiki 页的相对链接与 canonical。
  - docs/site/sitemap.xml：收录 context-viz/index.html 一条。
- **site**: publish the memory & self-evolution 3D visualisation page ([`0602f88`](https://github.com/xlbbb-cn/ai-chat/commit/0602f8840f8ebb36a4ab6dc5c6354bcafb512615))
  - docs/wiki/{zh,en}/memory-todos-and-timers.md：在「记忆（memory）」一节开头加引导链接，指到站点上的页面（绝对 URL——同一份 markdown 也进 GitHub wiki，相对路径在那边 404）；页面标题区加返回该 wiki 页的相对链接与 canonical。
  - docs/site/sitemap.xml：收录 memory-viz/index.html 一条。
  - 重新跑 gen-site.ps1：architecture.html 94 223 bytes、wiki 40 页（中文 20 / 英文 20）、v3.17.0、无断链；这三处生成产物不入库（CI 重建）。浏览器探过：/memory-viz/index.html 200、控制台 0 错 0 警、两个 wiki 记忆页都含该链接、返回链接 200。

### 杂项

- bump version to 3.17.1 ([`15e3c51`](https://github.com/xlbbb-cn/ai-chat/commit/15e3c51499f86962d3edb642ef1c928b2e3efa0e))

### 其它

- feate(file_action)L:file_actions` 结果里重复附加的提示词收紧。 ([`22a157a`](https://github.com/xlbbb-cn/ai-chat/commit/22a157a0aca4ff2a629d984426f9265a74746fee))
- **memory**: P0 risk ([`98f5d36`](https://github.com/xlbbb-cn/ai-chat/commit/98f5d3618ac2041f23cd0d9b25141eb2444cad14))

**完整对比**：[v3.17.0...v3.17.1](https://github.com/xlbbb-cn/ai-chat/compare/v3.17.0...v3.17.1)

## [v3.17.0](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.17.0) — 2026-12-25

### 新增

- **skills**: gate skill writes on the frontmatter still parsing ([`0c6cb19`](https://github.com/xlbbb-cn/ai-chat/commit/0c6cb194f08ba5e5122ecc04eaf2262f552cbf86))
  - tools/file_actions.rs: `skill_write_violation(path, content, skills_root)` — a `skill.md` / `SKILL.md` one level under the skills root must parse (`skills::parse_skill_md`); the `write` and `patch` actions refuse a change that would break it before anything is touched (the file stays as it was, so there is nothing to restore)
  - tools/skill_admin.rs: `merge_skill` re-reads the written target and re-parses it; on failure it restores the previous target from its `.bak.N` backup (or removes a brand-new broken file) before enabling anything or retiring a source
  - tests: `skill_writes_must_keep_the_frontmatter_parsable`; the merge test now asserts the written target parses
  - docs/wiki/{en,zh}/skills.md + docs/agents/change-log.md
- **evolution**: anneal the per-pass ceilings and keep an exploration slot ([`0d0b713`](https://github.com/xlbbb-cn/ai-chat/commit/0d0b713e7edb6b33937c941d337c4fc007e5cdc6))
  - evolution_maintenance.rs: `PassLimits` / `anneal_ceiling` / `annealed_limits` / `completed_passes` — the ceilings start at the old constants and tighten linearly to a floor (4 adds / 15 deletes / 4 consolidations / 4 skill merges) over 20 completed passes, counted from the `outcome=completed` lines of `passes.jsonl`
  - `PassBudgets::new(limits)`; `admit` enforces the annealed ceilings and gives one `memory add` per pass flagged `exploration: true` its own slot instead of the add ceiling; `summary` appends `exploration_adds=N`
  - build_system_prompt: the stated numbers follow the annealed limits and the RULES gain the exploration-slot paragraph
  - tests: `pass_limits_anneal_with_completed_passes`, `completed_passes_counts_only_completed_log_lines`, `the_exploration_slot_is_spent_once_beyond_the_add_ceiling`
  - docs/wiki/{en,zh}/skills.md + docs/agents/change-log.md
- **todos**: let an item name a parent so a plan can hold subtasks ([`a42e609`](https://github.com/xlbbb-cn/ai-chat/commit/a42e6096c61e07cf9a38772aedbeed511ce78314))
  - tools/todos.rs: `TodoRecord.parent_id` (`serde(default)`, old list files read as roots); `add_todo` takes `parent_id` and resolves it against the list (exact id or an unambiguous prefix; unknown/ambiguous is an error); `render_list_block_unchecked` renders a subtask indented under its parent (one level deep — a dangling parent falls back to a root and an item in a parent cycle still renders, nothing disappears)
  - tools/schema.rs: `todos` description + `parent_id` parameter
  - types/tools.ts: `parent_id` on `TodoRecord`
  - tests: `subtask_renders_indented_under_its_parent`
  - docs/wiki/{en,zh}/memory-todos-and-timers.md + docs/agents/change-log.md
- **skills**: aggregate skill usage from the turn archive ([`8a7961f`](https://github.com/xlbbb-cn/ai-chat/commit/8a7961fc02c278a0371db3f62403cd5c4f8712a8))
  - db/history.rs: `SkillUsageRow` + `skill_usage(conn)` — counts turns per loaded skill (`turn_context.loaded_skills`) and keeps the newest timestamp
  - ipc/skills.rs + lib.rs: new command `list_skill_usage`
  - evolution_maintenance.rs: `build_inventory` takes the usage rows, adds `used in N turn(s), last …` / `never loaded` per skill, and a "long unused" summary (never loaded or >30 days without a load)
  - SkillsPanel: each skill row shows `loaded in N turn(s)` / `never loaded` (api, types, i18n en/zh, `.skill-usage` CSS)
  - db/archive_tests.rs: `skill_usage_aggregates_loaded_skills_across_turns`
  - docs/wiki/{en,zh}/skills.md + docs/agents/change-log.md
- **memory**: write trace usage back into the entry front matter ([`b5b72fe`](https://github.com/xlbbb-cn/ai-chat/commit/b5b72fec9b29f5f1a582dbcfeb2bf2fadc4d06f2))
  - tools/memory/entry.rs: `EvolutionMeta` 新增 `trace_hits` / `trace_failed_hits`（serde(default)、零值不序列化，旧文件兼容）
  - tools/memory/trace.rs: `record_trace_usage`——turn 收尾时给本轮注入过的条目各 +1 `trace_hits`，失败回合再 +1 `trace_failed_hits`，只重写有变化的条目
  - llm_complete/engine.rs: trace.finish 之后调用 `record_trace_usage`
  - tools/memory/panel.rs + src/components/MemoryPanel.tsx + types + i18n: 记忆面板显示累计计数
  - evolution_maintenance.rs: inventory 在「Memory consulted」之后列出条目的持久计数
  - docs/wiki/{en,zh}/memory-todos-and-timers.md、docs/agents/architecture.md、docs/agents/change-log.md
- **memory**: queue failed and goal-done turns for the next maintenance pass ([`4d4242a`](https://github.com/xlbbb-cn/ai-chat/commit/4d4242a239022ea1b7842be761f0a28f5e1dbb59))
  - tools/memory/review.rs（新）: `ReviewItem` / `enqueue_review` / `pending_reviews` / `pending_review_count` / `clear_review_queue`——`<workspace>/.data/evolution/review-queue.jsonl`，按 (session, turn) 去重，上限 50 条，坏行跳过
  - llm_complete/engine.rs: trace 收尾后入队（turn 失败，或最终答复以 `[goal:DONE]` 收尾）
  - evolution_maintenance.rs: inventory 在 trace 段前先列 Review queue；pass 完成时清空队列；prompt 第 6 步提示先看队列
  - ipc/evolution.rs + lib.rs: 新命令 `get_review_queue_count`
  - App.tsx / api/evolution.ts / i18n / App.css: 空态小脸下方显示「N 轮待复盘」，维护完成后自动刷新
  - docs/wiki/{en,zh}/memory-todos-and-timers.md、docs/agents/architecture.md、docs/agents/change-log.md
- **memory**: persist the session memory scope to disk ([`e2cce2e`](https://github.com/xlbbb-cn/ai-chat/commit/e2cce2e76aff40bbb2a5ec05972be72d5f8b0880))
  - tools/memory/session.rs（新）: `session_memory_dir` / `session_memory_file` / `persist_session_memory` / `load_session_memories`——按会话存到 `<workspace>/.data/memory/session/<id>.json`（write_atomic；空 map 删文件；解析失败的文件跳过）
  - tools/memory/handler.rs: session 作用域 `add` / `delete` 后写盘
  - llm_complete/engine.rs: 压缩归档 `session-archive-N` 写入 session map 后写盘
  - tools/memory/sweep.rs: `prune_session_noise` 有改动的会话写盘
  - lib.rs: 启动时从磁盘加载 `session_memories`；`apply_config` 切工作区时重新加载新工作区的会话记忆
  - docs/wiki/{en,zh}/memory-todos-and-timers.md、docs/agents/turn-policy.md、docs/agents/change-log.md: 同步「session 已落盘」

### 修复

- **plugins**: register the two new IPC commands in the bridge catalog ([`93fa534`](https://github.com/xlbbb-cn/ai-chat/commit/93fa53465002072d8fd6fdfef8b08df6d43bdeb9))
  - plugins/bridge/catalog.rs: `get_review_queue_count` (G2) and `list_skill_usage` (G4) got a level (Read) and a dispatch arm — the `every_command_has_a_level` test caught them missing after the full `--lib` run

### 杂项

- bump version to 3.17.0 ([`f4a2b8b`](https://github.com/xlbbb-cn/ai-chat/commit/f4a2b8bf9d38c29ffbfa859c1cfb9887b5a38787))

**完整对比**：[v3.16.11...v3.17.0](https://github.com/xlbbb-cn/ai-chat/compare/v3.16.11...v3.17.0)

## [v3.16.11](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.16.11) — 2026-12-24

### 修复

- **providers**: let an explicit adapter override drive the thinking fields ([`b9f8c2c`](https://github.com/xlbbb-cn/ai-chat/commit/b9f8c2c765e036828f08ee575072aae97b9a04a6))
  - thinking_request(adapter, model, value) calls the passed adapter's shape_thinking instead of re-resolving by model id, so a model_providers override drives reasoning_effort / enable_thinking / thinking as well
  - default needs_reasoning_passthrough falls back to a `deepseek` model id, so a DeepSeek model behind an OpenAI-compatible adapter still replays reasoning_content
  - RETIRED_TOOL_IDS gains `experience`, the id left behind by the removed global experience vault, dropped on load / save / read
  - tests: pass resolve(...) into thinking_request, add the adapter-override and passthrough cases plus the experience retirement assertion
  - docs/agents/change-log.md: one new row
- **llm**: give the chat stream its own User-Agent ([`8b28e33`](https://github.com/xlbbb-cn/ai-chat/commit/8b28e33e3ca7d1bd4d9a4db4988fd789ed21a545))
  - llm_client.rs：新增 STREAM_USER_AGENT（`Rabbit Chat Studio v<版本>`，版本由 Cargo.toml 在编译期拼入），在 stream_llm_request 的每个 round 上挂 User-Agent 头，relay/gateway 日志能看出是哪个应用、哪个版本发来的请求，不再是匿名的 HTTP 客户端。
  - 头挂在 RequestBuilder 而不是共享的 build_stream_client：一个连接池服务所有调用点，头属于这一次请求；Settings 里配置了 User-Agent 行时不重复发送（抽出通用的 has_request_header，has_authorization_header 改为委托它），因为 reqwest 的 header() 是 append，两条会一起发出去。
  - http.rs：APP_USER_AGENT 的注释原来写「聊天流故意不带 UA」，与新行为矛盾，改为指向 llm_client::STREAM_USER_AGENT；后台 agent / 更新检查仍是 rabbit-chat-studio/<版本>，两者依然可区分。
  - 测试：the_chat_stream_user_agent_names_the_client_and_version、a_configured_user_agent_header_is_not_sent_twice。

### 重构

- **providers**: add GLM adapter, own the model catalogue, serve adapter ids over IPC ([`7a8527b`](https://github.com/xlbbb-cn/ai-chat/commit/7a8527bdc115bdd3e4fabeaf566e194fe955c632))
  - providers/glm.rs: Z.ai / BigModel adapter (thinking table by generation, temperature/top_p limits)
  - move model_metadata.rs under providers/ as the model-info fallback, re-export DTOs at crate root
  - providers::adapter_ids() + IPC provider_adapter_ids; frontend drops the hardcoded PROVIDER_ADAPTER_IDS
- **providers**: drop the internal ds_format pipeline and add Gemini / MiniMax adapters ([`56a5a02`](https://github.com/xlbbb-cn/ai-chat/commit/56a5a02926ac73b1fc3a160fefe53c580ac2dd20))
  - DS-Format 不再是内部管道：`ProviderAdapter` 新增 `shape_messages`（默认在 `needs_reasoning_passthrough(ctx.config, ctx.model)` 为真时调 `ensure_reasoning_passthrough(body)`），默认 `shape_request` 先调它；`ensure_reasoning_passthrough(body)` 去掉 `ds_format: bool` 参数；新增 `providers::apply_message_shaping(req_body, config, model, base_url)` 并由 planner supervisor 在流式调用前显式调用。
  - 删除 `AppConfig.ds_format` / `AppConfig::ds_format_for` 及其测试、`StreamOptions.ds_format`、`ContextCompressor.ds_format`、`stream_request` 的 `ds_format` 参数、`is_deepseek_model`；`stream_llm_request` 不再在入口调用 `ensure_reasoning_passthrough`，`llm_client.rs` 不再 re-export；`needs_reasoning_passthrough` 默认只查目录 vendor（改名网关 id 的兜底），`deepseek.rs` override 返回 `true`。
  - 新增 `src-tauri/src/providers/gemini.rs`（`id="gemini"`，按模型名 `gemini` / 主机 `generativelanguage`、`ai.google.dev` 匹配；`shape_thinking` 按官方深度表修正：`max`→`high`、`xhigh` 仅 `gemini-4-neon`/`gemini-4-hydrogen`/`gemini-helium`、`minimal` 遇 Gemini 4 非 helium→`low`、`none` 仅 Gemini 2.5 生效）与 `providers/minimax.rs`（`id="minimax"`，按模型名 `minimax`/`abab`、主机 `minimax.io`/`minimaxi.com`/`minimax.chat` 匹配；自家思考模型删掉 `none`，同端点的 `DeepSeek-Flash` 仍走 DeepSeek 规则）；`shape_thinking` 增加 `model: &str` 参数；`ADAPTERS` 顺序 qwen / kimi / deepseek / minimax / gemini / openai。
  - 前端：Settings 去掉 DS-Format 复选框 / `dsFormatAuto` / `isDeepSeekModel` / `AppConfig.ds_format` 类型 / 3 个 i18n 键 / `.settings-checkbox input:disabled` 规则；适配器覆盖下拉加入 `gemini`、`minimax`。
  - 文档：`docs/agents/{architecture.md,modules.md,change-log.md}` 与 `docs/wiki/{zh,en}` 的 configuration-and-backup / interface-and-chat / prompts-and-context / faq 同步。
- **experience**: remove the global experience package feature ([`d12f09b`](https://github.com/xlbbb-cn/ai-chat/commit/d12f09b04fc155bdcf55797403a1ecb01064ea8b))
  - 删除经验包子系统：`experience.rs`、`tools/experience.rs`、`ipc/experiences.rs`（`list_experiences` / `delete_experience`）与前端 `ExperiencePanel.tsx` / `.css`；`lib.rs` / `ipc/mod.rs` / `tools/mod.rs` / `tools/schema.rs` / `tools/execute/mod.rs` / `tools/batch.rs` 解除引用，`tools/file_actions.rs` 去掉 `self_evolution` 形参，`skills.rs` 的自我进化提示去掉 EXPERIENCE PACKAGES 块与 `store_clause`。
  - 清理只为经验包存在的代码：`backup.rs` 的 `experiences/` 打包与还原两段移除（`add_tree_to_zip` 注释改指 `backgrounds/`），`evolution_maintenance.rs` 去掉 `experience_inventory` 与 `build_inventory` 的 `app_data` 形参，`plugins/package.rs` 删 `strip_settings` / `install_dir` / `dir_plugin_id` / `dir_schema_file` / `copy_payload`，`util::walk_files` 与 `Path`/`PathBuf` 导入改 `#[cfg(test)]`；`workspace.rs` 顺带删掉从未被引用的 `attachments_root`（原编译警告）。
  - 桥接表对齐生成器：`scripts/gen-plugin-catalog.py` 的 `DENY` 去掉 `delete_experience`、补上 `call_plugin_page_tool`（`plugin_id` 是参数，桥接即跨插件），`TURN` 补 `request_turn_stop_summary`；`scripts/plugin-catalog-template.rs` 补回 HARD_DENY 注释、删掉测试未用的 `args`；`plugins/bridge/catalog.rs` 用 `--emit` 重新生成。
  - 前端与手册：`SettingsPanel.tsx` 去调试入口与弹层，`App.tsx` 去 `app.tip.archiveExperience`，`toolKinds.ts` 去 `experience`（连带 `faBoxOpen`），`api/skills.ts` 去经验包类型与两个命令，`en.ts` / `zh-CN.ts` 去 `experiencePanel` 等四组键；`prompt.rs`、`plugins/runtime.rs`、`ipc/plugins.rs`、`env.rs` 注释与 `.data/manuals/create-plugin.md` 手册改述。
  - 文档：`docs/agents/{architecture,modules,interface-design,turn-policy,change-log}.md` 与 `docs/wiki/{zh,en}` 相应页同步（skills 整节删除、tools-overview、configuration-and-backup 步骤重编号、workspace-and-data、index、quick-start、plugins）；`scripts/gen-architecture.py` 里 9 处旧「交付物」文案改成 `.data/tmp/agents` 交换区。
- **agents**: move the sub-agent exchange area to .data/tmp/agents ([`71113ff`](https://github.com/xlbbb-cn/ai-chat/commit/71113ff694ca641e0bef02e7ce83235fc3017d0c))
  - 删除 `.data/deliver`：`workspace.rs` 去掉 `deliver_root` / `session_deliver_root` 与启动时的 `create_dir_all`，新增 `exchange_root`（`tmp/agents`）与 `session_exchange_root`（仍按路径分量校验 session id），启动只建 `scripts/` 与 `tmp/`，两个测试同步改名。
  - 子代理交换区改到 `.data/tmp/agents/<session-id>/<batch-id>/`：`agents/exchange.rs` 批次根与子代理提示（中转区，不是交付副本；用户要留的写进 `./<project>/...`），删 `DeliverableFile` / `DeliverableBatch` / `list_session_deliverables` 及列表测试；`db/history.rs` 删会话时清理 `session_exchange_root`。
  - 删两个 IPC：`list_deliverables`（`agents.rs` / `ipc/agents.rs`）与 `app_open_session_deliver_dir`（`ipc/app.rs` / `lib.rs`）；插件桥 `catalog.rs` / `policy.rs` 与 `scripts/gen-plugin-catalog.py` 同步去掉（交换批次落在 tmp 子目录，composer 的 24h 清扫碰不到，也不进备份）。
  - 前端删交付物面板：`AgentMissionPanel.tsx` / `.css` 的区块、按钮与样式，`listDeliverables` / `openSessionDeliverDir` / `DeliverableFile` / `DeliverableBatch`，`openDeliverablesDir` 改名 `openWorkspaceDataDir`，i18n 删 7 个 `mission.*` 键、`appMenuOpenDeliverables` 改 `appMenuOpenWorkspaceData`，`missionsHint` 去掉「交付物」。
  - 文案与文档同步：`backup.rs`、`workspace_files.rs`、`cloud.rs`、`helper.rs`、`planning.rs`、`llm_complete/tool_call.rs`、`fileMention.ts`、`composerFiles.ts`；`docs/agents/{architecture.md,modules.md,turn-policy.md,change-log.md}` 与 `docs/wiki/{zh,en}` 10 页。

### 杂项

- bump version to 3.16.11 ([`acfa80d`](https://github.com/xlbbb-cn/ai-chat/commit/acfa80d9a1fbdbd8340426204ccbb57ead2e8453))

**完整对比**：[v3.16.10...v3.16.11](https://github.com/xlbbb-cn/ai-chat/compare/v3.16.10...v3.16.11)

## [v3.16.10](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.16.10) — 2026-12-24

### 新增

- **backup**: include the workspace plugins directory in the archive ([`9a11e50`](https://github.com/xlbbb-cn/ai-chat/commit/9a11e50f9d7ab377a0e835a207e57bf92696282e))
  - workspace_backup_dirs 从 7 项增到 8 项：加入 ("plugins", plugins::plugins_dir(workspace_dir))（<workspace>/.data/plugins， 整目录含 .link-token / wechat-bridge-state.json 等状态文件，与 skills/mcp 等目录一致）；打包为 workspace/plugins/...，还原侧 restore_workspace_dirs 遍历同一数组自动覆盖。
  - app data 的 experiences/、sub_agents.json + agents/，workspace 的 skills/、 mcp/、scripts/ 本就在归档内（已核对）；plugin-backups/ 不打包。
  - 模块头 zip 布局清单、architecture.md Backup 条目、change-log.md 同步。
- scheduled auto backup, provider routing by model name, adapter override UI ([`f1fa594`](https://github.com/xlbbb-cn/ai-chat/commit/f1fa59441a2befe5b955be354f7c860646b17871))
  - 定时自动备份：`BackupConfig.auto_hours`（None/0=关）；状态记在 `<app-data>/backup-auto.json`（last_attempt_unix / last_ok / last_error，不写 config.json）。 `backup.rs` 新增 `spawn_auto_backup_scheduler`（tokio 60s tick，仅 primary 实例启动）、 `auto_backup_due` 纯函数、`BACKUP_IN_FLIGHT` 互斥（与手动「立即备份」共用）；自动备份 走 `deliver_backup(..., announce=false)`，不发 `backup-export-*` 事件（不锁输入框）， 完成后发新事件 `backup-auto-done`；新 IPC `backup_auto_status`（HARD_DENY， `scripts/gen-plugin-catalog.py` + `catalog.rs` 同步）。
  - 多套供应商按模型名自动切换：`ProviderProfile { id, name, base_url, api_key(sealed), models }` 与 `AppConfig.providers`；`model_pattern_matches`（`*` 通配、大小写不敏感）； `AppConfig::endpoint_for(model)` 取首个匹配 profile 的 base_url + api_key，否则回落默认 `api_base_url` / `api_key`。全部请求构建点改用它：`engine.rs`、`helper.rs`（子代理， `url` 参数从 run_llm_agent_body → run_sub_agent_inner → run_sub_agent → execute_* 链路 移除，按 agent 模型现算）、`planning.rs`、`supervisor.rs`、`evolution_maintenance.rs`、 `llm_complete/tool_call.rs`、`config.rs::ds_format_for`；`secret::ipc_value` 同时还原 `providers[].api_key`。
  - 适配器覆盖 UI + 供应商编辑器（Settings → API）：`config.model_providers[当前模型]` 下拉 （auto/openai/deepseek/qwen/kimi）+ 供应商列表（名称 / Base URL / API Key / 模型匹配， 逗号分隔，`*` 通配，可「获取模型」并入匹配与 model_catalog）；Settings → 备份增加 自动备份间隔与上次自动备份状态（监听 `backup-auto-done` 刷新）。
  - 文档：docs/agents/modules.md、architecture.md、change-log.md 同步。
- **backup**: add a storage abstraction (local + WebDAV) and a provider compatibility layer ([`614ac5f`](https://github.com/xlbbb-cn/ai-chat/commit/614ac5fc1da409d5d0b78f9bad186c0654e83893))
  - 存储层 `src-tauri/src/storage/`：`StorageBackend` trait（`put_file` / `get_file` / `list` / `delete` / `probe`，boxed future，不引入 async-trait）+ `validate_key` （与 `backup::safe_join` 同规则）+ `storage_from_config`。两个实现：`local.rs` （目录，`.part` + rename 原子写）与 `webdav.rs`（Basic auth 走 header、`PROPFIND` 手写命名空间无关解析、`MKCOL`、`PUT <key>.part` 后 `MOVE` 发布并在 405/501 回退 直传、`GET` 流式落盘、`DELETE`；默认只允许 https）。`http.rs` 新增 `build_transfer_client` 槽（无总超时、不跟随重定向）。
  - 备份改造 `backup.rs`：`build_archive` 先写 `<app-data>/tmp` 暂存，再交给 `StorageBackend::put_file` 投递并按 `keep` 修剪；标题栏导出与 IPC 导出走同一 本地后端。`BackupConfig`（`target` local/webdav、`local_dir`、 `webdav{url,username,password(sealed),remote_dir,allow_insecure_http}`、`keep`） 进 `AppConfig`，`secret::ipc_value` 同时还原 `backup.webdav.password`。新 IPC `backup_run_now` / `backup_list` / `backup_restore_remote` / `backup_test_connection`（后者可接表单未保存的值），四个命令全部 HARD_DENY。
  - 供应商层 `src-tauri/src/providers/`：`ProviderAdapter` trait（`resolve`、 `shape_request` / `shape_thinking` / `shape_limits`、 `needs_reasoning_passthrough`、`sanitize_tool_pairs`、`chat_completions_url` / `models_url`、`context_length`）+ openai / deepseek / qwen / kimi 适配器； `llm_client.rs` 的 effort 映射、`thinking_request`、`apply_reasoning_config`、 `ensure_reasoning_passthrough`、`is_deepseek_model` 迁入，`ds_format_for` 委托 provider，7 处手写 `/chat/completions`、`/models` URL 与 3 处 `apply_reasoning_config` 调用点改为 provider 调用（现有测试原样通过）； `AppConfig::model_providers` 支持按模型覆盖 adapter id。
  - 前端：Settings 新增「备份」分区（目标 / WebDAV 字段 / 保留份数 / 测试连接 / 立即备份 / 备份列表 + 恢复），`types/config.ts` 加 `BackupConfig` / `WebDavTarget` / `model_providers`，`api/app.ts` 加 4 个包装 + `BackupFileInfo`，i18n zh-CN + en。
  - 文档：`docs/agents/modules.md`、`architecture.md` 与 `change-log.md` 顶部一行。

### 修复

- **backup**: drop todos, deliver and attachments from the archive ([`07bbb96`](https://github.com/xlbbb-cn/ai-chat/commit/07bbb96834b959579b41066753c1bc3d5be28aca))
  - workspace_backup_dirs 8 项 → 5 项：删掉 todos（待办列表）、deliver（子代理 交付物）、attachments（会话图片载荷），保留 memory / skills / scripts / mcp / plugins。
  - 模块头 zip 布局清单删掉三行并注明三类不备份；restore_workspace_dirs 文档 注释同步。
  - 还原侧遍历同一数组：旧归档里的 workspace/todos、workspace/deliver、 workspace/attachments 条目直接忽略（不写回、不动本地现有目录）。
  - 测试改为 5 项断言 + 断言三项不在列表内。
  - 文档：architecture.md Backup 条目清单更新；change-log.md 顶部一行。
- **backup**: tag archive names with the workspace so targets stay separated ([`38a4c47`](https://github.com/xlbbb-cn/ai-chat/commit/38a4c476f3360c5caa59469cc54678b2e1129ab6))
  - 归档名从 rabbit-chat-studio-<stamp>.backup.zip 改为 rabbit-chat-studio-<slug>-<hash6>-<stamp>.backup.zip： workspace_slug（工作区目录名小写、仅保留字母数字/.-_、其余折成 -、截 40 字、 空回落 workspace）+ workspace_path_digest（规范化路径 FNV-1a 取 6 位 hex： 小写、\ → /、去尾斜杠，区分同名不同路径的工作区）。
  - list_backups 与 prune_backups（新增纯函数 prune_candidates）只作用于当前工作区 前缀 rabbit-chat-studio-<slug>-<hash6>-：修正多工作区共用同一目标时互相列出、 keep 误删别的工作区归档的问题。
  - backup_to_target / deliver_backup 用 state.workspace_dir 生成名字（手动与自动 同一路径）；标题栏保存对话框默认名改用 backup::default_export_file_name。
  - 旧格式（无工作区段）不再列出/修剪，文件留在目标上不动。
  - 文档：architecture.md / modules.md / change-log.md 同步。

### 杂项

- bump version to 3.16.10 ([`db7c357`](https://github.com/xlbbb-cn/ai-chat/commit/db7c357c09d4782a0a6811bee8a3f4bd055f0c3f))

**完整对比**：[v3.16.9...v3.16.10](https://github.com/xlbbb-cn/ai-chat/compare/v3.16.9...v3.16.10)

## [v3.16.9](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.16.9) — 2026-12-23

### 修复

- **ui**: drop the /skill token from a history title ([`767e35f`](https://github.com/xlbbb-cn/ai-chat/commit/767e35f58652c9a604d40810f231bcc3fbeabb5d))
  - `stripTitleDirectives`（src/utils/composerDirectives.ts）新增第三个参数 `skillNames`：先用 `composerDirectiveSpans(out, { skills })` 取出 `/name` 的 span、从后往前删除，再走原有的 `#folder` → 行首 `+role` → 空白折叠。`#`/`+` 两支一行未改，零回归。
  - 顺序：`/skill` 必须最先删。`+role` 只在文本最开头剥离，而 `/code-plan +设计 检查` 里 `/code-plan` 会把 `+设计` 顶到中间，先删 `/skill` 才接得上原来的角色剥离。
  - 只删「已知技能名」的 token：`/usr/bin`、`/pdfs`、`1/2` 仍是正文，靠集合而不是 靠语法猜。技能集合为空时优雅降级（保留 token，行为同前）。
  - `HistoryPanel` 新 prop `knownSkills`，`getSessionTitle` 的两个分支（纯文本 / 多模态 text part）都传入；`App.tsx` 复用既有的 `knownSkillNames` memo （`slashSkills` ∪ `skillStatus.skills` 的键），零额外 IPC。状态文件保留已改名 / 已删除技能的旧名，所以老会话标题里的僵尸 token 也在清理范围内。
  - 单测 +3 例：删已知 `/skill`（含 `/code-plan +设计 检查` → `检查`）、保留非技能 `/word`、纯 token 变空串（由 `history.titleEmpty` 兜底）。

### 重构

- **ui**: hand an unreadable attachment over as a lead-in plus its path ([`c5f6efd`](https://github.com/xlbbb-cn/ai-chat/commit/c5f6efda74e336e83a371cb4fabd0e2952ba7535))
  - `src/fileMention.ts` 新增 `pathOnlyMentions(text, paths)`：用 `parseFileMentions` 的 `start/end` 从后往前，把 `handoff` 集合里的 token 换成「`app.fileMention.handoffHint` + 它代表的路径」——`@@BOOT.bin` → `检查参考文件: .data/tmp/BOOT.bin`，`@docs/a.bin#3-5` → `检查参考文件: docs/a.bin`（区间随 token 丢掉：文件本来切不了，`#3-5` 粘在路径上会被工具当成文件名的一部分）。已内联/已转换的 token 与正文其余字符一字不动；引导句里没有 `@`，所以二次应用幂等。
  - `src/composerFiles.ts` 删 `handoffNote` 及其 doc（那段「【附件转交——当前模型无法直接读取这些格式……】」）与随之不再使用的 `t` 导入。原注释里「机器上没有就先装个转换工具」是过期指引——插件本来就能扩格式（`plugin.json` 的 `converters` → `PluginConverter`）。
  - `src/App.tsx`：`sentText` 变成一行 `pathOnlyMentions(messageText, mentionResult.handoff)`。整段说明属于 user turn，会随 transcript 在之后每次请求里重放；一句引导 + 路径既告诉模型「这是要打开的文件、不是正文」，又只需要一份拷贝的代价。
  - i18n：删 `app.fileMention.handoffNote`，加 `app.fileMention.handoffHint`（zh-CN `检查参考文件: {path}`、en `check the reference file: {path}`）。路径走 `{path}` 占位符，冒号后的空格留给译文，不写成不可见尾随空格。
  - `src/fileMention.test.ts` 6 例：期望值用同一条 `t(...)` 构造（`hint(path)`），只锁形状不锁语言；覆盖 tmp token、项目路径 + 区间、已附加文件不动、`user@example.com` 与正文不动、二次应用幂等、空列表原样返回。
  - 文档：`turn-policy.md` 两条规则改成「按路径交接、只追加一句引导」，并把「发送文本不携带粘贴路径」那条补上 handoff 这个例外（字节不在请求里时，路径就是交付物）；`interface-design.md` 与 `change-log.md` 同步。

### 杂项

- bump version to 3.16.9 ([`32e6122`](https://github.com/xlbbb-cn/ai-chat/commit/32e6122cb3b498434cf4f8c96458b58965ce30cf))

**完整对比**：[v3.16.8...v3.16.9](https://github.com/xlbbb-cn/ai-chat/compare/v3.16.8...v3.16.9)

## [v3.16.8](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.16.8) — 2026-12-23

### 新增

- **turn**: stop asks first — end it now, or summarize and end ([`f9cf981`](https://github.com/xlbbb-cn/ai-chat/commit/f9cf98129640e2b14760a93c38302f839dad3d12))
  - Stop 不再点了就砍：点击先展开 `components/StopConfirm.tsx`（composer 主按钮上方的浮层，沿用 mention 弹层的表面，不遮输入框），两个出口——「立即停止」是原来那条路径一字未动；「停止并总结」让回合跑到下一个请求边界，用一次不带工具的请求写下进度再自行结束。焦点落在可恢复的那个，误按 Enter 只会总结；Esc / 点外面什么都不决定。
  - 后端 `turn`：`LlmTurn::stop_summary` 是独立于 `cancel` 的原子标志，`request_turn_stop_summary` 幂等并拒绝已取消的回合（`mark_stop_requested`，带单测）；`TurnSnapshot::stop_summary_requested` 让切走的会话切回来仍显示「总结中」，回合一停就清；两半共用的后台任务清理抽成 `cancel_background_of_session`——它们的产出只能送到一个正在结束的回合。
  - 引擎 `llm_complete::engine`：`WrapUpCause` / `decide_wrap_up` 统一两种收尾，预算耗尽优先于用户请求（超限的回合本来也跑不动下一轮）；`announce_stop_summary` 在尾部追加 `user` 消息（prompt 前缀保持逐字节一致）并配 `tool_choice: "none"`，空回复落 `STOP_FALLBACK_ANSWER`，不会按了停止却什么都没有。
  - 计划保留：`todos::settle_after_stop_summary` 只释放被打断的 `in_progress` 项、不归档，`ResumeStrip` 能接着做。`close_pending_gates` 在点击时就把挡在边界前的东西关掉（审批记 unanswered、`todos ask` 记 dismissed），不必等 15 分钟上限。
  - 前端：`requestTurnStopSummary` 落在 `api/chat.ts`，`summaryStopSessions` 记住哪些会话已请求；`ChatNotice` 增加 `stop_summary` 走 info 提示；中英 i18n 各一套文案；`docs/agents/turn-policy.md` 补上这条规则，`plugins/bridge/catalog.rs` 登记新方法。

### 文档

- **wiki**: stamp the site at v3.16.8 ([`329280f`](https://github.com/xlbbb-cn/ai-chat/commit/329280f5f27a7208160a4e2bced4184135c7d05f))
- **agents**: split the change log out of AGENTS.md ([`a539eaf`](https://github.com/xlbbb-cn/ai-chat/commit/a539eaf5e01bc4287a4228b8cda65edb5cb1259a))
  - AGENTS.md 只留索引：`## Change log` 的 101 行历史搬到新文件 `docs/agents/change-log.md`，185 KB / 175 行降到 6.5 KB / 76 行，原位置改为三行指向新文件的说明——读规则不必先翻过整张历史表。
  - 新文件表头升为 `# Change log` 并回指 `../../AGENTS.md`；表内多出的两条 2026-12-23 记录分别是本次拆分和并行会话的「停止按钮分两档」。
  - AGENTS.md 内同步：`## Docs map` 增加 change-log 一行；`## Keeping the split honest` 改为「新行写进 change-log.md 顶部，新文件才进上面的 map」；开头 "five topic files"（实际 7 个）改为不数数、点名新文件。
  - docs/agents/modules.md 与 docs/agents/domain_extern_instruction.md：三处 "Change log in AGENTS.md" 的引用改指 `docs/agents/change-log.md`。
- **wiki**: stamp the site at v3.16.7 ([`7b9b23f`](https://github.com/xlbbb-cn/ai-chat/commit/7b9b23f27d9764c581cfc5973543e68f2a5fb1d8))
  - `docs/wiki/nav.json` 的 `docsVersion` 改为 3.16.7；
  - `docs/wiki/en/index.md` 与 `docs/wiki/zh/index.md` 里写死的版本号（英文 1 处、中文 2 处）一起对齐。

### 杂项

- bump version to 3.16.8 ([`1faf690`](https://github.com/xlbbb-cn/ai-chat/commit/1faf69049b3b0f60388b9eee2eb34c06867414b4))

**完整对比**：[v3.16.7...v3.16.8](https://github.com/xlbbb-cn/ai-chat/compare/v3.16.7...v3.16.8)

## [v3.16.7](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.16.7) — 2026-12-22

### 新增

- **plugins**: settings page first, and it can reach its own service ([`9ddfcb6`](https://github.com/xlbbb-cn/ai-chat/commit/9ddfcb678c6cd3ea210ce4b05d75b165526c3039))
  - 手册（prompt.rs::plugin_manual）：`## Settings` 改为决策表（`config_page` = First choice， `config.schema.yaml` 只留给几个平铺字段），`### Own page (config_page)` 前置、 `### Generated form (config.schema.yaml)` 靠后（原 `###` 子节降为 `####`）；`## Toolbar menus` 重写：示例加 `config_page` 且设置项改 `{"type":"page"}`，动作表把 `page` / `plugin` 提到最前 并写明「声明了页面就用 `page`，`plugin` 是回退」，那句折叠长句拆成 4 条 bullet。
  - 清单 `page_connect`：最多 4 条 loopback 服务（`127.0.0.1` / `localhost` / `[::1]`，必须显式 端口，不收路径与凭据），load 时由 `page::page_connects` 净化一次，丢弃项落成 `PluginIssue` 而不是静默消失。
  - CSP：`page_csp(page_connect)` 按插件生成，空表时逐字节不变，且内部再净化一次（清单无法注入 策略文本）；`serve()` 经 `page_scope` → 当前清单取白名单，reload 后立即生效，插件消失则回到 全关。
  - 页面桥新增 `call` / `result`：宿主的 `call_plugin_page_tool` 只调本插件清单声明过的工具， `plugin_id` 取自模态框 props 而非页面消息，前端用 promise 链串行转发；该命令在 bridge/catalog.rs 进 HARD_DENY（带 `plugin_id` 参数，桥接即跨插件）。
  - 同步：manuals.rs 的 create-plugin 指针行、wiki 中英（网络句 + 连服务整段 + 两行消息 + 清单字段行）、architecture.md、AGENTS.md 变更表。

### 性能

- **llm**: budget tool output per round and compress deeper ([`cac6ea2`](https://github.com/xlbbb-cn/ai-chat/commit/cac6ea2152ce07e0ffc2a72cc39ad0fc54847c32))
  - src-tauri/src/llm_complete/engine.rs：一轮的并行调用共用 16,000 字符的工具输出预算（`round_tool_shares`，每个结果地板 2,500，单调用轮完全不碰），此前只有每个结果 8,000 字符的上限，四个并行结果就把四倍上下文塞进尾巴；实测「上一轮 assistant 消息很小」的轮平均追加 7.9k token（4 天 1,834 轮 14.4M），而纯追加占全部未命中的 63.2%、整段失效的断点合计只有 4.4%，所以预算该落在工具输出上而不是布局上。
  - src-tauri/src/llm_complete/engine.rs：`write_request_round` 在断点或追加 ≥8k 字符时打一行 `prompt tail:`（`tail_breakdown` 按 role 统计字符，含 `tool_calls` 里写文件的参数），以后每一轮为什么没命中可以直接读日志，不必再靠推断。
  - src-tauri/src/llm_complete/context.rs：`first_prefix_break` 把「列表变短」的判断提到逐块比较之前——压缩之后每个块都移位，先做逐块比较会把第一次差异报成 `skills@1` / `system@0`，看起来像布局 bug，实际是压缩已经付过的全额重算。
  - src-tauri/src/llm_complete/context.rs：`deeper_keep_recent` 按可压缩文本的 1/3 决定保留窗口（floor 6,000 token、ceiling 12 条，`static_context_tokens` 把 system+tools+pinned 排除在预算外，最新一条即使超预算也保留），一次压缩落到后面几轮不再触发的位置；固定 12 条窗口只把 prompt 降到触发线下方，下一轮又压缩，等于第二次摘要调用加第二次全额重算（压缩重算占最差一天未命中的 18%）。
  - src-tauri/src/llm_complete.rs、src-tauri/src/llm_complete/context.rs：摘要提示词从 9 段重排为 7 段账本，1 Completed Work 打头（精确路径、证明它的命令、结果），5 User Messages 不可省，`SUMMARY_SECTION_TITLES` 同步为 7 项、`CONTEXT_SUMMARY_MIN_SECTIONS` 由 6 降为 5。
  - src-tauri/src/llm_complete/context.rs、src-tauri/src/llm_complete/engine.rs：`session_archive_entry` 每次压缩往 session 记忆作用域写一条 `session-archive-<covered_messages>`——`session_summaries` 每个会话只有一行、后一次会顶掉前一次的细节，记忆 map 保留每一次且 `memory list`/`search`（scope `session`）读它；`CONTEXT_SUMMARY_ARCHIVE_NOTE` 写进摘要 framing，引导模型回查被压缩掉的细节而不是猜或重新推导，`extract_summary_body` 逐段剥离三种历史形态，归档指针不会被当成摘要内容再喂给摘要器。
  - src-tauri/src/tools/execute/mod.rs、src-tauri/src/tools/result.rs：`truncate_tool_output` 拆成薄壳加 `truncate_tool_output_to(output, budget)`（3:1 头尾、同一条截断提示，默认 8,000 字符的行为逐字节不变），`ToolResult::clip_to(chars)` 走同一函数并记录 `truncated`。
  - docs/agents/turn-policy.md、AGENTS.md：记下每轮工具预算、断点命名规则与压缩归档/召回，变更表加一行含实测数字。

### 杂项

- bump version to 3.16.7 ([`4c2acf4`](https://github.com/xlbbb-cn/ai-chat/commit/4c2acf47acefb57328be49801153001764466325))

**完整对比**：[v3.16.6...v3.16.7](https://github.com/xlbbb-cn/ai-chat/compare/v3.16.6...v3.16.7)

## [v3.16.6](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.16.6) — 2026-12-22

### 新增

- **ui**: notify card wears the palette glass at the frame's glass level ([`db09b2b`](https://github.com/xlbbb-cn/ai-chat/commit/db09b2bc591f5a3cf8f2c34de2aa4b06fc968505))
  - src/App.css：卡片材质重做为 app 明暗配色的毛玻璃。四团色块收敛为单一 `--glass-card-glow`（accent 16% 右上 + 9% 左脚；深色 11% / 7%），叠在 `--glass-faux` 的霜面上；`html[data-vibrancy]` 的卡面从 `transparent` 改为 `color-mix(in srgb, var(--c-window) 62%, var(--c-surface))`，即 53 / 63 / 74% surface，随玻璃档位（24 / 40 / 58%）逐级变厚；`off` 与 `data-glass-fallback` 共用不透明的模拟霜面（`--glass-sheen-top` + `--glass-faux` + glow），因为这两处 卡片窗口后面没有任何已模糊的底层，半透明只会把清晰的桌面漏到 12px 正文底下。 删除 `--c-toast-block-{warm,rose,violet,cool}` 与 `--glass-card-veil-*` 共 24 行， 色晕全部由 `--c-accent` 推导，Cream / 无印骨不再需要各自的覆盖块。 为什么：卡片此前有原生 backdrop 时是系统写死的 tint（三个调色板长得一样、调档位 毫无变化），off 时是四团彩虹色块，两种都不是 app 自己的玻璃。
  - src/App.css：卡面地板取 62% 而不是直接抄 `--c-window` 的 alpha —— 实测照抄时 Cream 明色正文只有 3.3:1，而卡片装的是 12px 文字，按 transcript 94% 地板同样的 理由抬一档；阶梯仍单调跟随档位。
  - docs/agents/interface-design.md：卡片材质段改写为「一种材质、两种存在形态」， 写入实测数字（正文最低 4.66:1、标题 5.55:1；卡片内跨桌面 ΔRGB 18–19 对 2）。
  - AGENTS.md：变更记录新增一行，并标明它取代同日「vibrancy 下不画底色」那条。
- **ui**: toolbar feedback round — visible divider, plugin-group wash, ⋯ inside the group ([`fe05d43`](https://github.com/xlbbb-cn/ai-chat/commit/fe05d436271a57828b9a6e0b14152e2113f6c028))
  - `⋯` 并进「扩展工具」组：`Toolbar.tsx` 把插件菜单与 `ToolbarMoreMenu` 一起包进 `.toolbar-group.toolbar-group--plugins`（`visibleMenus.length > 0 || hasFolded` 才渲染），`visibleMenus` 预先算好。
  - 组底纹从内置工具组挪到扩展工具组：`App.css` `.toolbar-group` 只留 flex + gap 2px，`.toolbar-group--plugins` 带 `--c-hover` 底 + `--r-sm`，组内 `.toolbar-btn:hover` → `--c-active`（含 `⋯`）。
  - `历史` 前的竖分隔线改用 `--c-border-i`：`--c-border` 在玻璃条上不可见。
  - `docs/agents/interface-design.md` Nav/toolbar 段同步（含 `⋯` 在插件组末尾）；探针选择器改到新组（`.data/scripts/toolbar-panel-probe/*`，未入库）。
- **plugins**: 插件管理器改为主窗口模态框 —— 不再使用独立 webview ([`7711b22`](https://github.com/xlbbb-cn/ai-chat/commit/7711b228d9c05fa2dc15008027acc36376c4bb78))
  - 前端：新增 `components/PluginManagerModal.tsx` —— Memory Monitor 对话框几何（与 `PluginPageModal.css` 同款 `.plugin-manager-overlay` / `.plugin-manager-modal`：`inset: var(--titlebar-h) 0 0 0`、z-index 1000、遮罩 + `--glass-scrim-filter`、`min(1180px,100%) × min(860px,100%)`、`--c-bg`、`1px --c-border-i`、`--r-sm`、无阴影），直接渲染 `PluginManagerPanel`（不是 iframe）；✕ / 遮罩点击 / Esc 关闭，面板内有 `.pm-sheet-backdrop` 或 `.plugin-page-overlay` 时 Esc 让给内层。`PluginManagerPanel` 改 `{ pluginId?, onClose }` props 预选（删 `plugin-manager-select` 监听）、header 末尾加关闭按钮；`PluginManagerPanel.css` 删 `.pm-boot` / `.pm-fatal`，`.pm-root` 改 `height: 100%`、背景 `--c-bg`，`.pm-header` 压成模态 header band（9px 12px、`--c-panel`、h1 15px），`.pm-sheet-backdrop` / `.pm-busy` / `.pm-result` z-index 40/50 → 1010/1020（Portal 到 body 后仍盖过管理器遮罩）。
  - `App.tsx`：新增 `pluginManager { pluginId } | null` 状态 + `lazy()` + `<Portal>` 挂载；`closePluginManager` 刷新 convertible extensions 并 bump `pluginRosterVersion` 让工具栏插件菜单重读名册（替代原独立窗口关闭后的焦点刷新）；`runPluginMenu` 的 `openPlugin` 改 `setPluginManager`，`ToolsPanel` 换 `onOpenPluginManager` 回调。
  - 后端与构建：删 `plugin-manager.html`、`src/plugin-manager.tsx`、`vite.config.ts` 第三入口、`capabilities/plugin-manager.json`、`open_plugin_manager` / `plugin_window_report` 命令（`ipc/plugins_config.rs` 的 `MANAGER_WINDOW` / `manager_window` / `probe_after_load` / `trace` 一并删除）、`PLUGIN_MANAGER_SELECT` 事件与 `openPluginManager()`；`scripts/gen-plugin-catalog.py` 去掉两条命令并重新生成 `catalog.rs`（160 commands）；`scripts/baselines/module-edges.txt` 收紧 `ipc -> platform`（`ipc/plugins_config.rs` 不再建窗）；若干 Rust 注释的 “manager window” 措辞改为插件管理器 / 主窗口模态。
  - 文档：`docs/agents/architecture.md`（Manager window → Manager modal 整段重写、小节标题）、`modules.md`、`workflow.md`、`docs/wiki/{zh,en}/plugins.md` 与 `AGENTS.md` 变更表。
- **ui**: rework the toolbar — folding tool groups and a folded-only "more" card ([`45449ef`](https://github.com/xlbbb-cn/ai-chat/commit/45449efea51c2a4c5331dbc75d5e752b65c3cd49))
  - 工具栏按设计稿重排成三簇：新建对话（`.toolbar-lead`）│ 工具区（内置四工具组 + 插件菜单 + `⋯`）│ 历史、设置，簇间 1px 细竖线（`.toolbar-sep`）；整条 JSX、滑动选中底与量宽逻辑搬进 `components/Toolbar.tsx`，`App.tsx` 只留 `<Toolbar …/>`（图标 import 一并清掉）。组底改 `--c-hover` + `--r-sm`（组内 hover → `--c-active`），滑动选中底改 `--c-accent-soft` 并补 4px 圆点；多条目插件菜单带 `⌄`（`.toolbar-btn-caret`）。
  - 自适应：新增 DOM-free 的 `toolbarLayout.ts`（`planToolbarLayout`，取代 `fitToolbarMenus`）：全量放得下就全量；否则只要纯图标行宽还不到可用宽度的 80%（`COMPACT_AT_RATIO`）就保留文字、按 foldRank 折叠（插件菜单 → 工具 → MCP → 技能 → 智能体），到 80% 才进图标档；历史/设置只缩图标、永不折。`Toolbar` 用隐藏镜像 `.toolbar-measure`（放在 `.toolbar-actions` 之外，`.is-compact` 的 CSS 只作用于行内）量 full/icon 两档宽度 + `ResizeObserver` 盯 `.toolbar-actions`；并修掉「active 按钮被折叠后滑动底留在原位」（`activeShown` 控制 `.visible`）。
  - `⋯` 折叠卡片（`components/ToolbarMoreMenu.tsx`）：插件菜单行内最多 3 个（`MAX_ROW_PLUGIN_MENUS` / `splitRowPluginMenus`，其余从开始就折）；`⋯` 只在有折叠时出现，卡片只列被折叠的项（内置工具 / 动态工具两组），不重复行内按钮，也不含历史/设置。删 `PluginMenuGroup.tsx`；i18n 增 `app.toolbarMore` / `toolbarMoreBuiltin` / `toolbarMoreDynamic`，删 `app.pluginMenus` / `pluginMenusMore`。
  - 文档与探针同步：`interface-design.md` Nav/toolbar 与 Overlays 段、wiki zh/en `interface-and-chat` 与 `plugins`、`architecture.md`、`modules.md`、`prompt.rs`、`create-plugin.md`、`AGENTS.md` 变更表；`toolbar-panel-probe` 三页改挂真实 `Toolbar`（`menu-clip.html` 的 `?v=2` 升 `?v=3`，Vite 对带版本 query 的模块是 immutable 缓存）。
- **plugins**: host a plugin's own config_page in a modal over the pluginpage scheme ([`86af199`](https://github.com/xlbbb-cn/ai-chat/commit/86af1999c3518cab5e594d8f6e38a9b131ce5701))
  - 后端：新增 `plugins/page.rs` —— `page_relative` 把清单里的 `config_page` 解析成插件目录内的相对 `.html`/`.htm`（拒绝 `..`、盘符、非 html、符号链接越界）；`PluginHost::page_token` / `page_dir` / `clear_page_tokens`（`page_scopes` 表）为每个插件发一个不透明能力令牌，工作区切换时清空；`serve` 是 `register_uri_scheme_protocol("pluginpage", …)` 的处理器，路径 `<token>/<path>`，percent 解码 + 路径沙箱 + 2 MiB 上限 + `config.yaml` 永不下发，每响应带 `Content-Security-Policy`（钉死 scheme 自身源、`connect-src` 同源无网络）、`nosniff`、`no-store`；`page_values` 复用 `config::effective`，把 `secret` 字段换成 `SECRET_MASK` 并列进 `secrets`。为什么走自定义协议而不是 `srcdoc`：页面要能加载同目录的 CSS/JS/图标。
  - `PluginMenuAction::Page`（`{"type":"page"}`，清单没有 `config_page` 时净化阶段丢弃）；新 IPC 命令 `get_plugin_page` 返回 `PluginPageView{url, page, values, secrets, name}`；`scripts/gen-plugin-catalog.py` 把 `get_plugin_page` 列为 `HARD_DENY`，顺带修正 `get_config` 桥接臂的漂移（仍走 `crate::get_config` + `redact_config`），重新生成 `catalog.rs`。
  - 前端：`components/PluginPageModal.tsx/.css`（Memory Monitor 同款 overlay/modal 几何，`<iframe sandbox="allow-scripts">`，Esc / 遮罩 / ✕ 关闭，第二次 `load` 视为页面自行导航并关闭）、`utils/pluginPage.ts`（`plugin-page` 标签的 `ready` / `values` / `save` / `saved` / `theme` / `close`，父侧校验 `event.source` 是自己这帧）、`pluginMenus.ts` host 加 `openPage`、`App.tsx` 挂载模态、`PluginManagerPanel` 设置区把「待实现」提示换成「打开设置页面」按钮、`api/plugins.ts` / `types/plugins.ts` / i18n 四个新 key（删 `pagePending`）。
  - 手册与文档：`prompt.rs` 的 `## Own settings page (config_page)` 一节 + 菜单动作表加 `page`，并新增 `### Styling the page` —— frame 是独立文档，但 `color-scheme` 会继承进 frame、frame 底下的表面颜色也是应用的，所以禁止硬编码颜色，收到 `values` / `theme` 时把 `tokens` 挂到 `:root`、`colorScheme = theme`，全程 `var(--c-*)`；wiki zh/en、`architecture.md`、`modules.md`、`scripts/baselines/module-edges.txt` 同步；按 `manuals.rs` 的指纹重新生成 `.data/manuals/create-plugin.md`。
- **ui**: fold the turn-context strip into one quiet line of glyphs ([`526fa54`](https://github.com/xlbbb-cn/ai-chat/commit/526fa5433ad1fd42dc2df3ee010ab2e743d83de7))
  - 现象：助手消息上方把「子工作区 / 助手角色赋值 / 本轮调用技能」竖着堆成三块，每块一行标签再跟一个 `<ul>`，2 角色 + 1 技能就占 5 行、约 125px，把回答正文整块压下去；`#` 与 `+` 是会话级、首条发送即冻结，却每条助手消息都重印；列表的 disc 标记与回复正文的列表同构，读起来像三段正文。用户反馈「显示方式有些突兀」。
  - `src/components/ChatMessage.tsx`：新增 `TurnContextStrip`，改成一行三组 inline（`glyph + values`，组内多值用 ` · `，与 `.message-usage-meta` 同一个分隔符），组间 16px、放不下才 wrap；超过 3 个名字折叠为 `+N`（`TURN_CONTEXT_MAX_VALUES`）且 group 的 `title` 给全名单；长文件夹名 24em 截断省略；名词不上屏 —— 只作 tooltip 前缀与视觉隐藏 label。
  - `src/components/ChatMessage.css`：`.message-turn-context` 改为 `flex-wrap` 单行，删 `.message-turn-context-row` / `-list` / `-value`，新增 `-group` / `-values` / `-more`；`-label` 改 1×1 + `clip-path: inset(50%)`。仍无填充、无边框、无圆角，仍在思考卡文本轴（10.5px）与 14px mark 列。
  - `src/i18n/messages/zh-CN.ts` `src/i18n/messages/en.ts`：四个 key 收成三个，`turnSubWorkspaceLead` / `turnSubWorkspaceTail` → `turnSubWorkspace`，`turnRoles` / `turnSkills` 由句子（「助手角色赋值：」）改成名词（子工作区 / 角色 / 技能）。
  - `docs/agents/interface-design.md`：条带条目按新造型重写；`AGENTS.md` 变更表加一行。
- **ui**: draw the tool card's kind mark as a wrench ([`a7b95ba`](https://github.com/xlbbb-cn/ai-chat/commit/a7b95ba8e5f862973b42b44b7c368e294ac2e826))
  - `dotMatrixPainter.ts`：`DOT_ICONS` 新增 `wrench`（立式开口扳手：两道爪 + 颈 + 柄，九行 字符画），`DotIcon` 联合类型同步；dev gallery `dot-matrix.tsx` 的 `ICONS` 补上，方便 在 `dot-matrix.html` 里看尺寸与配色。
  - `ToolCallGroup.tsx`：标题前的 `DotMatrix` 传 `mask="wrench"`、`size` 14 → 16px，`pattern` 改为 `isRunning ? "breathe" : "static"`（`paused={!isRunning}` 保留）。`scan` 的静止帧只是 一条斜向亮带（实测柄的 4 行全黑）、运行中也只亮那条带，套在图形上看不出扳手；`blink` 每个 1.6s 周期约有 0.4s 全灭（同一时刻采样为全 0）；`breathe`（0.4→1.0）最暗相位整把扳手仍可读， 且与后台任务行的「进行中」是同一种脉冲语汇；结束后的 `static` 把整把扳手点亮，一帧不起循环。
  - `docs/agents/interface-design.md`：原来写死「kind mark 只命名 pattern、不命名 picture」， 改为推理卡仍是 14px 纯 pattern 场，工具卡在 16px 上带 `wrench` 图形（低于 16px 会被辉光 糊回一片亮场），静止态必须 `static`。
  - 验证：`npx tsc --noEmit`、`npx vite build`、`npx vitest run`（227 passed）；ui-repro 逐像素 采样 9×9 画布确认 16px 静止帧爪/颈/柄齐全、运行帧 `breathe` 3.2s 内 16 次采样中心亮度 25–106、同一时刻 `blink` 全 0、dark + macaron 切主题后重墨仍成形；真实 `.tool-call-group-head` 行高仍 22px、mark 16×16 居中。
- **plugins**: toolbar menus injected by plugins, fitted to the toolbar width ([`d1c01da`](https://github.com/xlbbb-cn/ai-chat/commit/d1c01daefdc7a2ea8d6caf5e2152501dd894a303))
  - 插件可在 manifest 里声明 `menus: Vec<PluginMenu>`（`label` / `title` / `icon` / `items[]`）， 每个菜单项是一个闭合的 tagged enum `PluginMenuAction`：`url`（外部地址）、`panel`（侧栏 面板）、`file`（`open` / `reveal` 工作区文件）、`plugin`（本插件设置）。 `PluginManifest::toolbar_menus()` 在加载期净化（空标签丢弃、标签 40 字符、每插件 8 菜单 / 每菜单 16 项），`PluginView.menus` 随 `list_plugins` 下发。
  - 前端 `pluginMenus.ts`：`visiblePluginMenus` 决定显示（跨插件总数上限 `MAX_TOOLBAR_MENUS = 32`），`runPluginMenuAction` 分发，动作全部走已有校验命令 （`open_web_target` / `open_workspace_target` / 侧栏 / `openPluginManager`）； `PluginMenuButton` 复用 `.toolbar-btn` / `.titlebar-menu`（单项直跑、多项下拉）。
  - `PluginMenuGroup` 负责按可用宽度收纳：隐藏镜像量每个按钮与 `⋯` 的自然宽度， `ResizeObserver` 观察 `.toolbar-actions` 与固定兄弟，预算 = actions 宽度 − 固定兄弟 − gap； `fitToolbarMenus`（DOM-free）决定直出前缀与末尾 `⋯` 下拉，放不下时不再挤爆工具栏。 `useMenuDropdown` 抽出下拉的关闭与焦点逻辑，插件菜单与管理器共用。
  - CSS：`.toolbar-actions` 改 `flex: 1 1 0; min-width: 0; justify-content: flex-end`，内置按钮 与能力组 `flex-shrink: 0`，`.app-title` 不换行，插件组 `flex: 0 1 auto; min-width: 0`， `.plugin-menu-items` 裁剪、`.plugin-menu-label` 140px 省略、`.plugin-menu-measure` 隐藏镜像、 `⋯` 下拉限高滚动并带分组标题；i18n 新增 `pluginMenus` / `pluginMenusMore` / `pluginMenuFailed`。
  - 文档同步：插件书写手册（`prompt::plugin_manual` + `.data/manuals/create-plugin.md`）、 wiki zh/en、`docs/agents/architecture.md`。
  - 验证：`cargo test --lib plugins::` 99 passed；`npx vitest run` 227 passed（新增 `src/pluginMenus.test.ts` 14 例）；`npx tsc --noEmit`、`npx vite build` 通过；headless Chromium 实测 6 插件 12 菜单：1600px 直出 8 + ⋯4、1200px 4 + ⋯8、900px 1 + ⋯11、 700px 0 + ⋯12，内置「历史 / 设置」始终贴右。

### 修复

- **ui**: sidebar outer corner back to the 4px in-app radius ([`c6133a3`](https://github.com/xlbbb-cn/ai-chat/commit/c6133a37150c95452b52bf43ff0093d51df93011))
  - `.sidebar` 的 `--r-side` 从 12px（实验值，3fbea59 引入）改回 `var(--r-sm)` 4px：`interface-design.md` Radii 一节规定窗口内表面一律 4px，12px 越界。
  - 注释同步；`interface-design.md` Zone 表 Sidebar 行补记「右角 4px、左缘贴窗口边直角」。
  - `.sidebar::after` 描边 `border-radius: inherit`，自动跟随新轮廓。

### 性能

- **plugins**: message bus — split locks, slot backpressure, batched audit, write timeout ([`1cafe0c`](https://github.com/xlbbb-cn/ai-chat/commit/1cafe0c98e1d5a482bf3135a90d59581fad83fa1))
  - `bus.rs`：pending 表与审计环拆成两把锁（UI 读整环时所有 `begin`/`complete` 都排在后面），`records(limit)` 只克隆尾部；`MAX_PENDING_REQUESTS` 256 → 1024，槽位改成 `Semaphore` permit（`PendingEntry` 持 `OwnedSemaphorePermit`，`complete`/`expire`/guard drop 统一归还），新增 `begin_awaiting` 让 `call` 在满载时等 `min(timeout, 5s)` 再报饱和（`BusSaturated { pending, waited_ms }`）；`complete` 由两次加锁并为一次，oneshot send 放到锁外。
  - `instance.rs`：`send_line` 加 2s 写超时（等锁也算在内），超时用 `try_lock` 毒化该实例的出站流并置 `failed` —— 插件不读 stdin 时不再把发送者永久挂住，`call` 已有的 failover 由此生效。
  - `mod.rs`：`Sink` 新增 `BusBatch` —— 每条总线记录不再各自 emit（Tauri 每条都要序列化 + 每个 webview 一次 JS eval，且跑在实例读任务上），改为约 100ms 一个 `plugin-bus-batch` 数组事件，`plugin-bus` 仅作无 runtime 回退；`publish` 并发扇出、事件帧只构建一次、订阅表按插件缓存；`ensure_started` 加健康快路径（ready 够用时不碰 endpoint 锁 / start_lock），`live_instances` 改用 `retain`。
  - `events.rs` / `bridge/policy.rs`：新增 `PLUGIN_BUS_BATCH`，`subscribers` 与 `plugin-bus`、`plugin-ipc` 一同排除。
  - 前端：`PluginManagerPanel.tsx` 监听批次，按 `seq` 去重后 prepend 进本地状态（截到 `BUS_LIMIT`），不再每条记录回读一次 `get_plugin_bus_records`；`api/plugins.ts` 的 `onPluginBus` 同步改成批量。
  - 清理：删掉两处已无调用者的 `load_session_messages_page_full`（`db/history.rs`、`ipc/history.rs`；桥接目录早已改走 slim 的 `load_session_messages_page`），lib 构建警告清零。
  - 文档：`AGENTS.md` 变更表加一行，`docs/agents/architecture.md` 的 bus 条目与事件清单同步。

### 杂项

- bump version to 3.16.6 ([`de97cc1`](https://github.com/xlbbb-cn/ai-chat/commit/de97cc1067317017999587cf2d4cea8f8f138e88))
- **ci**: accept the ipc -> secret module edge in the baseline ([`c0d89fc`](https://github.com/xlbbb-cn/ai-chat/commit/c0d89fcd206f62c6830286462ef91e51cd8d0e80))

### 其它

- **plugin-ui**: 插件工具栏菜单的下拉不再被裁剪容器切掉：多项菜单的面板改走 `Portal` + `position: fixed` ([`6e42963`](https://github.com/xlbbb-cn/ai-chat/commit/6e429637bf74319bbe19b89a7e0081324816c799))

**完整对比**：[v3.16.5...v3.16.6](https://github.com/xlbbb-cn/ai-chat/compare/v3.16.5...v3.16.6)

## [v3.16.5](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.16.5) — 2026-12-21

### 修复

- **config**: get_config hands the UI the plaintext api_key, not the ciphertext ([`86f29c4`](https://github.com/xlbbb-cn/ai-chat/commit/86f29c40e80b04e30dc2155c8c5913dbb0ea660b))
  - `secret.rs`：新增 `ipc_value(&AppConfig) -> serde_json::Value`——先把 `api_key` 取出再序列化（因此不加密、不碰主密钥），最后把内存里的明文填回。`sealed_string` 是双向 serde 边界，Tauri 序列化 IPC 返回值走的也是它，所以任何返回 `AppConfig` 的命令都会把 `security:aesgcm:…` 发给前端；以后带配置的 IPC 回复一律走这个出口，磁盘写入仍直接走 serde。
  - `ipc/config.rs`：`get_config` 改为返回 `serde_json::Value`。设置面板因此重新拿到明文，`fetch_models` / `run_injection_probe` 不再把密文当 Bearer 发出去（此前网关 401 `Invalid token`，聊天回合走 Rust 侧内存明文所以不受影响）。
  - `plugins/bridge/catalog.rs`：`get_config` 桥接改调 `crate::get_config`，仍经 `redact_config` 清空密钥。
  - 磁盘路径不变：`config.json`、影子窗口快照、备份导出与恢复仍由 serde 边界加解密，旧配置无需迁移。
  - 验证：`cargo test --manifest-path src-tauri/Cargo.toml --lib` 1069 passed（新增 `secret::tests::the_ipc_value_carries_the_plaintext_key`）；`npx tsc --noEmit && npx vite build` 通过。

### 杂项

- bump version to 3.16.5 ([`78d8e59`](https://github.com/xlbbb-cn/ai-chat/commit/78d8e59524276641c665268657acdb7a69fa4874))

**完整对比**：[v3.16.4...v3.16.5](https://github.com/xlbbb-cn/ai-chat/compare/v3.16.4...v3.16.5)

## [v3.16.4](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.16.4) — 2026-12-21

### 新增

- **theme**: Tech 四色成为默认配色，马卡龙换成无印骨，notify 跟随主题 ([`48d693b`](https://github.com/xlbbb-cn/ai-chat/commit/48d693b8c7cba0e119f544769acb1f71f9d7b540))
  - 默认调色板（`:root` 与 `[data-theme="dark"]`）整块换成「科技 Tech」：浅色 snow `#FAFBFC` 画布、白面、cloud `#E8ECF1` 次级面、Deep Slate `#0F172A` 墨、Steel Gray `#334155` 正文、`--c-muted #52627A`、占位 slate `#94A3B8`；深色 navy `#0B1220` 画布、 `#131C2B` 面板、`#1B2638` 次级面、`#E8ECF1` 文字。原来那套 Slate/Sky 删掉，Tech 不单独 做调色板 id —— `default` 就是它。
  - 强调色背景一律浅色前景：`--c-on-accent` / `--c-knob` 改 `#FFFFFF`，填充因此从 `#3B82F6` 降一档到 `#2563EB`（白字 3.7:1 → 5.1:1），hover `#1D4ED8`；浅色 ink `--c-accent-text` `#173E9B`（9.2:1），深色 ink `#4F9BEF`（5.9:1）。乳白深色同理：填充 `#5B7EF0` → `#4C6BE4`， 白字 3.69:1 → 4.64:1，`--c-accent-text` `#7E9BF3` 不动。
  - 浅色语义三色统一到 `:root` + cream + macaron 三块：`--c-danger #B3311F`、 `--c-success #16702D`、`--c-success-text #14682B`、`--c-warning-text #7A5000`； `--c-kind-plan` 微调 `#0C6944` → `#0A6650`（离新 success ΔE 0.043 → 0.066）。
  - `[data-palette="macaron"]` 与其深色块整块重写为「无印骨 / Muji Bone」：骨白 `#F8F6F1` 画布、`#FDFCF9` 面板、麻布 `#E6E1D4` 次级面与代码、石灰 `#9B9285` 占位、墨 `#1A1A1A` 文字 兼唯一 accent（深色块 accent 反转为麻布、label 为墨）；id 仍为 `macaron`，只改 i18n 显示名。
  - notify 跟主题：`theme.ts` 抽出 `normalizePalette` / `normalizeGlass`，补回三处白名单漏掉的 `standard` 档（此前 standard 档卡片被画成 off、换主题还会把原生 Acrylic 清掉）； `notify.tsx` / `plugin-manager.tsx` 改用它俩，卡片把解析后的 dark 传给 `refresh_notify_backdrop`（Rust 侧 `Option<bool>`，`set_window_vibrancy` 透传，plugin bridge 传 `None` 回退 config）。toast 色块改 accent 主导（浅 72/72/30/24%，深 34/34/16/14%）， 无印骨在自己的块里 override 成墨+麻布（22/14/10/16%）。
  - 图卡 / 流程图 / mermaid / HTML 图的 token 回退字面量跟随新默认值，mermaid 的 gantt 任务条 与 pie 文字改读 `--c-on-accent`（pastel fill 上白字读不出）。
  - 一并带上上一会话未提交的对话区底纹改动：`--chat-bg-wash: var(--glass-faux)`（无照片时对话区 复用启动欢迎页那块板子）、`.messages` 的 `background-image` 换成它、`chat-bg-thumb` 预览同一层 底纹，以及 `interface-design.md` 的「Chat background」一章。
- **i18n**: 修改输入框提示 ([`97adb70`](https://github.com/xlbbb-cn/ai-chat/commit/97adb70859b8a605f1f4ed236062fed714ba0f9a))
- **settings**: store the model api_key as ciphertext in config.json ([`c1cd9cc`](https://github.com/xlbbb-cn/ai-chat/commit/c1cd9ccb446f4c31653db1b9fcc8c3064a9fc29b))
  - `secret.rs`（新）：`api_key` 以后写成 `security:aesgcm:<base64(nonce[12]‖密文‖tag[16])>`， AES-256-GCM、AAD 绑定 `com.leonard.aichat.api_key.v1`、每次加密换新 nonce；32 字节主密钥落在 `<app_data>/secret.key`，Windows 上是 DPAPI blob（`CryptProtectData`/`CryptUnprotectData`， 用户作用域、不弹窗），macOS/Linux 是 0600 裸字节；首次用 `create_new` 生成，两个进程同时抢 只会写入一次。
  - `config.rs`：`AppConfig::api_key` 加 `#[serde(with = "crate::secret::sealed_string")]`——保存配置、 影子窗口快照、备份导出以及它们对应的读取路径全部在 serde 边界自动加解密，内存里仍是明文密钥， 前端、IPC 与请求侧零改动。
  - `lib.rs`：`setup` 在首次配置读取前把 Tauri 实际解析出的 app-data 目录交给 `secret`；读到旧版 明文 `api_key`（`secret::needs_upgrade`）就并入 `config_dirty`，启动时当场升级成密文，不必等 用户手动保存一次设置。
  - 失败策略：解不开的密文（换 Windows 用户、换机器恢复备份、删了 `secret.key`）原样保留，`seal` 对 `security:` 前缀幂等、空串不加密，任何路径都不会把密钥写成空串；用户在设置里重填一次即可。
  - 依赖：`aes-gcm 0.10`、`getrandom 0.2`（锁文件里已有 0.2.17），`windows-sys` 增加 `Win32_Security_Cryptography`；`module-edges` 基线补 `config -> secret` 一条边。
  - 文档：AGENTS.md 变更记录一行，`docs/agents/architecture.md` 新增「`api_key` at rest」一段。
- **ui**: anchor the `#` and `+` composer tokens to the draft head ([`2ee181b`](https://github.com/xlbbb-cn/ai-chat/commit/2ee181b861585addc730e0df6fb6e597f65e8f36))
  - 输入框的 `#`（选子工作区）与 `+`（嵌入子代理）共用同一套「头」锚点，新增 `src/composerHead.ts`：`isTokenAnchor(text, index, kinds)` 只在草稿第 0 个字符或触发字符所在行的行头词序列之后返回真，`tokenInsertion(text, caret, trigger, kinds)` 给出工具按钮该落的位置（光标可放则 null，否则草稿首行头之后、否则第 0 位，后随非空白时片段带一个空格）。`#` 的 kinds 为 `+`（只能跟在 `+agent` 词之后，所以第二个 `#` 是普通字符），`+` 的 kinds 为 `#+`（可跟在 `#folder` 或 `+agent` 词之后），两者都不认第二行行首。
  - `agentMention.ts`：`activeAgentQuery` 改为取 `before` 中最后一个 `+` 并校验锚点，新增 `isAgentTokenAnchor` / `agentTokenInsertion`，`hasAgentToken` 收紧到同一锚点（正文里的 `+token` 不再算嵌入角色，整词边界与句读集合不变）；`subWorkspaceMention.ts` 改用共享模块，行为不变。
  - `App.tsx`：`#` 与 `+` 工具按钮走落点逻辑，光标在正文里时把字符落到最近的允许位置并把光标放在其后，`@` `/` 不变。
  - 文档与占位符同步：`docs/agents/architecture.md`、`docs/agents/interface-design.md`、`AGENTS.md` 变更表、en/zh-CN 占位符。
  - 验证：tsc --noEmit clean；vitest 213 passed（新增 `src/agentMention.test.ts` 16）；build-frontend.ps1 built。

### 杂项

- bump version to 3.16.4 ([`66b5267`](https://github.com/xlbbb-cn/ai-chat/commit/66b52673ff756922005247d15d38004f3a81af4b))
- **ci**: accept the repo_import module edges in the baseline ([`ce8d0c6`](https://github.com/xlbbb-cn/ai-chat/commit/ce8d0c689e23d38940b160f7914f93b1769614f4))
  - 导入模块 `repo_import` 是这一批新依赖的正当理由：它要读技能/智能体落盘 规则（skills、agents）、路径与原子写（workspace）、语言与锁（util）、 共享 HTTP 客户端（http）；`ipc` 与 `agents` 对它的引用是命令转发和索引重建
  - 同时纳入两条先前已在 main 上、但基线里没有的 workspace -> db / tools 边
  - 没有移除任何边

**完整对比**：[v3.16.3...v3.16.4](https://github.com/xlbbb-cn/ai-chat/compare/v3.16.3...v3.16.4)

## [v3.16.3](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.16.3) — 2026-12-20

### 新增

- **import**: read the import catalogue from the packaged site index ([`fd36984`](https://github.com/xlbbb-cn/ai-chat/commit/fd36984cec8501bc6d381f63dd7c391a280e3e1e))
  - 新增 scripts/gen-import-index.py：把 xlbbb-cn/agency-agents 与 xlbbb-cn/skill 打包成 docs/site/import/<source>/index.json + 原样镜像的文件（筛选 / 命名 / 去重 / 上限规则从 repo_import.rs 挪到脚本侧；--self-check 用合成目录跑断言，CI 部署前先跑）
  - pages.yml：浅克隆两个来源仓库 + 跑脚本，paths 加脚本，加每周一 cron 重新打包； .gitignore 忽略生成物 docs/site/import/ 与克隆用的 .import-src/
  - repo_import.rs：不再调 api.github.com / raw.githubusercontent.com，改读站点索引并只下载 勾选的文件；整份索引（含附件列表）缓存在 <app_data>/import-cache/，站点取不到时回落并标 stale；两个命令去掉 prefer_mirror，返回字段 tree_sha→commit、新增 generated_at
  - ImportPage / types / api / i18n：副行显示「打包于 <日期> · <commit 前 7 位>」
  - 顺手修 Pages 一直失败的原因：docs/wiki/nav.json 的 docsVersion 停在 3.16.0 而 package.json 是 3.16.2，gen-wiki 直接退出；同步 nav.json 与两份 index.md 到 3.16.2
  - docs：modules.md、AGENTS.md 变更行、wiki 的 skills / sub-agents 页各加一条「从站点导入」
- **import**: import agents and skills from the two curated GitHub repositories ([`e130ed8`](https://github.com/xlbbb-cn/ai-chat/commit/e130ed8be3a5f8617f1a04c690e35c1ff5428aa7))
  - 技能面板与智能体面板各加一个「导入」按钮，进入面板内推入的二级页面（ImportPage：← 返回、来源仓库行、搜索、分组勾选、已存在徽标、导入所选与结果摘要）；只认两个写死的仓库，前端永远不传 URL，面板不会变成任意下载器。
  - 新增 src-tauri/src/repo_import.rs：一次 git/trees?recursive=1 取目录（api.github.com 不走镜像），正文走 raw.githubusercontent.com 并沿用 update.rs 的 gh-proxy 规则（中文界面先走镜像，本机直连 raw 是 TLS 失败），并发 12 抓 frontmatter 补名称与描述；结果按 tree sha 缓存在 <app_data>/import-cache/<source>.json，限流或离线时回落缓存并标 stale，所以配额耗尽时列表仍可用。
  - 智能体：<分区>/<slug>.md 原样写进 <app_data>/agents/<分区>/<slug>.md（排除 integrations/strategy/examples/scripts/.github 与根文档，frontmatter 没有 name 的 md 视为文档丢弃），写完后用抽出来的 agents::refresh_agent_index_core 重建 index.yaml，新发现默认关闭。
  - 技能：**/SKILL.md（排除 _template 与 .github，同名只留最浅一条）按 frontmatter 的 name 清洗后写 .data/skills/<folder>/skill.md，并把该技能目录下 scripts/、references/、assets/ 的文件一起下载（归属最近的 SKILL.md 目录，嵌套技能不互吞，根 SKILL.md 不拉同级目录）；已存在目录直接覆盖，旧文件留 .bak.<n>，内容不变则不写；同名但目录名不同的 zip 风格目录写回原目录，不产生幽灵条目。附带 10MB/文件、32MB、300 个上限（仓库里有 25MB 字体与 77MB 资产的技能），超出的计入跳过数。
  - agents/files.rs 的 ensure_inside 与 skills.rs 的 find_skill_file / scan_skill_dirs / mark_skill_source 提为 pub(crate)，update.rs 的 api_error_message / is_mirror_locale 复用给导入模块，所有写入路径都过 normalize_relative / ensure_inside / safe_relative / validate_skill_name。
  - 插件桥：gen-plugin-catalog.py 的 DENY 加入 import_catalog_items（写技能/智能体目录），list_import_catalog 记为 Read；模板落后于已提交的 catalog.rs，故 catalog.rs 手工补两条而不跑 --emit（否则回退已有手工改动）。
  - 文档：AGENTS.md 变更行与 docs/agents/modules.md 的新模块条目。

### 修复

- **ui**: note the gh-proxy mirror in the update panel footer ([`2cefe76`](https://github.com/xlbbb-cn/ai-chat/commit/2cefe762f93ddbdf65075103f6d083e2040d5b01))
  - 更新面板页脚在简体中文界面（`preferMirror` 为真）时多显示一句 `update.mirrorNote`：下载安装包优先走 gh-proxy 镜像、不可用时自动改回 GitHub。`docs/wiki/{zh,en}/updates.md` 一直写着「面板页脚会注明」，但界面里没有任何镜像相关文案，用户看不到自己走的是哪条链路。
  - 新增 i18n key `update.mirrorNote`（zh-CN / en 各一条，保持词典对齐）；英文串只在 `preferMirror` 为假时不渲染，非简体中文界面页脚保持原样。
  - 只加一行文案，不改判定逻辑：`preferMirror = locale === "zh-CN"`（UpdatePanel.tsx:37）与后端 `mirror_url` 的 `https://github.com/` 前缀限制都没动，样式复用现有的 `update-muted`。

### 文档

- **site**: bump the wiki docsVersion to 3.16.3 ([`0914b85`](https://github.com/xlbbb-cn/ai-chat/commit/0914b85084fe69133b2d8ad7a381597b7fa8b43f))
  - nav.json 的 docsVersion 与两份 index.md 里写死的版本号同步到 3.16.3， 否则 gen-wiki 以版本不一致退出，Pages 部署会失败

### 杂项

- bump version to 3.16.3 ([`5fec969`](https://github.com/xlbbb-cn/ai-chat/commit/5fec969149d1ea5fc7371a48bf5673aa95c2ace1))

**完整对比**：[v3.16.2...v3.16.3](https://github.com/xlbbb-cn/ai-chat/compare/v3.16.2...v3.16.3)

## [v3.16.2](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.16.2) — 2026-12-19

### 新增

- **composer**: teach the `#`/`+` hints only in a new conversation ([`b335a16`](https://github.com/xlbbb-cn/ai-chat/commit/b335a16195719e1b6722ee09af8ccc9e1e7ffb2b))
  - 新增 `app.inputPlaceholderNew`；`app.inputPlaceholder` 去掉 `#` 说明
  - `App.tsx` 的 placeholder 三段选择：流式中走 `injections.placeholder`， 空 transcript 走 `inputPlaceholderNew`，否则 `inputPlaceholder`
  - 与两个触发按钮的门控一致（`#`/`+` 仅在 `messages.length === 0` 时存在）
- **chat**: hide composer directives in the bubble, state `/skill` in the turn strip ([`ccbb92a`](https://github.com/xlbbb-cn/ai-chat/commit/ccbb92a8282e6e767b4388f591d01586d26a102b))
- **chat**: state the turn's sub-workspace and embedded roles above the reasoning card ([`b77002b`](https://github.com/xlbbb-cn/ai-chat/commit/b77002bfd1abf6c12741a539bb74f809c6eac3a4))
  - 代码审查员
  - 架构师
  - 子工作区行只在本会话有 `#` 固定时出现；角色行只在内嵌了 `+agent` 时出现， 每个角色一条 `-`；两者都没有时整块不渲染。
  - 渲染位置沿用「最新助手行」规则（`todoMessageId`），与待办面板、后台任务组一致。
  - `ChatMessage` 移除 `highlightAgentMentions` / `highlightSubWorkspaceMentions` 两处调用与两个 ref、以及 `agentTokens` prop；`utils/messageHighlights.ts` 里这两个 已无调用者的高亮函数一并删除（`/skill` 高亮不动）。
  - 角色是会话级快照（首条消息冻结进 `session_meta.embedded_roles`），所以新增 `ipc::chat::get_session_embedded_roles` 与 `api/chat.ts::getSessionEmbeddedRoles`、 `types/agents.ts::EmbeddedRole`；`App` 随 `sessionId` 读回，发送时把刚嵌入的 `embeddedAgents` 乐观镜像进 `sessionRoles`，首轮条带即正确。
  - `plugins/bridge/catalog.rs` 手工补一条 MethodInfo 与一条 dispatch（不跑 `--emit`， 理由见上一行提交）。
- **composer**: `#` pins a conversation to one sub-workspace folder ([`5181177`](https://github.com/xlbbb-cn/ai-chat/commit/5181177f36599c3dbbe2428df22dbb5de840623e))

### 杂项

- bump version to 3.16.2 ([`3779d20`](https://github.com/xlbbb-cn/ai-chat/commit/3779d202df7935e791aeadba095d393af507beaf))

**完整对比**：[v3.16.1...v3.16.2](https://github.com/xlbbb-cn/ai-chat/compare/v3.16.1...v3.16.2)

## [v3.16.1](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.16.1) — 2026-12-18

### 新增

- **rabbit**: the face looks around, smiles on its moments, and the answer grows to 96px ([`e570d83`](https://github.com/xlbbb-cn/ai-chat/commit/e570d836cee0257595d8a931f0079a2b1a96f5f0))
  - Idle actions: the eye pair glances left / right / up / down (5.2 / 2.8 viewBox units × 0.9, eased in 240ms, held 800ms, eased out 300ms) between the 4.6s blink cadences (every 1–2 cadences). The homepage schedule is in `src/hooks/useRabbitIdle.ts` (with the pointer glance folded in), the pure table in `src/utils/rabbitIdle.ts`; the icon mirrors the same table in `status_bar.rs` (`TrayAction` / `TRAY_ACTIONS` / `pick_action` / `pose_for`), pre-renders the frames at setup and swaps them on the cadence. No RNG crate: a small xorshift64 is used for randomness.
  - Smile (no mouth): the eyes cross-fade into two upward arcs (`.rabbit-hop-eye-smile`), likewise for the icon. It is never rolled: it answers three moments — a conversation state change / notification (`turn-state`, `confirm-required`, `todo-ask`; tray: `note_turn_state` / `note_gates` changes + `notify::show_notify_card`), the window regaining focus (`window focus` / `WindowEvent::Focused(true)`), and the pointer entering the icon (`TrayIconEvent::Enter`). A trigger preempts a look in flight and re-arms the 1.2s hold; the tray uses a `SMILE_TRIGGER` channel + `platform::tray_smile()` facade (windows/linux no-op).
  - Size: the homepage face 48px → 96px (`--rabbit-face-size` on `.rabbit-hop`), the nap bubble and z sit at `calc(var(--rabbit-face-size) + 6px)`, and the pointer glance range 84 → 168px (still 1.75× the face). The start mark and the tray bitmap are untouched.
  - Docs: interface-design / modules / AGENTS.md change log. `.data/ui-repro/mock.ts` now answers `get_evolution_maintenance_state` with `false` (the generic `get_*` `{}` was truthy and put the harness face to sleep) and exposes `__REPRO_EMIT__` to fire backend events in the harness.
- **timer**: a fired timer raises a snoozable alarm card, and the menu bar keeps the recent alerts ([`5189e9d`](https://github.com/xlbbb-cn/ai-chat/commit/5189e9df409b8d5ca9352129b5abf8e8086bfa9c))
  - `timer::fire` 把刚移除的条目记进 `RECENT_FIRED`（保留最近 8 条），`timer::snooze` 据此把同一 session / label / message 再排 `SNOOZE_SECONDS`（10 分钟）后——注册表 已经没有这条了，一次闹钟只能 snooze 一次（条目被取走）。
  - 前端在主窗口不可见时弹闹钟卡（`notifyTimer`，kind `timer`，标题 `⏰ <label>`， 正文是 message，配 info 音）：定时器**已经**排队了它的唤醒 prompt，所以卡片是 通知而不是闸门——无人值守的 agent 不能因为用户不在就停住；它唯一的按钮是 `snooze:<timer id>` → `snooze_timer`。
  - `notify.rs` 额外保留最近 8 张展示过的卡片（`RECENT` / `remember_recent`， `recent_cards()` 新的在前），栈清空之后它们还在；右键菜单多一个「最近提醒」 子菜单，每行打印卡片 title · body，点一行打开那张卡片的会话（id 是 `tray-recent:<card id>`，会话在点击时查表，所以列表在打开菜单与点击之间 移动过也仍然打开正确的那一个；卡片已过期则只把窗口带回来）。每次弹卡刷新菜单。
  - i18n 新增 `app.notify.timerTitle` / `app.notify.snooze`；`snooze_timer` 为 write 级 bridged 方法。
  - 模块基线接受 `platform -> notify`（状态栏的最近提醒行读 `notify::recent_cards`）。
  - 文档：interface-design 动作行 / dwell 一节、architecture（定时器与菜单两处）、 modules、AGENTS.md 更改记录。
- **notify**: the card is a stack, and a failed turn retries from its card ([`eeb884d`](https://github.com/xlbbb-cn/ai-chat/commit/eeb884d6149a5ee8f2df6082a17a79f10dfc019d))
  - `notify.rs` 的 `CARDS` 保存屏上的卡片（新卡在后，`MAX_CARDS` = 3）：第四张 进栈时丢最老的 toast，gate 卡保留；每张卡带 id（`CARD_SEQ`），可单独 `dismiss_notify_card(card_id)`（前端淡出结束后调用，以及每张卡自己的强隐保 险——普通卡 30s、gate 卡 120s）；`present_cards` 每次按 `stack_height`（卡片 高度之和 + 8px `CARD_GAP`）调整窗口并重发整个列表。
  - `Focused(true)` 和 `focus_main_from_notify` 改调 `clear_notify_cards`：卡片属 于「应用不在眼前」的那一刻。
  - `actions` 从 `NotifyGate` 移到 payload 顶层（`NotifyAction { id, label, tone }`）。 `NotifyGate` 只剩等待的标识（`request_id`、`question_id`），所以按钮不再只属 于 gate：`error` 卡片带一个 `retry`，`notify_turn_action(session_id, "retry")` 把主窗口拉回来并发出 `notify-turn-action`，App 端跑的就是失败消息自己那个 按钮的 `retryPendingUserMessage`（只在那个会话仍是屏上会话时生效）。
  - `src/notifyGate.ts` 现在返回 `{ gate, actions }`（`confirmCard` / `askCard`）； `notify.tsx` 每张卡一个 `Card` 组件，各自淡入、各自计时（toast 6s、带动作 15s、gate 卡不计时，指针停在栈上全部暂停）。
  - 插件桥：`notify_turn_action` 进 hard-deny，`dismiss_notify_card` 为 write 级， `hide_notify_card` 改为清空栈。
  - 文档：interface-design 通知卡片一节（栈、动作行、dwell）、modules、 AGENTS.md 更改记录。
- **status-bar**: the right-click menu lists the live state and acts on it ([`e0fca85`](https://github.com/xlbbb-cn/ai-chat/commit/e0fca85f627f83e00b20c8d43c1d7480ee39f4da))
  - 活状态分区（每次刷新从后端真值读）：待你应答（`授权：<命令>` / `回答：<问题>`， 点一行把窗口带回那个会话）、运行中会话（点一行切到那个会话，标题用 `db::session_label` —— 自定义标题优先，否则首条用户消息；`try_lock` 取不到 就用短 id，托盘菜单绝不为了数据库等待）、定时器子菜单（点一行取消该定时器）。
  - 固定项：新建对话、打开工作区文件夹、设置…（`tray-open-panel` → `isSidebarPanel` 校验后打开侧栏设置）、退出；文案跟随 `config.language`。
  - 每行把目标编码进菜单 id（`tray-open:<session id>` / `tray-timer:<timer id>`）， 由纯函数 `menu_action` 解码。
  - 菜单无法「打开前重建」：`tray-icon` 在同一个 mouse-down 上报事件并弹出菜单， 所以 `platform::refresh_status_menu` 由它读的三条漏斗重建 —— `note_turn_state`、`note_gates`、定时器注册表的 `emit_state` —— 并在安装时 建一次。
- **notify**: the card answers a blocked gate in place, and the menu bar counts the waits ([`1ac40b9`](https://github.com/xlbbb-cn/ai-chat/commit/1ac40b9d7af4f490c4b2cf0a9e1bb1f928cd9ece))
  - `NotifyGate`（`notify.rs`）随 `notify-show` 下发：request_id + 按钮列表。卡片按 `kind` 回答 —— confirm 走 `confirm_command(allow/deny)`，ask 走 `todo_ask_reply([{ id: question_id, value: option }])`，与主窗口同一个命令， 后端照旧忽略过期的 request_id。
  - `src/notifyGate.ts` 决定哪些 ask 够格上按钮：审批一律 allow/deny（sudo 除外， 密码只能在对话框里填）；单问题且选项 ≤3 的提问给选项按钮。多问题表单、自由 输入、sudo 审批保持「点开主窗口」。
  - 带按钮的卡片是第二种固定尺寸 348×114（`CARD_HEIGHT_ACTIONS`，只看 `gate.actions` 是否非空 —— 与 CSS 的 `.notify-card-actions` 同一条件）；它不跑 6s 自动消失（等待还开着），随 `confirm-closed` / `todo-ask-closed` 收场，后端 的强隐保险从 30s 延到 120s。
  - 菜单栏兔子：有待应答 gate 时徽章显示 `!<n>`（优先于运行中会话数），tooltip 写明待应答数；计数取自 `AppState.confirm`（`waiting_gate_count`），每次 gate 增删（注册 / 回答 / 超时 / 取消）经 `crate::note_gates` 刷新。
  - 插件桥的 `show_notify_card` 传 `None`：卡上的按钮只属于 app 自己的待办 gate。

### 修复

- **window**: the minimized restore plays one genie, and the card is clickable edge to edge ([`e7d4a93`](https://github.com/xlbbb-cn/ai-chat/commit/e7d4a938870d8928ece1a1b07bb71f58d9066f7f))
- **file_actions**: delete and a move source no longer require a prior read ([`1496a96`](https://github.com/xlbbb-cn/ai-chat/commit/1496a96c402f5dcdf17af6f7248138b93d331a3f))
  - `Full` — write and an existing move destination: read required, then unchanged since that read. Blind overwrites, unchanged.
  - `ChangedSinceRead` — delete and a move source: an unseen path is fine; a file this session read that changed after the read is still refused.
  - `Off` — patch, unchanged (hunks prove the content).
- **notify**: a plain toast no longer blanks the card, and the card wears the rabbit and colour-block glass ([`76250d5`](https://github.com/xlbbb-cn/ai-chat/commit/76250d52c47f0414d8165864e02c71cae3203c34))
- **ui**: the titlebar and the bar under it are one sheet at the off glass level ([`9087c6c`](https://github.com/xlbbb-cn/ai-chat/commit/9087c6cbe6790f79bfb67c6c36a25c326c4cf985))

### 杂项

- bump version to 3.16.1 ([`d094af4`](https://github.com/xlbbb-cn/ai-chat/commit/d094af4a6f76b85deca79c5e9e404647c9a1acfe))

**完整对比**：[v3.16.0...v3.16.1](https://github.com/xlbbb-cn/ai-chat/compare/v3.16.0...v3.16.1)

## [v3.16.0](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.16.0) — 2026-12-17

### 新增

- **platform**: 平台代码迁入 platform/，macOS 增加菜单栏状态图标 ([`53efd43`](https://github.com/xlbbb-cn/ai-chat/commit/53efd43239d18b32470974ab6223b9e4ccbee2de))
  - 新增 src-tauri/src/platform/{mod.rs, macos/, windows/, linux/}，mod.rs 为跨平台门面（apply_window_backdrop / apply_card_backdrop / card_work_area / disable_default_context_menu / setup_status_bar / note_turn_state）
  - window.rs / notify.rs 的窗口平台分支迁入 platforms；webview_menu.rs 并入 platform/windows/context_menu.rs
  - platform/macos/status_bar.rs 新增菜单栏兔子图标：首页会眨眼兔子（模板位图，4.6s 眨眼周期），左键唤起并聚焦窗口，右键菜单（新建对话 / 退出，文案跟随 config.language），标题为运行中会话数徽章（turn-state 同源计数），由 turn::emit_turn_state 统一驱动
  - 仅 primary 实例创建图标；tauri 的 tray-icon feature 仅声明在 macOS 目标依赖
  - 图标直径经反馈调整为占据 18pt 菜单栏高度的 4/5（约 14pt）
- **memory**: memory_long_horizon_fixture ([`659f503`](https://github.com/xlbbb-cn/ai-chat/commit/659f503afc43a817604138c58c277eae31f7f0c7))
- **memory**: recall at execution events, gate every write, trace the turn ([`0efc017`](https://github.com/xlbbb-cn/ai-chat/commit/0efc0170085c6ae913ff0bb93806cf7ec358397f))
  - tools/memory/hint.rs: 把排序抽成唯一入口 `rank_hint_candidates` / `render_memory_hint`，`HintCandidate` 带 `tier`、`hint_score` 返回 `(score, tier)`，新增 `build_round_memory_hint`（只要 name/tag 命中、跳过本 turn 已注入的 key、同样 200 字符预算）。turn-start hint 冻结在用户消息里，长工具循环中那句一字不变，卡住的那一步从来查不到记忆
  - tools/memory/gate.rs（新）: `check_evolution_candidate` 取最多 8 个 curated anchor（非 auto、confidence ≥ 4）按自身 title 重放同一套排序，候选把任一 anchor 挤出渲染块就拒收并点名该 anchor；低信任写入、无变化的确认、anchor 自身豁免
  - tools/memory/trace.rs（新）: 每 turn 一份 JSON 落 `<workspace>/.data/evolution/trace/`（注入的 key、逐步工具名/成败/失败行、终态），保留最新 100 份，只存摘要不存工具输出
  - tools/memory/write.rs: 只在 ranking 能看见的变化上过 gate（确认与冲突删除路径不受影响）
  - llm_complete/{engine,context,tests}.rs: `build_initial_messages` 回传 turn-start 注入的 key；`ToolRound` 带 `TurnTrace` 逐步骤记账，`TurnTraceGuard` 的 Drop 兜底写盘（答案/报错/Stop 都留证据）；每轮工具之后把「工具名 + 失败行 + 未完成 todo 标题」的召回结果作为 request-only 尾部 system 注（`CONTEXT_MEMORY_STEP_MARKER`），不进 `all_messages`、不落历史、不动缓存前缀；`prompt_shape` 跳过尾部 step note，否则每个工具轮都会报一个提供方从没看见的 `prefix_break`
  - tools/todos.rs: `unresolved_titles` 把模型自报的未完成目标交给召回当「状态」用（只是查询条件，从不作为完成证据）
  - workspace.rs: `evolution_state_root`（`.data/evolution`）
  - evolution_maintenance.rs: inventory 增加失败 turn（含注入 key 与失败步骤）、逐 key 使用率、stale `auto` 候选（只提案不自动删）；prompt 新增第 6 步「诊断失败 turn」并强制 cite `<session>#<turn>`、禁止一次性规则；`PassBudgets` 把 prompt 写着的上限变成硬拒绝（add ≤10 / delete ≤40 / consolidate ≤10 / skill_merge ≤10）；每次 pass 追加一行到 `.data/evolution/passes.jsonl`
  - docs/agents/{architecture,modules}.md + AGENTS.md: 记下新的召回/门/轨迹/维护契约
- **tools**: parallel_tool_calls on the wire follows the Tools panel switch ([`7af3da0`](https://github.com/xlbbb-cn/ai-chat/commit/7af3da0b1f13974b7a2f178ff0987dd843c42dbb))
  - `llm_client::apply_parallel_tool_calls` 只在请求带非空 `tools` 时写 `parallel_tool_calls: true/false`（OpenAI 对无 tools 的请求会拒绝这个字段）。 主请求（`llm_complete/engine.rs`）与子智能体请求（`agents/helper.rs`）都传 `config.parallel_tools && config.max_parallel_tools > 1` —— 与系统提示宣传批量 用的是同一个谓词，提示和请求不会互相矛盾。
  - 开关关闭时写 `false` 而不是省略：默认 `true` 的网关会因此停止发出 只会被排队的多个调用。`supervisor`（只有一个工具）与 `evolution_maintenance` （顺序执行，从不并行）不发这个字段。
  - 兜底：严格网关把该字段当未知字段回 400 时，`stream_llm_request` 从请求体 删掉它并重试一次（`is_parallel_tool_calls_rejection`），把一次 400 变成 一次无害重试而不是整轮失败。
  - 文案与文档：`parallelToolsHint` 补一句“关闭后模型每轮只发一个调用”； `config.parallel_tools` 注释、`docs/agents/turn-policy.md`、 `docs/wiki/{zh,en}/tools-overview.md`、`AGENTS.md` 同步。

### 修复

- **tests**: three assertions depended on the host filesystem, not the code ([`4844929`](https://github.com/xlbbb-cn/ai-chat/commit/4844929e37b9b9136e8b277c8c0245fd6fee59cb))
  - `plugins::package` compared `skipped_names` against `[".env", "main.py.bak.1"]`, an order nothing promises: it is the directory's readdir order, and ext4 (CI) hands it back differently from APFS (here). Compare the sorted set, as the sibling symlink test already does.
  - `tools::file_locks` asserted that `/ws/./manuals//x` and `/ws/manuals/x` "start out distinct". `Path` equality compares `components()`, which normalises away a `.` and repeated separators on every platform, so the two were the same path — the assertion could never hold. The spelling pair that actually differs as paths but not as lock keys is a leading `./`, which `lock_key` drops as a `CurDir` component.
  - `tools::tests::resolve_safe_path_allows_new_file_inside_workspace` compared the resolved (canonical) path against the raw `temp_dir()` root; on macOS that root is `/var/folders/…`, a symlink to `/private/var/folders/…`, so `starts_with` failed on the spelling, not on the resolution.
- **plugins**: the bridge's save_history arm reads turn_id again ([`55e4024`](https://github.com/xlbbb-cn/ai-chat/commit/55e4024274adb8e1f89b19bc7e26dd750263d939))
  - 生成器：切分参数前先剥掉 `//` 与 `/* */` 注释，并断言推断出的参数名是 Rust 标识符（不合规直接 SystemExit），同类问题不会再静默生成。
  - `catalog.rs`：该臂恢复为 `args.opt("turn_id")?`。
  - 测试：`every_argument_key_is_a_plain_name` 扫描桥臂里的所有 `args.req/opt` 键，凡是不是纯 snake_case 的键直接失败（用修复前的文件跑过，确实报红）。
- **db**: the launch pass works on its own connection, not the window's ([`e412194`](https://github.com/xlbbb-cn/ai-chat/commit/e41219466b2ac3874a949ec1621c48914e3239eb))
  - 新增 `db::maintenance_connection(path)`：`open_db`（带 `BUSY_TIMEOUT`、 WAL、把旧库补到当前 schema）；`run_launch_pass` 开头打开它，`checkpoint_wal` 与 `archive_backfill` 改成接收 `&Connection`。
  - 进 `compact_logs_at` 前先 `drop(db)`：重写要自己一条连接，`VACUUM` 不该 被一个还开着的读者拖到 `BUSY_TIMEOUT`。
  - 打不开文件时记一条 WARN 并收敛到 `failed`，行为和原来锁被 poison 时一致。
  - 测试 `the_launch_pass_runs_on_its_own_connection`：应用连接开着一个读快照 （窗口正在读对话）时，pass 自己的连接能完成 prune，两边各看到一致的快照。
  - 文档：`docs/agents/architecture.md` 的 Launch 一节加第三条规则， `docs/agents/modules.md` 记上 `ipc/off_ui.rs`，AGENTS.md 变更表加一行。
- **instance**: the primary lock is a real Windows file lock, warning list empty ([`d329889`](https://github.com/xlbbb-cn/ai-chat/commit/d32988997ba1715998000e2445914049c62c581c))
  - instance.rs: `try_lock_exclusive` 只有 unix 分支，Windows 落到 `Unsupported`，`PrimaryGuard::acquire` 永远 `Err` → 角色退回 pid 协议，7 个 `instance::tests` 在 "no file lock on this platform" 上 panic；补 `#[cfg(windows)]` 分支用 `LockFileEx(LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY)` 锁第 0 字节，只有 `ERROR_LOCK_VIOLATION`(33) 才算「被别人持有」，其它错误仍是 `Err`（说不清不能读成角色空闲）；std 以 FILE_SHARE_DELETE 打开，所以 `shutdown` 在 guard 持有期间仍能 unlink
  - src-tauri/Cargo.toml: windows-sys 加 `Win32_System_IO`（`OVERLAPPED` 所在）
  - llm_client.rs / plugins/bridge/catalog.rs / tools/risk/mod.rs: 清掉 5 个测试期 warning（两个多余 import、一个不需要的 mut、一个未使用的 `Args` 绑定、从未被调用的 `debug_parse`）
  - docs/agents/turn-policy.md + AGENTS.md: `prefix_break` 段说明 step note 不算 shape 的 block
- **site**: architecture.html published again, wiki bumped to v3.15.7 ([`a623e4c`](https://github.com/xlbbb-cn/ai-chat/commit/a623e4c193df4301e6c60f9f51139adc7bf55a32))
  - gen-architecture: resolve `OUT` from the repo root, not the script directory, so moving the script can no longer break the publish path
  - ignore `scripts/site/` and drop the build artifact that `99ae900` committed by mistake
  - gen-wiki: fail when `nav.json` docsVersion drifts from package.json (it sat at 3.13.2 while the app shipped 3.15.7)
  - wiki: bump to v3.15.7 and document what 3.14/3.15 added — MCP schema cost measurement and description truncation, prompt estimates now counting reasoning alongside `reasoning_replay_keep_rounds` and the `prefix_break` cache marker, height-limited in-reply images with the lightbox, and turn archives plus the four `turn_*` tables
  - architecture figure: derive the footer facts (152 commands, 61 event constants, 13 tables, 196 files) and the version instead of hardcoding them, and retarget the module paths the 3.15 refactor moved — `mcp.rs`->`mcp/`, `db.rs`->`db/`, `turn_guard.rs`->`turn/`, `risk.rs`->`security.rs`, `agents.rs`->`agents/`
  - docs/agents/workflow.md: the four stale `docs/gen.py` references, plus the constraint that `OUT` resolves from the repo root and `scripts/site/` must never appear

### 性能

- **ipc**: database commands run on the blocking pool, not the UI thread ([`b47190f`](https://github.com/xlbbb-cn/ai-chat/commit/b47190fcf7a9908c23a1923a20828d9b8efe87ee))
  - 新增 `ipc::off_ui::db`：`spawn_blocking` + 取 managed state，任务 panic 时 用原 payload 重新抛回（和它在主线程上发生时一样）。
  - `ipc/history.rs` 里 16 个锁 db 的命令、`ipc/chat.rs` 的 `get_session_model` 与 `list_session_activity`、`ipc/agents.rs` 的 `list_agent_missions` 与 `list_mission_bus_messages` 改成 `async fn` + `AppHandle`，在阻塞池上跑。
  - 插件桥（`plugins/bridge/catalog.rs` 的对应分支、`bridge/chat.rs`）改调 `crate::db::*`：它在自己的线程上分发，不需要这一层。
  - `get_startup_maintenance_state` 只锁 `startup_maintenance`，保持同步。
- **ui**: 低配电脑兼容 — 毛玻璃默认关闭，off 档改用不透明假毛玻璃 ([`ff56cb8`](https://github.com/xlbbb-cn/ai-chat/commit/ff56cb8305c1a7f5d169563702ee9e2cb62da60b))
  - 默认值与迁移：`glass_effect` 的缺省改为 `off`（`utils/theme.ts`、`SettingsPanel.tsx`、`notify.tsx`、`plugin-manager.tsx`、`start-screen-gallery.tsx`、`lib.rs`、`notify.rs`）；`lib.rs` 对磁盘上已存在的配置一次性写入 `standard`，老配置保持原来的毛玻璃，只有新装落在 `off`。
  - 假毛玻璃材质：`App.css` 把 `off` 的值提到 `:root`（配置到达前的首屏就是无滤镜的廉价外观），新增 `--glass-faux`（不透明两段渐变，浅色 surface → 5% ink，深色 2% ink → surface；实测六组配色 `--c-muted` 最低 4.83 / 4.70，守住 4.5:1 底线）。`subtle/standard/strong` 收进一个块，原样还原 0.62 透明、180% 饱和与模糊。
  - 去掉滤镜层：15 处 `backdrop-filter` 改为 `var(--glass-filter)` / `var(--glass-scrim-filter)`，`off` 解析为 `none`（声明 `blur(0px)` 仍会分配 backdrop 层，软件合成下遮罩+滚动 30fps → 60fps）；`.input-area` 补 `position: relative`，补回 backdrop-filter 消失后丢失的包含块（`.usage-panel` / `.composer-drop`）。
  - 文档与文案：`docs/agents/interface-design.md` 玻璃章重写；中英提示改为说明默认关闭与三档还原；探针 `glass-perf-probe` 改为按新 token 取配置（subtle/standard/strong/off）。
  - 验证：`tsc --noEmit`、`vite build`、`cargo check` 通过；真实几何（2560×1440 @175%）探针：GPU 路径各档 60fps；软件路径遮罩+滚动 standard 5.8fps、off 60fps；`standard` 档 computed style 与改前逐值相同（blur(20px) saturate(1.8)、rgba(255,255,255,0.62)）。AGENTS.md 的变更行落在并行会话的 a623e4c 里（对方 `git add -A` 带走）。
- **tools**: a parallel round keeps its slots full, and MCP runs per server ([`736bcac`](https://github.com/xlbbb-cn/ai-chat/commit/736bcac644e2580a5a8d1fd4696b5e09d8623cfd))
  - `tools::batch::run_round`（`buffer_unordered`）取代 `chunks(max_parallel)` + `join_all`： 空出一个位置就立刻开始下一个调用；Stop 在“下一个调用将要开始”的那一刻读取； 被 blocked 的调用不参与分段，不再把并发段切开。两个循环都用它， 子智能体的耗时也从调用开始计（以前从规划时刻起算，把等待算进了自己头上）。
  - MCP 按服务器并发：`McpSession` 每个 stdio 进程各自一把锁（map 只用于查表）， `turn.mcp` 不再是 `Mutex<McpSession>`，`invoke_mcp_tool_in` / `get_server_tools_in` 只在 stdio 分支才碰 session —— 以前整段会话一把锁，并行段里的 MCP 调用 （包括 HTTP/SSE）实际是逐个执行的。
  - `run_shell` 按 `run_type` 分类：`serve` 的 start/stop/list 是独占段 （以前和 direct 一样并发，同一轮里 stop 可能先于 start 执行）。
  - 流式解析对不规范 relay 加固：缺 `index` 的 delta 按 `id` 归位（以前全部落进 0 号槽， 两个并行调用的 arguments 被拼在一起）；`index` 有上限；`function.name` 分片时拼接而不是覆盖；稀疏 `index` 留下的空槽在收尾时剔除。
  - 行事件：`start` 在该调用真正开始时发、`done` 在它结束时发，不再等整轮跑完； 失败计数与 `tool_guard` 判定仍按 `tool_calls` 顺序在整轮之后结算。

### 重构

- **platform**: 全部平台相关代码迁入 platform/ 按 OS 分域存放 ([`3318009`](https://github.com/xlbbb-cn/ai-chat/commit/3318009ed7a5ad4ad215387855c204e6b4ddcf54))
  - platform/{macos,windows,linux}/ 新增 locale / sleep_lock / browser / process / shell / fs 域文件，及 macOS menu、Windows takeover/dialog；每个目标只编译 自己的目录，单一 OS 能力（menu、takeover、dialog、代码页解码、login shell 探测、状态栏）在 platform/mod.rs 门面用 cfg 分发，不再为其他系统留空壳。
  - 业务文件（agents/cli、env、executable、fatal、html_pdf、instance、lib、 mcp/*、plugins/*、process_guard、system_locale、takeover、tools/*、window、 workspace）去掉全部运行期 cfg(target_os|windows|unix) 分支，改调门面； agents/cli 去掉 SpawnTarget/spawn_target/quote_windows_argument，tools/process 去掉 Windows 解码与 shell 包装函数，tools/timer 去掉内嵌 mod platform。
  - 行为逐字保留，无新依赖；docs/agents/modules.md 与 AGENTS.md 更改记录同步。
  - 验证：cargo check 零警告；cargo test --lib 1026 passed + 本机既有 3 条基线 失败；clippy 新增平台代码无告警。Windows 目标因 zstd-sys 需 Windows C 工具链 无法本机交叉检查，改为脚本核对门面↔三平台实现一致并逐字审阅。

### 杂项

- bump version to 3.16.0 ([`e8feb6b`](https://github.com/xlbbb-cn/ai-chat/commit/e8feb6bb1ec4603d6d59fcc725f70a392333f4ff))
- **ci**: the module baseline accepts the platform/ edges ([`38ca272`](https://github.com/xlbbb-cn/ai-chat/commit/38ca272b9a2906efa1517a2cd50c901255378f1f))
  - The platform refactor is what the new edges are: every OS capability moved into `src-tauri/src/platform/`, so each caller now depends on the facade and the facade depends on `events` / `executable` / `process_guard` / `system_locale` / `takeover` / `util`. That is the intended shape, not a layering slip — the alternative is the `cfg(target_os)` scatter the module was built to end.
  - `db`/`llm_complete`/`plugins` ↔ `turn_context`, `mcp`/`state` -> `llm_complete` and `platform -> events` come from the same move and the turn-context split.
  - Four edges no longer exist and are tightened away: `ipc -> webview_menu`, `notify -> webview_menu` (merged into `platform/windows/context_menu.rs`), `tools -> executable`, `window -> util`.

**完整对比**：[v3.15.7...v3.16.0](https://github.com/xlbbb-cn/ai-chat/compare/v3.15.7...v3.16.0)

## [v3.15.7](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.15.7) — 2026-12-16

### 新增

- **ui**: a picture in a reply is capped, then opened whole ([`ba83dc2`](https://github.com/xlbbb-cn/ai-chat/commit/ba83dc268ee16ca5a33dcfdc948d69634cf3a00e))

### 修复

- **ui**: the MCP description cap shares a row with the failure limit in Settings ([`8ddc6aa`](https://github.com/xlbbb-cn/ai-chat/commit/8ddc6aa861cd3f261bba338e6f1abcf783fa0fc4))
- **db**: the file checks itself at launch, and damage costs a read, not the transcript ([`49b45d8`](https://github.com/xlbbb-cn/ai-chat/commit/49b45d872673d5012e2aac8ccb759241f6f7bbeb))
  - A damaged archive now costs a slower read. `archive_missing` becomes `archive_unusable`: the fallback this module promises ("every reader falls back to the row when an anchor is missing") now also answers for an archive that is *there and unreadable* — `SQLITE_CORRUPT`, `NOTADB`, an I/O error — not only for one that is absent. `insert_history_row` hands the projection error back instead of returning it and runs the projection inside its own `SAVEPOINT`, so a failing statement cannot refuse the enclosing `COMMIT`; `save_history` / `save_turn_transcript` log it as a `WARN` that says the row is stored, `project_session` and the launch backfill stop quietly on an unwritable archive instead of propagating.
  - A launch checks the file and repairs the one thing this build can rebuild. `db::heal_archive` runs `PRAGMA quick_check` on the launch pass's own blocking thread: sound → nothing happens; a complaint confined to the four archive tables → `WARN` naming it and how many rows were re-projected; a complaint that survives → `ERROR` saying the damage is outside the archive. The tables are unregistered through `PRAGMA writable_schema` (`DELETE FROM sqlite_master`, indexes matched by `tbl_name`), never `DROP`ped — a drop walks the damaged b-tree to move its pages to the free list and fails with the very error being repaired, measured on the real incident file — so the damaged pages merely become unreachable. A file below 256 MB is `VACUUM`ed on the spot to reclaim them; above it the launch pass's compaction owns the rewrite.

### 性能

- **mcp**: a server's schema cost is measured, capped on request, and both knobs reach Settings ([`04d3a35`](https://github.com/xlbbb-cn/ai-chat/commit/04d3a3527bf3a6f82c487608b9f66d2bec3a7209))
  - Metering. `build_turn_tools` folds every enabled server's adapted function entries into `McpSchemaCost { tools, tokens, chars }` (`schema_cost_of` / `schema_cost`; `tokens` is `estimate_text_tokens` over the entry JSON, the same yardstick `estimate_prompt_tokens` uses), keeps the map in `AppState::mcp_schema_costs` and logs one INFO line when it changes. The MCP panel reads it (`get_mcp_schema_costs`, also bridged at `Level::Read`) and prints "N tools · ≈ X tokens per request" under the transport line. Measured here: the firecrawl server (44 tools) cost ~30K tokens of schema on every request against four calls in 1,976 requests.
  - Slimming. `config.mcp_description_max_chars` (`None` = off, default) caps every `description` in an MCP tool's schema — whitespace folded, cut at a sentence/word boundary with an ellipsis, deterministic — while names, types, enums and required lists stay. `adapt_tool_for_llm` grew a 4th argument; engine, sub-agent helper and `mcp_self` callers updated. Switching it changes the `tools` array once (`prefix_break = tools`).
  - Settings → Advanced now edits both knobs: `reasoning_replay_keep_rounds` (empty = off) and `mcp_description_max_chars` (empty = off, placeholder 400), with en/zh strings.
- **prompt**: the estimate counts reasoning, a miss names its break, old reasoning stops riding along ([`c3ca7dc`](https://github.com/xlbbb-cn/ai-chat/commit/c3ca7dc0ea0f6ea6199e640d3fcbd32e8144bbaf))
  - The estimate counts reasoning. `estimate_prompt_tokens` and `security::body_accounting` now add `reasoning_content`, which a thinking model replays into every later round: leaving it out put the recorded `prompt_estimate` 1.61x below the provider's `prompt_tokens` across 1,060 DeepSeek requests (glm-5.4, which sends no reasoning back, sat at 0.93x), so the 0.9 pre-check fired only past the window it guards. The pre-check then applies a measured scale — `next_prompt_scale` folds each response's reported `prompt_tokens` over the estimate of that same request into an EWMA and `scaled_estimate` applies it, clamped to 0.8–2.5.
  - A cache miss names the block that broke it. `prompt_shape` fingerprints `tools` and every message (FNV-1a) and `first_prefix_break` compares a round's shape with the previous round of the same session: the result rides in the new `api_requests.prefix_break` column (`tools` / `system@0` = whole cache gone, `<kind>@<index>`, `truncated@<n>`, `model`, `cold`, NULL = pure append, the cache-hit case) and in the `llm_api` interaction metadata, and a hit ratio below 0.9 with a named non-`cold` break logs a `WARN`. The baseline is `AppState::prompt_shapes` — in memory, 32 sessions.
  - Old reasoning stops riding along (`config.reasoning_replay_keep_rounds`, `None` = off by default): `trim_old_reasoning` blanks the `reasoning_content` of assistant messages older than the newest `k` rounds — to `""`, never removed, because a provider that requires the key rejects the message without it — gated at a 60K-token estimate and 20K blankable characters, so the prefix re-prefill a cut costs is batched (~every 8 rounds) instead of paid every round. Cuts show up as `assistant@<index>` in `prefix_break`.
- **transcript**: read a turn from storage, through a turn archive ([`0587523`](https://github.com/xlbbb-cn/ai-chat/commit/0587523b62e76c193c9a0283d7d5c24a1505229c))
  - Each finished turn is archived at turn end into four new tables — `turn_message` (the anchor), `turn_reasoning` (chars + the tail the closed card peeks at), `turn_toolcall` (one row per call) and `turn_context` (injections, attachments, usage, loaded skills). Written in the same transaction as the history row, deleted with it, re-projected by a fork, swept by compaction, backfilled at launch. `history` is not altered — four `CREATE TABLE IF NOT EXISTS` and nothing else, so an older build sharing the file ignores the archive and every reader falls back to the row when an anchor is missing.
  - The page carries `reasoning_chars`/`reasoning_peek` instead of the trace and `tool_calls_digest`/`tool_calls_last` instead of the call list; the stored text arrives on the first open (`load_row_reasoning`, `load_row_tool_calls`).
  - `query_turn_context` stops inflating a call list that cannot produce a skill: a row with an anchor and no `loaded_skills` reads the column as NULL, a row without an anchor keeps its own list.
  - Both collapsed cards stop mounting their bodies — a closed `<details>` keeps its children in the DOM, so the thinking markdown and the tool `<ul>` render only while open.

### 杂项

- bump version to 3.15.7 ([`6179a5a`](https://github.com/xlbbb-cn/ai-chat/commit/6179a5a9ec052e08839bc7f41df375f263678317))

**完整对比**：[v3.15.6...v3.15.7](https://github.com/xlbbb-cn/ai-chat/compare/v3.15.6...v3.15.7)

## [v3.15.6](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.15.6) — 2026-12-16

### 重构

- **turn**: one end-of-turn state, one usage type, one publish argument ([`d82bd27`](https://github.com/xlbbb-cn/ai-chat/commit/d82bd278dc50fb2e3328178bd8d4e889eaf03b2d))

### 杂项

- bump version to 3.15.6 ([`04dfe55`](https://github.com/xlbbb-cn/ai-chat/commit/04dfe5594664551270fe7c6769416ae6cdbdc5ef))

### 其它

- **ui**: drop backdrop-filter from bands that sit on an opaque fill ([`bcfd872`](https://github.com/xlbbb-cn/ai-chat/commit/bcfd872359d5570ec771310c6e9ef1e3d030a3a1))

**完整对比**：[v3.15.5...v3.15.6](https://github.com/xlbbb-cn/ai-chat/compare/v3.15.5...v3.15.6)

## [v3.15.5](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.15.5) — 2026-12-16

### 修复

- **ui**: stop the session switch from blanking the window ([`9101455`](https://github.com/xlbbb-cn/ai-chat/commit/9101455d68e9c5e897cfc4dcfb319b776a3a0ffe))
  - transcriptStage: the cursor belongs to the module now (`takeBatch()`, `remaining`); the caller takes the batch and closes over the value.
  - RootBoundary wraps App in main.tsx, so an uncaught render error shows a localised card with the message and a reload instead of an empty window.

### 杂项

- bump version to 3.15.5 ([`89af793`](https://github.com/xlbbb-cn/ai-chat/commit/89af7935d5b1393767b9d613e378b4ddcc0ff05d))

### 其它

- feat(ui): ([`ecc68a0`](https://github.com/xlbbb-cn/ai-chat/commit/ecc68a0834dbe15e41b19d2ebbe49923d6bd3f91))

**完整对比**：[v3.15.4...v3.15.5](https://github.com/xlbbb-cn/ai-chat/compare/v3.15.4...v3.15.5)

## [v3.15.4](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.15.4) — 2026-12-16

### 修复

- **tools**: score PowerShell rc writes as persistence regardless of shape ([`938af4f`](https://github.com/xlbbb-cn/ai-chat/commit/938af4f164924d2f04f6062068514646fcfa15a7))

### 重构

- **tools**: use the caller's operand list in write_targets ([`71f0aae`](https://github.com/xlbbb-cn/ai-chat/commit/71f0aaeff649f282acd45b40a8af3180548cdb33))

### 测试

- **security**: drain the whole request before the stub server replies ([`9c8ac62`](https://github.com/xlbbb-cn/ai-chat/commit/9c8ac6250a67813e20ad70d48b30bc28c5284b15))

### 杂项

- bump version to 3.15.4 ([`bd34f78`](https://github.com/xlbbb-cn/ai-chat/commit/bd34f78f5764e450eb6ff69ecb88ab8332087bf3))

**完整对比**：[v3.15.3...v3.15.4](https://github.com/xlbbb-cn/ai-chat/compare/v3.15.3...v3.15.4)

## [v3.15.3](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.15.3) — 2026-12-15

### 新增

- **tools**: parse the script before scoring it ([`7f44b79`](https://github.com/xlbbb-cn/ai-chat/commit/7f44b79ed5415732a33bbae39e56aad4ec306c10))
  - `src-tauri/src/tools/risk/` 取代单文件 `risk.rs`：语法门禁改为按 shell 完整解析（bash 手写词法+递归下降解析器，zsh 复用；PowerShell 经子进程 `pwsh` 调 `Parser::ParseInput`），解析失败直接拒绝、不评分，并一次报出全部错误（行、列、期望 token、修复建议）。旧门禁只找未闭合引号，残缺的 `if`/`for` 会交给 shell 在运行时才报错。
  - `ast.rs`：两种 shell 的解析结果映射为同一棵归一化树 `Node { kind, name, args, position, raw }`，规则只针对节点编写，与具体语言无关。
  - `rules.rs`：黑名单改为数据表（编号/严重度/适用语言/匹配方式/贡献），按命令名和参数匹配，不再对整段脚本做子串匹配。修正了由此产生的误判：`Format-Table` 被当成 `format`、注释或字符串里的 `mkfs` 命中 L0、`git push origin main` 被判为下载并执行；补上了 PowerShell 命令规则和 `/`、`\` 两种路径写法，`Remove-Item -Recurse -Force ~`、`Get-Content ~\.aws\credentials`、写入 rc 文件此前都会被自动放行。
  - `mod.rs`：四个维度和惩罚项的公式、权重不变，改为在树上计算；报告里的覆盖率、各维度得分取自实际计算结果。
  - `execute/run_shell.rs`：评分达到 `REJECT_THRESHOLD`（90）时直接拒绝，不再弹出确认。此前该阈值只影响报告文字。
  - `tests.rs`：风险用例按 bash 和 pwsh 各跑一遍，新增上述误判的回归用例和语法错误报告用例。未闭合的 `if`/`for` 现在会被拒绝，相应的旧断言已改。
  - `docs/agents/modules.md`、`docs/agents/turn-policy.md`、`AGENTS.md`：记录风险门禁的结构和拒绝规则。

### 修复

- **tools**: keep pwsh path operands visible to the risk rules ([`5e53b95`](https://github.com/xlbbb-cn/ai-chat/commit/5e53b95e3a5042e5d9459abf61dc7c26e4b278b7))
- **tools**: close the risk-score bypasses in the shell gate ([`8e47561`](https://github.com/xlbbb-cn/ai-chat/commit/8e475610d435263b1d7edbc0cb8b8d2870528258))
  - 支持裸 `name() { … }` 与 `function name { … }`（无括号）两种函数定义， 此前函数体被 parse_simple 当作关键字丢弃，得分 25。
  - `time` 前缀进入 parse_timed_pipeline；`read_word` 在 `(` / `)` 处断词， `( … )` 子 shell 与 `case` 模式现在正确解析。
  - 包装器提升：sudo / doas / env / command / nohup / timeout N / nice / xargs / exec 之后的真实命令成为命令名，各规则与白名单统计看到的都是真实命令。
  - `$(…)` 参数标记为 Subst 并重新解析拼接其命令；带重入上限 MAX_REPARSE_DEPTH=8 —— 反引号参数不再重解析，此前会无限递归导致栈溢出。
  - 路径匹配改为分段感知并去掉尾部斜杠：`rm -rf /etc` 此前 52 分， 比 `rm -rf /etc/nginx`（97）还低。
  - 新增 is_forced_recursive 统一判定 rm 的强制递归：-rf / -fr / -Rf / -r -f / --recursive --force 五种写法此前只有部分被识别。
  - path_flags 改为方向敏感的读写模型：读操作数始终做敏感检查， 写入检查只作用于写命令的目标与重定向目标。`tee ~/.ssh/id_rsa` 此前未标记；`cp /etc/hosts /tmp/x` 不再误报。
  - R007 权限规则只在世界可写模式、系统路径目标或递归时触发， `chmod 644 f` / `chown $USER f` 此前均为 52 分。
  - high_risk_command 及四个重复的惩罚块改为调用上述 helper， 此前各自维护的路径与标志逻辑已相互分叉。
  - 写入系统路径单独计为严重度：`>> /etc/hosts` 此前 21 分 L5 自动批准。
  - 未评分（语法门失败）的脚本返回 u32::MAX 而非 0，任何调用方都不可能 把它当作可批准的分数。
  - 门控失败时清空 SCORE_PARTS，报告不再带着上一次的维度分。
  - DimensionScores.whitelist_coverage 重命名为 whitelist_risk（它存的是 风险值，与同级字段一致），JSON key 不变。
  - base64 单独使用不再计为混淆，只保留解码后执行的组合。
  - pwsh 不存在时失败关闭：报告 parser_unavailable，状态 failed， 绝不自动批准。此前静默回退到 bash 解析器评判 PowerShell 脚本。
  - 去掉 Box::leak，错误类型映射到固定词表；删除脚本中的死代码 （未调用的 Get-ArgKind、重复的 elseif 分支、空的 $arguments 循环）。
  - 新增 gate_closes_the_score_bypasses_found_in_review：22 个拒绝用例 逐条标注关闭的绕过，外加 5 个必须保持不标记的日常命令。
  - 新增 powershell_without_pwsh_fails_closed。缺少 pwsh 的开发机上， PowerShell 断言明确跳过并打印原因，而不是静默通过。
- **buidl**: remove CREATE_NO_WINDOW in not windows ([`c234b89`](https://github.com/xlbbb-cn/ai-chat/commit/c234b89341d940b2079fdbdc4927064fc71e88c0))
- **tools**: start the pwsh parser child without a console window ([`a1e327a`](https://github.com/xlbbb-cn/ai-chat/commit/a1e327a6c204409f5c604c08f5fd4c00289eb1ff))
  - `src-tauri/src/tools/risk/pwsh_parser.rs`：语法门禁调 `pwsh` 解析脚本时加 `CREATE_NO_WINDOW`（`creation_flags(0x0800_0000)`）。应用是窗口进程、没有控制台，此前每次评分都会在屏幕上闪出一个控制台窗口；stdin/stdout/stderr 的管道设置不变，解析行为没有改动。
  - 非 Windows 构建保留空实现 `no_window`，调用处无需 cfg 分支。

### 杂项

- bump version to 3.15.3 ([`9b291f3`](https://github.com/xlbbb-cn/ai-chat/commit/9b291f37780c1651684e1819300bd6bdc2281ace))

### 其它

- feat(scripts/gen-architecture.py) move to scripts folder ([`99ae900`](https://github.com/xlbbb-cn/ai-chat/commit/99ae900e4ce6503c0de8f09363d1c7b7cd88cf8e))

**完整对比**：[v3.15.2...v3.15.3](https://github.com/xlbbb-cn/ai-chat/compare/v3.15.2...v3.15.3)

## [v3.15.2](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.15.2) — 2026-12-13

### 新增

- **memory**: recall the right entry, not the newest one ([`b0695f2`](https://github.com/xlbbb-cn/ai-chat/commit/b0695f2d48424b68b72d39be13c24f348f8805ce))
  - auto 源条目降权：`HintCandidate.verified`，排序在 confidence 之后、importance 之前裁决。证据分仍优先，只做平手项，200 字符预算先给人工确认过的事实。
  - 回看最多 3 条用户消息（`hint_query` 接收 `&[String]`）：连续"好""继续"的 短消息链此前会让提示完全消失。
  - `render_hint` 增量计数：表头长度只在 `hint_header(omitted)` 一处定义， 计数与输出共用同一个函数，不再对每个前缀重拼整串。
  - 笔记尾行新增 `aliases: a, b`，与 `tags:` 同一语法。`legacy_body` 返回 (body, tags, aliases) 并抽出 `split_tag_list`；`read_scope_note` 返回 `ScopeNote`，其 `field_texts()` 是笔记四字段的唯一定义——hint 缓存路径与 `search` 路径共用，消除了后者自行拼字段的重复。
  - evolution 条目已有的 `meta.aliases` 此前只用于 key 查找，从不参与匹配； 现在并入 tag tier。legacy 格式解析出的别名填回 `meta.aliases`，否则会在 下一次格式迁移时永久丢失。
  - `memory add` 接受 `aliases`（schema 字段），用于 user/repo scope。
  - `inferred_tags` 从 key + title 提取 `TERM_GROUPS` 命中项。刻意不含 body： tag 命中是 tier 2，正文里偶然出现的通用词不配当主题标签。
  - 与显式 tags 合为一个链，去重逻辑只有一份。
  - evolution：credible → TF-IDF → phrase → tier → hits → 经验分 → updated_at → key
  - 笔记：credible → tier → hits → mtime → key（笔记无语料与 uses）
  - 两条链共用同一个 `is_credible`，此前它只用于渲染 weak 行、不参与排序。
  - `bump_uses` 只对实际渲染出的前 12 条 credible 命中计数，而不是全部命中—— 一次宽查询不再把十几条都升为"用过"。
  - 头行文案同步为 `most relevant first (experience, then recency)`。
- **ui**: zoom and pan the 2D diagram cards (mermaid, flow, svg) ([`3822639`](https://github.com/xlbbb-cn/ai-chat/commit/3822639fb5f93a0c2e25b61556f9476a26631045))
  - 缩放落在视口与 SVG 之间的 .chat-figure-stage 层（CSS transform），不改 viewBox：figurePng.ts 按 viewBox 栅格化，改它会让"保存 PNG"存成缩放后的 窗口而不是整图。
  - 普通滚轮不拦截，对话流照常滚动；carve 卡片"故意不做滚轮缩放"针对的是 吞掉普通滚轮，这里不这么做。
  - 主题切换会重建 SVG 节点（颜色烤在 SVG 里）：缩放状态存在闭包， paint() 之后 rebind 把新 SVG 重新包回同一个 stage 并套用视图。
  - 图卡按源码哈希缓存（最新 48 张），被逐出后滚回时重建；现在从第一帧就 带着离开时的级别（居中到新视口），不再闪回 100%。
  - ZoomMemory 按源码哈希记级别、与卡片缓存同上限；回到 100% 即清除条目。 平移量不保留——那是旧视口里的像素偏移，卡片重建时宽度可能已变。
  - 恢复是"还原"而非"用户改动"：attachDiagramZoom 直接写 stage、不触发 onChange。第一版走了 onChange，读到卡片闭包里尚未赋值的 const zoom （TDZ），被 mermaid paint() 的 .catch(showSource) 吞掉，所有缩放过的图在 逐出重建后都显示"无法绘制"——render-probe 逐出再挂载才暴露出来。
  - node node_modules/typescript/bin/tsc --noEmit → 0 错误
  - vitest → 12 文件 133 passed（新增 diagramZoom.test.ts 13 条）
  - node node_modules/vite/bin/vite.js build → 成功
  - render-probe 实机：三种卡片 × Ctrl 滚轮 / 普通滚轮不缩放 / 按钮步进与边界 禁用 / 拖拽 / 回家清理 / 主题切换保留视图（sameStage）/ 保存 PNG 仍是整图 （viewBox 1018×183）/ 逐出重建 125% 与 100%。

### 修复

- **prompt**: one canonical scratch rule instead of four drifting copies ([`75f9b70`](https://github.com/xlbbb-cn/ai-chat/commit/75f9b70500009fce3e7e6689ce4238a84512156a))
  - tools/file_actions.rs 新增 SCRATCH_RULE，是这条规则唯一的措辞出处，经 tools/mod.rs 导出。
  - 写入落在 .data/tmp 下时，工具结果附带的那条提示改为引用它（原是一段独立的 文案，与 nudge 各写各的）。
  - llm_complete/engine.rs 的回合末 nudge 也引用同一常量，并从 331 字符缩短到 约 230 字符。
  - 面向用户的 [System] 提示保留受众化表述，但不再声称 "after a day"。
  - 旧文案写 "files under `.data/tmp` … swept after a day"，而 workspace_files.rs::sweep_composer_tmp 只删除直接位于该目录的文件，且是惰性 的（下一次 composer 粘贴时才跑）；.data/tmp 下的子目录永远不会被清扫。新文案 按事实写：直接位于才清扫、子目录不清扫。
  - docs/agents/turn-policy.md 仍在描述"系统提示里的 DELIVERABLES 块"和"两处都 要求把 .data/deliver 产物复制进项目文件夹"。该块在更早的改动中已删除 （engine.rs 有明确记录），file_actions 描述里也从来没有 .data/deliver 要求 —— 这一段按现状重写。
- **llm**: harden intra-turn context compression (live request, fidelity, cost) ([`9ccb656`](https://github.com/xlbbb-cn/ai-chat/commit/9ccb6568e055790995b00e4ea1d25f152bda01af))
  - 保留窗永不为空：尾部没有干净边界时回退到更早的边界，不再把用户当前请求 一起摘要掉；尾窗为空、或可摘要区不足 4 条消息时，直接放弃本轮压缩。
  - 摘要验收门槛：拒绝 cancelled / length、拒绝九段中不足六段、超长改为头尾 双段裁剪，第 7-9 段（待办/当前/下一步）不再被截掉。
  - 转录改头尾采样：最初的需求不再因为超出字符预算被整段丢弃。
  - 摘要请求的真实 prompt/completion/cached 计入回合账本（SummaryUsage → turn.record_usage）并落日志；此前它不进 api_requests、不进用量表盘。
  - 摘要输入预算跟随模型窗口（半窗减预留，夹在 4K-96K 字符），32K 窗口不再 让摘要请求自身超窗而被拒。
  - 每回合最多两次压缩，避免「一条消息挤一次摘要」。
  - token 估算改 CJK 感知：ASCII 仍 ≈4 字符/token，宽字符记一个 token，中文 预检不再低估 2-3 倍而永不触发。
  - count_frontend_messages 不再把后端临时 assistant 计为回合结束，避免覆盖数 多一格导致下一回合把刚写好的摘要当成 stale 丢掉。
  - 每轮脚手架（时钟/agent 注记、任务报告）改放摘要之后，不再挡住缓存前缀。
  - 切模型走 compress_for_switch：新增 frontend 消息不足 2 条时不再重复有损 压缩，A→B→A 不再逐次叠加丢失。
  - 覆盖边界改存最多 3 个锚点，覆盖数漂移一格不会再被重复短消息（「继续」） 蒙对；旧行（单锚点、无分隔符）仍走同一条校验路径。
- **llm**: read goal-loop markers only at the tail of the reply ([`70d9e09`](https://github.com/xlbbb-cn/ai-chat/commit/70d9e0920144f5182e3dcd3be5a6964450dcb776))
- **llm**: retry a stream that drops mid-response ([`d9e03a3`](https://github.com/xlbbb-cn/ai-chat/commit/d9e03a392e4728dd32640980aebc17bef9daa42f))
  - reqwest 0.12 的错误文字只剩包装层（`error decoding response body`、`error sending request for url (…)`），底层原因在 `source()` 链里，`err.to_string()` 取不到；`is_retryable_network_error` 的关键词是按 0.11（当时会带出原因）写的，升级后永远匹配不上，流一断整个轮次直接失败，`STREAM_MAX_RETRIES` 的 3 次重试一次没用上
  - 新增 `error_chain_text`：把包装文字和每一层原因拼成一句话，请求日志和错误事件现在记录完整错误链
  - 新增 `is_retryable_transport_error`：直接按错误对象判定，`is_timeout` / `is_body` / `is_decode` 按类别可重试，关键词匹配改为在整条错误链上进行；`SendOutcome::Failed` 改为携带 `reqwest::Error`，流读取中断和连接阶段发送失败两处统一使用
  - 测试：`error_chain_text_appends_every_cause`、`dropped_stream_is_retryable_only_through_its_cause_chain`、`cut_off_chunked_body_is_a_retryable_decode_error`（本地服务发出 chunked 响应后直接断开，产生真实的断流错误）
  - AGENTS.md 变更表记一行

### 性能

- **transcript**: fade a streamed character in without a blur ([`c7d28ac`](https://github.com/xlbbb-cn/ai-chat/commit/c7d28ac685fea776cf3d35e0f1f2ebe32a6a6e15))
- **transcript**: scan only the blocks a streamed flush wrote ([`b2bdfb5`](https://github.com/xlbbb-cn/ai-chat/commit/b2bdfb5bb7a30fbc0802487654b7fa9539933c65))
  - `src/utils/replyBlocks.ts` 新增 `writtenReplyBlocks(previous, next)`：返回一次写入放进文档的 顶层元素（整段重写是全部块，tail 写入是从第一个变化的块起，正文没变则为空）。
  - `highlightFilePaths` / `hydrateLocalImages` 增加可选的 `scopes` 参数，只读这些块。路径存在性 检查的回包仍在整个正文上降级 chip：后来的一次 flush 可能把同一个路径重新写进一个本次 调用没见过的块。
  - `ChatMessage`：layout effect 记下本次写入的块，路径高亮和本地图片只扫这些块；reveal 的 TreeWalker 也只走这些块，起点的文字偏移用「全文长度减去从该块到末尾的文字长度」得到， 不必为了算偏移再遍历一遍保留下来的块。若仍在淡入的字符落在这些块之前（按流式只会追加 的规则不会发生），回落为扫整条正文 —— 只是慢，不会错。

### 重构

- **prompt**: keep the script-library PATH fact in the run_shell description ([`602dabb`](https://github.com/xlbbb-cn/ai-chat/commit/602dabb8da3c7841600b0422bacaab998026f1c2))
  - tools/scripts.rs：提示块只留「保存政策 + 指针」，环境事实交给 run_shell 描述 （约 430 → 265 字符）。
  - 新增测试 prompt_block_leaves_the_environment_fact_to_the_tool_description： 断言块内含 "tool description" 与 "@usage:"，不含 VIRTUAL_ENV / "Python 3.13" / "prepended to the PATH"，且长度 < 400 字符。
  - AGENTS.md：变更行（按最新在前放在表首）。
- **prompt**: state the memory conflict contract once ([`b6c2574`](https://github.com/xlbbb-cn/ai-chat/commit/b6c2574c47447a0cbed001179d0516ca54425a98))
  - 提示里的 TRUST CALIBRATION 副本丢了 "plain re-add raises its confidence" 的 "+1"，也整段没有 "never kept at low trust"；工具描述反而是严格超集（还多一条 "Re-verify anything at confidence 2 or below"）。
  - hint 说明在两处各写一套措辞（提示："the titles … are prepended to it as a short hint"；描述："a short hint (under 200 characters, ranked by confidence) … it is a pointer, not the record"），两份由同一个 memory_hint 开关控制。
  - skills.rs：TRUST CALIBRATION 块缩为指针 + 触发条件（约 520 → 265 字符）； hint_clause 缩为一句主张（约 205 → 135 字符）。
  - tools/tests.rs：既然工具描述成为唯一契约出处，把它的关键细节（confidence 2 / never kept at low trust / every copy of the same fact）纳入断言，防止被删。
  - skills.rs 新增 trust_calibration_stays_a_pointer_in_the_prompt：断言提示块含 "tool description"、长度 < 400 字符、且不含上述三个细节 —— 有人把契约贴回提示 就会失败。
  - docs/agents/architecture.md：记录契约现在住在哪里。

### 文档

- **agents**: log the todo-guidance dedup (code landed in b0695f2) ([`09e3414`](https://github.com/xlbbb-cn/ai-chat/commit/09e34149e9716b7fcfecffab09e52bd77006614e))
  - 提示块只留 policy + 指针（`list` before planning / `add` 用于多步任务 / 继续既有 清单而不是另起一份），约 490 → 355 字符。
  - 机制（动作、状态阶梯）单点在 `todos` 工具描述；`selected_tools` 同时门控两者， 所以描述必然与提示块同在一个请求里。
  - 续跑消息里第三份 `(pending → in_progress → completed)` 改为 "keep the list updated as you go"。
  - 消除一处语义冲突：提示块原写 "end with [goal:DONE] when the goal is reached"， 而续跑消息要求 "only when every item is done" —— 现在提示块只指向续跑消息。
- record what the transcript render performance plan measured ([`1e27959`](https://github.com/xlbbb-cn/ai-chat/commit/1e2795951bf829db3468336610bf6a88d3beda04))

### CI

- publish the cargo test failure summary as a check-run annotation ([`1eb594c`](https://github.com/xlbbb-cn/ai-chat/commit/1eb594c804b4773c67d58a67e2a77f8b6c4516b6))

### 杂项

- bump version to 3.15.2 ([`504264c`](https://github.com/xlbbb-cn/ai-chat/commit/504264cc447eaa06f5eec0bc86b6650dbdc66aa8))
- **ci**: accept the module edges the 1acb99e refactor added ([`53bacee`](https://github.com/xlbbb-cn/ai-chat/commit/53bacee19004826ba37db3cda81ca14f80f0eea9))

**完整对比**：[v3.15.1...v3.15.2](https://github.com/xlbbb-cn/ai-chat/compare/v3.15.1...v3.15.2)
