# Changelog

本文件由 `scripts/gen-changelog.cjs` 从两个 tag 之间的提交信息生成，请勿手工编辑：

```bash
npm run changelog -- --from <上一个 tag> --to <本次 tag> --details --write
```

条目按 Conventional Commits 的类型分组，作用域加粗；工作区里提交标题是英文、正文是中文，
所以带 `--details` 时是中英对照。

只保留最近 20 个版本；更早的版本见 [Releases](https://github.com/xlbbb-cn/ai-chat/releases)。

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

## [v3.15.1](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.15.1) — 2026-12-11

### 新增

- **tools**: prefer the @@ line number in file_actions patch, warn on large drift ([`3c4673a`](https://github.com/xlbbb-cn/ai-chat/commit/3c4673a3a43c08ff0ea50ba7ce3609bc8daff708))
- **ui**: list only the catalogue depths in the thinking-depth picker ([`991ba89`](https://github.com/xlbbb-cn/ai-chat/commit/991ba89fc7d70500fbfcc57e6fddbd1df030fcb0))
  - 思考强度下拉框只列出当前模型目录（model-meta.json）实际声明的档位，不再显示灰掉的不可用行；"默认"行始终保留
  - reasoningDepthSupport 改为逐档判断：low 接受 low/minimal，max 接受 max/xhigh，medium / high 需目录明确列出，off 需要 none 且模型允许关闭思考；目录不认识的模型保持全量开放，toggle 模型仍只给开关
  - App.tsx 按 depthSupport 过滤选项；存储的档位没有对应行时（切换模型、或配置里存的是 minimal / xhigh）触发器回退显示"默认"，请求仍按原值发送、由后端就近换算
  - i18n：reasoningDepthTitle 改为"仅列出该模型支持的档位"（中英同步），删除随灰行一起失效的 reasoningOffUnsupported
  - types/models.ts 修正指向不存在的 reasoningDepthOptions 的注释；docs/agents/architecture.md 同步新规则；AGENTS.md 记录变更
  - 新增 src/utils/modelMetadata.test.ts（6 个用例）：缺档位、minimal→low、xhigh→max、Off 的三种条件、toggle 模型、未知模型全量
- **llm**: drive thinking depth from the embedded model catalogue ([`64a5271`](https://github.com/xlbbb-cn/ai-chat/commit/64a52712e4811645d812b2bb77aa3a5e5b4142d5))
  - `src-tauri/gen/llm_meta/model-meta.json`（474 个模型，由 `scripts/gen-model-meta.py` 生成）用 `include_str!` 编译进程序， 运行时不联网；`ModelMetadata` 映射目录的全部字段（思考档位、 是否可关闭、思考模式、默认档位、价格、发布日期、知识截止等）。
  - `llm_client.rs` 按模型列出的档位换算用户选择（`adapt_to_catalog` / `thinking_request`），删除厂商映射表和硬编码的不可关闭名单。 修掉两个真实问题：模型缺「低」时换算结果可能变成关闭思考； 模型同时列出 `low` 和 `minimal` 时总是发送 `low`。
  - 前端思考深度下拉对不可关闭的模型禁用「关闭」并给出提示； 同名条目取档位最全的一条，与后端一致。
  - 仅剩两处仍按厂商名判断（目录里没有对应信息）：Qwen 额外发送 `enable_thinking`，Kimi 的 `max_tokens` 不低于 16000 且不发 `temperature`。
  - 文档同步：AGENTS、架构说明、wiki 中英文、隐私政策（目录随应用 内置，不再查询 models.dev / OpenRouter / llm-metadata）。
- **llm**: adapt thinking depth to each provider; drop two unused assets ([`a99cca3`](https://github.com/xlbbb-cn/ai-chat/commit/a99cca3fad73127eefdf3f04d21611e7a15686d6))
- **plugins**: page the bridged history reads and redact the MCP registry ([`c2d8ba6`](https://github.com/xlbbb-cn/ai-chat/commit/c2d8ba633ea4c15623e8624b5c93a83716de3a8e))
- **plugins**: ui.open_session / ui.open_panel / ui.toast verbs and a live view for plugin turns ([`5c11d30`](https://github.com/xlbbb-cn/ai-chat/commit/5c11d30e2a05a770f0b5ef433a36fb6afa004ec1))
- **plugins**: show the bridge policy as capabilities and attach session_id to chat events ([`869ccb3`](https://github.com/xlbbb-cn/ai-chat/commit/869ccb3350d85310e612dcc43c665d72722d2669))
  - chat-token / chat-done / chat-error / chat-retry now carry the session_id they belong to (omitted when unknown), so a subscriber can tell which conversation a token or a finished turn belongs to.
  - MethodInfo gains a Category (bridge / chat / turn / workspace / ui / config / other); ipc.status adds a grouped capabilities view next to methods, and the read-only command list_ipc_capabilities exposes the table to the manager window.
  - The IPC editor in the plugin manager draws the table as grouped checkboxes with read/write/turn badges (turn verbs granted while 	urns is off are marked); the textarea remains the source of truth and still accepts prefix entries.
  - After an import, the notice lists the categories the imported manifest's policy reaches and highlights when it can start turns.

### 修复

- **util**: make walk_files test compare platform path separators ([`09a6e6d`](https://github.com/xlbbb-cn/ai-chat/commit/09a6e6d31a8e75821818c916b8ea00e39f1b24ba))

### 重构

- **tools**: drop the read gate and STALE WRITE check from file_actions patch ([`57bdb82`](https://github.com/xlbbb-cn/ai-chat/commit/57bdb82f10d38cd66b7cc6788de8b3c8e264f951))
  - file_locks: 新增 `with_path_lock_as`；`guarded` 增加 `check_stale` 参数，其他调用方传 true
  - file_actions: patch 分支删除 `has_read_as` 检查，改用 `with_path_lock_as`
  - schema: patch 参数说明不再写 "Re-read first"，改为区间读即可
  - 新增测试 `path_lock_skips_the_staleness_check_but_write_keeps_it`
  - AGENTS.md 记录变更
- **models**: move the embedded model catalogue from gen/llm_meta to src-tauri/llm_meta ([`0c0488b`](https://github.com/xlbbb-cn/ai-chat/commit/0c0488b4d230402537ef7e57873b20c089d1861b))
  - src-tauri/gen/llm_meta 整体 git mv 到 src-tauri/llm_meta（model-meta.json、README.md，历史保留），gen/ 回到只放 Tauri 自动生成的 schemas/
  - model_metadata.rs 的 include_str! 改读 ../llm_meta/model-meta.json，注释与 expect 消息同步
  - scripts/gen-model-meta.py 的默认输出路径与帮助文本指向新位置
  - src-tauri/.gitignore 删除 llm_meta 的忽略/放行规则，目录整体纳入版本控制
  - README、config.example.md、docs/agents、docs/wiki 中英文、前端三处注释里的路径跟随（两份框线图补空格保持对齐）
  - AGENTS.md 变更日志新增一行

### 杂项

- bump version to 3.15.1 ([`544e96b`](https://github.com/xlbbb-cn/ai-chat/commit/544e96b36764473efef92b637bb87187517d6ff3))
- **catalog**: remove the unused model-catalog crate and its Pages job ([`ca864ea`](https://github.com/xlbbb-cn/ai-chat/commit/ca864eaca19f92e2e41cad0217f1bd1333915523))

### 其它

- feat(llm meta) gen file ([`375049a`](https://github.com/xlbbb-cn/ai-chat/commit/375049a89eaa34d33e78d386946846d94d1d8f03))

**完整对比**：[v3.15.0...v3.15.1](https://github.com/xlbbb-cn/ai-chat/compare/v3.15.0...v3.15.1)

## [v3.15.0](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.15.0) — 2026-12-10

### 新增

- **toolbar**: show the running-session count on the History button ([`799a0e3`](https://github.com/xlbbb-cn/ai-chat/commit/799a0e3eec9f8d8792149daa1a93de8e411f44fa))

### 修复

- **window**: gate the WINDOW_CORNER_RADIUS re-export on macOS ([`98d5b71`](https://github.com/xlbbb-cn/ai-chat/commit/98d5b718c8462e599e676a05297f3dd0dd06e2e5))
  - `window::WINDOW_CORNER_RADIUS` 只在 macOS 下定义（`window.rs`），而 `lib.rs` 无条件 `pub(crate) use` 它，非 macOS 平台会因符号不存在而编译失败
  - 唯一读取方是 `notify.rs` 里 macOS 分支的 `apply_vibrancy`，所以把 re-export 放进同一个 `#[cfg(target_os = "macos")]`，Windows/Linux 不再引用一个不存在的常量
- **tools**: serve shutdown counts a zombie as exited on macOS ([`6a17d5a`](https://github.com/xlbbb-cn/ai-chat/commit/6a17d5a119cdad9f63d83dafbc327e5c5cc8b6ed))
  - 新增 `#[cfg(target_os = "macos")]` 的 `pid_gone`：用 `sysctl(CTL_KERN, KERN_PROC, KERN_PROC_PID, pid)` 读 `p_stat`，`SZOMB` 和 `p_pid == 0`（无此进程）都算作已退出，语义与 Linux 的 `/proc` 分支对齐。 sysctl 被拒（sandbox / EPERM）时降级回 `kill(pid, 0)`，只会在"仍存活"方向 误判，是安全侧。
  - libc 在 macOS 上不导出 `kinfo_proc`，故以 `#[repr(C)]` 手写前 44 字节，并用 const 断言钉死 `size_of == 648` 与 `_p_flag`/`p_stat`/`p_pid` 的偏移：SDK 布局一变即编译失败，而不是运行时静默读错字段。
  - 新增 `pid_gone_distinguishes_dead_live_and_zombie`：已 wait 回收 = gone、 运行中 = not gone、kill 后故意不 wait 制造的僵尸 = gone，把"僵尸即已退出" 这个契约写进测试，因为它直接决定关闭是立刻返回还是空转 3 秒。

### 重构

- modularize and decouple across backend and frontend ([`1acb99e`](https://github.com/xlbbb-cn/ai-chat/commit/1acb99ee30b6b351e77bfdcc96ed54aa190cd77d))
  - util::walk_files replaces experience.rs local recursion
  - db/history: delete_history no longer imports tools; timer cancel moved to ipc/history via after_rows_deleted callback
  - tools/memory.rs (6927) -> tools/memory/{mod,entry,load,hint,write,consolidate,sweep,handler,panel}.rs
  - lib.rs (3568) -> 2024 + config.rs / state.rs / window.rs, items re-exported at crate root so crate::X paths are unchanged
  - mcp.rs (2973) -> mcp/{mod,types,config,stdio,http,tools}.rs
  - plugins/bridge.rs (2016) -> bridge/{mod,policy,args,chat}.rs
  - App.tsx (7847) -> ~7445: theme DOM helpers to utils/theme.ts; useMentionPopup (three mention popups), useStartupVeil extracted
  - api.ts / types.ts split into per-domain files with re-export barrels
  - ChatMessage.tsx (2194) -> 1267: markdown/highlights/stream helpers to utils/message*.ts
  - SettingsPanel.tsx (2078) -> 1894: pure helpers to utils/settingsTheme.ts, settingsModels.ts
  - i18n: remove zh-TW locale
  - scripts/gen-changelog.cjs keeps latest 20 versions (--keep)
  - docs/agents/turn-policy.md holds turn-guard rules; modules.md is layout index only
  - AGENTS.md change log and layout updated

### 文档

- **agents**: add the domain-module guide for industry extensions ([`10437d6`](https://github.com/xlbbb-cn/ai-chat/commit/10437d6ecda232f7b3027242ea6965185232fb25))
- **agents**: record that the tools::serve failure is fixed ([`06baaed`](https://github.com/xlbbb-cn/ai-chat/commit/06baaed0a2fcaa5cde230b86456ce8725c476fba))

### 杂项

- bump version to 3.15.0 ([`22f9f56`](https://github.com/xlbbb-cn/ai-chat/commit/22f9f5695feb4017aa2a6a772182ad4de5067490))

**完整对比**：[v3.14.4...v3.15.0](https://github.com/xlbbb-cn/ai-chat/compare/v3.14.4...v3.15.0)

## [v3.14.4](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.14.4) — 2026-12-10

### 新增

- **plugins**: export report dialog and off-main-thread package import/export ([`2db64ea`](https://github.com/xlbbb-cn/ai-chat/commit/2db64ea1db1964a77001971c71ee10dd898fee99))
- **i18n**: shorter todo description, drop the plugin-system hint ([`f835c73`](https://github.com/xlbbb-cn/ai-chat/commit/f835c735ee23a52e8f8f764e78649c8663703180))
- **tools**: compact plugin row in the tools sidebar ([`1be0af5`](https://github.com/xlbbb-cn/ai-chat/commit/1be0af5171929145d6a5d4f75fbb4e8607b71d89))
- **agents**: `agent_admin` follows self-evolution mode alone, not the sub-agent switch ([`06fa9c3`](https://github.com/xlbbb-cn/ai-chat/commit/06fa9c3ce9d82b01acea1ae3434a1dd7e2a910e3))
  - 下发（`engine.rs::build_turn_tools`）与派发（`tool_call.rs`）的门控从 `subagents_enabled && self_evolution_mode` 收成只看自进化，统一走新增的 `tools::agent_admin::is_available`；拒绝文案同步。
  - `create-subagent` 手册的指针公告同样只跟自进化走，不再依赖子智能体开关。
  - `call_subagent` 的门控保持不变：开关关着时新建的智能体只进入花名册， 本会话里不能被委派；打开开关后即可选中。工具描述里点明这一句。
  - `build_turn_tools` 的 `subagents_enabled` 参数因此再无读者，连同两个调用点 一起删除（`enabled_agents` 已表达「开关开且花名册非空」）。
  - 测试：`agent_admin` 增加门控用例（自进化关→不下发，开→下发）。
  - 文档：`docs/agents/modules.md`、wiki 中英 `sub-agents.md` 同步。
- **agents**: self-evolution creates llm/cli/cloud sub-agents, manual included ([`e114340`](https://github.com/xlbbb-cn/ai-chat/commit/e11434079b54afafc211d747d980da260461fe83))
  - `agent_admin`（自进化 + 子智能体系统开着时的第三个工具，与 `memory`、`mcp_self` 并列） 现在真的能建出智能体：`SubAgent::id` 补上 `#[serde(default)]`，手册写的「省略 `id` 即 创建」不再在反序列化就报 `missing field 'id'`；id 仍由 core 派生（`llm` 取 `custom/<slug>`，`cli` / `cloud` 取 UUID）。
  - 广播条件从 `!enabled_agents.is_empty() && self_evolution_mode` 改成 `subagents_enabled && self_evolution_mode`：一个 agent 都没有时也能创建第一个，不再出现 「指针公告了手册、工具却不在列表里」的死锁；`call_subagent` 依旧按 roster 判。
  - `save` 加整体替换守卫：更新已有 `id` 时缺 `system_prompt` / `cli.command` / `cloud.endpoint` 直接拒绝且不落盘，避免静默清空别人的字段；`list` 每行补 `command:` / `endpoint:` / `approval:`，让模型能自检写对了没有；回执改准——新 agent 从**下一条消息** 起可委派（一轮对话只在开始时解析一次 roster，原来的「本轮下一个请求」是错的）。
  - `create-subagent` 手册重写到与 `create-mcp-server` 同级（160 行）：类型选择表、`agent` 通用字段表、`llm` / `cli` / `cloud` 三张字段表（含 `cli.default_timeout_seconds`、 `cloud.poll_*` 全部项与默认值）、三段可照抄的 JSON 示例（cli argv 模板、cloud 单响应、 cloud 异步轮询）、模板占位符与保留键、常见错误串。种子文件仍由 `manuals.rs` 按指纹刷新， 旧版留 `.bak.n`。
  - 测试：`agents/tests.rs` 12 个用例（不带 `id` 创建 `cli`/`cloud`、空 command / endpoint 拒绝且不写文件、`llm` 定义落盘并派生 `custom/code-reviewer`、类型不可改、按 id 更新不重复、 library 文件不可删），`manuals.rs` 增加手册覆盖面与字节稳定性用例。
  - 文档：`docs/agents/modules.md` 补 `agent_admin` 条目（唯一写 roster 的工具、双开关门禁、 `require_read` 门禁、`id` 的 serde default、整体替换语义）；wiki 中英 `sub-agents.md` 新增「让智能体自己创建子智能体（自进化模式）」一节。
- **plugins**: import prepares the runtime and export names what stayed behind ([`4b0e840`](https://github.com/xlbbb-cn/ai-chat/commit/4b0e840bc26b9693e3296281dea2522f5d12b868))
  - `import_plugin_package` 在文件落位后再跑一遍与 spawn 相同的运行环境检查 （`plugins/runtime.rs::prepare`）：manifest 指定的解释器经 app-data 工具目录解析， 再把文件夹声明的依赖装上——`requirements.txt` 用 `uv` 进挂载的 venv， `package.json` 的 `dependencies` 用 `npm install --omit=dev`。结果写进 `PluginImportReport.runtime`（`{lines, problems}`）；没有 app-data 环境时该字段为 `null`，保持旧的「只落文件」行为。
  - 导入前正在运行的插件只有 `problems` 为空时才重新启动；否则文件留在原处、实例保持 停止，管理面板把每一条问题（各自带着修复命令）作为错误提示列出。缺运行环境不回滚： 插件是装上了，只是还不能启动。
  - 导出报告新增 `skipped_names`：未随包导出的隐藏文件、`*.bak.*` 与符号链接按相对路径 列出（目录以 `/` 结尾），`node_modules` 等依赖目录仍只计入 `skipped` 计数。
  - 插件管理器：导入按钮改成「正在导入并安装依赖…」，导入后按 `runtime` 报「运行环境 就绪」或逐条列出问题；导出提示未随包导出的文件，其中含 `.env` 时明说导入方需自行 填写这些值。
  - i18n en / zh-CN / zh-TW 同步；`prompt.rs`（技能文档里「导入即准备环境」一句）、 `docs/agents/architecture.md` 与 `src/types.ts` 的 `PluginRuntimeReport` 一并更新， 并补上导出符号链接命名、导入报告 runtime 槽位、runtime 序列化三个用例。
- **plugins**: the settings page is a form, not a schema dump ([`fd5130e`](https://github.com/xlbbb-cn/ai-chat/commit/fd5130ec4680843197f55d832d42a2dacece910c))
  - 新增 6 种字段类型：`list`（标签编辑器）、`keyvalue`（名/值成对行）、 `multiselect`、`url`、`color`、`code`。`coerce` 逐一对齐：`list` / `multiselect` 也接受 `a, b` 这样的手写文本并去空去重，`keyvalue` 键必须唯一、按名排序落盘， `color` 归一成 `#rrggbb`（`#abc` 展开），`url` 只收 http(s)。同时新增 `presentation`（dropdown / segmented / slider / textarea / file / directory， 未知值归一成空串而不是让整个 schema 报废）、`span`、`max_items`，以及分区的 `columns` / `collapsed` / `note`。
  - 控件回到设计系统：布尔改成 36×20 的 `.toggle-switch`，枚举 ≤3 项走选项条、 更多走 `Dropdown`（不再用原生 `<select>`），`path` 真正接上文件/文件夹选择器 与「在文件管理器中显示」，`secret` 补眼睛、清除，并在清空时明说「保存后将删除」。 字段的 `default` 首次下发到窗口，`FormField.default` 对 `secret` 恒为 null —— schema 里写的凭据不进前端。
  - 编辑体验：脏态吸底栏（`N 项未保存的更改`、放弃改动、Ctrl/Cmd+S）、单字段恢复 默认、分区折叠、两列网格、保存失败滚到第一个出错字段。`src/pluginForm.ts` 是 Rust `coerce` 的前端镜像，边打边报，`npm test` 里 18 个用例守着两边同判。
  - 吸底栏是一条带，不是一张卡：`margin: 16px -22px 0` 通栏，面板让出自身底部内边距 （sticky 元素进不去滚动容器的 padding，那 28px 正是它「浮」起来的空隙），并留 8px 垂直呼吸；总线消息流标题收成 32px 折叠行，选择记在 `localStorage`。
  - 文档：`architecture.md`、`modules.md`、`interface-design.md`（新增 PATCH v2.5） 与 wiki 中英 `plugins.md` 的字段类型表都已同步；参考插件 `echo` 的 `config.schema.yaml` 加了一段默认折叠的 Field showcase，每种控件各一行，由 `the_reference_plugin_s_schema_still_loads` 守着不漂。
- **plugins**: the app hosts service plugins and injects the bus endpoint ([`02e9498`](https://github.com/xlbbb-cn/ai-chat/commit/02e9498117828de236a4d16170c37d9fc0b148b7))
  - service 插件新增 `managed: true`：进程由宿主启动（`instances` 个），端点通过 `PLUGIN_LINK_ADDRESS` / `PLUGIN_LINK_TOKEN` 交棒；15 秒内没拨入即判定启动失败并 杀掉子进程，报错点名这两个变量。`stop`、禁用、切换工作区与应用退出都连同进程树 一起回收（`PluginHost::managed_children`），spawn/both 的子进程同样拿到端点变量。 `transport: "both"` 配 `managed` 在加载时被拒，不会被悄悄当成 spawn。
  - 插件管理器不再常驻展示服务接入点与令牌，改为工具栏最左的「复制端点信息」 （内容与 `plugin.json` 的约定同形），服务型插件行加「宿主启动」徽章；帮助页第 4 节 改写为「宿主托管 / 外部守护」两条路径。
  - 插件系统开关从「设置 → 运行」移到工具侧边栏底部并即时落盘，`plugins_enabled` 加入 `CONFIG_FIELDS_OWNED_ELSEWHERE`，设置保存不再回滚它；设置里留一行指向说明。
  - 新增插件测试：`managed` 校验、环境变量注入、以及真起 Node 服务进程拨入 → 收编两个实例 → 走 socket 调用 → `stop` 回收进程的端到端用例。
  - 同步 `prompt.rs`、`docs/agents/architecture.md`、`docs/agents/modules.md` 与 wiki 的 en/zh（plugins、tools-overview、configuration-and-backup、workspace-and-data）。

### 修复

- **plugins**: the package symlink test compiles on Unix ([`7e11708`](https://github.com/xlbbb-cn/ai-chat/commit/7e1170885a1928f7af91c6742fceea8d661dd89b))
- **mcp**: the pre-flight command check looks where the spawn actually looks ([`0b1b24c`](https://github.com/xlbbb-cn/ai-chat/commit/0b1b24ce37853f3611cdbba1a035f7de6ffe5b30))
- **tools**: file content is the stale-write witness; one atomic write path ([`cf12dcc`](https://github.com/xlbbb-cn/ai-chat/commit/cf12dccac887faa11c2957b81e01a5eb56527738))
  - file_locks: ReadStamp and PathRecord.last_write carry a content fingerprint; stale_reason now asks (1) has the writer read this file and (2) does its read-time fingerprint match the disk, independent of the in-memory registry (survives app restart). WriterId{session,mission} keeps sub-agents of one session from overwriting each other.
  - file_actions: `write` over an existing file requires a prior read (same 40-line preview refusal as `patch`); read stamps are taken only after a successful full read; a refused patch no longer counts as a read.
  - workspace::write_atomic: temp file + rename, shared by file_actions, memory, todos, agents/files, skill_admin, mcp_self, figures and write_soul (drops two private copies).
  - docs/agents/modules.md 42-43 updated; session_activity no longer claims run_shell is a blind spot for the next write.
- **plugins**: plugin-manager window trace goes to the app log, not a temp file ([`ec21c9d`](https://github.com/xlbbb-cn/ai-chat/commit/ec21c9d9406424ac470ca5dab7f268feaf6f574b))
- **tools**: one lock key for the verbatim and the plain spelling of a file ([`d18e416`](https://github.com/xlbbb-cn/ai-chat/commit/d18e4164380340ff2ad41efe737000a1ecc647f0))
- **tools**: read the manual gate's lock registry from AppState, not the app ([`f645da4`](https://github.com/xlbbb-cn/ai-chat/commit/f645da4f8e1d3adbe5fe048765772ca2a488810b))
  - 两处门禁改为从已持有的 `AppState.file_locks` 取注册表
  - 新增源码扫描测试，禁止代码行再出现 `state::<…FileLockRegistry>`

### 性能

- **start**: drop the double-helix field from the boot veil ([`4400bd2`](https://github.com/xlbbb-cn/ai-chat/commit/4400bd2f0d00d611eae03a8fa057fb392cc3f6a5))

### 杂项

- bump the manifests to 3.14.4 ([`69f3426`](https://github.com/xlbbb-cn/ai-chat/commit/69f34261dac3a1b4dff349e2d272d430ad152a34))

**完整对比**：[v3.14.3...v3.14.4](https://github.com/xlbbb-cn/ai-chat/compare/v3.14.3...v3.14.4)

## [v3.14.3](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.14.3) — 2026-12-09

### 修复

- **turn**: settle the interface at the Stop click ([`42f0bab`](https://github.com/xlbbb-cn/ai-chat/commit/42f0babb833be1686ef9c0034a5d4fdea20598aa))

### 杂项

- bump the manifests to 3.14.3 ([`1fb57d2`](https://github.com/xlbbb-cn/ai-chat/commit/1fb57d291421304cbd7ab91edae2918680b17103))

**完整对比**：[v3.14.2...v3.14.3](https://github.com/xlbbb-cn/ai-chat/compare/v3.14.2...v3.14.3)

## [v3.14.2](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.14.2) — 2026-12-09

### 新增

- **experience**: packages carry a plugin and install prepares its runtime ([`c5f9984`](https://github.com/xlbbb-cn/ai-chat/commit/c5f9984a490904b3486823043f9106907b3aaabd))
  - 新部件 `plugin/`：`pack` 用 `plugin: "<.data/plugins 下的目录名>"` 把它装进包，走 `plugins::package::copy_payload`（与 zip 导出同一套 payload 规则：`node_modules`、 `__pycache__`、`.venv`、隐藏文件不随包走）；`distill` 最多接受一个带 `plugin/` 的来源，与 `mcp/` 同规则
  - 包是拿来分享的，所以 `config.yaml` 里被 schema 标成 `secret` 的字段在打包/蒸馏时剥离。 `strip_settings` 只看 payload 自带的 schema，因此不必 load 进工作区；没有 schema 或解析失败 就整份设置留在本机，不赌它安全
  - `install` 把 `plugin/` 交给新的 `plugins::package::install_dir`：staging → loader 复核 → `.data/plugin-backups/` → 失败回滚，与 `import_plugin` 同一个安装器；落盘目录取 `plugin.json` 的 `id`，不是包名
  - `plugins::runtime::prepare` 准备运行时：用 `env::tool_path_dirs` 解析 manifest 要求的解释器 （spawn 看到的那个 app-data venv），再装目录**声明**的依赖 —— python 走 `uv pip install --python <venv interpreter> -r requirements.txt`，node 走插件目录里的 `npm install --omit=dev`，两者都经 `tools::process`（与 `run_shell` 同一个 shell 和挂载）。 静态 import 扫描不拿来装包（`import yaml` 不等于 PyYAML），`requires` 仍只是提示性元数据
  - 运行时就绪才启动：`RuntimeReport` 带 problem 时回报 "Not ready" 并给确切命令，文件夹保留可 load，重跑 `install` 会重新检查补齐；就绪则 `PluginHost::start` 起实例，同一轮即可调用 `plugin_<id>_<tool>`。`prepare_env: false` / `start: false` 是只报告的两半
  - 新增 `env::venv_bin_dir`，把「有没有 venv」的判定从 `mounted_venv` 收到一处
  - 前端：`installed` 现在真的由后端算出来（`skill/scripts/mcp/plugin`；`api.ts` 早就声明了这个 字段却没人发，面板永远显示 none），部件列表含 `plugin`，三语补 `experiencePanel.partPlugin`
  - 文档：`architecture.md` 那句 "The app spawns nothing for an experience" 改写（并删掉早已不 存在的 `check_experience_environment` 说法），`modules.md` 补 barrier 的原因，`skills.rs` 的 EXPERIENCE PACKAGES 段重写，插件手册第 5 步，wiki 中英各三个文件同步
- **ui**: mark which window this is instead of suffixing the title ([`0847c07`](https://github.com/xlbbb-cn/ai-chat/commit/0847c07990d923912cbb20a77f546440362be72a))
  - 标记自成 10px 盒，由这一行居中 —— 与工作区 folder 字形同一套处理，标题那 12px × 1.4 行盒不动，两个角色的 wordmark 都从同一个 x 起
  - 10px 而非 folder 的 11px：两个字形的油墨都占满 em 盒，11px 的 `faClone` 实测 11–22px， 比 8.7px 的大写高出一头、还低了基线 2px；10px 时两者都是 11–21px，墨心落在栏中心 16.00px，不需要微调
  - 是标记不是控件：无填充、无描边、无 hover，标题仍是这一簇里唯一的 `--c-text` 墨
  - 三语新增 `app.workspacePrimaryNote`，`icons.ts` 补 `faHouse` / `faClone`
  - 文档同步：interface-design.md 新增 PATCH v2.4 与 Window mark 一行，architecture.md / workflow.md 把「app title 带上 `[shadow]` 后缀」的说法换成标记

### 修复

- **tools**: read the field the cancel test asserts on ([`021abd2`](https://github.com/xlbbb-cn/ai-chat/commit/021abd202508a080e2be047ae64f5e0efad6d9ab))
  - 断言改成 `output.text.contains("cancelled")`，失败诊断也打印 `output.text`
  - 只动测试：`run_command_timed` / `run_command_cancellable` 的行为不变
- **plugins**: expire a pending request when its future is dropped ([`e4d91d1`](https://github.com/xlbbb-cn/ai-chat/commit/e4d91d103d929e0706e14e7b237ad30ddc493b68))
  - 新增 `PendingGuard`（`Drop` 里 `expire`），由 `PluginBus::guard(&request)` 造； `PluginHost::call` 里紧跟 `begin` 持有，跨过 `timeout(...).await`（`pending.id` 随后会被搬进 frame，所以守卫取自己的副本）
  - 对已经 resolve 的 id 是 no-op，`complete` 与两条显式 `expire` 的路径行为不变； 第二条测试专门钉住"不会多记一条 Timeout"
- **agents**: say so when a bus message never reached the table ([`404a253`](https://github.com/xlbbb-cn/ai-chat/commit/404a253e46359b1e388771c85b4e006ebaca3533))
- **tools**: report broken tool arguments instead of "… is required" ([`69137fd`](https://github.com/xlbbb-cn/ai-chat/commit/69137fdbc60adaaad503628e39f0dd0de73720d6))
  - 抽成纯函数 `parse_tool_arguments`，三种输入分开说：空串（provider 对无参调用发 "" 而不是 "{}"）当成 `{}`；解析失败返回解析器原话 + 收到的原文（截 300 字符）； 解析成功但不是对象则说明 "must be a JSON object, got an array"
  - `tool_call.rs` 的交互日志不再把非法参数记成 `null`，改为保留原文 —— `null` 恰好 藏掉了唯一值得回看的那种情况
- **engine**: stop starting tool calls once the user pressed Stop ([`a35bc35`](https://github.com/xlbbb-cn/ai-chat/commit/a35bc35568bc137f63df54ed2238de4bf2eca56b))
  - 顺序分支：每个调用前查 `turn_cancelled`，命中即 break
  - 并发分支：每个 chunk 前查一次 —— 已经在飞的几个跑完，后面的不再启动
  - 没启动的调用在 `results` 里保持 `None`，settle 循环读到就 break，所以不会发 伪造的 `tool` 消息。取消后主循环在下一个请求边界 break，这一轮不再发请求， 因此不存在"半答的 tool_call 对"
  - 前端不用动：`stopStreaming()` 已经用 `settleInFlight(e, "cancelled")` 把在飞的 行收成 cancelled、queued 收成 skipped，并给持久化的 assistant 行写上 `status: "stopped"`
- **config**: stop a stale copy from rolling another surface's settings back ([`d5fe692`](https://github.com/xlbbb-cn/ai-chat/commit/d5fe692be0e66955a7c2d7eae010aa2e513a7283))
  - Settings 的 5 处保存各写一遍「保留别人的字段」，`applyPromptEditor`（系统提示词） 漏了 `selected_tools`：先勾工具、再改提示词并保存，勾选被写回成旧值
  - 工具面板只在挂载时读一次，之后每次勾选都把挂载那一刻的整份文档写回去：先改提示词、 再勾工具，提示词被写回成旧值
  - 新增 `src/configSave.ts` 收口这两种形状：`mergeConfigSave`（拥有多数字段的表单， 写明别人拥有的三个字段）与 `patchConfigSave`（只拥有一两个字段的面板）。共用的 规则是「先重读、再写，绝不写早先读到的副本」
  - Settings 的 5 处收敛成 `mergeConfigSave`，`selected_tools` 的自动补回不再靠每处 记得写那三行
  - 工具面板的 3 处改成先 `getConfig()` 再 `patchConfigSave`，并把合并结果写回本地 状态，后续操作都基于最新文档
- **tools**: stop counting words in the syntax gate ([`26c0077`](https://github.com/xlbbb-cn/ai-chat/commit/26c0077f2a429a739f5a99d30bb8cf5666814be2))
  - 只留两件会让 shell「挂住」的形态：NUL 字节（载荷损坏）、真正未闭合的引号 —— bash/pwsh 遇到开引号不会报错，而是停在续行提示上等输入，调用一直挂到超时， 模型什么也拿不到
  - 其余交给 shell：真语法错误本来就有非零退出和行号，`run_shell` 已经把 `Exit code: N` 带回去了
  - 引号扫描补上三件原来不认识的事：`#` 注释（按 bash 的「词首才算」，`a#b`、`$#`、 `${#arr}` 都不算）、here-document 正文（到终止行为止都是字面量）、转义（bash 的 反斜杠、pwsh 的反引号、`$'…'` 形式）
  - 不引入 `bash -n`：它更准，但 Windows 上没有 bash，而这个 gate 的职责只是别让调用 挂死，不是替 shell 报语法错
- **instance**: reclaim a lock nobody can read instead of demoting every launch ([`706f016`](https://github.com/xlbbb-cn/ai-chat/commit/706f01660163569502bea6f8281dcf6367db4d15))
  - 本机第一个窗口的标题栏显示 `Rabbit Chat Studio[shadow]`：`shadow/primary.lock` 里只有旧格式的裸 pid（`8254\n`），`read_owner` 只认 JSON，解析失败就落进「另一个 进程正处在 `create_new` 与写入 pid 之间」这一分支，三个重试之后返回 `Ok(false)`， 这个进程于是被判成 shadow；而那个文件没人删，所以从 2026-11-16 起每次启动都是 shadow（12-05、12-07 的 `app-*.log` 也是 `[shadow-…]`），设置写进一份退出即删的 临时 config
  - `read_owner` 同时接受裸 pid（`started_at_ms: 0` 标明起始时间未知），旧版本仍在 运行时它仍然是 primary，不能让新版抢走一个真有主人的锁
  - 「读不出主人」不再等于「有人在用」：整个重试窗口都读不出，就删掉文件再抢一次—— 没有哪个存活写者会把「创建 + 写 pid」拖到 60ms。抽出 `create_lock_file`，循环末 再补一次独占创建，`AlreadyExists` 才算 shadow
  - 新增三条单元测试：裸 pid 读成 owner、旧版存活仍让位、不可读的锁即便所有 pid 都 算活着也被回收（原实现会在这里断言失败）
  - 同步 `docs/agents/architecture.md` 的「Multiple windows」条目

### 性能

- **cloud,update**: stop building an HTTP client per call ([`3c9f125`](https://github.com/xlbbb-cn/ai-chat/commit/3c9f125a8a478abd88a0940a3b1bc196807d0033))
  - `cloud.rs` 的探测和每次云端 agent 运行都 `Client::builder().build()` —— 每次 调用一个新的空连接池，首字节之前先付一次 TCP + TLS
  - `update.rs` 有一份 `build_http_client` 的近似副本（UA + connect 12s + 120s）
- **mcp**: one cached HTTP client for every MCP transport ([`5106ec1`](https://github.com/xlbbb-cn/ai-chat/commit/5106ec1168db469919b6bfc8a946cb8f2414bfb1))

### 重构

- **ui**: one author for each settle decision ([`8638e12`](https://github.com/xlbbb-cn/ai-chat/commit/8638e12fbf4948de0e721988228d7c41633bc296))
  - 通知卡片的标题（"第一行非 `[System]` 文本"）—— 3 份
  - 回合收尾时在飞步骤怎么收敛（`settleInFlight` 的 map）—— 2 份
  - 失败回合是否值得落一行（有正文 / 推理 / 步骤才写）—— 2 份
  - `notifyTitle(content)`：跳过 `[System]` 状态行与空行，没有正文时返回空串 （卡片仍会显示，但不编一个标题）
  - `settleToolCalls(calls, ending)`：收尾时全量收敛；`queued` 在任何 ending 下都变 `skipped` —— 没跑过的步骤不能被说成做过
  - `shouldPersistPartial(content, reasoning, toolCalls)`：失败回合的落库条件
- **tools**: list the tool layer's surface instead of globbing it ([`d5697b1`](https://github.com/xlbbb-cn/ai-chat/commit/d5697b1449bb643fd9a2e3ee4b42520dfeed30d6))
  - 两行 glob 换成显式清单。编译器把所有外部引用点列了一遍，真实对外面只有 15 个 名字（`execute_tool`、`get_all_tools`、`RUN_SHELL_TYPE`、`machine_label` 等）， 比预想窄得多 —— 也就是说这些年来"顺手泄漏"的实际影响面很小，但**边界本身** 不存在
  - 其中 `parse_tool_arguments` 与 `advertises_background` 只被 `tools/tests.rs` 用到，属于测试面而不是 crate 面：让测试走真实路径（`super::execute::` / `super::schema::`），清单里只留非测试代码真正需要的东西
  - 以后往 `execute`/`schema` 加一个 `pub` 函数不再自动泄漏；要暴露就得改这份清单， 那是一个需要理由的动作
- recover from a poisoned lock instead of cascading the panic ([`07652e4`](https://github.com/xlbbb-cn/ai-chat/commit/07652e49d65499859353f5d0250d1756a3ed1da4))
  - `util::lock_recover(&mutex)` 把这条策略收口：取锁，毒化则恢复并 `clear_poison`。 清毒是必须的，否则后面每次取锁都会重新走 Err 分支、每次刷一行警告
  - 230 处机械替换，`cargo check` 零错误零告警；恢复时向 stderr 说一句，让"后果" 不至于无声（原始 panic 已由出事线程自己报过）
  - 新增测试：线程持锁 panic → 毒化 → 恢复后仍可读写，且 `is_poisoned()` 已清除， 下一次取锁走普通路径
- **bus**: one topic grammar for both in-app buses ([`ca058ef`](https://github.com/xlbbb-cn/ai-chat/commit/ca058eff4566e018a220bcab115827dcf80fab49))
  - 新增 `src/topic.rs`：`levels()` 只校验形状（空、空白、超长、空层、通配符 必须占整层且 `#` 在末位），`matches()` 只做匹配。**匹配大小写不敏感**， `levels` 因此统一小写 —— 同一个逻辑 topic 在 history、审计环和数据库里 只有一个写法
  - 差异按"语法共享、契约各自保留"处理：`all`/`*` 是 mission 的词汇，留在 `agents::mbus`；字符集是插件总线的策略（`[A-Za-z0-9._-]`），留在 `plugins::bus`
  - 匹配器测试合并进 `topic::tests`，并把上表四行做成回归用例
  - 两处有意行为变更：mission bus 改为大小写不敏感（修 bug）；`/build/` 从 "拒绝"改为 "trim"（模型一个看不见的 typo 不该浪费一轮）
- **tools**: give a tool call a verdict instead of reading its first word ([`aa8effd`](https://github.com/xlbbb-cn/ai-chat/commit/aa8effd86a71bd451dd2de3cb3cae10f9697b194))
  - 新增 `tools/result.rs`：`ToolResult { text, is_error, exit_code, truncated }`， 四个构造器 —— `output` / `error` / `process`（退出码即判决）/ `report` （报告式工具沿用 `Error:` 约定，判断只集中在这一处）
  - `file_actions` 拆成 `read_action`（内容）与 `handle_other_actions`（报告）： 在读路径上，"以 Error 开头的文件内容"与"真失败"共用过同一条通道，无法区分
  - `format_process_output` / `run_command*` / `run_shell::handle` 全程携带退出码； `maybe_save_script_hint` 改用 `failed()`，非零退出的脚本不再被建议入库
  - `outcome::measure` 读字段：exit_code 不再解析文本尾巴，truncated 来自预算而不是 搜索标记
  - `counts_as_failure` 移到 `ToolResult` 上 —— 规则跟着类型走；删除 `turn_guard::counts_as_failure` 与 `outcome::exit_code_of`
  - 8 个调用点（engine / helper / tool_call / background / evolution_maintenance / memory）改为携带 `ToolResult`，需要文本处读 `.text`

### 文档

- **reviews**: P3 is complete — CP1 was the last item, Ring<T> stays out ([`91fcc1a`](https://github.com/xlbbb-cn/ai-chat/commit/91fcc1a9feede72ce2f53165d500438ca9d6e43d))
  - CP1：`tools` 的对外面从两行 glob 变成 15 个显式名字，边界第一次由编译器守着； 以后往 `execute`/`schema` 加 `pub` 函数不再自动泄漏
  - 记下 `Ring<T>` 为什么不做：8 处环逐处检查全部正确，抽出来只统一外观，却要动 `mcp`/`plugins`/`mbus` 的热路径类型 —— 按本轮判据（差异是参数才抽）收益低于风险
  - 记下 P4 的两个前置已就位：前端纯函数测试与 `ToolResult`
- **reviews**: record C3 and the remaining http bypasses as done ([`491e5ce`](https://github.com/xlbbb-cn/ai-chat/commit/491e5cea2f7bc424d0817eb6e3d17d65cfbe3067))
- **reviews**: record P3 progress and why Ring<T> was dropped ([`cd3b86b`](https://github.com/xlbbb-cn/ai-chat/commit/cd3b86b571ecf2e47b78608b461b9e678a7d385d))
- **reviews**: mark P1 done in the roadmap ([`4e8a1ac`](https://github.com/xlbbb-cn/ai-chat/commit/4e8a1aceec74cd7d9f0e8bb39ad1f92ef921797b))
- **reviews**: keep the three review passes and the roadmap under docs/ ([`46748e4`](https://github.com/xlbbb-cn/ai-chat/commit/46748e494157dedae40c756b251513205bf6b821))
  - `review001.md`：第一轮全量画像（结构 / 抽象 / 耦合 / 逻辑），A1–A6、B1–B5、C1–C8
  - `review002.md`：第二轮，抽象层与耦合为主，含 4 个当场跑出的复现；新增 AB/CP/RB 编号，避免与第一轮的 A/B/C 撞号
  - `review003-message-bus.md`：消息层专项 —— 5 套总线、4 个匹配器、两个 topic 实现的 实测语义分叉，以及「该抽语法与容器、不抽投递契约」的结论
  - `review-roadmap.md`：合并后的 7 阶段顺序、三条时间线、明确不做的事，以及 P0/P1 的进度记录

### 测试

- **ui**: add a vitest harness for the DOM-free modules ([`eee3bf4`](https://github.com/xlbbb-cn/ai-chat/commit/eee3bf4b8d2a9f98b998d4b5e435b6347419a597))
  - 新增 `vitest.config.ts`：环境 node、只收 `src/**/*.test.ts`，不加载 app 的 React 与 KaTeX 插件
  - 五组断言 57 条：`turnMarkers`（后端控制标记的剥离，含流式未闭合、只剥尾部）、 `pacing`（假计时器下的分块/收尾/丢弃超时）、`toolKinds`（工具名→字形家族、MCP 名 哈希、`settleInFlight` 的组合）、`historyRows`（库里 JSON 列的反序列化，含坏 JSON、 running→skipped）、`fileMention`（@ 提及解析、# 行区间、打分、不可表示）
  - `npm test` / `npm run test:watch` 两个脚本；测试文件仍在 `tsconfig` 的 `src` 里， 所以 `tsc --noEmit` 会连断言一起类型检查

### 杂项

- bump the manifests to 3.14.2 ([`c464c82`](https://github.com/xlbbb-cn/ai-chat/commit/c464c8222638f3a8cd9994f5ffe976bd8fa0d46e))
- **ci**: gate pulls on tests, types and the three contract tables ([`5214910`](https://github.com/xlbbb-cn/ai-chat/commit/521491079f1fe33c69cd9f5763430cb588c21f91))
  - `.github/workflows/ci.yml` 三个 job：frontend（tsc + vitest）、rust（cargo test + clippy `-D clippy::correctness`）、contracts（三张表）
  - `scripts/ipc-check.py`：`generate_handler!` ↔ 前端 `invoke()` 对齐，今天 147 注册 / 142 调用 / 0 漂移。首版按逗号切整块，块内带逗号的注释会吞掉紧随其后的条目，报了 13 个假漂移；改成逐行先切注释再切逗号后与人工统计一致
  - `scripts/event-drift.py`：60 个事件常量 ↔ 前端监听，6 个只面向插件的事件进 `scripts/baselines/plugin-only-events.txt`，新增未声明事件即失败
  - `scripts/module-graph.py`：Rust 顶层 `use crate::` 边做棘轮，baseline 150 条 / 25 模块强连通。删边永远允许，新增边要显式 `--update-baseline`
  - 三个脚本都从 `__file__` 推仓库根，任意 cwd 可跑，违规 exit 1
- bump the manifests to 3.14.1 ([`b58fa38`](https://github.com/xlbbb-cn/ai-chat/commit/b58fa38a64d5a89426d5222a8870866e476a640c))

**完整对比**：[v3.14.1...v3.14.2](https://github.com/xlbbb-cn/ai-chat/compare/v3.14.1...v3.14.2)

## [v3.14.1](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.14.1) — 2026-12-08

### 新增

- **ui**: mark a second window as a shadow in the title and above the settings ([`6defb9d`](https://github.com/xlbbb-cn/ai-chat/commit/6defb9d0cf649f8a62c72ad76dc8c7191f01c68f))
  - 标题栏在 shadow 实例下渲染为 `Rabbit Chat Studio[shadow]`，后缀沿用标题自身的 span，12px × 1.4 行盒不变（实测墨心仍为 −0.01px）
  - 设置页标题下新增 `.settings-page-note`：6px `--t-warning` 圆点 + 12px `--t-body` 文案「shadow 窗口 保存在下次启动会失效」，页头只增高约 20px，动作按钮仍在框内居中
  - 色调落在圆点而非文字：`--c-warning` 作 12px 文字在浅色纸上只有 3.9:1，正文墨是 11.1:1(light) / 10.5:1(dark)，与日志维护状态同一条判定
  - 三语新增 `settings.shadowNote`，并把 `app.workspaceShadowNote` 补成「…关闭后设置丢失」，`--t-warning` 加进设置页的 token 别名表
  - 文档同步：interface-design.md 新增 PATCH v2.3（记录「不给 shadow 隐藏保存按钮」「不让 shadow 写共享配置」两处拒绝），workflow.md / architecture.md 补上 UI 标注的位置
- **plugins**: chat.send appends to a turn this plugin is answering ([`2b85396`](https://github.com/xlbbb-cn/ai-chat/commit/2b8539636cbe20491dd56e6dec8160c7cf6f750e))
  - a chat client sends again while the answer is still streaming; refusing with `session_busy` there is the wrong answer, and the window's own composer already injects instead of waiting for the turn to end
  - `chat.send` aimed at a session whose running turn is this plugin's own (`ipc:<plugin>:<uuid>`) queues the text as a mid-turn injection and answers `{appended: true, turn_id, injection_id}`: no second user row, delivery at the next request boundary, `chat-injected` reports it by id
  - only that turn. A window turn or another plugin's is not ours to steer — its tokens go to its owner's stream, so the caller would never get an answer — and that case keeps `session_busy`
  - a lost race (the turn ended and closed its inbox between the lookup and the inject) wrote nothing, so the ordinary start runs instead
  - `chat.send` leaves the gate's turn charge and pays it once it knows it starts a turn: a client's burst of follow-up messages must not be refused by `turns_per_minute` exactly when appending is what the user meant
  - `content_text` / `owns_turn` / `turn_budget_error` keep one copy of the payload rule and one wording for a spent budget
- **turns**: the start is an answer, not a pending request ([`2c25990`](https://github.com/xlbbb-cn/ai-chat/commit/2c25990ce4487ee91a655d460607d03b245cd1e3))
  - chat_completion returns StartOutcome::{Started, Admission} in milliseconds and runs the turn on a task of its own, so a webview reload no longer decides whether a turn survives
  - Refusal/StartRefused are typed: admission and busy are told apart without reading message text, and the refusal sentence has one source (Rust)
  - the frontend awaits that outcome (onStart); a refused background resume drops the driver it armed, takes the user row back and requeues the prompt — the "empty transcript means refused" guess is gone
  - a leaked registry entry is reclaimed on the admission path: the owning task moves a liveness token into its future, so "no strong reference left" means nothing will ever finish that turn (a heartbeat cannot tell a dead task from a legal 900s wait, and killing a live turn is worse than the leak)
  - a superseded turn is announced instead of leaving its window to guess until the next reconcile sweep
- **turns**: resume a background conversation on its own ([`41bef0e`](https://github.com/xlbbb-cn/ai-chat/commit/41bef0e7773cceb78c722ea525f6bec6d68e120c))
  - 起不来的启动退避重试（15s × 次数，4 次后丢弃），不对着没有模型的会话反复打
  - 那个会话已有 turn 在跑时只做 attach，提示词留在队列等它结算
  - driver arm 时盖一次 lastEventAt，否则一次还没吐 token 的 resume 会被 reconcile 立刻判死
  - chatCompletion 支持 headless（跳过打字节奏）和预置 turn_id，供 driver 接管自己的回合
- **notify**: clicking the card opens the conversation it is about ([`b14ec1d`](https://github.com/xlbbb-cn/ai-chat/commit/b14ec1d0c9d2a41a8aaa5c6541e0ea483e9ee705))
  - 打开走历史列表同一条 openSessionInFrame：那个会话还在跑就先 ensureDriverFor 重新挂上，否则用户看到的是一份没有输出、也没有 Stop 的死记录
  - 卡片说的就是眼前这个会话时什么都不做，不为一次点击拆掉正在流的回复
  - 会话已被删（一行都拉不到）只把窗口还回来，不打开空聊天
  - 后台 driver 的 notifySettled / notifyBlocked 带上自己的 sessionId， 它才是「历史里那个会话」的来源

### 修复

- **pacing**: a flush supersedes a pending drain instead of leaking it ([`74f9344`](https://github.com/xlbbb-cn/ai-chat/commit/74f9344c531a5805e79c0c15b36456f89d6117ed))
  - `flush()` cleared the timer and emptied the buffer but left the pending `drain` callback in `drainDone`, so the next `push` ticked with a stale callback and a stale deadline: the buffered text went out in one block, and on the tick after that the old `done` fired
  - in `api.ts` that callback settles the turn and persists the accumulator, so a retry (which pushes into the same pacer) could be settled mid-answer with half of it written
  - the callback belonged to text that was already on screen, so it is dropped: the caller that flushes has its own terminal path (error / retry) and settles the turn itself
  - `./.data/scripts/pacing-probe` drives the pacer on a fake clock: no character lost or reordered, the first chunk carries no latency, a drain stays inside its budget, `discard` keeps exactly the shown prefix, and this leak. Removing the one line makes that check fail
- **turns**: a stopped turn is stored as stopped, not as a failure ([`fa2da99`](https://github.com/xlbbb-cn/ai-chat/commit/fa2da995448d55397401000fbc1bad3f88934696))
  - `persist_transcript` wrote `status = 'error'` for every ending it did not answer, so the row a stopped turn left behind read as a failure. On a background or plugin turn — where no window writes a row of its own — that row is the only account of the turn there is
  - the transcript knows three markers and the frontend renders each: `stopped` is "Generation stopped", `interrupted` is "cut off before it finished", `error` is the failure banner. A bare `error` carries no text (the backend stores no error copy), so the truncated reply showed no marker at all
  - `transcript_status` maps the ending onto that vocabulary: an answer leaves none, a cancellation is `stopped` (the Stop button, a newer turn taking the conversation, the app closing), an unwind nobody announced is `interrupted`, and a real failure stays `error`
  - the frontend already wrote `stopped` for the same situation, so the two writers can no longer disagree about why a reply ends mid-sentence
- **tools**: every approval waits in the conversation that asked ([`7f742b9`](https://github.com/xlbbb-cn/ai-chat/commit/7f742b97f4da1d92f89a1ee30b1642ecaaaa29db))
  - `mcp_self` passed `None` as the asking session, so its card bypassed the per-conversation gate and was routed by "whichever chat is on screen": an approval for a background turn could appear in an unrelated conversation, and answering it approved work the user was not looking at. It also meant an approval card and a `todos ask` form could be open in one chat at once — the bug that one gate per conversation was introduced to remove
  - the external-agent approval passed no cancel flag, so Stop left the wait holding the conversation gate (and with it the turn concurrency slot) until the 900 s ceiling instead of ending it
  - `GatePayload` carries `session_id`, so `gatesBySession` no longer casts, and `notifySettled` drops a ternary that already repeated `detail`
  - modules.md records the two rules this round established: one gate per conversation, whoever asks; a reservation is adopted, not superseded — and a reclaim finishes the turn rather than only freeing the slot
- **turns**: a reservation is adopted, not superseded ([`ccd7d8c`](https://github.com/xlbbb-cn/ai-chat/commit/ccd7d8c381b9ae7276ece30b1cd13ebc78a14ff5))
  - `begin_exclusive` held the session but did not lock it: a `begin` from the window legitimately supersedes the reservation (the user pressed Send in that very conversation), and the bridge's `chat_completion` then superseded *that* turn — a plugin took a conversation away from the person typing in it, which is exactly what the reservation exists to prevent
  - `TurnRegistry::adopt` re-checks under the publishing lock that the entry still carries the same `turn_id`; anything else is `session_busy`. It also stops announcing `SUPERSEDED` on its own turn id, which failed a turn that had not started yet
  - the three rules live in `Takeover` / `takeover_effect`, so the decision is testable without an `AppHandle`, and `publish` is the one place a base becomes the session's turn (`begin` and `begin_exclusive` were 25 duplicated lines)
  - `Startup` on `chat_completion` says which of the two the caller is
  - a reclaimed entry now finishes its turn instead of only freeing the slot: the partial transcript, the `open_turns` row and the `turn-state` event ran nowhere else, so the reply that had already streamed was lost and the next launch explained an interruption this process already knew about
  - a refused bridge turn emits `chat-error`: `chat.send` had already answered with the turn id, so the plugin waited for tokens that could never arrive
- **engine**: the goal loop says when it hit its bound ([`68e3ba3`](https://github.com/xlbbb-cn/ai-chat/commit/68e3ba3cf06f4fe5df96319c5c60ca4c0c9b78b6))
  - the 4-continuation cap used to end the loop by falling through: the user saw a normal answer, the plan still open and nothing running — a bound nobody can see is indistinguishable from a turn that died
  - reaching it with items still open now says so in the transcript and logs a WARN; the next message resumes the plan, so the bound stays a pause
  - docs (en/zh) and the architecture note stop describing that stop as silent
- **turns**: a gate nobody answered is not a refusal ([`ab8f6b4`](https://github.com/xlbbb-cn/ai-chat/commit/ab8f6b4f3a04f6240819183e5e7359e75ff98164))
  - the approval wait no longer denies after 120 s: it waits for the user, up to the same 900 s ceiling as the `todos ask` form, and whatever ends it without an answer comes back as `ToolConfirmation { unanswered: true }`
  - `run_shell`, the external cli/cloud agents and `mcp_self` now say "nobody answered" instead of "the user rejected it" — the model was reading a decision the user never made, and a goal ended on that sentence
  - an external agent's approval joins its own conversation's gate (the global `external_lock` is gone) and the card is filed under that chat instead of wherever the user happens to be
  - `ConfirmState` gained `Default` and a unit test: two conversations hold different dialog locks, one conversation still queues on its own
  - the wiki pages and the architecture/interface notes stop teaching "120 s counts as denied"
- **turns**: one approval slot per conversation, not one for the whole app ([`d22adf5`](https://github.com/xlbbb-cn/ai-chat/commit/d22adf5c7671c7ed4942b4ec842b24d6cf53ddc3))
  - `ConfirmState` keys `sender` and `todo_ask` by session, each with its own dialog lock: two prompts of one chat still queue, two chats never wait for each other
  - that shared queue was how a background turn's tool got refused — it blocked behind the dialog the user was looking at, and its 120 s timeout then read as "the user said no"; nothing was ever shown for it
  - the frontend keeps gates in a map keyed by conversation (`putGate` / `dropGate` / `gatesBySession`), so a second chat's card can no longer overwrite the one on screen, and the history panel badges every conversation that is waiting
  - `get_pending_confirms` / `get_pending_todo_asks` restore them all after a reload; the single-slot commands keep their old meaning for plugin callers
  - `confirm-required` / `todo-ask-closed` now carry the session id
- **turns**: a turn that dies leaves a marker, not a truncated answer ([`0d7db4d`](https://github.com/xlbbb-cn/ai-chat/commit/0d7db4de34974962272df726f57860ff31dbe982))
  - open_turns is a disk ledger of the running turns: begin_turn and begin_turn_exclusive insert a row after admission, TurnEndGuard::finish and the pre-empted turn's own teardown delete their own row. The launch pass (db::reap_interrupted) marks a turn whose owner process is gone — or whose row is older than 12h, for a reused pid — as interrupted, and writes an empty marker row when the process died before a word was stored. The app's own pid is not evidence of life: at launch it has no turns yet.
  - save_turn_transcript no longer keeps the first writer: a terminal row wins over a status-less one, and a longer body wins over a shorter one (TurnConflict::Complete replaces KeepExisting). The backend's complete transcript is no longer buried by the truncated copy the UI settled from.
  - Frontend: interrupted joins done / error / stopped, with a note in en / zh-CN / zh-TW. stopped means the user pressed Stop again — not the app's guess that a turn went quiet — and when only a bare marker row survived, the retry affordance moves to the user message it belongs to.
- **history**: a live row shows its clock and nothing else ([`f250e81`](https://github.com/xlbbb-cn/ai-chat/commit/f250e818724283491c75c913a1d9eb73899543a5))
  - 模型名与「运行中」字样移进悬停提示，徽章只留状态点和计时
  - 消息条数、文件徽章、创建时间在运行期间全部让位，停下后一起回来
  - 等确认 / 等询问的行也算「还在跑」，同样只显示状态标签
  - 左侧 meta 加了 flex: 1，状态列因此贴住右端，计时器不会飘到行中间
- **composer**: key a paste's draft by the current session, not a stale one ([`80a2830`](https://github.com/xlbbb-cn/ai-chat/commit/80a28304df544cc81307302cd983d237631744a0))
  - 会话键改从 `sessionIdRef.current` 取（本文件其它事件回调的既有做法），读写同源。
  - 浏览器里跑整个 App 的回归路径（vite + tauri stub）：粘贴 → 新建对话 → 粘贴， 修复前得到 `@@screenshot-2.png @@screenshot.png`，修复后只有 `@@screenshot-2.png`。
  - 同一会话内 粘贴 → 发送 → 粘贴 不受影响：每条消息仍只带自己那张图。
  - `docs/agents/modules.md` 的 composer 附件条目补上这条约束。

### 重构

- **ui**: move the turn decisions out of App into turnBookkeeping ([`10353d9`](https://github.com/xlbbb-cn/ai-chat/commit/10353d99fc98f2b0b4f3a78a6ad22a378ba5063a))
  - the gate rules (one blocking gate per conversation: `gateKey` / `putGate` / `dropGate` / `gatesBySession`) and the reconcile merge leave the 7.8k-line component for a module a probe can bundle without React
  - the merge returns `prev` when a sweep changed nothing: it runs every 10 s while a turn streams, and a fresh object re-rendered the whole window each time for no change. Kept entries are the same objects, so identity per key is an exact comparison
  - `./.data/scripts/turn-bookkeeping-probe` (esbuild + node, 9 checks) covers what the review checked by hand: one gate per conversation, an empty-string session id is a real conversation the fallback must not swallow, a turn that started mid-sweep survives it, and an unchanged sweep returns the same object
  - App.tsx keeps its state shape through the exported `RunningSession` type and loses the duplicated entry type; the local helper block is now one pointer comment
- **turns**: one gate per conversation, whatever the question ([`026fbad`](https://github.com/xlbbb-cn/ai-chat/commit/026fbad8cfd880b36bc5375ff5d2d89443617f05))
  - the approval card and the `todos ask` form had a lock each, so a background task could open both in one conversation; the transcript renders one gate at a time, so the loser sat there invisible until its ceiling
  - `ConfirmState::gate` is now the single per-conversation lock shared by tool approvals, question forms and external-agent approvals (the two maps merge into one)
  - the queue is unchanged otherwise: the same conversation waits its turn, two conversations never wait for each other

### 文档

- **plugins**: the ipc bridge answers with where the row landed ([`cc5b8d6`](https://github.com/xlbbb-cn/ai-chat/commit/cc5b8d6a961e798b9efb18ae975ecab44eb16a47))
  - `chat.append` → `{session_id, row_id}`, `chat.stop` → `{session_id, stopped}`, and `chat.send` says the reply is the whole answer: the turn runs detached
  - the turn's events carry a `turn_id`, not a session id — `chat-*` is the app's stream and also carries other windows' traffic, so keep the id that came back
  - `allow` must name the method; `events` needs no `subscriptions` entry
  - panel: a live row hides its action cluster until the turn is over (archiving or deleting it would pull the row out from under the reply)

### 杂项

- bump version to 3.14.1 ([`6c36bcc`](https://github.com/xlbbb-cn/ai-chat/commit/6c36bcc626397f052a3d2e92fbac8bd58e2a2fc8))

**完整对比**：[v3.14.0...v3.14.1](https://github.com/xlbbb-cn/ai-chat/compare/v3.14.0...v3.14.1)

## [v3.14.0](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.14.0) — 2026-12-07

### 新增

- **plugins**: edit the bridge policy from the manager panel ([`a43525e`](https://github.com/xlbbb-cn/ai-chat/commit/a43525ee3facedf5b22f27dcbacfe86171cea9cb))
  - **只改一个字段，不重建 manifest**：命令读盘上的 `plugin.json`、替换 `ipc`、 写回。面板里的表单不渲染 tools / settings / description，若按整份 manifest 保存，那些字段会被静默丢掉。关闭且全默认时该块从文件里消失 （`skip_serializing_if`），不用桥的插件保持干净的 manifest。
  - **改完即生效**：策略直接交给 `Bridge`，而 gate 每次调用都读策略，所以撤掉的 方法在插件下一次 `ipc/call` 就被拒，不用重启；未运行的插件照旧在 `ensure_started` 时读取。
  - **`IpcPolicy::validate()`**：`*` 只能作后缀（`chat*reply` 永不匹配）、空项与 带空白或 `/` 的项一律拒。否则 manifest 里会躺一条 gate 永远不匹配的规则， 面板显示得像已授权。
  - **catalog 重生成**：145 命令 / 35 条硬拒。`save_plugin_ipc` 属于「改应用自身」， 插件永远拿不到，覆盖测试双向仍然绿。
  - **前端**：编辑期两个列表保持**文本**，否则每次按键把 `string[]` 回填会吞掉 用来开下一行的换行；未改动时保存按钮禁用（无谓的写入），保存后草稿清空， 于是段落显示的是后端真正存下的内容——被拒的规则也这样暴露出来。
  - **i18n**：三语把只读标签（allowed / denied / none / 一行预算句）换成编辑提示。
  - 手册与 `docs/agents/architecture.md` 各补一句：面板能改这块，改完下次调用生效。
- **plugins**: an IPC bridge lets a plugin drive the app ([`3eff9d2`](https://github.com/xlbbb-cn/ai-chat/commit/3eff9d2bc5969e6ed783f90f53e0bef9d705f999))
  - 方法面即 `src-tauri/src/ipc/` 的命令面：144 条按 57 read / 50 write / 3 turn 分级，另 34 条进 `HARD_DENY`——用户的确认闸（`confirm_command`、 `todo_ask_reply`）、改写应用自身（配置 / 工作区 / 备份 / 更新 / 插件包）、 写能力目录（技能、子 Agent、MCP、经验，那等于从侧面注入提示词）、以及需要 `Channel<T>` 的两条 `convert_*_mention`。分级不是注释而是闸门：manifest 的 `ipc.allow` 用前缀通配逐条放行，`ipc.turns: true` 才开 turn 级，硬拒名单 无论怎么写都开不了。
  - `plugins/bridge/catalog.rs` 由 `scripts/gen-plugin-catalog.py` 从真实命令签名 生成（参数类型由调用点反推，不手抄；`focus_main_from_notify` 这类需要窗口的 参数只有手写臂）。`every_command_has_a_level` 与 `every_level_names_a_real_command` 双向盯住 `generate_handler!`：加一条命令 不定级，测试就红。
  - 六个原生动词：`ipc.status`（自省：等级、allow、预算、硬拒）、 `chat.messages`、`chat.new`、`chat.append`、`chat.send`、`chat.stop`。前三个 补的前端独占行为——新建会话是窗口里的 `crypto.randomUUID()`，读一段对话 「模型看到的形状」根本没有命令。`plugins/transcript.rs` 把 `src/historyRows.ts::recordsToMessages` 的语义搬成 Rust：多模态 content 只在 能解析成数组时才还原，tool_calls / attachments / usage_meta 属于显示层， 不进 `ChatMessage`——否则插件读到的和用户发出去的会是两份东西。
  - 回合归属（D8）：`chat.send` 先 `begin_turn_exclusive` 占位再写库。无 `session_id` 就新建并取首条消息前 40 字为标题；有 id 且空闲就写进那个会话； 有 id 且有活回合返回 `session_busy`，**一行不写**也不能把用户的回合顶掉—— `begin()` 原本会 `previous.stop()`，这正是需要另一条入口的原因。回合被 spawn 出去，reply 立刻返回 `turn_id`（形如 `ipc:<plugin>:<uuid>`， `TurnSnapshot` / `turn-state` 形状一字未改），tokens 走 `ipc/emit/chat-*`。
  - 两个限速窗口：`calls_per_minute` 与 `turns_per_minute` 分开计数，且只对 「发起回合」的方法计 turn 费——`chat.stop` 是安全阀，预算花光时它必须仍然 可用。`ipc.status` 报告已用额度，插件不必靠撞墙来判断。
  - `events::emit` 成为唯一出口：28 个文件、110 处 `app.emit` 收口到它，序列化 一次、先给 webview 再交给桥；`nothing_bypasses_the_emit_funnel` 扫源码盯着 这条规矩。`plugin-bus` / `plugin-ipc` 审计帧不再下发给插件自己（会泄露邻居 的 payload，也会自回声）。
  - 前端：`history-changed` 让侧栏重读、空闲时重读正文（正在跑的回合拥有自己的 转写，不动）；插件面板多一段只读「IPC 桥接」，三份语言包各加 9 键。
  - 文档：`docs/agents/architecture.md` 记桥接、分级、漏斗与「插件回合不直播进 已打开会话」这条限制；设计稿 §13 记下两处偏差——`ipc/state` 推送不做（自省 走 `ipc.status`），D8 写库那一段因缺 mock app 只测到决策层。
  - 校验：`cargo test --lib` 816 passed（桥接 27 条）、`cargo check --all-targets` 零警告；`npx tsc --noEmit && npx vite build` 通过。

### 修复

- **plugins**: tie the event fan-out queue to its instance, not its label ([`f434ccd`](https://github.com/xlbbb-cn/ai-chat/commit/f434ccdf5844849b25f76fc0d4017bd4d9ee26d4))
  - `Outbox` 记自增 id 与 `Weak<Instance>`；`deliver` 只在 channel 未关闭且 `Weak::ptr_eq` 命中当前实例时复用，否则重建队列并重启 writer。
  - send 失败时删掉该条目、`dropped += 1`、写一条 IpcRecord（管理器 IPC 面板可见）， 下一帧自动重建，不再永久静音。
  - `spawn_forwarder` 返回是否真的起得来；拿不到 runtime 就不把队列留在表里，writer 退出时按 id 自删，不会误删后继队列。
  - `detach()` 清掉该插件前缀的所有队列，重启不再继承死通道。
  - `instance::spawn` / `attach` 建好 Arc 就 `register`，修掉启动期 `ipc reply for 'ipc.status' dropped: ... is gone` 与随后 5 秒超时。
  - 新增真实子进程回归测试 `an_event_reaches_a_plugin_across_a_restart`（投递 → 重启 → 再投递 → 再投递 → 未订阅事件不投递），修复前必失败。

### 文档

- **plugins**: teach the plugin manual the IPC bridge ([`56e117e`](https://github.com/xlbbb-cn/ai-chat/commit/56e117eb0de5b21b54eaec0ec55443084a2f8f5e))
  - 新增 `## Calling the app: the IPC bridge`，位置在「Service plugins」之后、 「Settings」之前：先讲帧形状（调用就是总线上一帧普通 `event`，回复走 `ipc/reply` 定向回发起的实例，没有新帧类型、没有第二条连接），再讲清单。
  - 清单 `ipc` 块给出 `enabled` / `allow` / `events` / `turns` / `calls_per_minute` / `turns_per_minute` 的含义与默认值，并写明 `allow` 与 `events` 共用一套名字语法（精确名或以 `*` 结尾的前缀，不引第二套 glob）。
  - 明确「先问 `ipc.status`」：它免 allow、返回策略、`budget`、带 `level` 与 `allowed` 的 `methods[]` 和 `denied` 名单，比猜名字快。
  - 五个原生动词给成表（`chat.messages` / `chat.new` / `chat.append` / `chat.send` / `chat.stop`），参数与返回值照实现写；`content` 支持 multimodal 片段数组的存取往返；`role` 只允许 `user` / `assistant`。
  - `chat.send` 的三种归属写成契约：无 id 新建并按前 40 字命名、会话空闲则写入、 会话在跑则 `session_busy` 且**不写任何行**，插件回合永不顶掉用户的回合。
  - 补上事件流与溯源：输出以 `ipc/emit/chat-token` / `chat-done` / `chat-error` 回来，`turn_id` 形如 `ipc:<plugin>:<uuid>`；同时点明已打开该会话的窗口不会 直播插件回合。
  - 硬拒范围与三条规则（拒绝是数据不是异常、`id` 自己保证实例内唯一、只在用户 请求需要时 append）。
  - 只写实现里真实存在的：`calls_per_minute` / `turns_per_minute` 的 `0` 即无 上限（设计稿里的「至少 10」从未落地，不写进手册）。

### 杂项

- bump version to 3.14.0 ([`56478fa`](https://github.com/xlbbb-cn/ai-chat/commit/56478fa3cee8bf2ed401374d7c278b5b4148bd2f))

**完整对比**：[v3.13.7...v3.14.0](https://github.com/xlbbb-cn/ai-chat/compare/v3.13.7...v3.14.0)
