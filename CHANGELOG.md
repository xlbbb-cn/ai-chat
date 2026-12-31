# Changelog

本文件由 `scripts/gen-changelog.cjs` 从两个 tag 之间的提交信息生成，请勿手工编辑：

```bash
npm run changelog -- --from <上一个 tag> --to <本次 tag> --details --write
```

条目按 Conventional Commits 的类型分组，作用域加粗；工作区里提交标题是英文、正文是中文，
所以带 `--details` 时是中英对照。

只保留最近 20 个版本；更早的版本见 [Releases](https://github.com/xlbbb-cn/ai-chat/releases)。

## [v3.18.5](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.18.5) — 2026-12-31

### 新增

- **agents**: 子智能体线程实时输出改走 mbus route，会议室去掉轮询（PATCH v2.26） ([`4fb1865`](https://github.com/xlbbb-cn/ai-chat/commit/4fb1865a9a85552b78121266675e2c2a057ba789))
  - 行为：新增 `AGENT_MBUS_ROUTE`（"agent-mbus-route"）与 `AgentMbusRoute { session_id, route, agent_id, kind, token?, row?, error? }` 作为 route 通道：bus 的 fan-out 去掉记账——不落 `agent_bus_messages`（每 bus 30 条上限，装不下 token 流）、不进 peer 收件箱、不计限；线程 route id = `thread:<agent_id>`（`mbus::thread_route`）。
  - 行为：`mbus.rs` 增 `route_token` / `route_row` / `thread_row_value` / `route_turn_start` / `route_turn_end` / `route_rewind`；`llm_client::StreamOptions` 增 `route: Option<(&str,&str)>`（设置后 token/reasoning delta 走 route，重试 rewind 走 route 的 `rewind`、不发 `chat-retry`，其余 5 处构造填 `route: None`）；`thread::run_agent_chat_turn` 广播 turn-start、每条 append 即 row、结束/失败发 turn-end（带 error），并新增 `append_task_final_row`；`helper.rs` 线程行广播 row。
  - 行为：`AgentRoomPanel` 去掉 2s 轮询，`agent-mbus-route` 驱动私聊（token/reasoning 草稿、row 追加、turn-end 清草稿并 reload 线程，失败显示 `.agent-room-turn-error`），`agent-mbus-message` 刷群聊、`agent-task-*` 刷座位；`AgentsPanel` 线程块监听 row；两处 listen 改从 `../api/events` 导入。
  - 文件：src-tauri/src/{events.rs,llm_client.rs,agents/{mbus,thread,helper,supervisor}.rs,evolution_maintenance.rs,llm_complete/context.rs}；src/{types/agents.ts,api/agents.ts,components/{AgentRoomPanel.tsx,AgentRoomPanel.css,AgentsPanel.tsx},i18n/messages/{zh-CN,en}.ts}。
  - 文档：docs/agents/interface-design.md（PATCH v2.26）、docs/agents/change-log.md、docs/wiki/{zh,en}/sub-agents.md。
  - 来由：用户「回复靠轮询呈现，为什么不适用mbus 实现流式输出呢？mbus作为一个route」。 Verified: cargo test --lib 1251 passed / 0 failed / 2 ignored；node node_modules/vitest/vitest.mjs run 39 files / 446 passed；tsc --noEmit 退出 0；build-frontend.ps1 OK（三块改动共享整棵工作树的一次验证）。
- **ui**: 工具调用轮一律默认折叠，运行中也折叠、折叠态不渲染 DOM（PATCH v2.25） ([`53d11b3`](https://github.com/xlbbb-cn/ai-chat/commit/53d11b359c14ff320b0442720736efbe149f83bc))
  - 行为：所有工具调用轮默认折叠（queued / waiting / running 的轮也一样），只有点击标题行才展开或收起；折叠态只渲染标题行，不渲染 `.tool-rows` 的任何节点（.tool-row / .agent-call / 输出 <details>）。不再「运行中展开、结算后自动收起」：手动开合在状态翻转后保持。
  - src/components/ToolCallGroup.tsx：`open` 初值由 `hasRunning` 改为固定 `false`，删掉 `hasRunning` 翻转时 `setOpen(hasRunning)` 的 effect；头部注释同步。运行中的标题行（「N 个进行中 · M 个已完成」）与轨道状态标记表明状态。
  - 文档：docs/agents/interface-design.md（Chat transcript 段、v2.20「Rest folded, running open」bullet 改为 Folded by default、新增 PATCH v2.25）、docs/wiki/{zh,en}/interface-and-chat.md、docs/wiki/{zh,en}/tools-overview.md、docs/agents/change-log.md 新行。
  - 来由：用户「优化一下，默认所有工具调用卡都是折叠状态，折叠态不渲染DOM」。
- **agents**: 子智能体卡片 v2、任务前提/目标、每 agent 持久线程与会议室（PATCH v2.22–v2.24） ([`d594d4d`](https://github.com/xlbbb-cn/ai-chat/commit/d594d4dc165de5bbfe8b5c86a787f227f9edebce))
  - 行为（P1，PATCH v2.22）：对话流里 `kind === "agent"` 的调用改画成 `AgentCallCard` 卡片——emoji 头像（roster 无则 faRobot）、名字 + 共享 `.card-count` `#序`（显式 18px 高）、耗时 + 状态灯、简介 + cwd、实时行 + 思考字数、答复/错误、mbus 语气行、动作「对话」（`focusTask` 展开该任务对话并滚动）。`StatusMark` 抽到 `StatusMark.tsx` 共享；`ToolCallGroup` 加 `agentEmojis` / `onOpenAgentChat` 与 `tool-rows--agents` 间距；App 落 `elapsed_ms` / `bus_id` / `mbus.last.kind` 三字段。
  - 行为（P1b）：`Task` 增 `objective` / `preconditions`（`#[serde(default)]`）；两份 planner 提示共享的 `plan_subject_block` / `plan_rules` 与 JSON 示例要求两字段，`single_task_fallback` 填默认，`parse_task_plan` trim 并对空 objective 回退 description / 空 preconditions 记 issue；子 agent 首条 `task_system` 改四段式（空值打印 "(not stated …)"）；`agent_missions` 加 `root_task_objective` / `root_task_preconditions`（含老库懒 ALTER），快照每轮输出 `Objective (authoritative):` / `Preconditions:`（300/600 字截断）；`call_subagent` schema/映射与两处系统提示补两可选参数。
  - 行为（P2，PATCH v2.23）：每 agent 一条持久线程——三表 `agent_threads` / `agent_thread_messages`（OpenAI 消息原样存，kind task/run/final/mbus/chat）/ `agent_thread_summaries`（`covered_until_id` 水位）+ `agents/thread.rs`（ensure/append/window/summary/view、`build_thread_agent_messages`、`compress_thread_if_needed`、`lock_agent_thread`）；run 回放水位后窗口（任务 brief、assistant/tool、mbus 投递、final 落线程），压缩复用主 agent 管线（`compress_prepare` → `ContextCompressor::summarize` → 机械回退；线程版摘要壳无 verify note）；隔离：`sub_agent_tool_ids` 运行时剔 `memory/use_skill/mcp_self/agent_admin/timer`，删自进化提示与 memory 块，`config.rs` v7 剥 memory，`files.rs` / 面板默认工具去 memory；Agents 面板加「线程」折叠块（共享 `AgentThreadLog`，摘要框、消息行、`.agent-thread-mark` 压缩分隔）。
  - 行为（P3/P4，PATCH v2.24）：会议室 modal `AgentRoomPanel`——在座座位（`list_agent_missions` 按 `bus_id` 去重）+ 群聊（mbus topic 日志）+ 私聊（agent 线程）+ composer；卡片「会议室」`onOpenRoom(taskId, busId)` 端到端接通。私聊 `send_agent_chat` → `thread::run_agent_chat_turn`（chat 行 + 线程上下文跑一轮，无 mission 工具/快照/mbus/MCP，detached）；群聊 `publish_room_message` → `MissionBus::publish_from_user` 以合成 `user` 发送者发到 `#broadcast`（弱引用 `LIVE_BUSES` 注册表，`planning.rs` 注册、`close` 注销）；两 IPC 已在 `lib.rs` 注册、`catalog.rs` 分级。
  - 文件：`src-tauri/src/{agents.rs,agents/{thread.rs,helper.rs,mission.rs,mbus.rs,planning.rs,config.rs,files.rs,tests.rs},db/{mod.rs,tests.rs},ipc/agents.rs,lib.rs,llm_complete/{context.rs,engine.rs,tool_call.rs},plugins/bridge/catalog.rs,prompt.rs}`；`src/{App.tsx,api/agents.ts,types/{chat.ts,agents.ts},components/{AgentCallCard.tsx,AgentCallCard.css,AgentRoomPanel.tsx,AgentRoomPanel.css,AgentThreadLog.tsx,StatusMark.tsx,ToolCallGroup.tsx,ToolCallGroup.css,ChatMessage.tsx,AgentsPanel.tsx,AgentsPanel.css},i18n/messages/{zh-CN,en}.ts}`；`subagent-room-demo.html`。
  - 文档：`docs/agents/interface-design.md` PATCH v2.22–v2.24；`docs/agents/change-log.md` 4 行（表头下，新在前）；`docs/agents/modules.md` 新模块（AgentCallCard / StatusMark / AgentThreadLog / AgentRoomPanel / agents/thread.rs）；wiki zh/en `interface-and-chat.md`（子智能体卡片条）与 `sub-agents.md`（子智能体线程 / 会议室节）。
  - 来由：用户「重新设计 子agent调用的时候，UI card 显示样式，参考 aisdkagents agent-list；出一个 html demo ui」→「继续优化设计，后面要做类似会议室的能力（可以单独和每个子agent对话，子agent也可以群聊【使用mbus实现】）」→「子agent的对话实现参照主agent，上下文压缩，但是不需要具备自进化能力，每个agent 自己单独的线程空间，交流靠mbus」→「planner 在派发任务的时候，需要描述准确当前任务的前提条件，以及目标任务」→「继续做 P3/P4」。
  - Verified: `node node_modules/typescript/bin/tsc --noEmit` exit 0；`node node_modules/vitest/vitest.mjs run` 37 files / 433 passed；`node node_modules/vite/bin/vite.js build` OK（36.79s）；`cargo check --lib --tests` clean；`cargo test --lib` 1237 passed / 0 failed / 2 ignored；`node scripts/gen-wiki.mjs` 40 页（zh 20 / en 20）无断链；render probe（headless Edge，AgentCallCard 5 态）：卡片高 117/99/118/99/58px、`.agent-call-head` 22px、`#序` 徽标 18px 高、圆角 4px、无横向溢出（会议室/线程面板未单独探针，仅 tsc/vitest/build 覆盖）。
- **ui**: 共享富文本编辑器渲染 mermaid 图、链接和图片（PATCH v2.21） ([`e78748f`](https://github.com/xlbbb-cn/ai-chat/commit/e78748ff95aee0d3b9563afa29fb1ca154181248))
  - 行为：RichMarkdownEditor 的 markdown-it 放开 link / autolink / image——链接目的地只存 data-link-href（DOM 永不出现 href，Ctrl/⌘+点击经 openMessageLink 打开；白名单外只是普通文字）；图片走聊天的 SAFE_IMAGE_SRC 或工作区路径（readWorkspaceImage 水合，取不到换成 .plan-rt-image-missing 并保留源）；```mermaid 围栏块画成图，块右上角「源码 / 预览」切换（主题切换重绘）；normalizeBlockHtml 与序列化配套往返，未触碰的块按原字节写回
  - 文件：新增 src/utils/planMermaid.ts、src/utils/planEditorImages.ts；改 src/utils/{planEditorMarkdown,htmlToMarkdown,planDiffMarks,figureCard,mermaidDiagrams,planRichText.test}.ts、src/components/{RichMarkdownEditor.tsx,RichMarkdownEditor.css}、src/i18n/messages/{zh-CN,en}.ts 的 app.planMode.rt.mermaid*
  - 文档：docs/agents/interface-design.md（Rich text editor: links, images and mermaid + PATCH v2.21）、modules.md、change-log.md 顶部新行、wiki zh/en
  - 来由：用户「富文本编辑器现在不能解析 mermaid 图以及链接和图片，增加支持」
- **ui**: 输入框「+」并入「/」能力弹窗（标注 agent/skill/tool），只发 /skill 时气泡显示技能名 ([`7bd7f8e`](https://github.com/xlbbb-cn/ai-chat/commit/7bd7f8eafa9db9330885a612420085fdefba0dd1))
  - 行为：输入框的「+」（子 agent 弹窗）并入「/」——`/` 弹窗成为唯一能力列表， 每一行用共享徽标（`.file-mention-badge`）标注种类 `agent` / `skill` / `tool` （tool = 内置斜杠命令 `/plan` `/research`，skill = 工作区技能，agent = 可嵌入 子 agent）。接受时：`tool` 立即执行并删掉 token；`skill` 插 `/name`（整段替换 `/query`）；`agent` 用 `placeAgentToken` 把 `+<token>` 落到草稿头部锚点并写入 `embeddedAgents`（agent 行仍只在新会话、无消息时出现）。`+` 不再有独立弹窗， `+token` 语义不变。
  - 行为：只发一条 `/xxxxx`（后面没有更多内容）时，用户气泡显示技能名 `xxxxx` （多个用空格连接）而不是空白；带正文的消息照旧隐藏指令 token。
  - 新增 `src/composerCapabilities.ts`：`capabilityOptions` 把内置命令（`tool`）、 技能（`skill`）、子 agent（`agent`）合并排序（命令在前并遮蔽同名 skill，其余按 相关度、启用技能同档优先）；`CapabilityOption` 带 `kind` 与 agent 载荷； `CapabilityCatalog` 是 `/` 弹窗一次加载的 `{skills, agents}`。 `composerCapabilities.test.ts` 5 例。
  - `components/SlashMentionPopup.tsx` 改吃 `CapabilityOption[]`（每行 kind 徽标 + emoji 盒入 CSS）；删除 `components/AgentMentionPopup.tsx` 与 `.css`。
  - `App.tsx`：`skillMention` + `agentMention` 两个 `useMentionPopup` 合成 `capabilityMention`（`loadCapabilityCatalog` 读技能，`listAgentMentions` 失败单独 报错但仍出技能；`blocked` 只受 `streaming`）；`acceptSlash` 按 `kind` 分派； 删掉 `+` 工具条按钮、`insertComposerTrigger("+")` 分支、`+agent` 弹窗的键盘表项 与 sync/close/accept 调用；`knownSkillNames` 改读 `capabilityCatalog.skills`； 备份恢复时 `invalidateCapabilityCatalog()` 取代 `agentMention.prime`。
  - `hooks/useMentionPopup.ts`：泛型 `T` 改为「加载到的整张表」（`load: () => Promise<T>`）， `fileMention` / `subWorkspace` 相应传 `WorkspaceFileEntry[]` / `SubWorkspaceOption[]`。
  - `agentMention.ts`：新增 `placeAgentToken(text, caret, token)`（按 `composerHead` 锚点落 `+token` 并返回新文本与新光标）；`agentMention.test.ts` 补 3 例。
  - `utils/composerDirectives.ts`：新增 `directiveOnlySkillText(text, directives)`； `ChatMessage.tsx` 用它让「只发 `/skill`」的用户气泡显示技能名；补 4 例。
  - i18n zh/en：`slashMention` 改能力口径、`agentMention` 只留 `listFailed`、 `composer.toolSkill` → `toolCapability`（删 `toolAgent`）、`inputPlaceholder(New)` 去 `+`；`ui-refresh-gallery.tsx` 同步去 `+` 按钮。
  - 文档：`interface-design.md`（触发条、弹窗段、指令隐藏段、文件映射）、 `architecture.md`、`turn-policy.md`、`modules.md`、`AGENTS.md`、`change-log.md` 新行、wiki zh/en（interface-and-chat、development-and-architecture、index）。
  - 来由：用户「输入框 + 与 / 进行合并， +功能合入 / 能力，并在弹出框标注是 agent/skill/tool；另外 使用 skill “/xxxxx ”没有更多的时候，将 xxxx 显示为用户信息」。
- **ui**: 助手消息里的工具调用轮默认折叠（PATCH v2.20） ([`2cc6cc3`](https://github.com/xlbbb-cn/ai-chat/commit/2cc6cc3752b366e1e22675c09a7cba9a244f18d9))
  - 行为：工具轮的标题行成为它自己的折叠开关（标题 / 轮次耗时 / 16px chevron）： 静止折叠；该轮有 queued / waiting / running 调用时自动展开，全部结算后自动 收起；手动开关保持到下次 hasRunning 翻转。思考正文、待办、后台仍不单独折叠， 活动面板头与 activityOpen（默认展开）不变。
  - ToolCallGroup.tsx：open 初值 hasRunning，useEffect 在 hasRunning 翻转时 setOpen(hasRunning)；标题行改为 <button className="step-title-row tool-call-toggle" aria-expanded={open}> 并加 .tool-call-chevron（路径同 ActivityHead）；.tool-rows 只在 open 时挂载；头部注释更新。
  - ToolCallGroup.css：.tool-call-toggle 按钮 reset（整行可点、--r-sm 圆角）+ :focus-visible 环；.tool-call-chevron（--c-muted）展开时旋转 180°； prefers-reduced-motion 关过渡。
  - 文档：interface-design.md（Chat transcript 段、v2.18 Step disclosure / Tempting 行改注、新增 PATCH v2.20、File map）、wiki zh/en interface-and-chat 与 tools-overview、change-log.md 新行。
  - 来由：用户「助手消息中，工具调用卡片，默认折叠状态」，确认「只折叠工具调用轮， 思考正文仍默认展开」「运行中展开，轮结束后自动收起」。
- **ui**: 调研模式 + 调研报告弹窗，/plan /research 改为内置斜杠命令 ([`6fbb254`](https://github.com/xlbbb-cn/ai-chat/commit/6fbb254f9d6abdf8dfe42ecb8c3a7831d8ac584d))
  - 后端：新增 src-tauri/src/research.rs（内置 research-mode 技能 + research 工具把整篇 Markdown 报告写进 .data/research/<session_id>.md，.bak.N 版本，fork 复制）；session_meta 加 research_mode （懒 ALTER + 列检查）；config.rs 加运行时字段 research_mode 并在 chat_completion 冻结本轮； engine 在 research_mode && !plan_mode 时注入 prompt_block 并追加 research 工具；tools/execute 加 research 分支（模式关则拒绝）；events.rs 加 research-updated（event_names_are_unique 补上 PLAN_UPDATED + RESEARCH_UPDATED）；ipc/research.rs 三个命令 + lib.rs 注册 + 启动时 ensure_builtin_skill；plugins/bridge/catalog.rs 三条 MethodInfo 与分派臂；plan.rs 的备份/修订 helper 改 pub(crate) 供 research 复用
  - 前端：types/research.ts、api/research.ts（barrel 各一行）；utils/researchReport.ts 解析报告 方言（# Title、> Deck、## Key findings、kpi / bars 围栏块、callout、GFM 表格、## Sources、 [n] 引用、阅读时长）+ researchReport.test.ts；components/ResearchReportModal（.tsx/.css） 只读弹窗：Halo 卡、顶栏（日期·来源数·阅读分钟 + 复制 Markdown / 打印 PDF / 关闭）、sticky 目录 scrollspy、.rr-* 文档（KPI 卡、条形图、callout、来源）、引用 chip → 预览卡 → 跳到来源 / 打开链接
  - 触发方式：新增 src/slashCommands.ts（内置斜杠命令注册表：/plan、/research）+ 单测；App.tsx 的 slashItems 把内置命令排在 skill 前并屏蔽同名 skill，knownSkillNames 过滤内置名，acceptSlash 直接执行命令并删掉 token，sendMessage / appendComposer 拦截整段草稿命令；删掉输入栏的计划 / 调研两个开关（App.css 的 .composer-plan-toggle 块、planToggleRef / researchToggleRef、 composerControlsWidth 恢复只算控件组）；TurnContextStrip 加 mode 组显示当前模式；执行命令后 弹开启 / 关闭提示；ui-refresh-gallery 去掉开关按钮
  - 文档按钮：ChatMessage.tsx 删掉信息流里的 PlanFileEntry 步骤，新增 MessageDocActions （助手消息尾部新行 .message-doc-actions：「打开计划」「打开调研报告」两个 .message-doc-btn， 版本与行数进 title）；toolKinds.ts 加 research
  - 文档：turn-policy.md（Built-in slash commands + Research mode）、interface-design.md （Research report overlay、Message-tail document row、composer 段去计划开关、PATCH v2.19、 File map）、modules.md、AGENTS.md 两条契约、wiki zh/en interface-and-chat 与 tools-overview、 change-log.md 顶部一行
  - 来由：用户「参考 aisdkagents research-report 页面，增加调研模式，调研报告 UI 参考以上页面」； 确认「计划打开按钮和调研报告打开按钮，放在助手信息尾部新行」「其他使用默认推荐」；随后 「计划和调研触发方法换成 /plan /research 触发，不显示按钮」「内置方法以后都做成这种触发方法， 当与 skill 重名时优先内置工具」
- **ui**: 计划条从输入栏上方搬进助手信息流（活动面板步骤） ([`6f89da3`](https://github.com/xlbbb-cn/ai-chat/commit/6f89da35c18f18aa6e481294045d66c62850d537))
  - App.tsx：删掉 .input-area 里的 .plan-strip 整块（输入栏上方那行归还 .composer-statusbar）； todoMessageId 改名 newestAssistantMessageId（todos 与计划条目共用最近助手消息）；新增 planFileSummary（按 planView memo），把 planFile / onOpenPlan={handleOpenPlan} 传给最近助手行的 ChatMessage
  - ChatMessage.tsx：新增 PlanFileEntry（.activity-step.plan-file + ActivityRail state="done" + .plan-file-row role="status"：.plan-file-text（title=路径）+ .plan-file-open 按钮），在 entries 中排在 todos 之后； 新增 planFile（Pick<PlanView, "path" | "revision" | "lines">）与 onOpenPlan props
  - App.css：删除旧 .plan-strip / .plan-strip-text / .plan-strip-actions / .plan-strip-btn 整段
  - ChatMessage.css：新增 .plan-file-row / .plan-file-text（13px --c-body 步骤标题行）/ .plan-file-open （右缘按钮，悬停 --c-hover）
  - 文档：interface-design.md（Plan strip 段改写为 Plan-file step、review overlay 句同步）、 turn-policy.md（review loop 句）、wiki zh/en interface-and-chat.md 与 tools-overview.md、 change-log.md 顶部一行
  - 根因：计划条占在 .input-area 顶部与 .composer-statusbar 抢位，会把输入栏状态栏盖掉
- **ui**: 助手信息流改为活动面板 + 步骤轨（参考 thinking-state） ([`2092520`](https://github.com/xlbbb-cn/ai-chat/commit/20925202fdbad83d4add89b895042b6b68c62b04))
  - 相邻交互块合并成一个 .activity 面板，四类块（思维正文 / 工具调用 / todos / 后台服务）成为 24px 轨道上的 .activity-step；新增 ActivityRail.tsx + ActivityRail.css（状态 glyph：working 旋转弧 / done 勾 / error 叉 / waiting 空心环 / skipped 短横，tone=success 给后台工作；连接线绝对定位跟随步骤高度）
  - ChatMessage：ThinkingBlock 去 DotMatrix 头标、先进 details 加 activity-step；渲染前把 flow 条目按相邻交互块分组成 .activity，正文与笔保持裸文本并切断 run
  - ToolCallGroup / TodoList / BackgroundTaskGroup：去各自头标，根元素改 activity-step 并按状态映射 rail glyph
  - 样式：去掉 --c-card-* 卡片填充/描边/圆角与卡片 inset（token 保留），删除 .message-reasoning-mark / .tool-call-group-mark / .todo-list-icon / .background-group-dot / .tool-call-group--running 及其动效；展开细线与 hover 带只到面板内沿、不跨轨道；后台 entry 去边框与填充
  - 文档：interface-design.md（Dot-matrix §2 改写、Chat transcript、新增 PATCH v2.17、File map 加 ActivityRail 行）、modules.md 登记 ActivityRail、change-log.md 顶部一行
  - demo：assistant-info.html（单文件，内联/面板形态 + 流式重播 + 浅/深）
- **agents**: 子 agent 调度改事件驱动 + 每 agent 并发上限 + 运行中动态改图 ([`065ff19`](https://github.com/xlbbb-cn/ai-chat/commit/065ff198dec964a90fda6e4b0d225c04fa2443cd))
  - P1 调度：execute_parallel 由「按 max_concurrent 切批、批内等最慢」的波次屏障改为事件驱动就绪队列（单个长生命周期 JoinSet，完成即补位）；新增纯状态机 DagSchedule（关键路径向上秩 task_priorities、order_ready 优先级降序+计划序破平局、take_ready / take_cascade_skips / drain_unresolvable / remaining）；保留未知 agent 预检、级联跳过、环兜底、panic/abort 归因与 Stop 语义
  - P2 资源槽位：AgentOrchestration 新增 max_per_agent（0–10，默认 0 = 不限制，同 agent 可并发多实例）；DagSchedule 按 agent_id 计占用并在 settle/block 时释放；AgentsPanel / types / i18n 加设置项
  - P2 补充：新增进程级实例门 agents/slots.rs（AgentSlots + RAII AgentSlotGuard，acquire 等待可被取消中断），run_sub_agent 入口 acquire，使并发的 call_subagent 与 mission 任务共用 max_per_agent 上限
  - P3 动态任务图：mbus 给 planner 新增 add_task / cancel_task（prepare_added_task 复用计划清洗规则：agent 必须在 mission 总线内、id 唯一且非 planner、依赖仅限已知 id、cwd 在工作区内、16 任务上限）；MissionBus 加 with_scheduler / submit_schedule / add_task_peer / peer_state；executor 通过命令通道与完成事件 select!，DagSchedule::add_task 重算优先级、cancel_pending 只取消未开始任务；supervisor 边界 / 提示 / 动作摘要同步；串行 mission 不接受这两个动作
  - 文档：change-log.md、modules.md（slots.rs）、architecture.md、wiki en/zh sub-agents.md
- **chat**: 回复正文渲染 markdown 链接 + 可选「准确性准则」注入提示词 ([`8f055c5`](https://github.com/xlbbb-cn/ai-chat/commit/8f055c59990fd8b92c4409fe4a29b83bc00de3cf))
  - 回复正文与思考过程渲染 `[文字](url)`：http(s) 交系统浏览器，file: 交 open_workspace_target("open")（白名单外自动回退 "reveal"），其余 scheme、 相对链接与裸 URL 保持字面；解析规则集中于 utils/messageLink.ts 并作为 markdown-it 的 validateLink，锚点不带 href（role="link" + data-link-*）， WebView 自身不会导航
  - Settings → System 新增「准确性准则」开关（默认关闭）：开启后每条请求在 system_message 之后追加固定的准确性准则块，中英文随界面语言切换 （prompt.rs 常量 + config.accuracy_guidelines + engine 拼装）
  - 文档：modules.md、interface-design.md、change-log.md

### 修复

- **ui**: 后台任务卡片输出渲染 ANSI 颜色并可滚动 ([`d9d75c8`](https://github.com/xlbbb-cn/ai-chat/commit/d9d75c8f037b28d2d1fa7b743b2ea1a7df4810e7))
  - 行为：Serve 进程的 recent_output 改用 AnsiText 渲染 SGR 终端颜色（原始转义串不再原样显示，空输出判断改走 stripAnsi）；.svc-output/.svc-preview 保留 5.5em 上限，overflow 改为 overflow-x: hidden + overflow-y: auto + overscroll-behavior: contain，长输出可原地滚动且不串联外层 .svc-list；单行任务 preview 仍用 stripAnsi。
  - 文件：src/components/BackgroundTaskGroup.tsx、src/components/BackgroundTaskGroup.css
  - 文档：docs/agents/interface-design.md Service card 行补充滚动与 AnsiText 说明
  - 来由：用户截图反馈「后台任务卡片2处优化。1 格式化字符，2，输出内容可以滚动」，并确认「保留颜色」 Verified: 提交树 worktree（HEAD + 本次 3 文件）tsc --noEmit exit 0、vitest run 37 files / 430 tests passed；工作树 vite build 通过（47.82s）、ansi.test.ts 15/15；render-probe（真实 BackgroundTaskGroup 组件）无原始转义串/控制字符，颜色 span 生效（green rgb(20,104,43)、cyan rgb(11,115,115)、bold 600），overflow-y auto + overscroll-behavior contain，clientHeight 61 < scrollHeight 168 可滚动（scrollTop 40 生效），errors 为空
- **ui**: 思考卡实时计时按推理段累加，修复后续轮推理时时钟停住 ([`ef2a57d`](https://github.com/xlbbb-cn/ai-chat/commit/ef2a57de3f5bcd56dbc0977b6633d7bba5eeedbd))
  - ThinkingBlock 计时由单段 reasoningStartRef 改为 clock { committed, start }： 推理文本增长开启一段 burst，正文长度增长或新工具调用出现时关段并累加到 committed，后续轮推理再开段续计；只在 burst 进行中跑 200ms tick。 props 以 answerChars + toolCallCount 取代 hasAnswer。
  - 根因：hasAnswer 取整条消息累积的 content，多轮工具回合第二轮推理时恒为 true，计时 effect 提前 return，时间冻结而 reasoning 仍在流式输出。
  - 文档：interface-design.md 计时口径同步，change-log.md 追加记录。
- **tools**: tool and MCP timeouts no longer end the turn early ([`2e9d932`](https://github.com/xlbbb-cn/ai-chat/commit/2e9d932f83a6cfbbed44c438927eed66650027ea))
  - run_shell 前台超时改为整进程树 kill（不再只靠 kill_on_drop 杀直接子进程）：删掉 run_command / 后台专用 runner，统一为 tools/process.rs::run_prepared_raced（spawn 进自有进程组、两条管道由 reader 任务读入共享缓冲、select 里 race child.wait() 与 timeout / cancel）；超时结果带已打印输出的尾部（每流最后 4 KiB）+ 恢复提示（更大的 timeout_seconds、run_in_background、run_type serve），新增两个单测。
  - MCP 超时不再计入 tool_failure_limit：ToolResult.transient + mcp::is_timeout_error；超时结果附带重试 / run_in_background（600 s）/ 换工具的建议。
  - 前台 MCP 请求超时统一为可配置的 mcp_request_timeout_secs（默认 120 s，上限 3600，Settings → 高级）：替换 stdio 10 s 与 SSE/HTTP 60 s 三个常量，启动和写配置时推入 mcp 的进程级值；同步 i18n / types / wiki。
  - 后台 hold 预算 BACKGROUND_HOLD_MAX_ROUNDS 3 → 30（30×120 s 覆盖后台任务最长 3600 s 预算）。
  - 审批 gate 900 s 无人回答时文案改为「不是拒绝，先继续做不需要这一步的工作」（tools::NO_ANSWER_GUIDANCE，run_shell / 外部 agent / mcp_self 三处共用）。
  - 没有开放 todo 计划时，失败工具轮次之后的最终答复续跑一次（FAILURE_LOOP_MAX_NUDGES / INTERNAL CONTEXT - FAILED TOOL ROUND）。
  - 同批带上：设置页分区合并（高级/备份/调试 → 高级配置 一组，安全检查并入 API 与模型）及 PluginManagerPanel bus 行换行修复。
  - 文档：docs/agents/{turn-policy,architecture,modules,change-log}.md 与 docs/wiki en/zh 对应页。
- **platform**: align CFStringCreateWithCString extern signature ([`a23054e`](https://github.com/xlbbb-cn/ai-chat/commit/a23054e5339eaa21801ab38066433aaa2b45637c))

### 性能

- **chat**: 历史会话打开卡顿治理（PATCH v2.27） ([`13d45fe`](https://github.com/xlbbb-cn/ai-chat/commit/13d45fef8aa1c31e8d316068a4b4e460452b0777))
  - 行为：分页新增 `tool_calls_anchors`（Rust 阻塞池解压提取 `[text_at, task_id, duration_ms]`，不进前端 JSON 大包），`digest` 存根直接画在正确的 `turnFlow` 轮次位置；工具全量列表改为 `ToolCallGroup.onOpen` 展开时才拉（`utils/transcriptCaches.ts` 按行缓存，去掉 `ChatMessage` 挂载即拉）。
  - 行为：思考全文改为 `load_rows_reasoning` 批量接口 + `utils/transcriptCaches.ts` 24ms 微批共享缓存并在 `loadSessionMessagePage` 预热（替代每卡片各自 `load_row_reasoning` 陆续落地重渲染）；超过 64 KiB 的思考首屏截断并给一键展开按钮（`chat.reasoningShowFull`）。
  - 行为：`recordsToMessages` 改用稳定 `row-<dbId>` id（原每次随机 uuid 导致切回全树重挂）；`ReplyBody` 修复首挂 settled 正文不走 `writeReplyWindowed` 并加跨组件共享 markdown 块缓存（`markdownBlocks.ts` / `messageMarkdown.ts`）；`App.tsx` 吸底 `MutationObserver` 按 rAF 合帧并去掉切换时重复的 `getPlan`/`getResearch` 请求。
  - 文件：src-tauri (`db/history.rs`, `db/archive.rs`, `db/archive_tests.rs`, `ipc/history.rs`, `plugins/bridge/catalog.rs`, `lib.rs`, 其余 HistoryRecord 构造点测试)；src (`api/history.ts`, `historyRows.ts`, `components/{ChatMessage.tsx,ChatMessage.css,ToolCallGroup.tsx,ReplyBody.tsx}`, `utils/{transcriptCaches,markdownBlocks,messageMarkdown}.ts`, `types/chat.ts`, `i18n/messages/{zh-CN,en}.ts`, `App.tsx` 等)。
  - 文档：docs/agents/{interface-design,architecture,modules,change-log}.md。
  - 来由：用户反馈「打开会话历史会卡顿一下」。 Verified: cargo test --lib 1251 passed / 0 failed / 2 ignored；node node_modules/vitest/vitest.mjs run 39 files / 446 passed；tsc --noEmit 退出 0；build-frontend.ps1 OK（三块改动共享整棵工作树的一次验证）。
- **events**: 后端事件按帧 + 按窗口合并投递，前端单点订阅 app-event-batch ([`4295b5d`](https://github.com/xlbbb-cn/ai-chat/commit/4295b5dbc42637eea2a7fec0dee8c509b331a511))
  - 行为：`events::emit` 与非 `notify` 的 `events::emit_to` 不再逐条走 Tauri emit（每条都会在 WebView 主线程触发一次 ExecuteScript），改由新模块 `src-tauri/src/event_batch.rs` 排队合批：16 ms 帧窗、单 flush 任务、每窗每帧最多一条 `app-event-batch` 数组事件；4 类纯追加 token 流（`chat-token`、`chat-reasoning-token`、`agent-task-token`、`agent-task-reasoning`）在 Rust 侧按相邻同 key 拼接（`(turn_id, session_id)` / `(task_id, session_id)`，64 KB 上限，严格 FIFO 不重排），交互/终止/导航事件立即唤醒冲刷；`plugins::bridge::publish` 每合并条目一次；`notify` 窗口保留原生 `listen`（`confirm-closed` / `todo-ask-closed` 由 flush 直转）。
  - 行为：前端新增 `src/api/events.ts` 单点订阅 `app-event-batch` 按序派发（单回调异常隔离、同批 unlisten 立即生效），主窗口各模块 `listen` 改从 `./api/events` / `../api/events` 导入；`chat-usage` 与 `tool-call` progress 不做语义合并，`agent-mbus-route` 按实时化约定原样进批、不拼接。
  - 文件：src-tauri/src/{event_batch.rs,events.rs,lib.rs}；src/api/{events.ts,events.test.ts}；src/{App.tsx,backgroundTurns.ts,api/{app,chat,evolution,mcp,plugins,voiceInput}.ts,components/{AgentMissionPanel,PluginManagerPanel,SettingsPanel,TitleBar,TodoList,VoiceInputBar}.tsx,hooks/useRabbitIdle.ts}。
  - 文档：docs/agents/architecture.md、docs/agents/modules.md、docs/agents/change-log.md。
  - 来由：用户「后端投递前需要先进行按帧和窗口合并，尽可能减少 emit 的投递次数」「要减少所有 emit 的频率，数据能在 rust 进行合并以及处理的优先在 rust 侧处理完成，减轻前端压力」。 Verified: cargo test --lib 1251 passed / 0 failed / 2 ignored；node node_modules/vitest/vitest.mjs run 39 files / 446 passed；tsc --noEmit 退出 0；build-frontend.ps1 OK（三块改动共享整棵工作树的一次验证）。
- **chat**: 流式掉帧 P2 —— 逐字 .stream-char 改为每 flush 一个 .stream-chunk 淡入、写字笔静态、turnFlush 55ms 提交 ([`462ae5f`](https://github.com/xlbbb-cn/ai-chat/commit/462ae5f50e5f59424ab5da86e7c46750e7bf0908))
  - 行为：ReplyBody 删 streamRevealRef 与逐字符 stagger/window 调度（不再按字符切 span），改为每次 streaming flush 用 textContent 前缀/后缀差量找新增区间 [prefix, newEnd)，只在覆盖该区间的文本节点上 splitText 并包成单个 .stream-chunk span（跳过 pre / svg / math / annotation / button / a / .katex / .chat-figure，保持 emoji 代理对边界与 STREAM_ANIMATED_CHARS 上限）；span 随下次 flush 替换块而消失，不再累积 DOM 节点。messageStream 删 STREAM_CHAR_FADE_MS / STREAM_CHAR_SPREAD_MS / STREAM_CHAR_STAGGER_MS / STREAM_CHAR_SPAN_LIMIT（保留 STREAM_ANIMATED_CHARS 与 STREAM_FLUSH_MS），createWritingIndicator 去掉 ink pathLength=100。ChatMessage.css：.stream-char + message-stream-char → .stream-chunk + message-stream-chunk（时长取 --t-dur-stream），.message-writing-ink path 改为静态已绘制 stroke（stroke-dasharray: none; stroke-dashoffset: 0）、删 message-writing-ink keyframes、reduced-motion 只关 nib；App.css --t-dur-stream 0.2s→0.11s（= 一个 flush）。turnFlush 由每帧 rAF 改 setTimeout(…, 55)（COMMIT_INTERVAL_MS = 55 ≈ STREAM_FLUSH_MS/2，避免与 useStreamedText 110ms interval 相位错拍），flush / cancel 语义与同步累积、currentAssistantMessageIdRef 守卫不变；turnFlush.test 同步；App.tsx 两处注释与 replyBlocks.ts 注释同步。
  - 文件：src/components/ReplyBody.tsx、src/utils/messageStream.ts、src/components/ChatMessage.css、src/App.css、src/utils/turnFlush.ts、src/utils/turnFlush.test.ts、src/utils/replyBlocks.ts、src/App.tsx（仅注释）
  - 文档：docs/agents/architecture.md、docs/agents/interface-design.md、docs/agents/modules.md、docs/agents/change-log.md（P2 行）、docs/wiki/zh/interface-and-chat.md、docs/wiki/en/interface-and-chat.md
  - 来由：用户「流式输出的时候，依然会掉帧」→ 诊断后「全做」（stream-probe 实测：旧逐字 span 下帧间隔中位 33.2–33.4ms、12s 估丢 405–530 帧；禁用其动画即回 16.7ms） Verified: 提交树 worktree（index-only）tsc --noEmit exit 0；vitest run 37 files / 433 passed；vite build OK 42.57s；node scripts/gen-wiki.mjs 40 页无断链；stream-probe.ps1（真实 ChatMessage、36k/12s、headless Edge）改后 timer commit=55：773/729 帧、帧间隔中位 16.7ms、p99 16.8–50ms、估算丢帧 16–59（改前 405–530），中段 DOM ~3.0k 节点（改前 ~6.4–7.3k）；mode=raf 对照 754 帧 / 16.7ms。
- **chat**: 长回复卡顿 P1 —— 正文按块 html 缓存、window 槽位分帧 hydrate、估算 contain-intrinsic-size、prepend 锚点跟随 ([`220374c`](https://github.com/xlbbb-cn/ai-chat/commit/220374caf509725e2e386e15bd80e1db7aeba003))
  - 行为：markdownBlocks 新增 renderMarkdownBlocksCached（块源行切片 + references stamp 为键复用未变块 html），messageMarkdown 新增 renderMarkdownBlocksCachedSafe（失败清缓存回退），ReplyBody 每气泡一份 Map 的 rendered memo 改用它（streaming / katexReady 翻转即清空）；replyWindow observer 只入队，rAF pumpHydration 按 HYDRATE_FRAME_BUDGET=4ms 分帧 hydrate，hydrateBlock 返回 holder 由帧批次统一回调 onHydrate，hydrateAllBlocks 先 dropQueue、releaseReplyWindow 取消帧清队，全部 hydrate 后断开 observer，导出 hasPendingWindowHydration()，holder（含尾部 4 块）内联 contain-intrinsic-size: auto <estimateBlockHeight>px；ChatMessage.css 把 content-visibility / contain-intrinsic-size 限定到 .reply-block:not(.reply-block-slot)；App.tsx 新增 startPrependFollow / stopPrependFollow，prepend 后最多 90 帧、静止 3 帧且无 pending hydrate 时停，每帧把布局增量加到 scrollTop 并写入 programmaticScrollRef，unmount 清理。
  - 文件：src/utils/markdownBlocks.ts、src/utils/markdownBlocks.test.ts（新）、src/utils/messageMarkdown.ts、src/utils/replyWindow.ts、src/utils/replyWindow.test.ts、src/components/ReplyBody.tsx、src/components/ChatMessage.css、src/App.tsx
  - 文档：docs/agents/architecture.md、docs/agents/change-log.md（P1 行）
  - 来由：用户「P1确认，实施」（P1-3 块回收仍待拍板，P1-6 等 profile） Verified: tsc --noEmit exit 0；vitest run 37 files / 430 passed（含新增 markdownBlocks 4 例 + replyWindow 3 例）；build-frontend.ps1 OK（vite v7.3.3，26.17s）；提交树 = 工作树（暂存后未暂存 diff 为空）。
- **chat**: 流式输出 / 长回复卡顿 P0 修复（推理块节流、token 合帧、收窄 O(n) memo、copyReply hydrate、滚动合帧） ([`650596c`](https://github.com/xlbbb-cn/ai-chat/commit/650596cdd0fde05cc6cdf74f076d2dfc3a1c0bd3))
  - 行为：live 回合的 onToken / onReasoningToken 只累加、每帧提交一次（新增 createTurnStreamCoalescer，onRetry 先 flush、onDone/onError 先 cancel，过期帧按 currentAssistantMessageIdRef 丢弃；答案首 token 的 running 工具行 settle 仍同步）；ThinkingBlock 改 memo + useStreamedText 节流 + useMemo 缓存渲染；turnSkillsByMessage 按 message 对象 WeakMap 缓存、composerContext 的 messages 依赖换成 hasReply 布尔；handleMessagesScroll 用 rAF 合帧、syncScrollEdges 只在 shade 翻转时写 class；replyPlainText 克隆前先 hydrateAllBlocks。
  - 文件：src/utils/turnFlush.ts（新）、src/utils/turnFlush.test.ts（新）、src/App.tsx、src/components/ChatMessage.tsx
  - 文档：docs/agents/modules.md（turnFlush 条目）、docs/agents/change-log.md（P0 行）
  - 来由：用户「/code-plan 助手消息太长的时候，滑动信息卡顿，如何优化」+「长文，推理在输出的时候卡顿明显」；按 P0 方案实施（P1 回收与块级 memo 另提） Verified: tsc --noEmit exit 0；vitest run 37 files / 430 passed（整棵工作树）；build-frontend.ps1 OK；提交树 worktree（只含本提交）tsc exit 0、vitest 36 files / 423 passed。

### 杂项

- bump version to 3.18.5 ([`6bd088c`](https://github.com/xlbbb-cn/ai-chat/commit/6bd088c82344c842ed39230de72999d899be80bc))

### 其它

- stash ([`9eedd33`](https://github.com/xlbbb-cn/ai-chat/commit/9eedd33aeb00993d5e5be64fa4d87bb4065e7571))

**完整对比**：[v3.18.2...v3.18.5](https://github.com/xlbbb-cn/ai-chat/compare/v3.18.2...v3.18.5)

## [v3.18.2](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.18.2) — 2026-12-29

### 新增

- **ui**: 1. 共享提示词模态框（一处代码，四处调用） ([`33a0060`](https://github.com/xlbbb-cn/ai-chat/commit/33a0060baa21bab8ea4f4633c982d80c83062481))
- **llm**: remind the model that images render through markdown image syntax ([`1532486`](https://github.com/xlbbb-cn/ai-chat/commit/153248678b5ae6a00af1cc214db2764cfc5b81f4))
  - 增强画图（`config.enhanced_figures`）打开时注入的 FIGURES 契约块（`prompt::figures_contract_block()`）末尾加一行：「- Images render inline: markdown image syntax `![caption](figures/chart.png)` takes a workspace image path or an http(s) URL.」—— 与前端真实能力对齐（`messageMarkdown.ts` 的 image 规则 + `read_workspace_image` 认工作区内的 png/jpg/gif/webp/bmp/svg/ico/avif ≤8 MiB 与 http(s) URL）；`engine.rs` 本来就只在 `enhanced_figures` 为真时注入这段，关掉仍一字不注入。
  - `src-tauri/src/manuals.rs`：`figures_guidance_is_split_between_inline_contract_and_manual` 加断言锁住这行（`markdown image syntax` + `![caption](figures/chart.png)`），并把字符预算 320 → 450（实测 286 → 412 字符）。
  - 文档：`docs/agents/workflow.md` 的 drawing-toggle 条目补一句提醒内容；`docs/agents/change-log.md` 顶部新行。
- **plan**: share the single-pane rich-text editor with the titlebar Markdown editor ([`fee9197`](https://github.com/xlbbb-cn/ai-chat/commit/fee919754a2cd7217919eb68edeabc5a56fef748))
  - 标题栏「Markdown 编辑器」改用与计划审阅同一套单栏富文本编辑器。组件泛化：`components/PlanRichEditor.tsx` 改名 `components/RichMarkdownEditor.tsx`（`RichMarkdownEditor` / `RichMarkdownEditorHandle`；句柄新增 `getHtml()`，`onEdit` 变可选）；`.plan-rt*` 与 diff 上色样式从 `PlanReviewModal.css` 抽出为 `components/RichMarkdownEditor.css`，并 import `MarkdownPreview.css` 取 `.md-preview` 排版；`PlanReviewModal.tsx` / `PlanReviewModal.css` 改引用；`utils/{htmlToMarkdown,markdownBlocks,planDiffMarks}.ts` 注释里的旧名改掉。
  - `App.tsx`：懒加载的 `MarkdownPreview` 换成 `RichMarkdownEditor`（`MarkdownPreview` 组件保留：AgentsPanel / SettingsPanel / SkillsPanel / UpdatePanel 的 prompt 预览仍在用）；新增 `markdownEditorKey`（每次 `markdown-edit-open` 自增，强制重挂载 —— 编辑器只在挂载时读一次 `content`）、`markdownHasContent`（Export PDF 的闸门，`onEdit` 时用 `getMarkdown()` 更新）、`markdownEditorRef`；保存走 `markdownEditorRef.current.getMarkdown()`（块级源文保留）；PDF 导出的 `bodyHtml` 改用 `getHtml()`（编辑器文档即打印源）；双栏 textarea + 预览移除。
  - `App.css`：`.markdown-editor-body` 由两列 grid 改单列 flex，删 `.markdown-editor-column/-textarea/-preview*`，给内嵌 `.plan-rt` 加 `--c-surface` 卡片外框；i18n en / zh-CN 删 `markdownPlaceholder`。
  - 文档：`interface-design.md`（Markdown editor 段改单栏富文本、PDF 说明；Plan review overlay 段引用改名）、`modules.md`、`turn-policy.md`、`architecture.md`（boot bundle 懒加载名）、`change-log.md` 新行、设计稿 `docs/markdown-editor-rich-plan.md`。
- **plan**: inline diff paint in the plan editor and diff-only edit feedback ([`7aadcb5`](https://github.com/xlbbb-cn/ai-chat/commit/7aadcb519521eea1baf5675cefb2b2f38c207c6e))
  - 计划审阅弹窗的富文本编辑器：打开时把当前计划与上一版（`.bak.<n>`）对比并就地标出 —— 新增绿色、删除红色带删除线、改写逐字红绿并存；开始输入即清除高亮。后端：`plan.rs` 的 `PlanView` 加 `previous: Option<String>`（`skip_serializing_if`，首版为 `None`）—— `previous_backup_content` 读 `.bak.<n>` 里 n 最大的一份，`read_plan` 填上；测试 `read_plan_previous_is_the_last_written_bytes`（`plan::*` 13 例）。前端：`utils/planDiff.ts`（纯：块级 LCS 对齐 + 间隙按 ≥0.45 相似度配对成 `changed`，否则 `removed`/`added`；token 级 `inlineDiff`：CJK 单字 / 英文词 / 空白串 / 其他字符，先剥公共前后缀，>1e6 DP cell 退化整段替换；`blockPlainText` 与浏览器 textContent 对齐，含 hardbreak 的 `\n`；`planDiff.test.ts` 13 例）、`utils/planDiffMarks.ts`（`applyDiffMarks`：`plan-rt-block-add`、逐文本节点 `<span class="plan-rt-add" data-plan-diff="add">`、边界 `<del class="plan-rt-del" data-plan-diff="del" contenteditable="false">`、`plan-rt-block-changed`、ghost `.plan-rt-del-block`；`clearDiffMarks`；`normalizeBlockHtml`）、`htmlToMarkdown.ts` 按 `data-plan-diff="del"` 属性跳过（用户自己的 `<del>` 仍是 `~~…~~`）、`serializePlan` 过滤 ghost 并按 `normalizeBlockHtml` 净化比较（带高亮但没改的块仍按原字节写回）；`PlanRichEditor.tsx` 加 `previous` / `onDiffChange`，`markEdited` 首次编辑 `clearDiffMarks`；`PlanReviewModal.tsx` 传 `view.previous` 并在 footer 显示 `app.planMode.diffLegend`；`PlanReviewModal.css` 用 `--c-success-*` / `--c-danger*` token 上色；`types/plan.ts` `PlanView.previous?`；`planRichText.test.ts` +1 例。
  - 提交修改反馈只发 diff：`App.tsx` 的 `handlePlanSubmit` 排队文本直接是 `outcome.diff`（去掉 `app.planMode.feedbackMessage` 模板，en/zh-CN 删该 key）。
  - 文档：`docs/agents/{turn-policy,architecture,interface-design,modules,change-log}.md`、wiki `tools-overview` en/zh、设计稿 `docs/plan-diff-highlight-plan.md`。

### 杂项

- bump version to 3.18.2 ([`1b0b99f`](https://github.com/xlbbb-cn/ai-chat/commit/1b0b99f924489266265e36de8b756b1d06a55d60))

### 其它

- **ui**: 1. 共享提示词模态框（一处代码，四处调用） ([`30a3474`](https://github.com/xlbbb-cn/ai-chat/commit/30a3474832c46da198df93344fd8e02fb5b1ade5))
- **ui**: voiceinput bar ([`804e15f`](https://github.com/xlbbb-cn/ai-chat/commit/804e15f028e2875b12af6ad02bbe2302de923c85))

**完整对比**：[v3.18.1...v3.18.2](https://github.com/xlbbb-cn/ai-chat/compare/v3.18.1...v3.18.2)

## [v3.18.1](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.18.1) — 2026-12-28

### 新增

- **plan**: scratch analysis scripts, rich-text plan editor and the plan switch at the input row ([`8c0c6cf`](https://github.com/xlbbb-cn/ai-chat/commit/8c0c6cf6845713d0576255ceda90c58b18c4a4c7))
  - 计划模式 v2：放开「写脚本 + 运行分析/统计」的两条窄口子。`plan.rs` 的 `is_allowed` / `refusal` 增加 `workspace`、`session_id` 参数（`tool_call.rs`、`tools/execute/mod.rs` 两处传参）；`file_actions write` 仅当解析后落在 `.data/tmp/plan/<session_id>/`（`scratch_write_allowed`、`workspace::plan_scripts_root` / `session_plan_scripts_root`、`tools::paths::path_is_within_lenient` 提为 `pub(crate)`）；`run_shell` 只允许一次直接的 scratch 脚本调用（`plan_shell_error`：单行、无元字符/管道/重定向/串联/内联 `-c`/serve/后台，解释器 + 扩展名匹配，路径已存在且在目录内），构建 shell 语言（`.ps1` / `.sh`）脚本正文再过 `generate_risk_report`（`>= REJECT_THRESHOLD` 拒绝），Python/Node 不评分；`plan_mode_tools` 新增收窄的 `run_shell`（`run_type` 只 `direct`，删 `action`/`serve_id`/`run_in_background`）与含 `write` 的 `file_actions` 枚举，`plan_tool_ids()` / `effective_tools()` 仍不含 `run_shell`；`SKILL_BODY` 加 Analysis scripts 段并全量替换 `<session_id>`（`SESSION_ID_TOKEN`，删 `PLAN_PATH_PLACEHOLDER`）；`db::history::delete_history` 清理清单加 `plan scripts` 目录。测试：`plan.rs` 12 例（scratch write 限制、shell 形态表、正文风险线）。
  - 「计划」开关移到输入区最前：`.composer-plan-toggle` 是 `.input-row` 的第一个 DOM 孩子（在 textarea 之前）；单行态顺序 计划 → 输入框 → 模型/深度/发送（各 6px gap）；展开态用 CSS `order` 把它放到第二行最前（整宽 textarea 仍是第一行）。`App.tsx` 新增 `planToggleRef`，`composerControlsWidth` 把计划开关与 `.composer-controls` 子节点一起求和并观察它；`App.css` 只加一条 `order` 规则 + 改两处注释。
  - 审阅弹窗改为富文本编辑器（WYSIWYG）：单栏 contentEditable 文档 + 一行工具条（正文 / H1–H3、粗体 / 斜体 / 删除线 / 行内代码、无序 / 有序列表、引用、代码块、分隔线、撤销 / 重做；`execCommand` + `styleWithCSS=false`；粘贴纯文本、禁拖放、标题末尾 Enter 新建 `<p>`、列表 Tab 缩进）。新增 `utils/planEditorMarkdown.ts`（编辑器专用 markdown-it：`html:false`、`linkify:false`、`typographer:false`、`breaks:false`，禁 link/autolink/image，无 hljs/KaTeX）、`utils/htmlToMarkdown.ts`（`MdNode` 镜像 + 纯 `escapeMarkdownText`/`renderMdBlock`/`serializePlanBlocks` + DOM 适配 `domBlockToMarkdown`/`serializePlan`）、`components/PlanRichEditor.tsx`、`utils/planRichText.test.ts`（18 例）；`utils/markdownBlocks.ts` 删 `MarkdownBlock`/`renderMarkdownBlocksWithLines` 加 `splitMarkdownBlocks`（顶层 token map 行区间，去尾部空行）；`utils/messageMarkdown.ts` 删 `renderMarkdownBlocksWithLinesSafe`；`PlanReviewModal.tsx` / `.css` 去掉 textarea/预览双栏，改用 `PlanRichEditor`（`dirty` 由 `onEdit` 置位、提交时 `getMarkdown()`；块级源文保留——没改的块按原字节写回，只有改过的块才序列化）；`icons.ts` 加 7 个图标；i18n en/zh-CN `app.planMode` 删 `sourceColumn` / `previewColumn` / `placeholder` / `previewEmpty`，加 `editorAria` + `rt.*`。
  - 文档：`docs/agents/{architecture,interface-design,modules,turn-policy,change-log}.md`、`AGENTS.md`、wiki zh/en（界面与对话、工具一览）、设计稿 `docs/plan-mode-scratch-sync-plan.md` 与 `docs/plan-rich-editor-plan.md`。

### 修复

- **ui**: the four flow-card titles read in neutral body ink ([`5bb6f82`](https://github.com/xlbbb-cn/ai-chat/commit/5bb6f822c662f31cfd8fdd5938daf1a7bc0abfce))
  - 思考过程、工具调用、todos、后台任务四张流程卡的 13px/500 标题不再涂 accent / success（PATCH v2.14）：`.message-reasoning summary`、`.tool-call-group-label`、`.todo-list-title`、`.background-group-title` 一律改用中性 `--c-body`。
  - `--c-card-*-rule` 保留给卡片色标：思考与工具卡的 DotMatrix、todo 图标与进度条、后台状态格仍持各自 accent / success 色相，`kind-ink-check.py` 继续量 `--c-card-tool-rule` 对 `--c-card-tool`；todo 进行态标题 shimmer 仍作短暂活动提示。背景卡标题也因此回到不可协商 #2（状态色只标状态，不涂标签）。
  - 四个主题（亮默认 / 深色 / 奶油 / 马卡龙）下卡片填充、发丝线与几何未动；`--c-body` 比 `--c-text` 更柔且无色相，在四张卡面上都过 4.5:1 的元数据对比底线。
  - 文档：`docs/agents/interface-design.md` 新增 PATCH v2.14 小节，作废 PATCH v2.10 / v2.12 中的标题配色那半。

### 文档

- **wiki**: stamp the site at v3.18.1 ([`586d1c5`](https://github.com/xlbbb-cn/ai-chat/commit/586d1c546e0b892d3db2602da65d9f669227754c))

### 杂项

- bump version to 3.18.1 ([`bcb235b`](https://github.com/xlbbb-cn/ai-chat/commit/bcb235bd03566995aa764b523b7e57033bf19d15))

**完整对比**：[v3.18.0...v3.18.1](https://github.com/xlbbb-cn/ai-chat/compare/v3.18.0...v3.18.1)

## [v3.18.0](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.18.0) — 2026-12-28

### 新增

- **plan**: plan mode, composer status bar and agent chat shortcut ([`c232972`](https://github.com/xlbbb-cn/ai-chat/commit/c232972a357c277d9582e08e22ff0b737c06773e))
  - 计划模式（内置技能 `plan-mode`）：会话级只读模式 + 计划文件审阅与 diff 反馈闭环。新增 `src-tauri/src/plan.rs`：计划文件 `.data/plans/<sid>.md`（旧版留 `.bak.<n>`，`revision` 递增）与 `diffy` unified diff `edit_feedback`，只读拒绝表 `is_allowed` / `refusal` 在 `run_tool_call` 与 `execute_tool` 两处拦截，`plan_mode_tools` 把下发工具收窄为固定只读集 + `plan` 工具，关闭子代理与轮末自动结论记录；`config.plan_mode` 为 runtime-only，会话态存 `session_meta.plan_mode`（fork 复制）；`ipc/plan.rs` 四个命令 + `plan-updated` 事件；前端新增 `PlanReviewModal`（遮罩弹窗：左 Markdown 编辑右预览、提交修改并反馈 / 开始实施）、模型选择器左侧的「计划」开关与输入框上方的计划细条；内置技能首次落盘 `.data/skills/plan-mode/skill.md`。
  - 输入栏上方新增共用状态栏：`TurnContextStrip`（`#folder` / `+agent` / `/skill`）与「本轮内追加」队列合并为一行 `.composer-statusbar`，没有可显示内容时整行不渲染；回复区（ChatMessage）不再显示 turn context；新增纯函数 `src/composerStatus.ts`（与 `sendMessage` 同一套规则）+ `composerStatus.test.ts`。
  - 子智能体卡片新增「新对话」按钮（`onChatWithAgent` → `+token` 提及并聚焦输入框）；对话历史显示子智能体名称徽章（`session_meta.embedded_roles` → `HistoryRole` → `historyRoleBadge`）。
  - 文档：`docs/agents/{architecture,interface-design,modules,turn-policy}.md`、`AGENTS.md`、设计稿 `docs/plan-mode-plan.md`、wiki zh/en（界面与对话、工具一览）。

### 文档

- **wiki**: stamp the site at v3.18.0 ([`c310c1e`](https://github.com/xlbbb-cn/ai-chat/commit/c310c1e74f2e95eed56db8ff290ab9369d47e728))
- **wiki**: fix the plan-mode link to the tools overview page ([`d667889`](https://github.com/xlbbb-cn/ai-chat/commit/d66788935226b189534b92076cdad5057be9ebc5))

### 杂项

- bump version to 3.18.0 ([`afae9fa`](https://github.com/xlbbb-cn/ai-chat/commit/afae9fa51bcd757669f708c73ff2023ca639157b))

**完整对比**：[v3.17.3...v3.18.0](https://github.com/xlbbb-cn/ai-chat/compare/v3.17.3...v3.18.0)

## [v3.17.3](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.17.3) — 2026-12-28

### 新增

- **ui**: resize the call inspector from its left edge and colour diffs ([`ea0eb94`](https://github.com/xlbbb-cn/ai-chat/commit/ea0eb9413899432c32c8fe1d36c5381d2ce4652b))
  - 宽度可拖：新增 src/utils/inspectorWidth.ts（30–80% of `.transcript-region`，默认 32%，localStorage key `ai-chat.inspector-width`，读/写都 clamp）。App.tsx 持 inspectorWidth state + handleInspectorResize，motion.aside inline `width: pct%`； InspectorPanel 收 width / onResize props。
  - InspectorPanel 左缘 8px 拖拽条（role="separator"、aria-orientation/valuemin/ valuemax/valuenow、tabIndex=0、i18n inspector.resize）：pointerdown 记 region 宽度 与面板右缘（含 12px 留边），pointermove 直接写面板 DOM `style.width`（不触发 App 重渲染），松手 onResize 提交；键盘 ←/→ 2%（Shift 10%）、Home/End 到 30/80。hover 或拖动显示 2px `--c-accent-text` 线、`:focus-visible` 1px outline，z-index 3 压在 sticky 的 panel-header（2）之上。
  - payloadFormat.ts 新增 diffLines(text) → {kind,text}[]（`--- `/`+++ ` file、@@ hunk、+ add、- del、其余 context）。InspectorPanel 对 patch / diff 的 content 逐行渲染 `<span class="inspector-diff-line inspector-diff-line--kind">`（空行以空格 保行高）；InspectorPanel.css：add 用 `--c-success`、del 用 `--c-danger`、file/hunk 用 `--c-muted`、context 继承 `--c-text`，只染文字不铺底色。read / write 保持原文 <pre>。
  - App.css `.right-panel` 默认宽度 `400px` → `32%`（inline style 覆盖）。
  - i18n en/zh 新增 inspector.resize；docs/agents/interface-design.md 新增 PATCH v2.7 并去掉 v2.6 行的 "400px" 说法；modules.md 加 utils/inspectorWidth.ts； change-log.md 新一行。
- **ui**: float the call inspector with margins and show file content directly ([`f5cdb66`](https://github.com/xlbbb-cn/ai-chat/commit/f5cdb660bbb95e1df57ab095c67e90029395a129))
  - `src/App.css`：`.right-panel` 由贴边（`top/right/bottom: 0`、仅左圆角、 `::after` hairline）改为 `--dock-inset: 12px` 四边留白（距 toolbar 下沿、 窗口右边缘、输入区上沿），四角 `--r-sm`、整圈 `1px --c-border`，新增 `--shadow-dock` 并删 `--shadow-side-left`，奶油晕染 `background-position: calc(100% + var(--dock-inset)) top`（`.panel-header` 同步）。
  - `src-tauri/src/tools/outcome.rs`：`ToolOutcome` 新增 `content` （`CONTENT_CHARS = 8000`）；`measure` 按 action 填：read / diff 取结果原文并把 `output` 置空，write 取 `args.content`，patch 取 `patch_text(args)`； write / patch 的 `input` 经 `without()` 去掉 payload 键（不再被 2000 截断打碎）； 失败时不把错误文本当 content。
  - `src/components/InspectorPanel.tsx`：`CONTENT_LABELS` 按 action 命名小节 （读取内容 / 写入内容 / Patch 内容 / 差异内容），顺序 内容 → 输入 → 输出， 内容以 `…` 结尾时显示 `inspector.truncated`，read / diff 无输出时隐藏输出节。 `InspectorPanel.css`：body padding 16 / gap 16，小节标题 11px muted， 新增 `.inspector-note`。
  - `src/types/chat.ts` 加 `content?: string`；i18n en/zh 新增 `inspector.{contentRead,contentWrite,contentPatch,contentDiff,truncated}`。
  - 文档：`docs/agents/interface-design.md` PATCH v2.6 两行改写； `docs/agents/change-log.md`。
- **settings**: fetch models filtered by the provider's model patterns ([`82d27b0`](https://github.com/xlbbb-cn/ai-chat/commit/82d27b01d24ad78bcacc1e39778fbd12ba5943bf))
  - `src-tauri/src/config.rs` 新增 `model_allowed_by_patterns(patterns, model)` （无可用规则 = 全部保留，空白项忽略，否则任一 `model_pattern_matches` 命中即保留）；`lib.rs::fetch_models` 增 `model_patterns: Option<Vec<String>>` 并在收集 `/models` 时按它过滤（语义与 `ProviderProfile::matches` 一致）； `ipc/config.rs` 与 `plugins/bridge/catalog.rs`（`gen-plugin-catalog.py --emit` 重生）转发新参数。
  - `src/api/config.ts::fetchModels` 增 `modelPatterns`； `SettingsPanel.tsx::handleFetchProviderModels` 传该供应商的匹配规则 （无规则不传 = 全量，主区域「从 API 获取模型」不变），0 命中时不写入 `models` / `model_catalog` 并用现有 `providerError` 显示 `settings.api.providerNoMatch`；i18n en/zh 新增 `providerNoMatch`， `providersHint` 补一句「填了匹配规则时只保留匹配到的模型」。
  - 文档：`docs/agents/change-log.md`。
- **memory**: deterministic recall checkpoint and normative framing pointer ([`32db8e7`](https://github.com/xlbbb-cn/ai-chat/commit/32db8e71e9c626d72e1d8005be50e5cef906b583))
  - `llm_complete.rs` / `llm_complete/context.rs` / `llm_complete/engine.rs`： 压缩后的召回引导从两条条件句改成确定性检查点 （`CONTEXT_COMPRESSION_CHECKPOINT_MARKER` / `..._REQUESTS = 2`， `render_compression_checkpoint(outcome)` 写明存档键 `session-archive-<covered>` 与覆盖数；predictive / reactive / post-response / model-switch 四条路径统一 入队，请求构建时在 step note 之后追加；模型回复带 `history_recall` / `memory` 调用即清除，否则扣预算，耗尽记 `compression checkpoint lapsed`）。 摘要正文后的指针换成一条规范句 `CONTEXT_SUMMARY_VERIFY_NOTE`（lossy → verify， 点名 `history_recall` 的 `recent` / `read` / `grep`）， `render_summary_message_body` 改为 marker + continuation + body + verify， 旧的两条条件句保留为 `extract_summary_body` 的剥离目标。
  - `tools/history_recall.rs` 新增 `recent` 动作（最新 N 条 `#id [role] timestamp` + 一行预览，`before` 向后翻页）；`tools/schema.rs` 同步 `history_recall` / `memory` 的描述与枚举；`tools/memory/handler.rs` 新增 `render_session_list` （session 作用域列出归档的覆盖数、标签与首行预览）； `tools/memory/trace.rs` 新增 `TraceCompression` 与 `TurnTrace.compressions`、 `note_compression*`、`seal_compression_checkpoints`，每次压缩进回合轨迹并记 obey / lapsed，`.data/scripts/compression-checkpoint-stats.cjs` 计算 `obeyed / (obeyed + lapsed)`。
  - 文档：`docs/agents/{architecture.md,turn-policy.md,modules.md,change-log.md}`、 `docs/wiki/{zh,en}/{prompts-and-context.md,memory-todos-and-timers.md,tools-overview.md}`。
- **mcp**: cache MCP tools/list across turns with one startup validation ([`0319e49`](https://github.com/xlbbb-cn/ai-chat/commit/0319e49dfae6e07a2b78bbdca2da89b916c5101b))
  - `src-tauri/src/mcp/cache.rs`（新）+ `state.rs` / `lib.rs` / `mcp/mod.rs`： 新增 `McpToolCache` 与 `AppState.mcp_tool_cache`，按 server id 缓存转换后的 工具清单，用「工作区 + 服务器条目指纹 + `AppState::mcp_revision`」判定有效； 失败结果只复用 `FAILURE_RETRY=10s`。启动预热块在拉起 stdio 之后调用 `warm_tool_cache`，对所有启用 server 并发做一次 live `tools/list` （initialize 握手）校验并回填缓存。
  - `src-tauri/src/mcp/http.rs`：`get_server_tools_in` 先查缓存——命中直接返回， 不握手也不 spawn stdio 进程（stdio 改由首次 `tools/call` 的 `McpSession::ensure` 惰性拉起）；miss 才 live 拉取并回填。 `get_server_tools`（面板 / `mcp_self` 的显式校验路径）保持每次 live 并回填缓存。
  - `src-tauri/src/llm_complete/engine.rs`、`src-tauri/src/agents/helper.rs`： `build_turn_tools` 与 `load_enabled_mcp_tools` 改成 `futures_util::future::join_all` 并发询问所有启用 server，冷 miss 取最慢者 的时间而不是相加。原因：原先每回合请求发出前串行拉 MCP `tools/list` （实测 firecrawl stream-http 3.25–3.77s + playwright stdio npx 冷启动 2.15–3.81s ≈ 5.4–7.6s，DB 里「用户行→首个请求开始」中位 10–12s），是 「首字输出等很久、铅笔动画 4-7s」的主要开销之一；缓存命中后这段等待消失。
  - 文档：`docs/agents/{architecture.md,modules.md,change-log.md}`、 `docs/wiki/{zh,en}/mcp-servers.md` 记录工具清单缓存与启动一次校验的行为。
- **ui**: restore fills and hairlines on the four interaction cards ([`78ec853`](https://github.com/xlbbb-cn/ai-chat/commit/78ec853cc1ff0ec4de901e555d32849906246fd9))
  - 助手流四张交互卡片（思考 / 工作计划 / 工具轮 / 后台工作）加回各自底色、1px 细线 与 4px 圆角（`docs/agents/interface-design.md` PATCH v2.12，反转 v2.9 的 「一步不画框」与 v2.1 的「卡片不用底色」两条）：流仍是一列、顺序不变，正文仍 裸排在画布上，不加 2.5px 左侧色条。
  - `src/App.css` 六组主题×配色块：default 浅色 `--c-card-think` `#F3F1FB`、 `--c-card-tool` `#EEF3FA`，default 深色 `rgba(147,138,246,.10)` / `rgba(120,160,230,.10)`，`--c-card-plan` / `--c-card-bg-task` 各处统一为 `var(--c-accent-soft)` / `var(--c-success-soft)`；cream 与 macaron 保留自身洗色。 四张卡因此彼此可辨、也与画布分开（浅 1.08–1.16:1、深 1.14–1.29:1）。
  - `ChatMessage.css`：`.message-reasoning` 容器加 `--c-card-think` + `--c-reason-image`、 1px `--c-border`、`padding: 6px 10px`、`--r-sm`；`[open] .message-reasoning-summary` 用 `margin: 0 -10px; padding: 0 10px 6px` 把分隔线铺满卡片。 `.message-turn-context` 的 `padding-left` 由 10.5px 改为 11px（1px 边框 + 10px 内边距），让上行标记列与卡片标题列对齐。
  - `TodoList.css` / `ToolCallGroup.css` / `BackgroundTaskGroup.css`：容器加底色 + 1px `--c-border` + `--r-sm` + `overflow: hidden`，10px 内边距放在行上（summary `6px 10px`、计划列表 `4px 10px`、工具列表 `6px 10px 4px`、后台 body `6px 10px 8px`、后台 header `min-height: 34px`），hover 带与展开细线铺满卡片。 `.todo-list-progress` 轨道由 `--c-border`（在着色的计划卡上只有 1.001:1，等于 看不见）改 `color-mix(in srgb, var(--c-card-plan-rule) 20%, transparent)` （浅 1.40 / 深 1.38:1）；`.todo-item` 去掉多余的右侧 4px，hover 带与 summary 同边。
  - 文档：`interface-design.md` 新增 PATCH v2.12 并订正「draw no fill and no outline」 与 turn-context 轴径两处；`change-log.md` 加一行；`docs/wiki/{zh,en}/interface-and-chat.md` 同步卡片描述。
- **ui**: assistant turn as an interleaved flow with accent-tinted interaction headers ([`7d21f26`](https://github.com/xlbbb-cn/ai-chat/commit/7d21f26c19f807d8e7600a126db00d81e5addeef))
  - 助手信息交互区改为按发生顺序排列的一列流（新增 `src/utils/turnFlow.ts`）： 思考过程 → todos → 每轮工具调用（默认折叠、无框）→ 正文 → … → 后台服务； 去掉 toolgroup 框与思考/待办/后台卡片的底色、描边与圆角，四类交互块都对齐 正文文本轴。工具行在开启时打上 `text_at` 锚点（`src/App.tsx` 的 `streamAnchorRef` + `updateActiveAssistantToolCalls`、`src/backgroundTurns.ts` 的 `setToolCalls`，随 `tool_calls` JSON 落库），`groupToolRounds`/`buildTurnFlow` 按锚点切分正文复现交错；无锚点的旧行回退为工具在前、正文在后。
  - 抽出 `src/components/ReplyBody.tsx`：原 `ChatMessage.tsx` 里的命令式正文渲染 （逐块写入、图表/公式挂载、逐字淡入、reply window、写作铅笔）改为每段正文 一个实例，只有 flow 末尾的正文是 live（`liveTextKey` 只认 flow 最后一项且 必须是正文）。写作铅笔恒在流末尾、最新工具轮下方正文的末尾——有 live 正文 时行内挂在正文末，两轮之间由 `FlowWritingTail`（`.message-flow-tail`）兜底。 摘要历史页（`tool_calls_digest`）改为挂载时 `loadRowToolCalls` 拉取真实列表； PDF 导出与「保存全部图」遍历 `flowRef` 里全部 `.message-content`。
  - 思考块与工具调用轮的标题、点阵标记改用主题强调色：`src/App.css` 六组 主题×配色块里 `--c-card-think-rule`、`--c-card-tool-rule` 由各自的字面色改为 `var(--c-accent-text)`（与 `--c-card-plan-rule` 一致，只有后台工作保留 `--c-success`）；`ChatMessage.css` / `ToolCallGroup.css` 仅更新注释，工具种类 glyph 的 `.tool-kind--*` 功能色不变。
  - 修复抽取 `ReplyBody` 时 `rendered` memo 的 plain 分支条件取反 （`if (!plain)` → `if (plain)`）：助手回合曾走 `renderPlainText`（`blocks: null`） 导致模型正文无 markdown / 无图表抽取 / 无逐块写入。
  - 深色下工具轮折叠预览的详情行 `.tool-call-preview-sub`（如 `4 行 · 4.4s`）由 `--c-placeholder` @0.55（≈2.0:1）提升为 `[data-theme="dark"]` 下 `--c-muted` @0.85（默认深色 5.57:1、cream 夜 5.44、macaron 夜 5.16），仍比主预览行 （`--c-muted` 全亮 7.30:1）低一档；浅色保持原样。
  - 测试与文档：新增 `src/utils/turnFlow.test.ts`；`docs/agents/interface-design.md` 新增 PATCH v2.9 / v2.10 / v2.11 并更新 kind mark 与 file map，`docs/agents/modules.md` 补新文件，`docs/wiki/{zh,en}/interface-and-chat.md` 与 `docs/agents/change-log.md` 同步。
- **voice**: six-row tool window and configurable mic toggle ([`a22f537`](https://github.com/xlbbb-cn/ai-chat/commit/a22f537e0ab3fae6a2be840dac14ae6afabeff46))
  - Cap capsule tool/action rows at six (MAX_VOICE_TOOL_ROWS): fixed-height window with smooth scroll pinned to the newest row, top fade mask and per-row fade-in, reduced-motion off; point the row summary at the existing .voice-bar-tool-summary rule (the old detail class had no CSS, so long text wrapped and overlapped the next row) and add stub keys.
  - Add VoiceLoopState.micOff + mic-toggle across every phase: closing stops dictation (local asr::stop drops capture and keeps the worker loaded, system dictation off) and drops asr-text; closing with composer text sends it as the turn from listening or appends it via inject-text during output; paused keeps the field text and resumes with the local prefix; start/stop calls share one promise queue.
  - Add voice_input.toggle_shortcut (default Ctrl+M, empty = disabled, normalised in Rust config): utils/shortcut.ts parse/format/match, a ShortcutRecorder in Settings -> Humanization & Voice, capsule capture-phase keydown handling, i18n hints/badges/placeholders.
  - Tests for the mic-toggle matrix and shortcuts; docs updated (interface design capsule rules, modules map, wiki zh/en, change-log row).
- **voice**: speech barge-in appends input to the running turn ([`1ec90c1`](https://github.com/xlbbb-cn/ai-chat/commit/1ec90c1baad9752c0c1b1afc5f0e4135694c10b3))
  - src/utils/voiceDictation.ts：新增 `inject-input`（thinking/responding 且非空 → state 同引用 + `inject-text` effect，不改 roundId/phase/submittedText）与 `external-turn`（listening/paused → thinking、roundId+1、submittedText 取最新 user 消息 + `schedule-barge-in`）事件；输出期 `wave-click` 无论有无文字都只停止（`interrupt-turn` + `restart-dictation`），`enter-press` 输出期有文字走 `inject-input`、空文本 no-op；`submitTurn` 去掉 `interruptAndSend` 参数，`VoiceEffect` 删 `interrupt-and-submit` 增 `inject-text`；`VoiceTurnProcess` 增 `injections`（取 assistant 消息 `injections`，过滤 `background_result`）。
  - src/components/{VoiceInputBar.tsx,VoiceInputBar.css}：watcher 结算回调改派 `inject-input`；props `onInterruptAndSend` → `onInject`，新增 `pendingInjections`；`inject-text` effect 清空输入框、`watcher.reset()`、本地引擎重发 `start_voice_dictation` 重置 worker round（避免已说的话被重复转写）、`focusDictationField()`、调 `onInject`，不停听写不 disarm；`streaming` 变 true 且 listening/paused 时 `external-turn` adopt（`watcher.lock()`）；`waveAction` 输出期固定 `stopGenerating`、badge 改 `speakToAdd`；过程区顶部渲染 `.voice-bar-injections`（已送达 + `app.injections.queued` 未送达），加对应 CSS。
  - src/App.tsx：`appendInjection` 抽出 `injectText(text)` 共用，新增 `handleVoiceInject(text)`（`driverVisible` 走 `visibleDriver.inject`，否则 `injectText`），删 `handleVoiceInterruptAndSend`，向 `VoiceInputBar` 传 `onInject` / `pendingInjections`。
  - src/i18n/messages/{zh-CN,en}.ts：删 `interruptSend`/`interruptListen`，`bargeInPlaceholder` 改追加文案，`speakToInterrupt` → `speakToAdd`。
  - src/voiceDictation.test.ts、docs/agents/{interface-design,modules,change-log}.md：同步行为与文档。
- **voice**: continuous conversation setting, model-loading status and settled barge-in ([`9841a7f`](https://github.com/xlbbb-cn/ai-chat/commit/9841a7fc2ed17bb1b263961da27999efb620faeb))
  - src-tauri/src/{asr/mod.rs,asr/engine.rs,tts/mod.rs,tts/engine.rs,events.rs}：消除 4 条 dead_code 警告（删 `ModelPaths`，`ensure_installed` 直接返回模型目录；`asr`/`tts` 的 `model_status` 改用 `speech_env::venv_ready`；删除未用的 `TTS_REPO`/`CODEC_REPO`）；新增 `asr-state`（initializing→ready）与 `tts-state`（loading→ready）事件（事件表 58→60），供胶囊在模型加载期显示「初始化中」。
  - src/components/{VoiceInputBar.tsx,VoiceInputBar.css,SettingsPanel.tsx}、src/utils/voiceDictation.ts、src/{types,api,i18n}：设置→拟人化和语音新增「连续对话」复选框（`voice_input.continuous`，默认开，胶囊底部药丸经 `patchConfigSave` 回写同一字段）；`wave-click` 空文本暂停/恢复保留 `state.continuous`，修复关闭后继续对话又自动连听；`.voice-bar-thinking-body` 折叠为 2 行（`max-height: 38px; overflow: hidden`，仍钉在最新思考尾行）；打断改为「>1 speech token 且 2s 无新文字 → 视为新信息 → `wave-click`+`interrupt-and-submit`」，删除 `barge-in-speech`/`arm-after-barge-in`；`auto_speak` 开启时输出阶段不再开麦做 barge-in（`schedule-barge-in` 跳过、输出期提前返回、中途打开播报先关麦），避免 TTS 外放进入 ASR；回答收尾时保留正在听写的 live 轮交给停顿发送器。
  - src/App.tsx：语音模式默认沿用当前会话（仅空首页新建会话）；`handleVoiceSendUser` 在复用会话仍在回答时先 `stopStreaming` 再发送，避免被流式守卫丢弃。
  - .gitignore：忽略 `**/__pycache__/**`。
  - docs/{agents/{change-log,interface-design,modules}.md,wiki/{zh,en}/interface-and-chat.md}：同步上述行为与事件（语音胶囊初始化状态、连续对话设置、思考正文 2 行、打断结算规则、TTS 与 ASR 隔离）。
- **voice**: local MOSS-TTS-Nano replies and Python-env SenseVoice ASR ([`c4672e6`](https://github.com/xlbbb-cn/ai-chat/commit/c4672e6db72ae62e449ce39352a03f276daf147d))
  - 本地语音听写 ASR 从进程内 sherpa-onnx Rust crate 改为共享 APP_RUN_ENV（py313）上的 Python sherpa-onnx==2.0.4 worker，保留 Rust cpal 麦克风采集与 16kHz 重采样，新增 reset-ok 重置握手与代次丢弃防积压。
  - 新增 speech_env 自动部署共享 Python 环境（按需创建 py313 venv、uv pip 安装依赖并合并写 ready.json）与 speech_ipc 二进制帧子进程通信；Cargo 移除 sherpa-onnx 静态库依赖。
  - 接入 MOSS-TTS-Nano ONNX CPU（官方 OrtCpuRuntime，不依赖 PyTorch）：18 个内置音色、模型按需下载到 env/tts-models、常驻 worker 与快速取消；WAV 原始字节经 IPC 返回前端。
  - 顶部语音胶囊新增 speaking 阶段与按句流式播报流水线（播报期间暂停收音、播完恢复连续聆听），页脚新增语音播报开关与重播按钮；设置页新增语音播报卡片（自动播报默认关、默认音色 Junhao）。
  - 5 个 tts_* 命令加入桥接 HARD_DENY，补齐中英文案与文档、变更日志。
- **voice**: 语音发起回合默认拟人+短回复；拟人并入「拟人化和语音」；高级与运行合并 ([`988641c`](https://github.com/xlbbb-cn/ai-chat/commit/988641c90ca5f19539b5b337362b7afca85c5a49))
  - `chat_completion` 新参数 `voice_input`（wire `voiceInput`）读成 `from_voice`：冻结的 config 上置 `voice.enabled = true`，`build_initial_messages` 把 `prompt::voice_turn_note` 推进每轮提示词尾部（不进系统提示，前缀缓存不变）；bridge `chat.rs` 补 `None`，`catalog.rs` 由 `gen-plugin-catalog.py --emit` 重生
  - 前端 `chatCompletion(..., voiceInput)`；`App.tsx` 的 `sendMessage` 传 `isVoiceUser`
  - 设置：拟人块从系统消息搬到「拟人化和语音」分区（键 `settings.system.voice*` / `soul*` → `settings.voice.*`），分区更名为「拟人化和语音」/ “Humanization & Voice”
  - 设置：「运行」整节并入折叠的「高级与运行」/ “Advanced & Run”（`SETTINGS_SECTIONS` 去掉 `run`）
  - 文档：`turn-policy.md` 补 voice-turn 默认规则，全站分区名统一
- **voice**: 语音胶囊改用进程内 SenseVoice（sherpa-onnx），模型按需下载到 env/asr ([`1d586b1`](https://github.com/xlbbb-cn/ai-chat/commit/1d586b18b94e3ba0c27db22e1b936e1e24bbbda0))
  - 新增 src-tauri/src/asr/（mod.rs 模型表与 <app_data>/env/asr 路径、download.rs 官方地址流式下载 + .part 校验、engine.rs 单线程 cpal + Silero VAD + SenseVoice 伪流式）；事件 asr-text / asr-error / asr-model-progress；ipc/asr.rs（asr_model_status / asr_download_model）
  - AppConfig.voice_input（enabled / engine local|system / language / use_itn / num_threads）；voice_input.rs 按引擎派发 start_voice_dictation / stop_voice_dictation，exit 时 asr::shutdown
  - 噪声过滤：NOISE_FLOOR_RMS 静音门 + VAD 阈值 0.6 + meaningful_chars 丢纯标点解码；前端 isBargeInWorthy（interim ≥3 语音字符、VAD 终段 ≥1）才允许打断
  - 回答完成后保留思考/工具/正文面板直到下次提交（turn-finished 不清空 submittedText）
  - Settings 新增独立「语音」分区 + 语音总开关：关闭隐藏标题栏麦克风入口（App 不再传 onStartVoice，enter_voice_bar / start_dictation 拒绝）
  - plugin bridge catalog：7 个语音命令进 DENY 并 --emit 重新生成；修复上一提交遗留的 tsc 错误（重复 streamingRef、未使用 thinkingEnter）
  - 文档：change-log / interface-design / modules / architecture / tech-stack / wiki en+zh
- **ui**: 标题栏语音输入——主窗口缩为顶部听写胶囊并调用系统听写 ([`015501e`](https://github.com/xlbbb-cn/ai-chat/commit/015501e01e51fa8a9b4689dfad7d3f77be0bd5ae))
- **tool**: 增加mbus 在会话之间 ([`1feac98`](https://github.com/xlbbb-cn/ai-chat/commit/1feac985b8edae571637ef970c6b95c8b7ac5716))

### 修复

- **ci**: install libasound2-dev for the cpal microphone on Linux ([`b96cb0d`](https://github.com/xlbbb-cn/ai-chat/commit/b96cb0d5834460ddd705d15b26ed9fe94fa6e603))
  - release.yml / ci.yml 的 apt 依赖表补 libasound2-dev：本地语音采集的 cpal 走 alsa-sys，缺 ALSA 头文件时 Linux 在 Build installers 早期编译失败。

### 重构

- **voice**: remove MOSS-TTS-Nano speech playback ([`3509ead`](https://github.com/xlbbb-cn/ai-chat/commit/3509ead098d2c65892434b520a3690170ffd1d85))
  - Rust：删除 `src-tauri/src/tts/` 整模块（`mod.rs`/`engine.rs`/`download.rs`/`worker.py`/`ort_cpu_runtime.py`/`tts_robust_normalizer_single_script.py`/`NOTICE.md`）与 `src-tauri/src/ipc/tts.rs`；`lib.rs` 去掉 `mod tts;` 和 5 个 `ipc::tts::*` handler 注册；`config.rs` 删 `VoiceTtsConfig`、`voice_tts` 字段与默认值（旧 config.json 的 `voice_tts` 由 serde 忽略）；`events.rs` 删 `TTS_MODEL_PROGRESS`/`TTS_STATE`/`TtsModelProgress`/`TtsState`，名称表 60→58（`SPEECH_ENV_PROGRESS` 留给 ASR）；`speech_env.rs` 的 `VOICE_PACKAGES` 去掉 TTS 专用的 `onnxruntime`/`sentencepiece`，import 自检与 ready 行改为 `sherpa-onnx 2.0.4, numpy`；`speech_ipc.rs` 删 TTS 专用的 `stdin_handle`/`send_shared` 并清掉 TTS 注释；`plugins/bridge/catalog.rs` 由 `scripts/gen-plugin-catalog.py --emit` 重新生成（正好少 5 个 `tts_*`）；`Cargo.toml` 注释同步。
  - 前端：删 `src/api/tts.ts`、`src/utils/ttsPlayer.ts`、`src/utils/ttsText.ts`、`src/ttsText.test.ts`；`api.ts` 去掉 tts 导出，`api/voiceInput.ts` 承接 `onSpeechEnvProgress`（ASR 依赖安装进度仍用）；`types/config.ts`、`types/voice.ts` 删 TTS 类型与 `voice_tts`；`voiceDictation.ts` 删 `speaking` 阶段/`speech-finished`/`turn-finished.hasSpeech`/`VOICE_SPEECH_TAIL_DELAY_MS`，`isModelInitializing` 改 `(phase, asrInitializing)`；`VoiceInputBar.tsx` 删整条 TTS 流水线与「语音播报」「重播回答」按钮，并撤掉为 TTS 加的 barge-in 守卫（输出期始终按 >1 token + 2 s 结算打断）；`SettingsPanel.tsx` 删「语音播报（MOSS-TTS-Nano）」设置块与 TTS 订阅（保留 `envStage` 给 ASR 下载）；`VoiceInputBar.css` 删 `.voice-bar-tts-setup`；i18n 中英删 TTS 文案；`voiceDictation.test.ts` 同步。
  - 文档：`docs/agents/interface-design.md` 删 Spoken replies 整条并更新 Listening / Continuous 段；`modules.md`、`tech-stack.md`、`architecture.md` 删 TTS 条目/段落并注明 Python 环境改为 ASR 专用；`change-log.md` 顶部加一行。已下载的 `env/tts-models/` 不自动删（可手删）。

### 文档

- **wiki**: list libasound2-dev in the Linux build prerequisites ([`6fa8b5c`](https://github.com/xlbbb-cn/ai-chat/commit/6fa8b5c40f620ccaf0bc2e6a4cdb983685842836))
  - en/zh 的 installation-and-build 补上 libasound2-dev 及一句说明（cpal 需要的 ALSA 头文件）。
- **wiki**: stamp the site at v3.17.3 ([`503955b`](https://github.com/xlbbb-cn/ai-chat/commit/503955b4d0a9cc090aaf25d310943fff3d70480e))

### 杂项

- bump version to 3.17.3 ([`f0567a4`](https://github.com/xlbbb-cn/ai-chat/commit/f0567a4438990e29f375cfed3d886d9eb7027084))

**完整对比**：[v3.17.2...v3.17.3](https://github.com/xlbbb-cn/ai-chat/compare/v3.17.2...v3.17.3)

## [v3.17.2](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.17.2) — 2026-12-26

### 修复

- **ui**: keep the model picker opaque over the transcript ([`8ac0314`](https://github.com/xlbbb-cn/ai-chat/commit/8ac031439361fbd0fe50cdb48250dfbefbaacf21))

### 杂项

- bump version to 3.17.2 ([`e90b4c1`](https://github.com/xlbbb-cn/ai-chat/commit/e90b4c1c32f335f785d1b822ab7a6b126d3534d1))

**完整对比**：[v3.17.1...v3.17.2](https://github.com/xlbbb-cn/ai-chat/compare/v3.17.1...v3.17.2)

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
