# Changelog

本文件由 `scripts/gen-changelog.cjs` 从两个 tag 之间的提交信息生成，请勿手工编辑：

```bash
npm run changelog -- --from <上一个 tag> --to <本次 tag> --details --write
```

条目按 Conventional Commits 的类型分组，作用域加粗；工作区里提交标题是英文、正文是中文，
所以带 `--details` 时是中英对照。

只保留最近 20 个版本；更早的版本见 [Releases](https://github.com/xlbbb-cn/ai-chat/releases)。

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

## [v3.13.7](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.13.7) — 2026-12-07

### 新增

- **figures**: save a Mermaid diagram as PNG ([`582fb0a`](https://github.com/xlbbb-cn/ai-chat/commit/582fb0a3599dce9dd9a747e34d0d1fd0fcd2fa43))
  - figureCard 抽出 createCardFrame：frame / viewport / 标题栏 / 状态行 / 动作区 的骨架成为共享原语，mermaidDiagrams 不再自己搭一遍（两边一旦各搭一份， 「卡片是什么」就会慢慢分叉）；addButton / saveStatus 一并导出，另加 savePngAs 收掉 svg / carve / flow 三处逐字重复的保存代码。
  - 按 viewBox 栅格化 2×、底色取 --c-surface：Mermaid 已把当前调色板烤进 SVG， 所以存下来的是屏幕上那张图，不是导出的打印色板。宽图在 scroll 模式下的 inline 宽度只作用于显示层，PNG 仍是完整图，不会被视口裁掉。
  - 首帧渲染落定前按钮禁用，渲染失败保持禁用；png 在点击时才查 svg —— 主题切换 会把那个节点换掉，不能拿构建时的引用去栅格化；另设 saving 闸，重绘落在保存 途中也不会重复写文件。
  - 文件名沿用同一个白名单（与 figures.rs::sanitize_slug 对齐）：围栏标题是纯 ASCII slug 就用它，否则 diagram-<n>；白名单从 figureSlug 抽成 slugOr 共用。
  - 「保存全部图片」现在也覆盖图表：handles 换成 savers + registerFigureSave， 图表注册自己的保存动作，消息级按钮的显示条件补上 diagrams —— 否则一条只有 图表的回复会既没有按钮，也点不到任何东西。
  - 文档：interface-design 的 Mermaid 一节由「Same frame, no save action」改成 同一套动作，并写明「保存跟屏幕、导出跟页面」这条分工；workflow 记下骨架只准 走 createCardFrame，modules 与 wiki 中英各补一句。
  - 校验：`npx tsc --noEmit && npx vite build` 通过；真机保存一次得到 figures/diagram-1.png（1191×1662，奶油底，内容完整未裁切）。

### 性能

- **transcript**: repaint only the tail block of a streaming reply ([`0b3ec9a`](https://github.com/xlbbb-cn/ai-chat/commit/0b3ec9a7a6381ca27f1ee2c9d8390a5376642970))
  - 新增 src/utils/markdownBlocks.ts：按 markdown-it 自己的顶层 token 分组逐块渲染， 而不是按空行切（列表、表格、围栏、引用里都有会被手写切分器切断的换行）。 blocks.join("") 与整段一次性渲染逐字节相同，这是增量写入成立的前提。
  - 新增 src/utils/replyBlocks.ts：DOM 侧的增量写入（bulk / tail 两条路径）。气泡仍是 .reply-bubble、块元素仍是它的直接子节点，不加包装层，样式表零改动；只有从最后一个 变化的块起才重新解析并替换，其余节点原地保留。变化不在尾部（重试、编辑、重载）或 结构变化（块被合并/减少）时回落到整段重写。
  - ChatMessage：渲染 memo 输出按块分组的 html，layout effect 经 replyBlocks 写入；settle 仍整段重画（动态图在回合结束后画法不同），用户消息仍一次性写入。
  - figureCard / mermaidDiagrams：把"本轮渲染产生的每个 spec"都算作 live，而不是只看 "还留着占位符的那些"。增量写入之后，先前挂好的图已经没有占位符了，按旧口径 prune 会把仍在屏幕上的 canvas / SVG 释放掉。
- **transcript**: per-session background work and cheaper streaming rows ([`248d9a2`](https://github.com/xlbbb-cn/ai-chat/commit/248d9a21d71a36d4c425f24e41a0cc5d7e46d9a8))
  - backgroundTurns：transcript 通知合并到约 33ms 一次（EMIT_INTERVAL_MS）； arm / inject / settle 仍同步 emit，dispose 取消挂起定时器 —— 落库与终态一帧不丢。
  - App：去掉 driver.onTranscript → bumpDrivers；bumpDrivers 只留在所有权变化处 （接管 / 结算 / 重挂），后台会话的 token 速率不再到达 App。
  - App：adoption effect 拆成两半 —— [sessionId] 负责前台重置与草稿回填， [sessionId, driversVersion] 只负责订阅并镜像 transcript，重订阅不再碰输入框。
  - serve.rs：ServeProcessInfo 增加 session_id（ServeProcess 本来就有），snapshot 带出； 补单测断言两个会话的进程互不覆盖。
  - BackgroundTaskGroup：按 sessionId 过滤 serve 与 task，live 判定改用过滤后的集合； ChatMessage 把会话 id 传下去。
  - App：listBackgroundTasks 加取消标志，切会话不再被旧请求覆盖；turn 边界安全网把 driver 拥有的 turn 也算活着；driver 订阅 background-task-state，切回时消息里的 任务行随 transcript 一起恢复。
  - ToolCallGroup：prop 从整条 message 收窄为 tool_calls（流式时 message 每帧换新对象， prop 带上它会让 memo 永远失效），并 memo 化。
  - BackgroundTaskGroup / TodoList：memo 化 —— 流式 flush 不再带动它们的子树，也不再 每次 flush 打断 BackgroundTaskGroup 的 serve 轮询与渲染。

### 杂项

- **gitignore**: ignore the workspace figures folder ([`b4e6b86`](https://github.com/xlbbb-cn/ai-chat/commit/b4e6b867d091ce34a14d63afceeb42dbea31eb46))
  - 存图的落点是 <workspace>/figures/（figures.rs::figures_root），仓库本身当开发 工作区时这些图会直接写进根目录；与 .data/、docs/site/wiki/ 同类，是本地生成的 产物，不该进仓库。
  - 顺手把根目录已经出现的那张测试图排除在外，文件本身没删。

**完整对比**：[v3.13.6...v3.13.7](https://github.com/xlbbb-cn/ai-chat/compare/v3.13.6...v3.13.7)

## [v3.13.6](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.13.6) — 2026-12-06

### 新增

- **update**: download release bundles through gh-proxy for the Chinese UI ([`6dd0fd4`](https://github.com/xlbbb-cn/ai-chat/commit/6dd0fd46eae2edb1fb8ec02b82be0031208b4df9))
  - update.rs 新增 GH_PROXY_PREFIX / mirror_url() / download_candidates()：只给 https://github.com/ 开头的资产 URL 加前缀，GitHub API 与发布页不动；镜像优先、 直连兜底，镜像失败只写一条 warn 日志再回落到原 URL，实际使用的 URL 进交互日志。
  - download_update 新增 prefer_mirror: Option<bool>：面板传界面语言判定结果， None（其他调用方）回落到 config.language，因此不会漏镜像。
  - 只有简体中文走镜像：繁体中文（台/港/澳）直连，套镜像只会更慢。
  - 界面不出现任何镜像信息：面板照旧只有进度与结果，路由对用户静默。
  - 单测覆盖语言判定、URL 前缀、候选顺序（镜像 → 直连）。
  - 文档：architecture.md 的 Update check 条目、wiki 的「下载行为」各记一句。

**完整对比**：[v3.13.5...v3.13.6](https://github.com/xlbbb-cn/ai-chat/compare/v3.13.5...v3.13.6)

## [v3.13.5](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.13.5) — 2026-12-06

### 新增

- **images**: compress images at the streaming choke point ([`c73e2f9`](https://github.com/xlbbb-cn/ai-chat/commit/c73e2f956d99074c0e5d3d618f31ee2885e3db87))
  - `image_compress` runs right after `normalize_content_parts` in `stream_llm_request`, which covers the main agent, sub-agents, the evolution pass and the completion calls alike.
  - Downscale to a longest edge of 1600 px (Lanczos3), JPEG q88 for opaque images, lossless PNG when the image has real transparency so a cut-out never turns black. The camera's EXIF orientation is baked into the pixels first, since the re-encode drops the tag.
  - A re-encode must save at least 3% or the original is kept, undecodable and remote payloads are left alone, and repeated payloads are memoised — compression can never grow a request.
  - The work runs in `spawn_blocking`, off the async runtime.
  - Settings → Advanced: `image_compression_enabled` (on by default), `image_compression_quality` (40–95, clamped read-side too) and `image_compression_max_dimension` (320–4096); documented in `config.example.md`, both wiki pages and the agent docs.
  - `image 0.25` (jpeg + png only) enters the tree for this; `figures.rs` and the interface-design note say why the crate is not a figure encoder.
- **agents**: live sub-agent conversations in the panel, stable roster order ([`ae1fe66`](https://github.com/xlbbb-cn/ai-chat/commit/ae1fe665284b2d4915687537757791c1309bd235))
  - 开关不再重排列表。排序键去掉 `enabled`（原 `Number(right.enabled) - Number(left.enabled) || name`，按一下整行就跳到「已启用」那一段），现在只按 `name`；`handleToggleAgent` 用 `agents.map` 就地替换后端返回的那一条，不重新 拉名单。开关只改自己和状态徽标，行留在光标底下
  - 运行中的子智能体在条目下就能读对话。`App` 收 `agent-task-start/-token/-reasoning/-tool/-done/-error` 六个事件进 `agentTranscripts`（`types.ts` 新增 `AgentTranscriptTask` / `AgentTranscriptEntry`）： 同种片段并进同一条目（一个回答是一段，不是一个 token 一个节点）、走已有的 400ms tick 批量刷新，首块立即刷一次所以行不会先空着；工具调用单独一行；上限 12 个任务 / 每任务 60 条 / 2 万字符
  - 面板只画最近一次任务，并按 `session_id` 过滤（新增派生 `panelAgentTranscripts`）：切到别的会话不会把上一个聊天的任务说明和回答挂在 那儿。同一 agent 再跑一次是新对话替换旧的，不堆叠
  - 折叠取「运行中锁定展开」：`conversationToggles[task_id] ?? running` 会让回答在 任务结束那一瞬被折叠掉——正好是最该读的时候。现在一次运行只要被展开就锁住， 跑完仍展开可读；面板没看着跑完的任务默认收起。块内 `stopPropagation`，读对话 不会误触整行的 enable/disable
  - 任务监视器入口从 设置 → 调试 搬到「子智能体」侧栏底部、**新建智能体**右侧： `AgentsPanel` 新增 `sessionId` prop（`App` 传入），页脚变成一行两个按钮 （主按钮 `flex:1`，监视器 `btn-secondary` + `faListCheck` 贴着自己的文字宽度）， `AgentMissionPanel` 用 `Portal` 挂在 `body` 下，沿用 `.mission-monitor-overlay/-modal` 那套壳；`SettingsPanel` 里那一行、 `showAgentMonitor` 状态与 overlay 一并删除，调试段只剩交互监视器、自进化记忆、 全局经验包
  - i18n：`agents` 段新增 `missions` / `missionsAria` / `missionsHint`（中英繁）， `settings.debug.agentMissions` 与 `settings.agentMissionsMonitorAria` 删除； `zh-TW` 补上这一轮漏掉的 `agents.conversation*` 六个键（补之前 `tsc` 是红的， 因为英文和简中先加、繁体没跟上）
  - 文档：wiki 的 `monitoring-and-logs` / `sub-agents`（中英）入口说明改成新位置； `docs/agents/architecture.md` 里「记忆面板在 agent missions 那一行下面」改成 「在交互监视器那一行下面」
  - 实测：`npx tsc --noEmit` 0 error、`npx vite build` ✓；localhost:1420 + IPC stub 的 DOM 探针（`.data/tmp/agents-panel-check.mjs`、`agents-missions-check.mjs`、 `agents-missions-zh.mjs`、`agents-missions-layer.mjs`）：切换前后顺序完全一致且 开关翻转、运行中一个对话块按流顺序落在 180px 内且无横向溢出（上限 220）、结束 仍展开、二次运行替换不堆叠；页脚两键同一行（间距 8px，中文 255+113px 不换行不 溢出）、弹窗在 Portal 里盖住侧栏、`×` 关闭、设置调试段已无智能体任务监视器行。 运行中的窗口仍是旧构建，已重建 release 二进制，重启后可见

**完整对比**：[v3.13.4...v3.13.5](https://github.com/xlbbb-cn/ai-chat/compare/v3.13.4...v3.13.5)

## [v3.13.4](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.13.4) — 2026-12-06

### 修复

- **mcp**: 面板不再把角标闪掉，测试闪电按有效性自动上色 ([`29e2386`](https://github.com/xlbbb-cn/ai-chat/commit/29e23863a28d8e18b46c9b8b30dbd4d06e0c15e8))
  - 角标闪一下不是动画，是"被卸载又挂回来"。`McpPanel` 用一个 `servers` 初值为 `[]` 的 effect 把 `servers.filter(enabled).length` 回声给 `App`：挂载后第一次 commit 就上报 `0`，工具栏的 `{activeMcpCount > 0 && …}` 直接卸载，等 `list_mcp_servers` 回来再挂上。派生的计数有两个写者，没有数据的那一个先说话。 用 25ms（≈一次真实 invoke 往返）的 stub 逐帧采样：缺席 174ms、约 10 帧；0ms 时两批更新合并提交，所以快后端能侥幸躲过——这也解释了它为什么"时有时无"
  - 面板现在只在读到的名单上说话：新增 `serversLoaded`，首读落地之前不上报 （`list_mcp_servers` 的 `.then`，以及同样会写名单的 `onMcpServersChanged` 刷新与 `saveEditing` 两条路径）。读失败时保持沉默，于是"打开面板反而把角标 清成 0"这条永久性的旧账一并销掉（原先只有重启才会恢复）。`App` 侧改传 `setActiveMcpCount` 本身而不是内联箭头：依赖数组从此表示"名单变了"，而不是 "父组件渲染了"——流式回复每个 token 都会渲染一次 `App`
  - `interface-design.md` 里 `.toolbar-btn-count` 一直是"label 流里的 11px/400 `--c-placeholder` 数字、无自有填充、hover/active 跟随 `--c-text`"，而 CSS 从 be71ae0 起是右上角的 accent 胶囊；比它早一小时的旧快照里还是 12px/500 `--c-muted`——这个位置漂移过两次。按文档定稿：数字回到文字流、等宽数字、 `--waiting` 保留 `--c-warning-text`（那一个才是状态）。实测 11px/400、 `#8E8E8E`、`position: static`、距标签 6px、垂直居中偏差 0px
  - 测试闪电自动变绿：面板对每个 enabled 服务器按"有效配置指纹"跑一次后端自己的 检查，绿=`--c-success`、红=`--c-danger`、未判定保持 `--c-muted`（"还没答案" 不等于"坏了"）；指纹不变不重跑（registry 每次保存都会推刷新），改配置或换 名单先清空判定，旧结论不会贴到新配置上。手动点击仍写进同一张判定表，图标与 横幅不会互相矛盾
  - `test_mcp_server` 加 `quiet: Option<bool>`：自动检查不写诊断日志，否则每次 打开面板都在日志里堆 `Test started / Test passed`，把服务器真正的 stderr 埋掉。 缺参数默认 `false`，老调用行为不变
  - 顺带把 "valid" 变真：`test_stdio_config` 现在也走 `command_exists`，与 `spawn_stdio_process` 拒绝启动的条件一致——以前命令写错也报 `Configuration valid`，绿点会撒谎；现在报 `Command not found in PATH: …`
  - 文档：`interface-design.md` 的 *Icon button* 一节补上"glyph 可以带 state， state 压过 hover 重绘"（这是新出现的视觉模式）；`workflow.md` 的 *Common gotchas* 加一条"面板不得在自己的首读落地前回报派生数字"，带实测数字
  - 实测：`npx tsc --noEmit` 0 error、`npx vite build` ✓、`cargo check` ✓ （Finished dev profile）；localhost:1420 + IPC stub 逐帧采样：开面板角标缺席 0 帧（修复前同法 174ms）、有效服务器 `mcp-action-btn--ok` `rgb(31,138,59)`、 后端拒绝时 `--fail` `rgb(192,57,43)` 且手动点击仍带原因横幅、禁用的服务器 保持中性 disabled
- **mcp**: count isError failures, exempt built-in tools, shorten names ([`cafb093`](https://github.com/xlbbb-cn/ai-chat/commit/cafb093592de49fb69f3d83f72cb1f8a69779bb3))
  - 失败守卫只治理 MCP 工具。`tool_failure_limit` 之前对所有工具生效：一个 `run_shell` 连败三次就把这个会话的工具禁掉，而内置工具的失败通常是调用本身的 问题（路径、参数、shell 语法），换个参数重试才是恢复方式——禁用之后提示还会 叫模型"换个工具或 MCP 服务器"，而此时根本没有别的工具能修它。主智能体 (`llm_complete/engine.rs`) 与子智能体 (`agents/helper.rs`) 现在都先按 `mcp_tool_map` 成员判定，再决定要不要调 `blocked_notice` / `record`；内置 工具那条路不记账，行颜色仍由 `outcome::measure` 单独决定。判据用注册表而不是 名字前缀：前缀会随命名方案漂移（这一轮就改了），而内置的 `mcp_self` 恰好长得 像旧式 MCP 名
  - MCP 工具级失败过去完全不计。规范里服务器内部失败是一次**成功**的 JSON-RPC 响应，判定在 `result.isError`，文本由各家自定（Playwright 写 `### Error` + `Error: …`）。`mcp::extract_tool_result` 是五条传输（stdio 池、 隔离 stdio、SSE、HTTP、streamable HTTP）唯一的出口，在那里把 `isError` 归一化 成 `MCP tool error:` 前缀，守卫与转录行（`turn_guard::tool_output_is_error` → `outcome::measure`）一起对齐。改之前这种失败不但不计数，还会被当成一次成功 把连续计数清零，行也显示绿色 done——所以 MCP 工具实际上永远禁不掉
  - 后台路由的 MCP 调用不再用占位符充任成功（结算处跳过记账，占位串既非成功也 非失败）；子智能体的失败判定改用 `counts_as_failure`，与主循环和 `docs/agents/modules.md` 的"取消不算失败"一致
  - 广告名从 `mcp_<16 hex>_<tool>` 缩短为 `f_<8 hex server hash>_<tool>`：工具名 可用长度 43 → 53 字符。超过 64 字符（供应商上限）时截到 46 并追加 `_<6 hex>` 的**原始名**摘要——两个长名不再塌成同一个函数名，短名保持可读不加尾巴； `sanitize_fn_name` 改成只保留 ASCII，中文工具名原本会让整个 payload 因为函数名 非法被拒
  - 撞名时 hash 段自动加长。8 位前缀可能被两台服务器共享（~4×10⁻⁹/对）， `mcp::resolve_fn_names` 按**完整** id 哈希排序——不看名单顺序，所以启用/停用 别的服务器不会给任何工具改名——第一名保留 8 位，其余每轮加 2 位到 10/12/14/16。 宽度不同永远拼不出同一字符串，循环必然收敛；同一 id 的同名对最后靠宽度区分成 两个可用名字，而不是互相顶掉。两个入口都改成"先收集、后命名"： `engine.rs::build_turn_tools` 与 `helper.rs::load_enabled_mcp_tools`
  - 前端 `toolKinds.ts` 用 `/^(?:f_[0-9a-f]{8}|mcp_[0-9a-f]{1,16})_/` 认 MCP 族： 同时兼容旧拼写，交互日志里的历史行仍有 MCP 图标；`mcp_self` 与普通工具都不会 误判（旧写法 `startsWith("mcp_")` 会把 `mcp_self` 也算进去）
  - 文档与文案：三语 i18n 的标签/hint 改成"MCP 工具连续失败次数上限（内置工具不受 此限）"；`modules.md` 与 `architecture.md` 补上守卫范围与命名规则； wiki 的 `tools-overview` / `configuration-and-backup` 同步；`mcp-servers.md` 的 "工具如何到达模型"一节原本写着"工具名不加服务器前缀"，早在 `mcp_<hash>_` 时代 就过时了，现在如实写明 `f_<8 位哈希>_`、64 字符上限、截断摘要、ASCII 规则与 加长规则
  - 实测：`cargo check` 无 warning；`cargo test --manifest-path src-tauri/Cargo.toml --lib -- mcp:: resolve guard::` 35 passed（新增 `iserror_results_read_as_tool_failures`、 `long_tool_names_stay_distinct_and_within_the_provider_limit`、 `colliding_server_hashes_get_a_longer_segment`、 `identical_servers_do_not_loop_forever`）；`npx tsc --noEmit`、`npx vite build` 全过（仅既有的 chunk 体积告警）；`.data/scripts/i18n-hint-length.py` 无新增 超长 hint。运行中的进程仍是旧命名，重启后 MCP 工具名才会变成 `f_…`

**完整对比**：[v3.13.3...v3.13.4](https://github.com/xlbbb-cn/ai-chat/compare/v3.13.3...v3.13.4)

## [v3.13.3](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.13.3) — 2026-12-05

### 新增

- **window**: 4px corner on the main frame, painted by the webview ([`78806a6`](https://github.com/xlbbb-cn/ai-chat/commit/78806a68ceb03ebea45ffbc71941282396701bc9))
  - 主窗口是无边框窗口，系统不给它圆角：Windows 的 DWM 只圆角通知卡片 （`round_window`，8px），Linux 的圆角属于 WM，都不认识这个自绘的窗口框。所以 角在 webview 里画：`index.html` 给 `<html>` 挂 `data-window="frame"`， `App.css` 用 `clip-path: inset(0 round var(--r-window))`（`--r-window: 4px`） 一刀切掉四角，标题栏、启动屏、玻璃洗色都在 root 里，同一条规则一起收边
  - 只加 clip 是看不见的，因为 root 上的裁切够不到 canvas：`html` / `body` 的底色 会传播到 canvas，由视口绘制。实测（同色填充，裁切开/关对比）角上像素完全一样。 于是页面底色下沉一层到 `body::after`（`z-index: -2`，仍在洗色 `body::before` 的 `-1` 之下，洗色与底色的层级关系与之前一致），canvas 留空，交给窗口自身的 `transparent(true)` 去透出桌面——角才是真的空
  - `data-vibrancy` 下 `::after` 不上色：那里桌面本身就是底，涂 `--c-bg` 会把玻璃 又压回不透明
  - macOS 是唯一还有原生圆角的平台：vibrancy sheet 改取 `FRAME_CORNER_RADIUS` （4px），否则 8px 的弧会从 4px 的角外面露出来；通知卡片仍用 `WINDOW_CORNER_RADIUS`（8px，即 `--r-toast`，那是 DWM 自己的圆角）
  - 文档：`interface-design.md` 的 *Radii* 一节重写——`--r-window`（主窗口自己的角， 画在 `body::after` 的底色上）与 `--r-toast`（卡片窗口的角，OS 给的）分开讲； `lib.rs` 里过时的 `docs/agents/DESIGN.md` 引用改指 `interface-design.md`
  - 实测：`npx tsc --noEmit`、`npx vite build`、`cargo check` 全过；900×600 截图上 每角只有 5–7 个像素变化（4px 弧的抗锯齿），中央与上下边条 0 像素变化——底色 从 canvas 搬到 `::after` 没有动到画面任何一处，除四角
- **start-screen**: welcome field — a double helix turning and drifting in liquid ([`d24e17a`](https://github.com/xlbbb-cn/ai-chat/commit/d24e17a2d7e96eece09cbe755468145ec27c2d78))
  - 背景从空状态搬到真正的欢迎页（启动遮罩）：`WelcomeField` 挂进 `StartScreen`， `PipelineField.tsx/.css` 与 `welcome-field.html` 画廊一并删除，验证改在 `start-screen.html`（遮罩 910×460，field 与 veil 同框、z-index 0 / face 1）
  - 双螺旋改为画布逐帧投影：`P(s, φ) = axis(s) + normal(s)·R·cos φ + ẑ·R·sin φ`，丢掉 ẑ 后落点深度为 `R·sin φ`，粒子转到正面变大变亮、转到背面沉进墨里；连接杆长度取 `2R·|cos φ|`，侧看实、交叉处消失——管子之所以成管靠的是深度，不是形状
  - 不再是直的：轴本身是曲线，两条异号长波各自游走（46px / 1600px 轴长 @0.12 rad/s； 21px / 700px @−0.19 rad/s），整幅再以最慢的钟摆漂移（15×10px @0.09 rad/s）并摆动 倾角 ±2.2°，管径沿长度呼吸 ±6%；截面骑在轴的**局部法线**上，弯折处两股不会切角。 周期互不整除，形状不会重复——像营养液里悬着的一缕丝，而不是转台上的弹簧
  - 直径收到原来的 1/3：`radius = min(50, max(22, min(w, h) × 0.053))`（910×460 下直径 约 49px，此前 147px）；螺距改由高度决定 `min(470, max(300, h × 0.65))`，于是收细 只改粗细、不改圈数，笔记本与显示器也不会对螺旋松紧各执一词
  - 基因连接杆加密：`RUNGS_PER_TURN` 8 → 16，轴向约每 21px 一根（原 35px）；管细了以后 一根杆只有几像素长，稀了就像一条点线，杆子才是“碱基对”的那句话
  - 玻璃质感：`.welcome-field-frost` 用帧自身 `--glass-blur` 的十二分之一做 `backdrop-filter`（`data-glass="off"` 就没有这层玻璃，螺旋照旧），再压一道左上主 高光与一道右下反向微光，玻璃才有朝向；两个光团各按 21s / 29s 漂移
  - 成本与降级：一个 canvas 一个 rAF，DPR 上限 2.5，页面隐藏即停，`ResizeObserver` 重新量尺不重启，画布脱离文档时循环自行结束；`prefers-reduced-motion` 画一帧静帧 （`STILL_SPIN` 0.62，两股张开，仍一眼是螺旋），光团停在首帧
  - 文档：`interface-design.md` 的 *Welcome field* 整段重写（画布/深度模型/摆动参数/ 直径与螺距公式/连接杆密度/玻璃/降级/成本），*PATCH v2.0* 里两处旧描述同步； `modules.md` 组件清单与 `StartScreen` 注释改正
  - 实测：画布 910×460、dpr 1；沿轴分箱量得垂直展宽中位 48–50px（恰为 147 的 1/3）， 轴中心相对直线拟合游走 −25 … +46 … −71px（S 形，非直杆）；1.2s 内像素哈希连续变化 （在动）；reduced-motion 下 1.5s 内哈希不变、`document.getAnimations()` 为 0
- **empty-state**: welcome field — halo, hyperbola particle waves and starlight behind an empty chat ([`400d8cc`](https://github.com/xlbbb-cn/ai-chat/commit/400d8cceb715b1b99678bcf795c875e725496d08))
  - 空状态背后新增动态背景 `WelcomeField`：调色板强调色聚成的淡色光晕（19s 呼吸）+ 四条双曲线（x²/a² − y²/b² = 1，a = 76/168/282/420，各两支）上的粒子流 + 22 颗确定性散布的微星
  - 粒子只画 dash（0.1 实线 / 17 间隔、圆头，曲线本身不成线），靠 `stroke-dashoffset` 沿曲线行进；一条 keyframe 正好走过一个 dash+gap，循环无缝； 速度 27–45s、相位与方向按 :nth-child 分行差异，八股合成一道波
  - 全部 SVG + CSS，无逐帧 JS：空闲不产生帧工作；`prefers-reduced-motion` 停掉呼吸、 行进与闪烁，留下一幅静态画面（光晕与粒子仍在，只是不动）
  - 新增三个 token——`--c-welcome-glow` / `-wave` / `-star`，全部由调色板的 `--c-accent` 与 `--c-muted` / `--c-text` 推导：Default 与 Cream 是淡蓝，Macaron 随调色板转淡玫瑰，palette 块无需重复任何值；暗色下提高 alpha，让光晕成为光源
  - 挂在 `.messages` 自己的盒子（新增 `position: relative`）而不是问候语的 420px 列， 光晕才能铺到窗口边缘；`.empty-state` 提到 `z-index: 1`，首条消息出现即卸载
  - 新增 dev 画廊 `welcome-field.html`（不参与构建），可在六种主题×调色板组合下对照， 并可用 reduced-motion 模拟看静态帧
  - 文档：`interface-design.md` 的 *Ambient field* 段改写为 *Welcome field*（原组件已在 a05d057 删除，文档一直悬空）+ token 表三行 + Motion 段的例外说明；`modules.md` 组件清单同步；`StartScreen.css` 与 `.empty-tip` 注释里对旧字段的引用改正
  - 实测：真实 dev webview 中 field 与 messages 同框（1000×603）、z-index 0 / 1、 8 条波 + 22 颗星、35 个动画；渲染截图里粒子到解析曲线的距离中位数 1.28 单位， 77% 落在 2 单位内（即点半径），说明画出来的就是设计的那族双曲线

### 修复

- **empty-state**: keep the rabbit's glance on the eye group the face actually renders ([`86db228`](https://github.com/xlbbb-cn/ai-chat/commit/86db2284e1f83a4107a2774862da66eec2b0bac6))
  - 根因：effect 挂载时取到的是装饰 <div> 里的 <g class="rabbit-hop-eyes">， self_evolution_mode 落定后同一位置换成 <button>，React 重建整个 SVG；依赖只有 [messages.length, dreamState]，effect 不重跑，于是 transform 一直写进已脱离文档的 旧节点（dev webview 实测 connected:false / live:false），可见的眼睛永远不动。 d6ae04d 与 f1d0a6f 只改“怎么写 transform”，所以都没修好。
  - 写入前现查眼睛组（.rabbit-hop-eyes），任何重挂都不再吞掉目光
  - selfEvolutionMode 进依赖，模式落定时 effect 重挂；清理改 reset()，对活节点回正
  - docs/agents/interface-design.md：Empty-state nap face 段补上目光规范 （5.2 / 2.8 单位上限、84px 满偏、离开窗口回正、reduced-motion 停用）
- SVG transform attribute instead of CSS style on eye group ([`f1d0a6f`](https://github.com/xlbbb-cn/ai-chat/commit/f1d0a6ff3cd88d4012504297beb5e22de7d8f8fc))
- rabbit eyes not following pointer — set transform directly on SVG group instead of CSS custom properties ([`d6ae04d`](https://github.com/xlbbb-cn/ai-chat/commit/d6ae04d261d4ffcc332664b78705caa52136f326))

### 性能

- **start-screen**: thin the welcome field's particle grain and cap its backing store lower ([`d23abfa`](https://github.com/xlbbb-cn/ai-chat/commit/d23abfa2d34ca955405b0cd5670b4da80a19d1de))
  - DOT_STEP 7 → 10：每条链粒子少三成（~292 → ~205 个/帧）。连接杆按 `round(pitch / RUNGS_PER_TURN / DOT_STEP)` 落在采样点上，round() 正好吸收 这次变化：轴向间距 21px → 20px，梯子密度不变
  - MAX_DEVICE_PIXELS 4.2M → 2.6M：这张图最细的特征是 ~2px 的粒子，上面还压着 `.welcome-field-frost` 的 2.4px 模糊，超过 200 万设备像素没有可分辨的信息； 1440×900@dpr2 的 backing 从 5120×2880 降到 2039×1274，逐帧 clear/fill 面积减半
  - 实测（start-screen 画廊，910×460，dpr 1，同一页面内 A/B 对比：先测带背景、 再移除 `.welcome-field` 复测）：每帧绘制 **0.84 ms**（批处理优化前 ~5.7 ms， 本次改动前 ~1–2 ms），帧间隔无掉帧（p99 与无背景时相同，12 ms）
  - 墨量：亮像素 1619 → 1432（−12%）——粒子少三成，但连接杆与点的有效面积没跟着 减，丝仍是连续的珠链，没有断成点阵
- **start-screen**: keep the welcome field's paint off the frame budget ([`3fd85e8`](https://github.com/xlbbb-cn/ai-chat/commit/3fd85e8dcddf72423ca1037aefa99944d4296840))
  - 实测（同一组件、同一 CSS，dev 画廊 910×460，dpr 1）：逐帧 ~5.7ms、p95 帧间隔 33ms（掉帧） → 逐帧 ~1–2ms（p99 4ms）、p95 17.2ms（60fps 不再掉帧）；去掉背景前后总耗时差落在噪声内
  - 粒子按深度分 8 档，每档合成一条 path 一次 fill：584 次 fill → 8 次；连接杆分 3 档： 约 60 次 stroke → 3 次
  - 小点由 arc 改 rect（半径乘 √π/2，面积与圆点相等，墨量不变），bend 与其斜率共用一次 sin/cos，法线长度改用 √(1+slope²) 免去 hypot，逐样本不再产生临时对象
  - backing store 增加面积上限 4.2M 设备像素（比例仍 ≤2.5）：大窗口 + 高 DPI 下不再分配 几百 MB 的画布，clear/fill 也不必为看不见的细节逐帧付费
  - 主 chunk 体积：JS +2652B raw / +776B gz，CSS −1453B raw / −347B gz（替换掉 PipelineField 与其全屏 SVG），净 +1.2KB raw / +0.43KB gzip

### 重构

- remove ambient particle field from empty state; sunken toolbar group style ([`a05d057`](https://github.com/xlbbb-cn/ai-chat/commit/a05d0577d1bc8cdf7baa25f087135288ecf73c7b))
- unify sidebar panel container styles into SidebarPanel component; badge toolbar enable count ([`be71ae0`](https://github.com/xlbbb-cn/ai-chat/commit/be71ae0625aca255c5e99a15dc38222f35377ad5))

### 文档

- merge DESIGN.md into interface-design.md, sync wiki to v3.13.2 ([`d26b46d`](https://github.com/xlbbb-cn/ai-chat/commit/d26b46d2413314db4495b0226219b9b14da19ceb))
  - docs/agents/DESIGN.md merged into interface-design.md (single source of truth of the visual contract); the old file is deleted and every reference in src/, docs/agents/, AGENTS.md and CHANGELOG history is repointed
  - docs/wiki (zh/en): content synced from v3.8.0 to v3.13.2 — notification card geometry 348x82, tool states four to eight with category hues, result last-line truncation, log clear/compact moved to Settings > Debug, security-check section (injection probe + per-turn accounting), architecture gains webview_menu.rs and the shared reqwest clients
  - docs/site regenerated (40 pages, no broken links), nav banner v3.13.2
- **changelog**: add the v3.13.2 section ([`b606b60`](https://github.com/xlbbb-cn/ai-chat/commit/b606b608b61122696d8311d7a2aca18e16ca1c34))

**完整对比**：[v3.13.2...v3.13.3](https://github.com/xlbbb-cn/ai-chat/compare/v3.13.2...v3.13.3)

## [v3.13.2](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.13.2) — 2026-12-05

### 性能

- **fonts**: split the MiSans subset into a core and a tail unicode-range slice ([`bf716ed`](https://github.com/xlbbb-cn/ai-chat/commit/bf716ed0607cb37fade728b5c9ff0b3efd3926b8))
  - 原来只有一个 3.5 MB 的 misans-var-cn.woff2：webview 第一次画中文就要读整份文件，中文界面每次启动都付这个代价。
  - 现在切成两片，靠 unicode-range 分工：core（733 KB）装的是 app 自己中文文本用到的字——i18n 目录 ∪ docs ∪ 源码注释按字频取到 99% 覆盖——外加标点与符号块；tail（2.84 MB）是其余覆盖（GB2312 ∪ Big5 一级字剩下的部分）。
  - 是分区不是裁剪：两片 cmap 不相交、并集正好等于原文件可用的 9 225 个字形，轮廓和 wght 轴原样保留，所以只要都加载过，渲染结果和以前逐字一致。
  - @font-face 规则由脚本从产物反写进 misans-slices.css（App.css 顶部 @import，必须排在任何规则之前），范围不可能和文件漂移；脚本跑完会重新读两个产物，不满足分区就退出。
  - 顺手丢掉原文件里 @font-face 从未声明过的 191 个 Latin-1 字形：拉丁由 Inter 覆盖，这些字形本来取不到。
  - scripts/build-fonts.py 重构：master 降级为 .data/tmp 里的中间产物（不进仓库），新增 --reslice-from，重切不需要 260 MB 上游；连跑两次产物字节一致。
  - 实测：首次画中文 3.56 MB → 733 KB；core 覆盖 app 自身中文语料 99.31%，UI 文案一个字都不落在外片；dist 12.63 → 12.65 MB（+18 KB 的分片与 CSS 开销）。
- **build**: one katex copy, woff2 fonts only, honest vendor chunks ([`2e3fdbc`](https://github.com/xlbbb-cn/ai-chat/commit/2e3fdbc98e36dad62bf3d2150442cfc1c87017a2))
  - KaTeX 在依赖树里有三份：应用自己 ^0.17.0、rehype-katex 硬依赖的 ^0.16.0、mermaid 的 ^0.18.0。前两份用 npm overrides 对齐到 0.17（rehype-katex 只调 renderToString，构建产物实测渲染一致），MarkdownPreview 因此从 434 kB 降到 172 kB。
  - katex.min.css 每个字重都声明 woff2/woff/ttf 三种来源，后两种在当前所有 webview 上都是死重量：构建前剥掉，产物少 817 kB / 40 个文件，@font-face 仍是同一批 woff2（检查过每个 url 都能解析）。
  - `^katex$` 别名指向 ESM 构建，避免 CJS/ESM 两份同时进图。
  - manualChunks 把 react 运行时和 @fortawesome 图标分成具名 chunk：原来它们分别躺在 contextMenu-*.js 和 index-*.js 里，对着构建产物根本认不出谁是谁（字节数不变，只改可读性）。
  - 实测：dist 13.70 MB → 12.63 MB，JS 8.04 MB → 7.78 MB，woff/ttf 归零。
- **agents**: fold agent selection into the planning call ([`c6574bf`](https://github.com/xlbbb-cn/ai-chat/commit/c6574bf6c7a565f14e54127968afe76ba42b5703))
  - 规划前那次独立的名单选择（select_agents）并进规划请求：一次回答"要不要委派、谁参与、 任务是什么"，每轮省掉一个 RTT —— 思考型规划模型上是一到五秒。
  - 任务里出现的智能体一定进参与者名单：答复漏写就补回来并记一条日志，而不是把任务交给 执行器手里没有的 agent。
  - 名单为空、写了不存在的 id、或置信度低于 0.5 时退回全量名单，沿用原来"宁可放宽也不失败" 的规则；两次都解析不出来时仍退回"最有能力的智能体跑单任务"，同时给出全量名单。
  - auto_configure 关闭、以及委派提示已判定多任务这两条路径不变，继续走 plan_tasks。
  - 提示词共用段落（工作区/交付目录、任务字段、名单规则）抽成函数，两个入口不再各写一份。
  - 同步更新 architecture.md、wiki（中英）、三条 auto_configure 提示文案。
- **http**: share one reqwest client per transport policy ([`6af7e8b`](https://github.com/xlbbb-cn/ai-chat/commit/6af7e8bd0af1805c6d2fb1af47ed85c44a9b3317))
  - 每个回合都新建一个 reqwest::Client：连接池是空的，首字之前要多付一次 TCP + TLS 握手， 两个并发回合也无法共用连接。
  - 三种用途（流式聊天 / 短请求 / 子代理）各自缓存在 OnceLock 里，交出去的只是 Arc 克隆， 调用方一行都没改。
  - 子代理带 User-Agent、聊天流不带，所以两者刻意不共用池子：网关靠这个区分后台流量和对话。
  - 构建失败不进缓存：下一个回合重试，而不是让进程带着坏传输一直活下去。

### 文档

- **changelog**: v3.13.1 ([`1b19c53`](https://github.com/xlbbb-cn/ai-chat/commit/1b19c53bb37a0098d29a9d39ab04c92845f9eeed))

**完整对比**：[v3.13.1...v3.13.2](https://github.com/xlbbb-cn/ai-chat/compare/v3.13.1...v3.13.2)

## [v3.13.1](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.13.1) — 2026-12-05

### 修复

- **settings**: gate Clear logs / Compact DB on the running turn and veil the busy one ([`9632380`](https://github.com/xlbbb-cn/ai-chat/commit/9632380999644f0b9d646b6e30bcac6c3db21f16))
  - 两个按钮在有请求进行时一起禁用：原来只挡住 Compact DB，清理日志在对话中仍可点。
  - 运行中的按钮盖一层遮罩 + 旋转图标：标签保持占位（宽度不跳），文字设成透明只为屏幕阅读器保留，不再和遮罩糊在一起。
  - 遮罩盖满 3px 透明边框，`aria-busy` 取消共享的 :disabled 50% 透明度；color-mix 之前先给一个不透明背景兜底。
  - 三语补 `settings.debug.clearTurnActive`（清理按钮的对话中提示）。

### 重构

- **monitor**: drop the clear/compact buttons from the monitor header ([`c2e11a9`](https://github.com/xlbbb-cn/ai-chat/commit/c2e11a9cf716eaa4681df94407cf315f28687e69))
  - 清空日志与压缩数据库只在设置 → 调试里操作：监视器是只读的观察窗，不该再有第二个下重手的入口
  - 一并删掉随之无用的 maintenance / status 状态、两个处理函数、.monitor-status 样式和两条 i18n 文案
  - 刷新按钮不再等维护动作，只看 busy / loading
  - 顶栏保留「删除会话后压缩」开关，它管的是删聊天那条路径，与这两个按钮无关

### 文档

- **changelog**: v3.13.0 ([`35f84e2`](https://github.com/xlbbb-cn/ai-chat/commit/35f84e251c1641b7c93e803d7823cf7233eee765))

### 杂项

- bump version to 3.13.1 ([`d7d7a92`](https://github.com/xlbbb-cn/ai-chat/commit/d7d7a92400240e3107f87af4e1cdf2cce8b317c7))

**完整对比**：[v3.13.0...v3.13.1](https://github.com/xlbbb-cn/ai-chat/compare/v3.13.0...v3.13.1)

## [v3.13.0](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.13.0) — 2026-12-05

### 新增

- **settings**: check the endpoint for injected prompts, tools and user content ([`0460bb2`](https://github.com/xlbbb-cn/ai-chat/commit/0460bb23ca339f8c038b08224375653c8e8542ba))
  - 设置新增「安全检查」分区：探针发一条 hello（不带 system、不带 tools、max_tokens 1），读 usage.prompt_tokens 判偏差；可疑或高风险时再发一次让模型自述收到的指令与可调用工具。两次请求都声明零工具，所以自述里出现的任何工具名都是服务端塞进去的
  - 第二项检查按轮记账：api_requests 新增 user_chars / body_chars / prompt_estimate 三列，相邻请求「实测增量 - 估算增量」超过阈值（默认 256 token，UI 可调、可关）即报用户内容注入风险；压缩导致的负增长标 skipped
  - 估算走 tiktoken cl100k 而不是 chars/4：后者把中文低估四倍，普通一轮就会误报；记账关掉时完全不计算
  - 新命令 run_injection_probe / get_user_injection_report；探针不写 api_requests，不污染第二项的账
  - SecurityCheckCard + 三语 i18n，样式只用既有 token

### 杂项

- bump version to 3.13.0 ([`37bed94`](https://github.com/xlbbb-cn/ai-chat/commit/37bed94c986c429a2ae9b3cc03fa116460159243))

**完整对比**：[v3.12.9...v3.13.0](https://github.com/xlbbb-cn/ai-chat/compare/v3.12.9...v3.13.0)

## [v3.12.9](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.12.9) — 2026-12-04

### 修复

- **chat**: validate workspace paths before rendering file-path chips ([`ab79a1c`](https://github.com/xlbbb-cn/ai-chat/commit/ab79a1c2c185ca115447ec2ca837fc4c70076d61))
- **chat**: uniform spacing between thinking/toolgroup/background/todos cards ([`7fa73e0`](https://github.com/xlbbb-cn/ai-chat/commit/7fa73e08afc73b6b3c2ce69c0933e4f65e426e9d))

**完整对比**：[v3.12.8...v3.12.9](https://github.com/xlbbb-cn/ai-chat/compare/v3.12.8...v3.12.9)

## [v3.12.8](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.12.8) — 2026-12-04

### 新增

- **chat**: render local image paths in assistant replies ([`3aeadb7`](https://github.com/xlbbb-cn/ai-chat/commit/3aeadb78d6ffa0e0c4744f1716ae65fd530dd14b))
  - Rust：`read_workspace_image` 命令走 `normalize_input_path` + `resolve_safe_path` 沙箱（与 open_target 同源），扩展名白名单 + 8 MiB 上限，返回完整 data URL；含 `image_mime` 单测
  - 前端：占位 → hydration 带 path→dataUrl 缓存（FIFO 上限 32，防止 base64 无界堆积），失败静默回退
  - 修复：markdown-it 会把图片目标百分号编码（`E:\a\b.png` → `E:%5Ca%5Cb.png`）并把行首 `..` 转成 `…`，两者都在识别前还原， 否则沙箱解析失败
  - 远程图片与内联 base64 行为不变；用户消息仍走 mdLiteral，无回归
- **chat**: render file paths in assistant replies as clickable accent links ([`167d6bb`](https://github.com/xlbbb-cn/ai-chat/commit/167d6bbd00f9b217231f31eee8f9abc65abbbe33))
  - ChatMessage.tsx: 新增 highlightFilePaths DOM-walk pass（幂等，仿 @mention 高亮）， 在助手消息 innerHTML 重建后运行；.message-content 委托 onClick 新增 .file-path-token 分支，调用 openWorkspaceTarget(path, "reveal")， 失败以 warning notice 呈现
  - token 规则：含 / 或 \ 分隔符 + 文件扩展名，行首或空白后开始； and/or、TCP/IP、chapter 4.2、URL 及围栏代码块均不命中； 行内代码中的路径同样渲染；markdown-it typographer 会把路径头 .. 转成 …， 已在 filePathToken 中还原
  - ChatMessage.css: .file-path-token 使用 --c-accent-text + 500 字重 + hover 下划线
  - i18n (en/zh-CN/zh-TW): 新增 chat.filePathRevealTitle / chat.filePathRevealFailed
  - docs/agents/modules.md: 补一行正文路径渲染约定

### 修复

- **build**: quiet the Windows-only dead code on a Linux build ([`d867b7a`](https://github.com/xlbbb-cn/ai-chat/commit/d867b7a8a891422eb0272fbd130094ecbe6bb9f1))

### 杂项

- bump version to 3.12.8 ([`a37d00d`](https://github.com/xlbbb-cn/ai-chat/commit/a37d00deeac6d5129cb4ef9335e0f3db57760b40))

**完整对比**：[v3.12.7...v3.12.8](https://github.com/xlbbb-cn/ai-chat/compare/v3.12.7...v3.12.8)

## [v3.12.7](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.12.7) — 2026-12-03

### 新增

- **macos**: real window vibrancy for the main frame ([`f30c758`](https://github.com/xlbbb-cn/ai-chat/commit/f30c758648ba362c598af85847cd8fd319e9e8f1))
  - `apply_window_backdrop` 拆成三个平台实现：Windows 的 Mica/Acrylic 配方 原样不动；macOS 新增 `NSVisualEffectView` sheet （`UnderWindowBackground` + `FollowsWindowActiveState` + 8px 圆角—— 只有它能模糊「窗口背后的全部内容」，`WindowBackground` 更像一层面色， `HudWindow` 强制自己的暗色）；Linux 仍是 `None`，走自绘底纹。
  - 外观只在显式 `light` / `dark` 时 pin：`window.set_theme` 在 macOS 是 app-wide 的 `NSApp.setAppearance`，会连带冻结 webview 的 `prefers-color-scheme`，而 `App.tsx` 的监听正是靠这个查询跟随系统主题， 所以 `auto` 必须 `set_theme(None)`，否则切一次系统外观后就再也跟不动。
  - 通知卡：`.transparent(true)` 去掉 macOS 的 cfg（卡片自己的 `Popover` sheet 以前一直被不透明 webview 挡着，现在才真的可见）； `apply_notify_backdrop` 改为按平台分派，避免在卡片上叠 `UnderWindowBackground`；两个表面都先 `clear_vibrancy` 再 apply， live preview 不会再叠 sheet。圆角收敛到 `WINDOW_CORNER_RADIUS`。
  - 前端与文档同步：`WindowVibrancy` 加 `vibrancy`；DESIGN / architecture / interface-design / AGENTS / wiki 里「macOS 没有窗口背板」的说法改成 Linux 专属，并记录 App Store 的代价。

### 杂项

- bump version to 3.12.7 ([`c976110`](https://github.com/xlbbb-cn/ai-chat/commit/c976110f0bc640ccf99ae98f56a61a33b92d7919))

**完整对比**：[v3.12.6...v3.12.7](https://github.com/xlbbb-cn/ai-chat/compare/v3.12.6...v3.12.7)

## [v3.12.6](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.12.6) — 2026-12-03

### 新增

- **ui**: one counter chip for both cards, a progress track for the plan ([`57d061c`](https://github.com/xlbbb-cn/ai-chat/commit/57d061cabc7d6fd23378e46d8e6b05d300db80aa))
  - 新增共享原子 `.card-count`（App.css）：18px 高（16px 文字行 + hairline）、11px、 `--c-muted`、tabular-nums、1px `--c-border`、4px 圆角、透明底。高度显式给出， 不再依赖继承的 leading；两种卡片的本地重复声明删除。
  - 计划卡片在那枚数字前加入进度条：2px 轨道（`--c-border`、2px 圆角、40px 固定宽， 与输入框那条转换进度条同规格），填充用卡片自己的 `--c-card-plan-rule`，只做宽度 过渡 `var(--t-dur)` / `var(--t-ease)`，`prefers-reduced-motion` 下取消。
  - 进度条是 `role="progressbar"`，带 aria-valuenow/max 与 i18n 无障碍名 （新增 `chat.todoProgress`，en / zh-CN / zh-TW）；可见的「1/2」标 `aria-hidden`， 单独念出来只是标点，数字由进度条统一朗读。
  - `docs/agents/interface-design.md` 补两条规范：counter chip 的统一盒，以及计划卡片如何画进度。

### 杂项

- bump version to 3.12.6 ([`7b662e8`](https://github.com/xlbbb-cn/ai-chat/commit/7b662e8bdb34d4052c77d67bb99709f4eb588359))

**完整对比**：[v3.12.5...v3.12.6](https://github.com/xlbbb-cn/ai-chat/compare/v3.12.5...v3.12.6)

## [v3.12.5](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.12.5) — 2026-12-03

### 新增

- **ui**: align the top chrome and quiet the empty composer ([`34c08a7`](https://github.com/xlbbb-cn/ai-chat/commit/34c08a794508b86cefc86ac71473e9772e32a55d))
- **ui**: slate canvas, one-row cards, persisted thinking time ([`7ebf3ff`](https://github.com/xlbbb-cn/ai-chat/commit/7ebf3ff3f05e3d9e32756863dca87be3aa09bc41))
  - `src/App.css`：画布换成石板色 `#F8FAFC`，面板仍是纯白——分层靠一档明度而不是阴影； 边框转 Slate 200/100，思考 / 工具 / 计划 / 后台四类卡片的着色统一收成 `var(--c-surface)`，只留 kind 色的 2.5px 前导竖线说话。
  - `src/components/ChatMessage.{css,tsx}`：思考卡从「标题 + 两行滚动预览」改成单行头部 （kind 标记 / 标题 / 实时状态 / 耗时 / 折角），折叠态换成两行 peek（`--ts-peek-lead`、 `--ts-peek-detail`，dark 单独覆盖），流式时不再有第二套布局在动。
  - `ToolCallGroup`、`TodoList`、`BackgroundTaskGroup`：折角统一成同一个箭头旋转，不再 right / up / down 换图标；三张卡与思考卡共用 35px 头部高度。
  - 思考耗时：`llm_client.rs` 把思考阶段的收尾从「首个回答 token」扩展到工具调用与无回答 结束（`close_reasoning`，幂等），`events.rs` 的 `chat_usage` 增加 `reasoning_ms`（未测量 时省略，与「想了 0ms」区分开），前端 `App.tsx` / `backgroundTurns.ts` 合计后写进 `usage_meta`，`types.ts` 补字段——重开会话仍显示当时的思考时间。
  - `src/i18n`：`chat.reasoningNow`；`scripts/kind-ink-check.py` 跟随 `var()` 别名解析 token， 卡片底色改成别名后仍能量到对比度。
  - `docs/agents/interface-design.md`：调色板表、边框表与 Code/Reasoning 面同步石板色，并补上思考卡 与 peek 的契约。
- **fonts**: Inter for Latin, MiSans for Chinese, drop the RazerF5 face ([`fe7eedd`](https://github.com/xlbbb-cn/ai-chat/commit/fe7eeddd73c38fe0142b0541ae309ef4e27dca59))
  - 只在 :root 定义 --font-sans / --font-mono 两个 token，调用点不再写字体栈； App.css、MarkdownPreview.css 里 4 处重复栈与 4 处等宽栈统一收口。
  - 字体是子集：Inter 变量 latin 68KB（+ 真斜体 74KB），MiSans 变量 GB2312 ∪ Big5 一级 ∪ 应用 i18n 用字 3.4MB，wght 150-700 一字重区间全覆盖。 MiSans 带 unicode-range，纯英文会话根本不读那 3.4MB。
  - 删除 src/assets/Web Fonts（RazerF5 的 woff2 + woff）与官网的 razer-f5.woff2； 文档站改用同一份 Inter 子集。
  - 打印/PDF：应用内 iframe 路径读 --font-sans / --font-mono token，standalone 仍用系统字体（文件在临时目录打开，够不到打包的资源 URL）。
  - 设置 → 关于新增字体署名（MiSans 许可要求在软件中注明）。
  - scripts/build-fonts.py 可复现地重建三个 woff2；DESIGN / tech-stack / architecture 三份文档同步，许可原文与声明随字体一起入库。
- **start**: boot veil with a pipeline field, gated on the launch ([`e22004e`](https://github.com/xlbbb-cn/ai-chat/commit/e22004e061286e5764b37d386f6be2dce7aba652))
  - StartScreen + PipelineField: the titlebar's glass over a running line, the app's rabbit lattice and one status line, on the same backdrop the titlebar shows — the shell's layers are hidden while it is up, so the veil never shows the home page it is covering.
  - The handoff shares one clock: the glass fades over --t-dur while the app rises under it, and the ambient field resumes on the same signal instead of switching on a frame after the veil unmounts.
  - The launch pass now has a contract the veil can follow: MaintenancePhase and StartupMaintenance in events.rs, MaintenanceState with write-then-emit in db/logs.rs, the `checking` phase claimed synchronously in setup (a webview that loads mid-pass must not read `idle`), and get_startup_maintenance_state for exactly that late reader. run_launch_pass always publishes a terminal phase.
  - Drop the .toolbar-group hairline between Tools and History: the toolbar's own gap already spaces the cluster from History, and the rule was the only vertical line in the row. DESIGN.md records that now.
  - docs: DESIGN PATCH v2.0 (the start screen), the launch contract in architecture.md, the file map in modules.md.
- **update**: download process  move up ([`25003c6`](https://github.com/xlbbb-cn/ai-chat/commit/25003c6d037cea020dd712b6dd07d0a35d67690f))

### 修复

- **backup**: restore chat.db when importing a backup ([`75a856e`](https://github.com/xlbbb-cn/ai-chat/commit/75a856ea6b5a5cf756882cc1cb0a488da22c31d2))
  - `src-tauri/src/backup.rs`：导出一直往包里写 `chat.db`，`import_backup` 却从不读它 ——`zip.start_file("chat.db", …)` 是全仓库唯一提到它的地方，于是「导出备份 → 在新版本 恢复」把记忆、技能、配置都带回来了，聊天历史一条不回。新增 `restore_chat_db`：先把包里 的快照写到数据库旁边的暂存文件并 `db::open_db` 打开一次（3.5.0 那类老库正是靠这一步补列 迁移；截断或非 SQLite 的文件在这里就失败，正式库不动）；`VACUUM INTO` 留一份 `chat.before-restore-<时间戳>.db`；把连接换成内存库让出文件句柄，删掉旧库与 `-wal`/`-shm`/`-journal`，rename 上来再 `open_db` 重开——重开失败就把备份放回去并重新 打开，避免留下一个打不开的工作区。包里没有 `chat.db` 只记 WARN，不算失败。
  - `src/App.tsx`：`backup-restored` 除了刷新配置与 MCP，还要 `resetConversation()` 并 bump 历史列表的 key——界面上的会话属于刚被换掉的那个数据库，继续发消息会写进恢复后的历史里 根本不存在的 session id，理由与切工作区相同。
  - `docs/wiki/{en,zh}/configuration-and-backup.md`、`{en,zh}/faq.md`：导入步骤补第 8 条、 写清失败语义（校验失败即中止，正式库与 MCP 重启都不动），FAQ 那行「导入后 MCP/历史缺失」 改成「两者都由导入恢复」。
- **start**: show a startup death and close a stale instance ([`18e514d`](https://github.com/xlbbb-cn/ai-chat/commit/18e514d823b1d89d29b592e30beb908955c73304))
  - `src-tauri/src/fatal.rs`（新）：`run()` 一进来就装 panic hook，写 `<app_data>/crash.log`（时间、版本、线程、调用位置，设了 `RUST_BACKTRACE` 还带栈）， `setup` 结束之前同时弹一个 `MessageBoxW`。打包版 `windows_subsystem = "windows"` 没有控制台，`AppLogger` 又是在 `setup` 里才创建，这种死法以前一个字都不留。
  - `src-tauri/src/takeover.rs`（新）：单实例锁按 identifier 起、跟版本无关，所以升级后 第一次启动会把命令行转交给旧版本窗口、自己 `exit(0)`——无窗口、无日志行，看起来就是 闪退。现在启动前用插件自己的窗口名找到持有者，用「exe 的 mtime 晚于进程启动时间」判定 它跑的是被安装包覆盖过的旧镜像，`WM_CLOSE` 等 6 秒、不走就 `TerminateProcess`；关不掉 则弹窗写明 pid 与原因。同镜像的第二次启动不动它，仍旧交给插件把已有窗口提到前面。
  - `src-tauri/src/lib.rs`：`app.windows` 清空，改由 `create_main_window` 在 `setup` 里 创建——Tauri 自己创建失败会 `panic!("Failed to setup app: {e}")`，现在拿到的是 `Result`，完整错误链与错误码进弹窗和日志。单实例那段从 `cfg` 改成运行时 `cfg!(not(debug_assertions))`，让接管逻辑在 debug 下也参与编译。
  - `src-tauri/Cargo.toml`、`tauri.conf.json`：`windows-sys` 加 `Win32_UI_WindowsAndMessaging`（弹窗与窗口查找）；窗口参数从配置搬进代码 （1000×720、min 800×500、`decorations false`、`shadow`、`transparent`）。
  - `docs/wiki/{en,zh}/updates.md`：新增「覆盖安装时旧版本还在运行」「启动失败时的弹窗与 crash.log」，附退出码对照表（0 转交 / 101 启动期 panic / 0xC0000139、0xC0000135 加载期） 与两条 FAQ。

### 杂项

- bump version to 3.12.5 ([`a3dd613`](https://github.com/xlbbb-cn/ai-chat/commit/a3dd613b1169f16d29a16c3583c6daa0ee21a361))

**完整对比**：[v3.12.4...v3.12.5](https://github.com/xlbbb-cn/ai-chat/compare/v3.12.4...v3.12.5)

## [v3.12.4](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.12.4) — 2026-12-03

### 新增

- **gitworkflow**: remove store and winget workflow ([`9021310`](https://github.com/xlbbb-cn/ai-chat/commit/9021310f9916d5b6060c8cc3c85a5b5986d5e94d))
- **settings**: log maintenance buttons beside the recording switch ([`4c6a9fa`](https://github.com/xlbbb-cn/ai-chat/commit/4c6a9faf540c60189455e39d47188eaa8861930a))
  - 清理：删除全部请求与交互日志行（所有会话，不动聊天历史），返回删除行数
  - 压缩：按保留期清理、重写超大 payload，随后 VACUUM 把空间还给磁盘
  - 两个动作即时生效，和监视器里同名按钮一致，不依赖「保存更改」
  - 对话进行中禁用压缩并说明原因；`turnActive` 来自已有 props，后端本身也会拒绝
  - 结果（释放字节 / 清理行数）与错误就地显示在按钮下方
  - 按钮放在 `<label>` 之外，避免点击顺带切换复选框
  - 新增 `settings.debug.maintenanceHint` / `compactTurnActive`，en / zh-CN / zh-TW 同步

### 杂项

- bump version to 3.12.4 ([`c33df9a`](https://github.com/xlbbb-cn/ai-chat/commit/c33df9a1622de4b7b04b2d4b5a4d6b0ae4d5c5be))

**完整对比**：[v3.12.3...v3.12.4](https://github.com/xlbbb-cn/ai-chat/compare/v3.12.3...v3.12.4)

## [v3.12.3](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.12.3) — 2026-12-02

### 新增

- **voice**: personality from workspace/.data/soul.md, drop the 称呼 field ([`1a61b45`](https://github.com/xlbbb-cn/ai-chat/commit/1a61b45f62ef44cddb3148d3b6e949181d49a927))
  - 设置页在温度 / 心情下面加一行「性格定义」（文本域 + 编辑），弹窗复用系统 提示词那个双栏编辑器——同一个 `promptEditor` 状态带 `system` / `soul` 两个 目标，不再复制一份 overlay；
  - 内容按工作区存 `.data/soul.md`（`workspace::soul_path`），新命令 `read_soul` / `save_soul`；`write_soul` 对空白内容直接删文件：空白与不存在 是同一种状态，都是一字节不加；
  - `prompt::soul_block` 只加一行的标题，正文是用户原文，`build_prompt_bundle` 在 voice_block 之后追加——离对话最近的块权重最高，性格就该在最后；同一份 文件内容每轮字节相同，前缀缓存不抖；
  - 跟 `voice.enabled` 同一个闸：拟人关掉时面板不显示这一行，提示词里也不留 一块看不见的性格。

### 其它

- **notify**: fit the card to its content, 348×112 → 348×82 ([`aa19074`](https://github.com/xlbbb-cn/ai-chat/commit/aa19074ce2284862b4c23d13c4d62fbf1c007708))
  - 窗口与卡片改为 348×82，`notify.rs` 的 `CARD_HEIGHT` 同步；
  - 插画换成 56px 方形框，radius 28 的圆形遮罩就是框本身，不再有上下透明带， 羽化 ≈2.4px；
  - 标题 13px/17、正文 12px/1.5 截两行、标题与正文间距 3px：17 + 3 + 2×18 = 56， 与头像同高，因此一行体和两行体出来是同一张卡片，卡面永远铺满窗口；
  - 左右内边距 12 → 14，给头像与文字之间的 12px 间距留出光学余量；
  - `docs/agents/interface-design.md` 新增「Desktop notification card」一节，把这条几何 契约写死：只改 CSS 不改 `CARD_HEIGHT` 就会露出窗口底色，反之则裁掉描边。

**完整对比**：[v3.12.2...v3.12.3](https://github.com/xlbbb-cn/ai-chat/compare/v3.12.2...v3.12.3)

## [v3.12.2](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.12.2) — 2026-12-02

### 新增

- **voice**: human voice layer, multi-bubble replies and a proactive half ([`8cf1266`](https://github.com/xlbbb-cn/ai-chat/commit/8cf126671b28ffd54198956575ab9bbb0959212b))
  - 语气层：`prompt::voice_block` 在系统提示末尾追加说话规则（强度三档、称呼、 心情，以及一条诚实规则——不许编造没吃过的饭、没经历的天气这类线下生活）， 同时保证代码、命令、风险步骤和真正的清单保持精确结构；关掉后一个字节都不追加。
  - 节奏层：`src/pacing.ts` 把流式文字按人的节奏放出来。`configurePacing` 由 `App.tsx` 在配置加载与保存时推进来，所以 `api.ts` 不必把布尔值穿过 `StreamCallbacks`。
  - 时间感：`prompt::clock_note` 渲染本地时间与星期，挂在 `CONTEXT_TURN_MARKER` 的每轮尾部而不是系统提示——每分钟都会变的值放进系统提示，会把提供方的前缀 缓存按请求作废一次。
  - 多气泡：模型用单独一行 `¶` 断开消息，`src/bubbles.ts` 是唯一的读者（围栏内 不切、最多三条、超出的合并回最后一条），`ChatMessage` 给每块包一层 `.reply-bubble`，整条回复仍只写一次 innerHTML，图片与图表插槽、逐字动画和 PDF 克隆都不受影响。标记随消息入库，回放不必再问模型一次。
  - 主动半边：`src/initiative.ts` 的 `decide` 是纯函数否决链——开关 → 主动子开关 → 静默时段 23:00-08:00 → 本处或别处有回合在跑 → 确认/询问闸门开着 → 用户正在 打字 → 窗口不可见 → 最后一句是用户说的 → 空会话 → 45 分钟未动 → 连续两次 没人应 → 日预算两条 → 冷却（全局 90 分钟、同会话 4 小时）。每个分支都返回 原因字符串，模型从不被问"你想不想说话"。开口时通过 `pendingAutoPrompts` 排 一条 `[主动开口]` kickoff，走和定时器续跑完全相同的普通回合，因此历史、工具、 节奏与语气规则照常生效，也没有新增写库路径。节奏状态 （lastAt / day / countToday / ignored）放 `localStorage["ai-chat.initiative"]`， 与 locale 种子同属机器本地状态，用不着 Rust 状态文件。
  - 只渲染不写库的那一半：`ResumeStrip` 在上一轮留下未完成清单或被中途停止时， 于输入框上方给一条 hairline 行（继续 / 先放着）。继续复用定时器那条队列， 先放着只对当前清单版本生效（键里带 `updated_at`），清单变了就自己回来。
  - 设置页：拟人组新增「主动搭话」子开关，全部说明文案按单行重写；`SettingsPanel` 与 `types.ts` 同步 `voice.proactive`。i18n 三语同步，新增 `app.resume.*` 与 `app.initiative.*`。
  - 文档：`modules.md` 补 Voice 段的时钟、多气泡、否决链、机器本地状态与诚实规则； `DESIGN.md` 补多气泡的 14px 间距理由与 Resume strip 的配方。

### 性能

- **prompt**: rewrite the voice rules to their shortest honest form ([`97ab5f3`](https://github.com/xlbbb-cn/ai-chat/commit/97ab5f3dd056a337f6e1b337ffe5e6c298fe3910))
  - `talk like a person` → `sound like a person`；主句从 `React first, then inform: the first sentence…` 压成 `React first: the opening sentence…`；
  - 长度规则改用数字区间 `3 to 25 words / 1 to 3 sentences`；
  - 不列点与 emoji、诚实规则的两句、多气泡的赘语，各自并成一句；
  - 例外句去掉重复的 `and`，语义不变。
- **prompt**: make mermaid the only inline drawing default ([`062b977`](https://github.com/xlbbb-cn/ai-chat/commit/062b97760c424fe428ea7742e954a19292e1e8e4))
  - 契约只剩两件事：`mermaid` 是任何图表的默认；`svg` / `flow` / `carve`(3D) / `html-fig`(交互) 也能画，但格式错了会静默失败，用之前必须读手册。
  - 防错规则全部下沉到手册（本来就写在那里）：`svg` 只能用 UI token、`<script>` / `<foreignObject>` / `<image>` / `<a>` 与事件处理器会被剥离、`flow` / `carve` 必须是单个 JSON 对象、`html-fig` 不能 `100vh`。它们此前每轮都要付一次钱， 只为省掉极少作图会话里的一次手册阅读。
  - 砍掉 `webbrowse` / `webfile`：契约与手册都不再教这两种围栏，链接写成普通代码。 卡片渲染器、`open_target.rs` IPC 与旧消息兼容保留，只是不再被提示到。
  - 手册的触发条件从「3D / 动画 / 交互」改成「除 `mermaid` 以外的一切」， 否则模型只会在前一种情况下去读，写裸 svg 时仍然是盲写。
- **prompt**: tighten the inline figures contract ([`fa554e0`](https://github.com/xlbbb-cn/ai-chat/commit/fa554e0da57fbdf449c1ca01445951e91e742a94))
  - 去掉的全是不影响行为的东西：`and each has a save button`（保存按钮是 UI， 模型拿它没用）、`exactly` / `NO` / `put … and keep them` 这类重复强调、 以及三个重复列举的 UI token 例子（留 `var(--c-accent)`、`var(--c-*)`、 `currentColor`）。
  - 保住的是会**静默失败**的规则：`mermaid` 是默认、手写 `svg` 会被剥离 `<script>`/`<foreignObject>`/`<image>`/`<a>` 和事件处理器、`flow` / `carve` 必须是单个 JSON 对象、`html-fig` 无外链且不能 `100vh`、`webbrowse` / `webfile` 不自作主张打开、以及指向手册的那一行。
  - 守卫从 1,800 收紧到 1,150 字符（留 5%）：改一句措辞能过，加一段话编译失败。
  - 函数注释里原来写的「~190 tokens」是估的，改成实测的字符数与 token 数。

**完整对比**：[v3.12.0...v3.12.2](https://github.com/xlbbb-cn/ai-chat/compare/v3.12.0...v3.12.2)

## [v3.12.0](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.12.0) — 2026-12-02

### 新增

- **tools,sessions**: 跨会话文件动态与对端编辑提醒 ([`488a667`](https://github.com/xlbbb-cn/ai-chat/commit/488a6675aaaf371baccc2059b74ad3cbf779ea9b))
  - `tools/session_activity.rs`：`AppState::session_activity` 作为唯一动态源 —— `file_locks` 的 写守卫在每次 mutating `file_actions` 外发布 begin/end_write（带动词），每次成功读取记 record_read；新增 `session_activity` 工具（list / check / recent），`check` 用 mtime 与最后 一次受跟踪写入对账，并如实说明 `run_shell` 的写入不可见
  - `announce_peer_edit`：向 10 分钟内动过同一路径、且仍有活动轮次的会话注入一行对端提醒， 按（接收方, 路径）限频，措辞是协作提醒而不是用户请求
  - stale-write 拒绝时点名对端会话标题（`describe_session`），"另一个会话"变成可操作的标题
  - History 面板每行文件徽标，仅面板打开时轮询（写守卫只存活几毫秒，没有事件可订阅）
  - 移除首页 starter 卡片（`HomeHub`）及其 i18n 与样式；composer 前导加 14px breathe 状态点
  - wiki 补 sessions-and-history / tools-overview（en + zh）；api.ts / toolKinds / ToolsPanel 接入新工具开关
- **figures**: 未画完的图卡用 DotMatrix 呼吸占位并预留盒高 ([`dc19c4a`](https://github.com/xlbbb-cn/ai-chat/commit/dc19c4a2dd3270d1d0ee5c474428de578250ad24))
  - 渲染器抽到 `src/utils/dotMatrixPainter.ts`（`mountDotMatrix(canvas, frame) → stop`， 支持 `origin` 续相位、canvas 脱离文档即自停）；`DotMatrix.tsx` 收敛为薄 React 座位， 导出面与 7 个在用座位的行为不变
  - `figureCard` 新增 `figurePlaceholder`：pending 立刻呼吸，loading 先等 150 ms 宽限， 出现后至少停留 240 ms 再 200 ms 淡出；盒高预留 112 px（`html-fig` 200 px）
  - 接入 svg / carve / flow / html-fig / mermaid 的全部未画完状态，flow 卡补上此前缺失的 loading 状态
  - 新增 i18n `figure.rendering`（三语），DESIGN.md 与 modules.md 同步
- **chat**: render the stopped-turn marker as a system note ([`7505ce8`](https://github.com/xlbbb-cn/ai-chat/commit/7505ce8052d4292c4bce996903d0fd64e7c7982e))
  - i18n 新增 `takeGenerationStopped()`：跨 locale 剥离标记，`isGenerationStopped` 与 `stripGenerationStopped` 转调它，标记有哪些写法只有一处真源
  - `ChatMessage` 先剥标记再解析 `[System]` 段落，两者共用同一张卡片；停止行排在 最后，因为它正是结束这一轮的那件事
  - 空回复被停止时落库内容里没有标记，用 `message.status === "stopped"` 兜底
  - 新增 `chat.stoppedNote` 文案（三种语言，卡片内不再带方括号）
  - `.message-content:empty` 不再占 flex 列的一个 gap 槽：一个 token 都没产出的 一轮只剩卡片与操作行

### 杂项

- bump version to 3.12.0 ([`c507202`](https://github.com/xlbbb-cn/ai-chat/commit/c5072026db95f5fd058d521d7306da08c1ac3d50))

**完整对比**：[v3.11.0...v3.12.0](https://github.com/xlbbb-cn/ai-chat/compare/v3.11.0...v3.12.0)

## [v3.11.0](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.11.0) — 2026-12-02

### 新增

- **ui**: empty-chat starter cards, one append gesture, docs under docs/agents/ ([`de3fecb`](https://github.com/xlbbb-cn/ai-chat/commit/de3fecb4cad86f6b82f9b3e8898238a21a242188))
  - 新增 src/components/HomeHub.tsx + HomeHub.css：两张起手卡，第二张按工作区能力挑选，点选只预填不发送
  - App.tsx：appendComposer() 合并回车与主按钮的追加路径，主按钮第三态 canAppend；insertComposerTrigger() 让 @ / + 按钮只写字符并把光标与弹窗交给原有 sync 函数
  - i18n 三份新增 app.hub.* 起手卡文案，以及附件 chip 的 toolFile / toolSkill / toolAgent 标签
  - 文档：DESIGN.md → docs/agents/interface-design.md（git mv，正文未改），AGENTS.md 文档地图与硬规则行、docs/agents 各正文、docs/site/assets/site.css 头注释、wiki en/zh 与 23 处代码注释同步指向新路径
  - 删除 docs/ 下 8 份过期 plan/review 文档（figures-prompt-cache、memory-recall、model-judgment、prompt-optimization、prompt-sinking、session-model、tool-call-icons、tool-call-outcome），结论已落到代码与 docs/agents
  - 校验：tsc --noEmit ✅ / vite build ✅
- **memory**: cache note views and inherit follow-up context ([`6e5b168`](https://github.com/xlbbb-cn/ai-chat/commit/6e5b168c2f04dba1ec057314ac78467fd0e8c73b))
- **transcript,ui**: 工具卡运行态恢复交通灯，展开箭头贴右居中 ([`9caadb3`](https://github.com/xlbbb-cn/ai-chat/commit/9caadb3f8d6885ee52f1b52c9b6b0f1e58539a03))

### 修复

- **memory**: evidence-ranked hints and a Chinese/English term bridge ([`4083d57`](https://github.com/xlbbb-cn/ai-chat/commit/4083d578659f0a2ef565d0feaedd6fc2f77bf3ed))

### 杂项

- bump version to 3.11.0 ([`cc58623`](https://github.com/xlbbb-cn/ai-chat/commit/cc5862352a369140789fa75b7c42c290212dac8e))

**完整对比**：[v3.10.8...v3.11.0](https://github.com/xlbbb-cn/ai-chat/compare/v3.10.8...v3.11.0)

## [v3.10.8](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.10.8) — 2026-12-02

### 新增

- **transcript,ui**: 状态指示换成点阵粒子，思考卡与工具卡带身份标记 ([`ca38e83`](https://github.com/xlbbb-cn/ai-chat/commit/ca38e83d4309a747216c53bffaaecf13bc4beeaa))
  - 新增 `DotMatrix` 渲染器（9×9 粒子、图案引擎、遮罩画图、光晕泄露），几何与配色全在渲染器里，`DotMatrix.css` 只有盒子尺寸；`dot-matrix.html` + `src/dot-matrix.tsx` 是开发用预览页，不进构建产物
  - 新增 `--c-dot-lit` / `--c-dot-dim` 两个 token，调用方在容器上改点 `--c-dot-lit` 就能换亮色，不必给组件加配色分支
  - 状态灯接入四处「活」的位置：工具行 `running` 灯改成 12px 点阵，思考阶段走 `thinking`、真正执行走 `scan`，仍在原有的 12×14 槽内；后台任务组头 14px `ripple`、serve 行 12px `breathe`；自进化维护的空状态 22px `thinking`
  - 思考正文卡与工具卡标题前各加一个身份点阵：思考卡 `thinking`、工具卡 `scan`，亮色取卡片自己的 rule 色而不是复用 accent；只在卡片 live 时运动，落定后画一帧静止且不启动循环，盒子常驻，避免回合结束时标题横向跳动
  - 删掉 `background-group-pulse` 和 `tool-call-light` 的呼吸关键帧，动效统一归渲染器，`prefers-reduced-motion` 与窗口隐藏只剩一处实现
  - `docs/agents/interface-design.md` 补「点阵用在哪里」两栏契约（实时状态 / 卡片身份标记）并写明清单即全部范围，同时把无投影规则从三条例外改成四条（粒子辉光）；`docs/agents/modules.md` 索引注明用途

### 杂项

- bump version to 3.10.8 ([`e7b1e5a`](https://github.com/xlbbb-cn/ai-chat/commit/e7b1e5a71194c83462480f4880e1ef741039c05e))

**完整对比**：[v3.10.7...v3.10.8](https://github.com/xlbbb-cn/ai-chat/compare/v3.10.7...v3.10.8)

## [v3.10.7](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.10.7) — 2026-12-02

### 新增

- **transcript**: 工具行显示结果的最后一行，不再展示整段摘要 ([`c09f6cb`](https://github.com/xlbbb-cn/ai-chat/commit/c09f6cb68b2fd087c1e57efa8cb840f93b526a94))
  - `outcome.rs`：`ToolOutcome` 新增 `last_line` —— 结果最后一个非空行，裁 200 字（`LAST_LINE_CHARS`）；末行是 `Exit code: N` 时取它上面一行，退出码已经是数字指标，最后一行应该说事而不是说码。`for_transcript` 在关闭交互记录时与 `preview` 一起清空它（两者同样是结果正文）。
  - `engine.rs`：turn 快照行的 `summary` 由 `truncate(&result, 400)` 改为 `outcome.last_line`，结果为空则不写该字段 —— 那段「n 行总结性文本」的唯一来源就在这里。
  - 前端：`resultLine()` 优先 `outcome.last_line`；旧记录（`summary` 里存着旧 blob）在渲染时取末行（`lastLineOf()`），老会话因此不需要迁移 DB 也读成同一形态。`detailFor()` 只对非 `agent` 行这样做：子代理行的 `summary` 是它自己的流式叙述，不是工具结果，原样保留。
  - 不动：行 1 的输入参数单行摘要（`call_label`）、行 3 的行数 / 字节 / 耗时指标、以及「查看输出」折叠块（点开才是结果前 12 行）。
- **titlebar,transcript**: 工作区标识带字形，弹出列表下滑/收起，折叠预览两行同列 ([`cbe7030`](https://github.com/xlbbb-cn/ai-chat/commit/cbe7030f05ce4a56169d02ac4c3cb7ee526331e3))
  - 字形：工作区标识前面加 11px `faFolder`（`icons.ts` 收录，按名引用、仍受 tree-shake）。它与名字共用 `currentColor`（静息 `--c-muted`、悬停 / 展开 `--c-text`），所以控件仍然只有一次颜色变化、没有第二套 ink。按钮改成 inline-flex，省略号与 1px `--c-danger` 下划线移到 `.titlebar-workspace-name`：字形永不截断，下划线只压在词上，不跑到图标底下。窄窗实测：320px 时名字省略、字形仍是 11px。
  - 打开动效：`titlebar-menu-in` —— `translateY(-8px)` → `0` 加淡入，走系统唯一的 `--t-dur` / `--t-ease`，origin `top center`；列表像是从栏后落下来。
  - 收起动效：`titlebar-menu-out` 140ms，选完一行、按 Esc、点外部都会播。`TitleBar` 的 `CLOSE_MS` 与 CSS 共用这个 140ms，元素多挂载这么久才卸载；折叠期间挂 `is-closing`，`pointer-events: none` 且不再接受焦点（点一个正在消失的行没有意义）。折叠中再点一下标识 = 立刻卸载，不等动画——第二次点击是改主意，不是等待。三条关闭路径都先回焦 trigger，否则行卸载后焦点掉回 body 上。
  - 高度：`max-height` 从 `min(320px, 60vh)` 改成 `calc(100vh * 2 / 3)`：历史再长也只占窗口 2/3，然后列表内部滚动，绝不盖住被它打开的对话。
  - 阴影：新增 `--c-menu-shade`（浅 `.14` / 深 `.45`）与 `--shadow-menu`，只给 `.titlebar-menu`（应用菜单同一个框、同一道影）。`DESIGN.md` 的「无高度」例外因此从两条扩到三条，并写清理由：标题栏弹出层悬在半空、下沿没有 hairline 可画，只能用一道同量级（和 `--shadow-side` 一档）的影把边收住——不是把表面抬起来。
  - 对齐：折叠预览加 `--preview-indent`（`13px 槽 + 5px` 行距），第三行（灰色摘要）缩进这么多，于是两行文字落在同一列。类别字形同时改成 13px 固定槽 —— 图标长宽比并不一样（`folder` 512×512、`folder-open` 640×512），不定槽时每行 `[kind]` 文字的 x 都不一样，缩进再多也对不齐。harness 实测三种调色板 × 亮暗共六块面板：第三行与上一行 `[kind]` 文字左边缘 delta = 0。
  - 规范先行：`DESIGN.md` 更新 Window chrome 的 Workspace indicator / switcher popup / 新增 motion 一行，以及 *No elevation* 的第三条例外、*Tool-kind hues* 的固定槽规则。应用菜单同框同影但不动：它的每一行都会打开对话框，弹框本来就把它盖掉。
- **transcript,ui**: 工具行按类别着色，状态从四态补到八态 ([`d22051e`](https://github.com/xlbbb-cn/ai-chat/commit/d22051ea45d1f7148a407acf240f970967a4e6a2))
  - 类别色：新增 `--c-kind-*` 家族（read / write / search / exec / knowledge / plan），只在 `:root` 与 `[data-theme="dark"]` 声明，不随调色板重染；`agent` 单独取蓝（复用 accent 在马卡龙下与 `write` 只差 ΔE 0.021），`external` 与 `exec` 共色相，未知工具落到 `--c-muted`。
  - 状态机：`ToolCallStatus` 扩到 `queued / waiting / running / done / error / blocked / cancelled / skipped`。点只表示过程（排队空心环、待确认琥珀呼吸环、运行绿点、跳过灰点），字形表示终止原因（失败红点、拦截 ⚠、取消 ⊘）。
  - 后端只发结构化事实：`ToolCall` 事件新增 `tool` / `action` / `blocked` / `blocked_reason`；轮次开始为每个调用开行（`queued`），segment 开始才发 `start` —— 此前排队中的 barrier 调用被画成「运行中」；被守卫 / 预算拦下的调用单独结算（`blocked`），不再计进失败数；持久化行带上 `tool` / `action`，顺带修掉实时 `[Tool]` / 刷新后 `[run_shell]` 的错位。
  - 结算统一走 `settleInFlight`：回合结束 → `done`，失败 → `error`，用户停止 → `cancelled`（此前记成失败），从未开始 → `skipped`；`confirm-required` / `confirm-closed` 把行标 `waiting` 再放回 `running`（`confirm-closed` 只带 `request_id`，映射在前台与后台驱动各留一份）。
  - 面板同步：后台任务组行首换成所属工具的类别图标（`cancelled` 不再显示成完成），Tools 面板与任务面板行首加类别字形。
  - 类别色是量出来的：工作区脚本 `.data/scripts/kind-ink-check.py`（未入库）按三种调色板 × 亮暗合成卡片底，校验对比度 ≥3:1 与两两 OKLab ΔE；实测最低对比度 4.14:1、类别色最小 ΔE 0.070、离状态色最近 0.062。七色方案最紧一对只有 ΔE 0.041（12px 下即同一色），故合并为六色。
  - 规范先行：`DESIGN.md` 新增 *Tool-kind hues* 全节，并把「一个主色」的例外从「语义色」扩为「语义色 + 类别色」两个受控例外；`agents/interface-design.md` 同步。
  - 小憩脸（`rabbit-hop-head`）按状态换色：装饰态 `--c-muted`、可点击态 `--c-accent-text`、悬停 / 聚焦混入 `--c-text` 加深一步（默认调色板里 `--c-accent-text` 就是 `--c-accent`，单纯换 token 会是空操作）、小憩中 `--c-success`；规范补了状态表。
  - 计划与实测记录：`docs/tool-call-icons-plan.md`；六种调色板组合的实测用工作区静态页（`.data/harness/`，未入库）。

### 构建

- **scripts**: 类别色校验脚本入库，规范引用的路径与仓库一致 ([`59bdb55`](https://github.com/xlbbb-cn/ai-chat/commit/59bdb55ad22384926ba2649bb1e6d2d3b9545b9d))
  - `scripts/kind-ink-check.py`（仅标准库，无三方依赖）：直接解析 `src/App.css` 的 token 块，把每个主题的 `--c-card-tool` 合成到该主题的 `--c-bg` 上，报三种调色板 × 亮暗的对比度、同主题墨色两两 OKLab ΔE，以及每个类别色离最近状态色的距离；任一项低于阈值退出码 1，可直接当提交前闸门。
  - 引用改为仓库路径：`docs/agents/interface-design.md`、`docs/agents/interface-design.md`、`docs/tool-call-icons-plan.md`（4 处，并把「工作区脚本库，不入库」改为「已入库」）。
  - 实测：`python scripts/kind-ink-check.py src/App.css` → `result: ok`，最低对比度 4.14:1、类别色最小 ΔE 0.070、离状态色最近 0.062。

### 杂项

- bump version to 3.10.7 ([`c60532f`](https://github.com/xlbbb-cn/ai-chat/commit/c60532fd92a4811036d4df206096259615765b68))

**完整对比**：[v3.10.6...v3.10.7](https://github.com/xlbbb-cn/ai-chat/compare/v3.10.6...v3.10.7)

## [v3.10.6](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.10.6) — 2026-12-01

### 新增

- **window,notify**: 关闭 release 版本 webview 自带的右键菜单 ([`20b6855`](https://github.com/xlbbb-cn/ai-chat/commit/20b6855caf38d9336bae0f790da0a40e10193558))
  - Windows 源头：新增 `src-tauri/src/webview_menu.rs`，`with_webview` 取 `PlatformWebview::controller()`，再 `CoreWebView2().Settings().SetAreDefaultContextMenusEnabled (false)`。设置对象管整个 webview，因此滚动条、元素间隙这些根本不触发 DOM `contextmenu` 的位置也一并盖住；tauri 2.11 没有透传 wry 的 `with_default_context_menus`，只能在窗口建好后调 COM。闸门用运行时 `cfg!(debug_assertions)` 而非 `#[cfg(not(debug_assertions))]`：`cargo check` 永远是 debug profile，编译期裁掉的 COM 调用在下一次 release 构建之前都不会被类型检查。 调用点三个，只关主窗口会让通知卡成为包里唯一的浏览器表面：`run()` setup 的 main 窗口、`notify::ensure_notify_window`、`ipc::plugins_config::manager_window`。
  - 依赖：`webview2-com = "0.38"` 只进 Windows 目标段。版本必须跟着 wry 链接的那个走 （当前 0.38.2）——它的 COM 接口是直接穿过 `PlatformWebview` 交过来的，版本对不上 是类型错误而不是静默降级。该包 wry 已带进锁文件，`Cargo.lock` 只多一行依赖声明， 没有引入新包。
  - 其余平台兜底：新增 `src/utils/contextMenu.ts`，`import.meta.env.PROD` 时在 capture 阶段 `preventDefault`，由 `main.tsx` / `notify.tsx` / `plugin-manager.tsx` 三个入口 副作用引入。macOS/Linux 靠它；Windows 上 WebView2 Runtime 低于 1.0.0.9 没有该设置、 COM 调用失败（`let _ =` 有意吞掉）时也靠它。`tauri dev` 是 vite dev 模式，不触发。
  - 文档：`docs/agents/modules.md` 目录表登记 `src/webview_menu.rs`； `docs/agents/workflow.md` gotcha 记下 release 版同时没有右键菜单、没有 console、 没有日志，新增窗口入口必须引入该 guard，`webview2-com` 要跟 wry 同步。

### 修复

- **turn,storage**: keep a turn's transcript when the webview cannot ([`bf5c272`](https://github.com/xlbbb-cn/ai-chat/commit/bf5c2725fad562026a62e712b7133c437de80a27))
  - 转录由后端兜底：`history` 新增 `turn_id` 列与唯一索引 `(session_id, turn_id, role)` （SQLite 里 NULL 互不相同，旧行与用户行不受影响）。`end_turn_cleanup` 开头与 `TurnEndGuard::finish` 都用 `LlmTurn::snapshot()` 的 content / reasoning / tool calls / injections / usage（`TurnUsageMeta` 同形）写成该回合的终态行，写入是 `ON CONFLICT DO NOTHING`；前端 `save_history` 带同一个 `turn_id` 时改成 `DO UPDATE` 覆盖它。两种顺序都安全：前端那条更全、必定赢，后端那条只在 webview 死掉时留下。落库点 前移到 cleanup 开头（serve 校验可能轮询数秒，原来被推到最后），`finish` 的那次是 panic /unwind 兜底且幂等。顺带修了 upsert 命中 UPDATE 时 `last_insert_rowid()` 不变、会把错误 的 id 交给前端去删的坑（改为按键回查）。
  - 启动不再因为坏库直接 abort：`open_db` 拆成 `Connection::open` + `init_schema`，打不开就 退回内存转录库并记一条写明文件名与原因的 ERROR，与 `reopen_workspace_db` 的处理对齐。 崩溃残留的 hot journal（进程被 job object 强杀就是这个现场）、只读或写满的 `.data`、 第二实例持锁，都不再让应用根本打不开。
  - 压缩不再和写入抢整库锁：手动压缩与删后自动压缩都补上 `turns.any()` 闸门，检查放进 `spawn_blocking` 闭包内部（排队等锁那段时间也可能起新回合），拒绝时走监视器已有的失败 提示，前端零改动。
  - 存储层收口：开 WAL（`journal_mode=WAL` 故意非致命，网络盘会退回 delete 模式）；三套 `busy_timeout` 魔数收敛成 `BUSY_TIMEOUT`（应用连接 + 压缩重写）与文档化的 `PURGE_BUSY_TIMEOUT`（退出清理，慢退出比跳过更糟）；开 `foreign_keys`（今天没有 FK， 为将来第一条 `REFERENCES` 生效）；`init_schema` 末尾新增 `verify_schema()`，用 `PRAGMA table_info` 核对代码会写的每一列。
  - 上面那一步立刻抓出一个真 bug：`api_requests` 的四个 `ALTER` 跑在它自己的 `CREATE TABLE` 之前，全新数据库上必然 "no such table"，而 `reasoning_content` / `cached_tokens` 又不在 CREATE 的列清单里 —— 于是新装环境的每一次 `INSERT INTO api_requests` 都静默失败（监视器没有请求、token 统计全是 0，且没有一行 日志）。现改为两列进 CREATE、ALTER 移到 CREATE 之后，并给那两处 `let _ =` 加上带原因的 WARN（先放锁再拿 logger 锁）。
  - 锁中毒不再级联：新增 `db::lock_db`（`unwrap_or_else(|p| p.into_inner())`），收编 19 处 `state.db.lock().unwrap()`。一次 panic 不再让此后每条历史命令都 panic，与 `LlmTurn` 早已 使用的 `lock().ok()` 风格对齐；`match state.db.lock()` / `if let Ok(db)` 那些故意不动， 它们已把中毒降级成「本次跳过」。
  - fork / delete 守卫：`fork_session` 整段进事务并 commit，源会话在流式中拒绝、目标会话已有 行拒绝（invoke 重放不再把转录复制两遍）；`delete_message` 先查行属哪个会话，再按 `id AND session_id` 删。新增 `TurnRegistry::streaming()`（已注册且未 announced）而不是 复用 `is_active`：`chat-done` 是在回合内部发的，注册表项要到清理之后才摘，用 `is_active` 会让重试按钮在清理窗口里直接失效。
  - 附件 GC 加 600 s 宽限期：`save_history` 先写 payload 文件再 INSERT，GC 先 SELECT 引用集 再删未引用文件，SELECT 落在「文件已写、行未提交」的缝隙里会把刚写的图当孤儿删掉；mtime 读不到一律按「年轻」处理（留一个文件只花磁盘，删一个被引用的花一张图）。
  - 流式解码改字节缓冲：新增 `take_sse_lines(&mut Vec<u8>)`，只在遇到 `\n` 时切行 —— 换行 不可能是 UTF-8 续字节，等 newline 就等于每行都是完整 UTF-8，根本不需要猜字符边界；只有 真正被截断的尾部仍走宽松解码，一个跨块汉字不会再变成两个 U+FFFD 落库。
  - prompt 尾缓存失效补齐 3 处（`purge_session_rows` / `prune_old_logs` / `prune_orphan_session_rows`）：删了行却不清 `PROMPT_TAILS`，下一次写链到已删的 `prompt_base` 会让监视器静默残缺、且无日志。删会话、跑保留策略、切工作区都会命中。
  - 外部化不再依赖「转义形式 == 解码形式」：改用 `json_literal()`（`serde_json::to_string` 生成的字面量）做替换，含引号或反斜杠的 payload 不再静默留在行内；仍是文本替换，因为整段 重序列化会改变键序与空格 —— 而那就是发给 provider 的消息正文，prompt cache 会因此失效。 restore 顺带加了路径穿越防护。
  - 日志写入离开 async worker：`log_request_round` 拆成「把请求快照 move 进 `spawn_blocking`」与 `write_request_round(&AppState, …)`，回合自己的记账不再占住 tokio worker 并排在 UI 命令前面，流式循环也不为它等待；闭包里用 `try_state`，回合结束后立刻 退出应用不会变成一次 panic。
  - 小修：superseded 分支补 `shutdown_mcp`（该池是本回合私有、与 session 无关，原来只少了那 条 MCP 日志）；删摘要失败改为带原因的 WARN（原本是读路径里一个 `let _ =`，且埋的位子让 「摘要为什么每回合都不见」几乎不可诊断）；拒绝切模型的文案不再可能打出「pinned to 」 空模型。订正上一轮的一处误判：`update_session_meta` 本来就有 `INSERT OR IGNORE` + UPDATE， 不是「只有 UPDATE、影响 0 行仍返回 Ok」。
  - 文档：`docs/agents/modules.md` 记下三条约定（回合终态行由后端写、前端 upsert 覆盖； `streaming` / `is_active` / `any` 三个谓词的分工；日志写入走 blocking 池，回合终态行是 刻意例外）；`docs/wiki/{en,zh}/…/monitoring-and-logs.md` 各补一句「有对话在跑时压缩会 拒绝执行」。

### 重构

- **turn,storage**: break up run_chat_turn, stream_llm_request and db.rs ([`d8a03e2`](https://github.com/xlbbb-cn/ai-chat/commit/d8a03e2c22a908c01352da5f9e94937808f33805))
  - 九个取消点原来各自摊开 `cancelled_result(&content, &reasoning_content, prompt_tokens, completion_tokens, cached_tokens, meter.timing)` 六行，现在累加器收进 `RoundAccumulator`， 每个点一句 `acc.cancelled()`（`retry_is_safe` / `into_result` 也在里面）。
  - 等待响应头 → `send_with_cancel`（`SendOutcome`: Response / Stopped / Failed）；非 2xx 的 错误体 → `read_error_body`（`None` = 还在读的时候用户按了 Stop）；响应体 → `read_stream_body`（`StreamBody`: Ended / Dropped / Broken / Stopped），SSE 循环、跨块字节 缓冲、retryable 断流的判定一起搬进去，控制流用枚举表达而不是 `break`/`return` 穿透外层。
  - 单行解析 `apply_sse_line`（`LineAction`）：原来循环和「没有换行结尾的尾部」各有一份同样的 `data:` 剥离 + `[DONE]` + JSON 解析，两份要手工保持一致；现在一份。
  - 三处 `emit_errors` 的 `chat-error` 发射 → `emit_request_error`。
  - `deliver_injections`：请求边界投递用户插话（含 `chat-injected` 事件与进度快照记账）。
  - `deliver_background_results`：后台工具结果的请求边界投递。
  - `announce_budget_stop`：预算耗尽的公告 + 尾部 `user` 指令（`tool_choice:"none"` 那一轮）。
  - `continue_truncated_round`（`TruncationStep`）：`finish_reason:"length"` 的续写与续写预算。
  - `db/mod.rs` 450 行：连接打开（WAL、busy_timeout、`lock_db`）、`init_schema` / `verify_schema`。
  - `db/history.rs` 1610：转录行与 `turn_id`、附件 payload、会话、meta、摘要、搜索。
  - `db/logs.rs` 1506：交互日志的 payload 打包、prompt 链、压缩与保留策略。
  - `db/monitor.rs` 444：监视器面板读的东西（交互查询、会话统计）。
  - `db/tests.rs` 2104：整个测试模块搬出生产文件（原来同在一个 6092 行的文件里）。
  - 每个子模块 `use super::*`，`mod.rs` 用 `pub(crate) use history::*` 等原样重导出，所以全仓 `crate::db::…` 的调用点一个都没改；跨模块使用的私有 helper 按需放宽成 `pub(super)` （由编译器的 "cannot find in this scope" 逐条点出，不是手工猜的）。

### 杂项

- bump version to 3.10.6 ([`d9be5dc`](https://github.com/xlbbb-cn/ai-chat/commit/d9be5dca3d88ee3a8a12daaef403592f87e72b43))
- **icons**: 分离 macOS 留白，其余平台贴满画布 ([`2f022e3`](https://github.com/xlbbb-cn/ai-chat/commit/2f022e387e79f8f758d5931d8318fd6fcd84b886))
  - macOS 网格：新增 `DEFAULT_PAD_MAC = 0.12` 与 `--pad-mac`，只作用于 `icon.icns`（1024 画布内缩 ≈ 100px，与系统图标等大）；`--pad` 默认回到 0，只管 PNG / ICO / Store / favicon。
  - 主流程：`load_master` 只做裁方与圆角，不再加边距，改为产出一份 `logo` 派生通用母版与 `mac_master` 两份再分别渲染。
  - 打印：输出行的 `✔` 换成 ASCII，GBK 控制台不再因为 UnicodeEncodeError 让脚本以退出码 1 结束（文件此前已写完）。
  - 重新生成：icns 的 1024/512 块内容分别内缩 9.67% / 9.18%，`icon.png`、`128x128*.png` 的 alpha 边界仍为 0。

**完整对比**：[v3.10.5...v3.10.6](https://github.com/xlbbb-cn/ai-chat/compare/v3.10.5...v3.10.6)

## [v3.10.5](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.10.5) — 2026-12-01

### 新增

- **monitor,storage**: 子代理流量进监视器，交互日志按增量与压缩落盘 ([`386fb73`](https://github.com/xlbbb-cn/ai-chat/commit/386fb73335fbf9c995abfbb0694fb68da4fbbfc9))
  - 预览跟随开关：`tools::outcome::for_transcript` 在 `log_interactions` 关闭时丢掉 `history.tool_calls[].outcome.preview`（结果头部 ≤ 12 行 / 800 字）， `agents::planning::result_excerpt` 与后台任务快照同样降级；指标、耗时与失败首行 照旧保留，由参数构成的标签不动。三语提示与 DESIGN/wiki 改写为事实。
  - 子代理流量：新增 `db::save_agent_tool_log`，复用主对话的交互类型 （tool_output/tool_error/mcp_response/mcp_call），`session_id` 为父会话、`actor` 为 `agent:<名字>`、metadata 带 mission/task；`run_llm_agent_body` 结算每个已执行调用时 写入，被 tool-guard 拦下的调用不写。会话报告的工具计数与排行因此覆盖派单。
  - prompt 链化：`interaction_log` 新增 `prompt_base`，同会话每轮只存相对上一轮 prompt 的增量，链深 24 轮封顶或前缀变化时重新落锚；`db::prompt_text` 沿链回溯拼回，详情 再按预算截断。老行 `prompt_base` 为 NULL 自带整段，`chain_prompt_rows` 在启动维护里 改写（幂等、只减不增）。
  - 载荷 deflate：新增 `input_packed`/`output_packed`，明文列保留 300 字可读开头，整段 文本 raw deflate 进 BLOB（`flate2`，≥ 2 KiB 且确有收益才压）；`db::unpack_payload` 是唯一需要知道 blob 的地方，旧版本读到的仍是可读文本。
  - 载荷窗口：`prune_log_payloads` 原先只在 `compact_logs_at` 里执行（受体积门槛与 「有回合在跑就跳过」门控），过期文本可能数月不清；改为 `startup_maintenance` 每次 启动无条件执行（分批 UPDATE、不做 VACUUM），门槛判定仍用清理前测得的 prunable。
  - 设置页：日志区块新增「日志正文保留天数」输入（`log_payload_retention_days`， 默认 14），三语补 `payloadRetention` / `payloadRetentionHint`（zh-TW 一并补齐）。
  - 转写 deflate：`history` 新增 `reasoning_packed`/`tool_calls_packed`。转写只压缩不 截断（它就是对话本身），`history_record_from_row` 解压后才给 UI，`fork_session` 连 blob 一起复制，`pack_history_payloads` 负责既有行且幂等。
  - 测试：补门控、子代理行形状、链化与回溯、压缩往返、载荷窗口连 blob 一起清、转写 无损等用例；测试用的 `BUDGET_LOCK` 改为忽略中毒（`db::budget_guard`），一个失败不再 连锁拖垮其余用例。
- **settings,todos**: 交互记录开关决定监视器可见性，Stop 归档当前计划 ([`e350324`](https://github.com/xlbbb-cn/ai-chat/commit/e350324559f9265222126696ff04cda8191efab7))
  - 交互记录：`AppConfig.log_interactions`（默认关）经 `db::set_log_interactions` 门控 `save_interaction_log`，关闭时不写 interaction_log 行，而 api_requests 仍按轮 记录回复正文与用量，会话统计因此不受影响；启动时与每次写配置都会同步该开关。
  - 设置页：开关改为整行可点的 `settings-checkbox` 并移到日志区块，交互监视器行只在 记录开启时渲染，关闭时已打开的监视器对话框一并收起，三语补 `interactionMonitorOff`。
  - 退出清理：`purge_interaction_logs_at` 改为 `purge_orphaned_logs_at`，只删 `session_id` 已无 history 行的日志，有历史的会话整段保留（重开后监视器统计仍在）， busy_timeout 收窄到 5 s，退出不再做 VACUUM。
  - 启动维护：`should_startup_vacuum` 改为空闲页 ≥ 32 MB 即重写（payload 预算为 0 也 重写），只有兜底分支才看 256 MB 体积；退出清出的空页交给下次启动的后台线程， 并复用既有的 `reclaimable_bytes` 而不是另写一份 freelist 统计。
  - 计划归档：Stop 时当前计划仍有未完成项则 `todos::archive_on_stop` 轮转出新的空计划， 旧列表留在 `lists/` 下；前端按 `isTodoToolSelected` 决定是否渲染计划面板， `todo_list_changed` 事件携带新计划的 summary。
  - 文档：DESIGN.md 补 Interaction monitor 契约与退出清理范围，agents/modules.md 记录 计划面板的可见性来源。

### 杂项

- bump version to 3.10.5 ([`dd19b75`](https://github.com/xlbbb-cn/ai-chat/commit/dd19b7591e5283e8c63aa27f6e891bc1e3106bc1))

**完整对比**：[v3.10.4...v3.10.5](https://github.com/xlbbb-cn/ai-chat/compare/v3.10.4...v3.10.5)

## [v3.10.4](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.10.4) — 2026-11-30

### 新增

- **prompt,settings**: 画图契约内联，会话钉住模型与切换压缩 ([`f8f0872`](https://github.com/xlbbb-cn/ai-chat/commit/f8f0872e256278c98f647b62a51067fd0db83ef7))
  - 系统提示注入约 190 token 的画图硬规则契约（prompt::figures_contract_block）， 全量语法仍在 .data/manuals/enhanced-figures.md 按需读；手册指针描述改为 "3D/动画/交互图前再读"。实测两种放法命中率只差 0.01pp，整本内联会让 89% 不画图的请求白背 1,015 token。
  - Settings → Advanced 新增"按会话钉住模型"（AppConfig.pin_model，默认关）： 开启后会话产生首次回复即冻结模型，输入框选择器变灰，后端拒绝对外来的切换。
  - 未钉住时中途换模型强制先压缩历史：session_meta.model 记录会话模型， run_chat_turn 检测到切换就在请求前跑一次压缩并持久化 summary + coverage， 新模型只带摘要块与短尾（实测 14 天 11 次切换浪费 1.15M token）。
  - 新增 get_session_model IPC，fork 继承钉住值（db::copy_session_model）； i18n 补 app.modelPinned 与 settings.advanced.pinModel/pinModelHint 三份。
  - 评审与实测数据落档 docs/figures-prompt-cache-review.md。
- **memory**: 搜索结果按时间倒序，冲突即删除记录 ([`5452581`](https://github.com/xlbbb-cn/ai-chat/commit/54525812256ff67e6cffd32e116dd5c78823c264))
  - `search`（evolution）主排序改为时间倒序：新的 `entry_time` 取 `updated_at`、 回退 `created_at`；relevance（TF-IDF / phrase / tier / 覆盖度 / 经验分）降为同一 时间戳的次级键，`key` 保证确定性。结果行加 `YYYY-MM-DD HH:MM` 时间列，头部改为 「newest first (relevance as tie-break)」，截断提示改为「older matches」。
  - `user` / `repo` 的 note 搜索新增 `render_note_matches`：note 没有自己的时间戳， 用文件 mtime 倒序，行内带时间、命中层级与正文摘要，超过 12 条给「older matches」； 只在有关键词且有命中时接管，其余仍回退 `run_integrated_search` 字面扫描。
  - 冲突 = 删除：`add` 带 `conflict: true` 时不再把 confidence 降到 1 留在记忆里， 改由新原语 `remove_evolution_records` 删掉该记录以及**同一正文的所有副本** —— 读路径只合并证据、文件仍在，留副本会让它带着新证据复活。同一调用给了修正 `content` 就以 confidence 2 / evidence 1 写成全新记录，`merge` 对冲突关闭，避免 相似合并把删除指向另一条事实。工具输出回报 `deleted` / `removed_keys` / `conflict_note` / `replacement`。
  - `memory delete` 复用同一原语，并修好旧缺陷：按别名或已合并的 key 删不掉文件。
  - 守卫未变：未知 key 报错、维护笔记拒绝、必须显式 `conflict: true`； `contradictions` / `last_conflict` 保留为只读遗留字段（旧文件与面板仍显示）。
  - 文案同步：`tools/schema.rs`（TRUST CALIBRATION、`content`、`conflict`、`search`）、 `skills.rs` 提示段、`evolution_maintenance.rs` 第 6 步改为按 confidence 复验。
- **gate**: quote the asking message and fold the gate to a 30px strip ([`ef3fe04`](https://github.com/xlbbb-cn/ai-chat/commit/ef3fe04a116aade5a11c884e6099b61001a24988))
  - 问答卡与审批卡共用的 TurnGate 新增收起态：卡片头部的按钮把卡片折到工具栏下沿的 30px 折角条（宽 `min(600px, 100%)`，只有下方两角 4px 圆角），遮罩去掉模糊并淡到 0；点折角条或按 `Esc` 恢复，`Esc` 在收起态只恢复、不取消请求。收起时卡片不卸载， 已填答案与选中的 tab 都保留；卡片的 `visibility` 延迟到淡出结束才隐藏，收起期间 控件退出 Tab 序列，焦点交给层，恢复时回到原控件。收起后正文可滚可读：层与遮罩 `pointer-events: none`，滚轮直接落到 `.messages`；同时在 `.chat-area` 捕获阶段吞掉 `click`，turn 仍被阻塞，正文只读不驱动。整个收起态只由 `--gate-sheet`（0 → 1） 一个变量表达，没有拖拽手势。
  - 问答卡正文引用：遮罩挡住了提问所依据的正文，卡片在题卡上方引一段只读正文 —— 由 `App.tsx` 用 `call_id`（即工具行的 `task_id`）在前端 transcript 里定位发起这次提问 的 assistant 消息，只取它的 `content`（多模态按 text 段拼接，取末 2000 字），定位 不到就不显示，绝不引用别的消息。外观是 2px `--c-border-i` 左定线的引用块，160px 封顶、打开在末尾（最后一行才是正对着问题的那行）。
  - i18n 三语补 `app.ask.contextBody` 与 `app.gate.expand` / `app.gate.collapse`； DESIGN.md 的 Turn gate 增加 Sheet 与 Body 条、Question form 增加 Context 条， modules.md 记录正文来源与「收起只在 `TurnGate.tsx`」。

### 修复

- **gate**: let the folded sheet scroll the transcript ([`52fe7e3`](https://github.com/xlbbb-cn/ai-chat/commit/52fe7e36e1d7a278af2cde01c176cd5e5f742675))
  - 折叠后遮罩与层都是 pointer-events: none，只有指针正好落在 .messages 上滚轮才生效， 折角条、两侧留白、输入条上方的空白都滚不动；键盘更是完全无效，因为焦点落在不可 滚动的遮罩层上。折叠期间在 .chat-area 上挂一个非 passive 的 wheel 监听，按 deltaMode 换算后把增量转发给 .messages；事件本身已经落在 .messages（原生滚动） 或 textarea/input/select（输入控件自己的滚动）上时不动。
  - 新增 scrollKeys：折叠时焦点在层上，↑/↓ 各 56px、PageUp/PageDown 一屏减 60px、 Space 同 PageDown、Home/End 到顶/到底，直接驱动正文滚动；与原有的 Tab 陷阱串在 同一个 onKeyDown，展开时两者都不生效。
  - DESIGN.md 的 Sheet 条同步写明：折叠后滚轮与方向/翻页键驱动正文滚动，滚轮落在正文 上仍走浏览器原生。

### 杂项

- bump version to 3.10.4 ([`a71169a`](https://github.com/xlbbb-cn/ai-chat/commit/a71169ac1676c1412dfcb78802f9f229f5aa82ba))

**完整对比**：[v3.10.3...v3.10.4](https://github.com/xlbbb-cn/ai-chat/compare/v3.10.3...v3.10.4)

## [v3.10.3](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.10.3) — 2026-11-30

### 新增

- **composer,figures**: 提及统一为 @，文档解析与链接卡片 ([`0ef2c3b`](https://github.com/xlbbb-cn/ai-chat/commit/0ef2c3b4f201efadadf4b241439c2aa62484ce9b))
  - 图卡：`webbrowse` / `webfile` 围栏成为新的卡片类型，点击才用系统默认浏览器 或应用打开；只放行 http(s)，拒绝带凭据的地址，可执行文件仅允许在文件夹中 定位。判决集中在 src-tauri/src/open_target.rs。
  - 文档提及：`@report.docx#3`、`@deck.pptx#2`、`@book.xlsx#1`、`@notes.odt` 在发送前转成 Markdown 并缓存，作为 text 附件内联。转换器是注册表（内置 docx/odt/pptx/xlsx + 插件 plugin.json 的 converters），管线不含具体格式； 插件声明后无需重建即出现在 @ 弹窗。
  - 读穿缓存：pdf 与 doc 共用一种缓存文件格式（mention_cache.rs），key = 请求 范围 + 大小 + mtime + 转换器身份，命中即跳过转换；改文件或 bump 插件 version 自动失效，进度与日志以 cached 标记。
  - `&` 并入 `@`：只剩一个文件 token，发送时按能否解析决定内联 / 转文本 / 只给 路径（handoff）。弹窗不再按模型能力过滤，改为逐行角标预告结果；删除 src/pathRef.ts，输入框提示与追加态提示都不再出现 `&`，老消息里的 `&path` 仍照常高亮。

### 杂项

- bump version to 3.10.3 ([`e21d268`](https://github.com/xlbbb-cn/ai-chat/commit/e21d2684bf8b30a4bed6c36b15c6600cb37011ab))

**完整对比**：[v3.10.2...v3.10.3](https://github.com/xlbbb-cn/ai-chat/compare/v3.10.2...v3.10.3)

## [v3.10.2](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.10.2) — 2026-11-29

### 新增

- **env**: 插件子进程挂载托管环境，提示词只留一行 APP_RUN_ENV ([`5922acd`](https://github.com/xlbbb-cn/ai-chat/commit/5922acd96134c4fa0daeba5b62ec4b0aba8c36e6))
  - 插件子进程按 ready.json 把 <app_data>/env 的 bin、uv 目录与 venv Scripts 挂到 PATH，并设置 VIRTUAL_ENV、清除 PYTHONHOME；解释器与 manifest 的 command 先在挂载目录里解析，plugin.json 的 env 仍可覆盖
  - prepend_to_path 收进 env.rs，run_shell 与插件子进程共用同一实现
  - 系统提示词删除 ENVIRONMENT 清单块，改为一行 APP_RUN_ENV=<root>， 仍只在启用 run_shell 时注入；pending 时仍落地 setup-env 手册但不宣告

### 性能

- **prompt**: 按轮文本移出系统提示，子智能体提示词按工具裁剪 ([`e6706c9`](https://github.com/xlbbb-cn/ai-chat/commit/e6706c9fa9a5831cafd024d0d1597386eb38bf72))
  - 系统提示改为逐轮字节不变：agent picks、declined 提示、explicit-invocation 合并成 `INTERNAL CONTEXT - THIS TURN` 尾块，放在 append-only 历史之后；技能上下文、摘要与历史 不再因为一次选择器判定而整段失效（prompt 缓存优先）。
  - agents 块不再按选择器收窄，改全量按 id 排序——每轮变化的块比重打一次前缀贵得多。
  - `self_evolution_prompt` 增加 tools 参数：没有 `experience` / `memory` 的子智能体不再收到 对应契约，最简 agent 每任务省约 2.5k 字符。
  - 手册：共享的 Python/portability 段抽成 `python-and-portability.md`，三本作者手册改为一行 指针；`mcp_self write` 与 `agent_admin save` 增加 `manuals::require_read` 先读门。
  - 去重：`[WAIT_EVT]` 规则只留在 nudge、plugin 描述删掉与 action 参数重复的条目、MEMORY 块 删掉与 schema 重复的 scope 语义；planner 任务字段改条目式并补「描述须自包含」，维护提示词 合并重复的工具/禁改文件规则。
  - 文档：新增 docs/prompt-optimization-review.md，docs/agents/architecture.md 同步花名册行为。

### 杂项

- bump version to 3.10.2 ([`682e3fe`](https://github.com/xlbbb-cn/ai-chat/commit/682e3fe91a37df0ca0726128b438a8f77d087217))

**完整对比**：[v3.10.1...v3.10.2](https://github.com/xlbbb-cn/ai-chat/compare/v3.10.1...v3.10.2)

## [v3.10.1](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.10.1) — 2026-11-29

### 新增

- **db,monitor**: 日志载荷上限与自动回收，图片载荷移出数据库 ([`bf36b81`](https://github.com/xlbbb-cn/ai-chat/commit/bf36b8131d09fe94a53c8b5b8dd421559cf48551))
  - 新增 `log_payload_max_kb`（config，默认 32 KiB，`0` 关闭）： `save_interaction_log` 作为唯一写入口统一截断，保留头 3/4 + 尾 1/4（按字符 边界，CJK 不会被切坏），真实字符数与 FNV-1a 指纹写进 `metadata.payload`； `llm_api` / `llm_error` 另外记录 prompt 摘要（消息数、角色直方图、序列化长度、 指纹），中间被裁掉后仍能辨认这一轮。
  - `shrink_log_payloads` 把已有超长日志行原地收到预算（分批事务，只改写不删行）； `compact_logs_at` 串起 清理过期 → 收紧载荷 → 附件落盘 → `VACUUM`； `startup_maintenance` 在库超过 256 MB 时于后台执行，有回合在跑就延后到下次启动。
  - 带图消息的 `data:` URL 移到 `<工作区>/.data/attachments/<fnv1a>.dataurl` （同一张图只存一份），行内只留 `attachment://` 引用；两个读路径还原成逐字节 一致的 `data:` URL，所以发给模型的请求不变（prompt 缓存照旧）。`gc_attachments` 在启动时回收孤立文件；取不回文件的引用由 `normalize_content_parts` 降级成文字 说明，不会让整个会话每次都 400；配置备份带上 `attachments/`。
  - 「删除会话后压缩数据库」从 设置 → 调试 移到交互监视器顶部，切换即持久化；详情 页对被截断的载荷给出提示。i18n 三语同步，wiki（中/英）记录载荷上限、附件目录与 开关的新位置。

### 文档

- **changelog**: v3.10.0 ([`22bfaca`](https://github.com/xlbbb-cn/ai-chat/commit/22bfacadd15a76aebbc0c616d2cf728256723ce4))

### 杂项

- bump version to 3.10.1 ([`56b667a`](https://github.com/xlbbb-cn/ai-chat/commit/56b667a27f3577cadf6531c76ce91ef258a6f386))

**完整对比**：[v3.10.0...v3.10.1](https://github.com/xlbbb-cn/ai-chat/compare/v3.10.0...v3.10.1)

## [v3.10.0](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.10.0) — 2026-11-29

### 新增

- **tools**: run_cmd 并入 run_shell，执行统一走固定 shell ([`9a91edd`](https://github.com/xlbbb-cn/ai-chat/commit/9a91eddd5c3419d90470bcde0f2e3e2ae54dc82f))
  - run_type "direct"：code + timeout_seconds
  - serve action "start"：code + run_in_background: true（serve 本身即分离进程，不取 timeout）
  - serve action "stop"：serve_id
  - serve action "list"：无 serve 的 run_in_background 由 tool_call 的剥旗分支放行，避免被通用后台包装层以 "run_in_background is not supported" 拒绝。
  - execute/run_cmd.rs 整体，process.rs 的 direct 通道（validate_path_resolved_program、 reject_shell_interpreter、run_program_timed、OutputDecodeHint::Direct）与 split_command_line
  - risk.rs 的 direct 白名单分支与库脚本体扫描（script_destructive_regex / push_script_hit / scan_script_body）
  - scripts.rs 的 resolve / render_list / 内容扫描 / 按哈希批准索引（ScriptEntry 精简为 file_name + name + description）
  - TOOL_DEPENDENCIES / enforce_tool_dependencies，以及 allowed_commands 强制链 （ToolContext、execute_tool、run_tool_call、后台启动、memory 工具、engine 的贯穿参数）
  - .data/scripts 恒挂在 run_shell 子进程的 PATH 上（serve 继承）；.ps1/.cmd/.exe 可裸名调用， 其余走解释器；重复执行成功的脚本体提示存成 .ps1
  - 脚本通道与 serve 共用同一套风险报告、语法门与确认链
  - run_cmd 进 RETIRED_TOOL_IDS，但按 TOOL_ID_MIGRATIONS 改写为 run_shell（去重）， 只选过 run_cmd 的旧配置不会丢能力
  - agents/config.rs 加 v6 迁移，把子智能体 allowed_tools 里的 run_cmd 换成 run_shell
  - 模型调用 run_cmd 时返回一句迁移提示（不是别名，不进 schema）
  - 技能 allowed-commands 不再强制，只作为提示词里的建议命令集
  - .data/scripts 库脚本不再做内容扫描与按哈希批准，风险分级 + 确认是唯一闸门
- **history,db**: 删除会话彻底清理，可选删后压缩数据库 ([`1c5f4a3`](https://github.com/xlbbb-cn/ai-chat/commit/1c5f4a39b3b1aca83542a918cbacce8538619b4d))
  - db: purge_session_rows 在一个事务里删掉会话名下的全部行（agent_tasks 先删， 它们挂在 agent_missions 上且无外键），delete_history 改用它并记录各类行数；
  - workspace: 抽出 validate_session_id，新增 session_todos_root，删除会话时连同 .data/deliver/<id>/ 与 .data/todos/<id>/ 两个目录一起删；
  - timer: cancel_for_session 取消该会话所有待触发的计时器——否则计时器醒来会把 消息重新注入一个已经不存在的对话（已挂起的 sleeper 醒来查不到 id，自动变成空操作）；
  - db: prune_orphan_session_rows 启动时（以及切换工作区重开库时）扫掉「日志表里有、 会话已不存在」且超过 60 分钟的残行，修复旧版本留下的数据，也给新会话 id 的复用留出 余量；reclaimable_bytes 用 freelist 页数算出 VACUUM 能归还多少；
  - 新增配置 config.vacuum_after_session_delete（默认关）：删除会话后若腾出 32 MB 以上，就在 blocking 线程上重写一次文件，命令本身立刻返回；低于阈值只把空闲页留给 后续写入。设置页调试区加了开关，i18n 三份、types.ts 同步；
  - HistoryPanel: 新增 onDeletedSession 回调。删掉的正好是当前会话、且列表里已经没有 可切换的会话时，界面上的对话不能再留着——它的行已经没了，下一条消息会拿这个 id 重新 建出一个只剩新内容的会话；App 收到回调后重置到新对话；
  - docs: 中英文 wiki 的 monitor / workspace 页说明删除会话会带走什么、文件大小何时 才变小，以及这个开关。

### 修复

- **tools**: 非零退出码也算工具失败，STDERR 摘录不再只看首行 ([`aa4b92d`](https://github.com/xlbbb-cn/ai-chat/commit/aa4b92dc18ab72e5da32881826053c3752ffacbe))
- **build**: 给 cargo 测试 harness 链接 comctl32 v6 清单 ([`9c17a91`](https://github.com/xlbbb-cn/ai-chat/commit/9c17a91c57e1e83dbb741fb256917f3a951ec90f))

### 测试

- **tools**: 对齐应用托管目录与脚本提示的断言 ([`71aaa7a`](https://github.com/xlbbb-cn/ai-chat/commit/71aaa7a000e91070ce50a9f4a673e040d01ff5f3))

**完整对比**：[v3.9.2...v3.10.0](https://github.com/xlbbb-cn/ai-chat/compare/v3.9.2...v3.10.0)

## [v3.9.2](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.9.2) — 2026-11-29

### 新增

- **tools,chat**: 提示词下沉收尾与会话级模型设置 ([`508d163`](https://github.com/xlbbb-cn/ai-chat/commit/508d163c2fc69d1a63b78bfef4854a44ae106549))
  - schema：压缩复述代码已强制事实的 7 段描述
  - memory：consolidate 的 apply 校验 keys 属于本次会话的 plan，且要求用户 明确要求整理记忆；.data/memory 由 file_actions 写保护
  - file_actions：.data/todos 同样写保护；patch 前校验本会话已读（未读返回 文件头）；写入 .data/tmp 时提示交付物应放项目目录
  - timer：同会话同 label/message 的 pending 定时器直接复用
  - run_cmd/scripts：脚本库策略段压缩；同一命令第二次成功时提示存成脚本
  - engine：{skill:<name>} 自动加载；显式调用语法仅在用户消息命中时注入； TODOS 段瘦身；回合尾“只写 tmp 未交付”提醒一次
  - 后台轮次运行期间切走再切回，工具栏恢复该轮实际使用的模型与思考深度
  - 后端在 turn-state / list_active_turns / get_turn_snapshot 上补 reasoning_effort
  - 运行中的轮次锁定模型与深度控件

### 杂项

- bump version to 3.9.2 ([`60b9091`](https://github.com/xlbbb-cn/ai-chat/commit/60b9091a5719b95ffb64502ee831a766638a293f))

**完整对比**：[v3.9.1...v3.9.2](https://github.com/xlbbb-cn/ai-chat/compare/v3.9.1...v3.9.2)

## [v3.9.1](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.9.1) — 2026-11-28

### 新增

- **tools**: 工具调用行显示参数、结果与错误 ([`c48db41`](https://github.com/xlbbb-cn/ai-chat/commit/c48db4181d9d6e15a2fd64eae8508d9f7687343d))
  - `tools/outcome.rs`（新）是唯一的测量点：`measure()` 把工具结果折成行数 / 行区间 / 退出码 / 匹配数 / 错误首行 / 耗时 / 输出首段，`call_label()` 给出单行参数标签。四十多个工具共用这一处，加新工具不需要动 UI。
  - `engine.rs` 结算处把 outcome 同时写进 `tool-call` 事件（`events.rs` 新增可选字段）和 `record_tool_row` 快照，重挂载不退化；新增 `timed()` 按调用计时，并发段里各算各的，不互相冒领耗时。
  - 计划阶段为每个会执行的调用先发一条带参数的标签行：没写进度行的工具（`memory`、`todos`、`calculator`）不再只剩一个工具名。后台任务与 `call_subagent` 跳过——它们有自己的行、结算不走 `tool-call`，提前建行会留下永久 running。`file_actions` 的读取行补 `(lines 40–80)`、搜索行补 `(max N)`。
  - 前端修掉 `ToolCallEntry.error` 从不赋值：`App.tsx` 的 done 分支只改 `status`，所以失败行永远只有一个红点，`detailFor` 的 `summary ?? error` 也就永远取不到错误。现在 outcome 的失败首行落到 `error`，行内直接显示，折叠卡片也显示最新一步的失败原因。
  - 指标行是 11px `--c-muted` 的分隔文本（`DESIGN.md` 的元数据规则：不做 pill、不填色、不用强调色），失败行不显示指标只显示错误；每行的输出预览按需展开（`<details>` + `pre`，上限 320px）。没有 outcome 的历史行渲染完全不变。
  - 三语补 `toolGroup.metrics.*` / `toolGroup.output.*`；计划与实施状态记在 `docs/tool-call-outcome-plan.md`。
- **chat**: 输入框加 &path 引用，只带路径不带文件内容 ([`455fc5d`](https://github.com/xlbbb-cn/ai-chat/commit/455fc5d25d721c43ba46a9f9575ff5f1ddca4a80))
  - `src/pathRef.ts`（新）：`&` 必须在行首或空白之后，终止集是空白 / `&` / `@` / `#` / `<` / `>`，所以 `R&D`、`A & B`、`cmd &&x` 都不触发；`isPathRefExpressible` 把含空格或终止字符的路径挡在列表外（插进去会指向另一个文件）。`activeMentionQuery` 的终止集补 `&`——否则 `@a&b` 会让 `@` 弹窗留在打开态，破坏「最多一个弹窗」的契约。
  - `FileMentionPopup` 加 `mode="path"`：同一个外壳、同一套键盘契约，只换 aria/header 文案，并把行内图标改成中性色（path 模式不过滤能力，图标不该再暗示"这个模型能不能吃这个格式"）。没有新增组件，也没有新增 CSS。
  - `App.tsx` 复用 `ensureWorkspaceFiles` 的 15s 缓存，两个弹窗共享一次工作区遍历；`handleKeyDown` 里三段 ternary 改写成一张四弹窗的表（`open/count/move/accept`），加第五个触发器时不会再漏掉 ↑↓ / Enter / Tab / Esc。`&` 是唯一在回复进行中仍保留的弹窗：注入的文本不携带附件，`&path` 只是文本。
  - 发送链路零改动就达成了"不附加内容"：`MENTION_RE` 只匹配 `@`，`resolveFileMentions` 看不到 `&` token，`partsForContent` 收到的附件列表为空，请求里没有 file/image part，也没有 handoffNote。`ChatMessage` 只补一层 `highlightPathRefs`，沿用 `.file-mention-token` 强调色——两者都是"指向一个工作区文件"，差别由弹窗解释，不该由正文颜色承担。
  - 三语补 `app.pathRef.{title,hint,noMatches}`，placeholder 与注入态提示加 `&`；文档：`modules.md` 记下这个 token 永不进附件管线及由此推出的三条结论，`DESIGN.md` 从三个 trigger 改为四个并写明 `&` 的注入例外，wiki 中英两页与模块树同步。
- **agents**: 编排设置收进子智能体行，展开入口改成无框文字 ([`2a5a8ef`](https://github.com/xlbbb-cn/ai-chat/commit/2a5a8efadaac7ce64588717e80c15b163cc0cbca))
  - 触发器去掉框：新增共享原语 `.text-btn`（透明、`border: none`、`--c-accent-text` 12px/500 标签、`--r-sm` 圆角），不再借用 `.inline-edit-btn` 的框体；组件样式表只留 `flex-shrink: 0`，不覆盖原语的框。
  - hover 走 `--c-accent-soft` 填充而不换字色：玫瑰粉 palette 的 `--c-accent-text` 在纸面上 7.1:1，换成 `--c-accent` 只剩 4.6:1，12px 的文字不能这样掉对比。
  - 触发器高度从 28px 回到 20px，与其余设置行齐平；chevron 取 `currentColor` 跟随 accent 标签，不再是 `--c-muted`。`aria-expanded` / `aria-controls` 保留。
  - 三语补 `agents.moreSettings`；原 `agents.orchestration` 文案转作按钮的 `title`，key 不删。DESIGN.md 新增「Text action」小节，并改写 §Disclosure row 的行内变体。
- **chat**: 空态背景改为逐代生长的年轮 ([`ad332d6`](https://github.com/xlbbb-cn/ai-chat/commit/ad332d683d70f524ad7b46298d229425724e8bca))
- **sidebar**: 侧栏外缘跟随窗口圆角 ([`3fbea59`](https://github.com/xlbbb-cn/ai-chat/commit/3fbea596fbc3dc6343b23ea7cd288bc8d8fbd16f))
- **tools**: 工具项不再折叠，自动确认模式挂到运行脚本行上 ([`77f1d91`](https://github.com/xlbbb-cn/ai-chat/commit/77f1d91222ae23af254f504eed20bcc03591324f))
  - 工具描述已是单行，去掉每一项的展开箭头与折叠描述框（`expandedTool` 状态、 `.tool-actions` / `.tool-action-btn*` / `.tool-desc-expanded` 一并删除）。
  - 「自动确认模式」从面板底部的独立分组挪进「运行脚本」这一项：标题行尾部是折叠 箭头，展开后 4 类确认与「全部自动获批」在名称列下方展开，左边线与工具名对齐； 默认收起（`useState(false)`，不再有加载完成后再收起的闪动）。
  - 工具项改成两列网格（`.tools-list .tool-item`）：开关固定在第 1 列第 1 行并垂直 居中，`.tool-info` 在第 2 列第 1 行，展开块在第 2 列第 2 行，所以展开与收起时 开关坐标完全相同；对应删除 `.tool-row` 包裹层、`:has` 两条对齐补丁和 `.tool-info` 的 `flex: 1`。
  - 关闭态变灰只作用于标题、说明和开关（从 `App.css` 的共享规则里移除 `.tool-item.disabled`），展开的确认选项仍可读可点。
  - 验证：`tsc --noEmit` 与 `vite build` 通过。本机没有可用的无头浏览器 （node_modules 无 playwright/puppeteer，`msedge --dump-dom` 返回空），布局按 盒模型与网格行核对，未截图验证。
- **tools**: 精简模型侧工具描述，去掉示例只留约束 ([`0eb06f2`](https://github.com/xlbbb-cn/ai-chat/commit/0eb06f2e7b3e1753d2477266fad95c897aef2faa))
  - `src-tauri/src/tools/{schema,experience,mcp_self,skill_admin}.rs` 的工具描述 合计约 9.5k → 5.8k 字符：`run_cmd` 1349→744、`run_shell` 1361→768、 `file_actions` 1286→409、`memory` 1509→979、`todos` 701→406、 `experience` 810→604、`skill_merge` 555→388、`mcp_self` 约 1.8k→0.8k。
  - 保留会让调用直接出错的那几条：`run_cmd` 的脚本库 / 裸程序解析与拒绝路径和 shell 解释器，`run_shell` 的本机 shell 与无 UAC，`file_actions` 的 `./` 路径与 `.data/chat.db` 只读，`memory` 的作用域和 TRUST CALIBRATION（含 `tests.rs` 锁定的 "is prepended to that message" 与 `conflict: true` 措辞），计算器的 "NEVER guess a number" 及 `run_cmd` / `run_shell` 兜底分支。示例、教程式的 分步说明移交给 `.data/manuals`。
  - 参数描述保持原样：模型靠它们决定参数形状。
  - 验证：`cargo check --manifest-path src-tauri/Cargo.toml --lib --tests` 通过； 测试二进制在本机仍以 0xc0000139 起不来（改动前即如此，与本次无关）。
- **i18n**: 说明性文案压成一行，工具说明压到 10–30 字符 ([`8109788`](https://github.com/xlbbb-cn/ai-chat/commit/8109788adaf49f5cd7d5f5754a69693ccd90bdc0))
  - 三语 `src/i18n/messages/{en,zh-CN,zh-TW}.ts` 共 96 条说明性文案（hint、副标题、 空状态、tip）改写成一句话：英文平均 144 → 64 字符，中文 59 → 27 字符。占位符 （`{prompt}` `{cwd}` `{model}` `{rounds}` 等）与各语言既有术语保留：zh-CN 用 智能体 / 自我进化 / 插件，zh-TW 用代理程式 / 自我演化 / 外掛，`+智能体` 与 `+代理程式` 这类本地化触发词照旧。
  - 模型侧文案不在此列：`app.fileMention.handoffNote`、`agents.toolHints.*` 原样 保留，只动界面上的说明文字。
  - 工具面板的 7 条 `tools.items.*.description` 由多段（最长 600 字符）压成单行 10–30 字符，只留"做什么"；细节仍由工具 schema 提供给模型。
  - 验证：`node node_modules/typescript/bin/tsc --noEmit` 与 `node node_modules/vite/bin/vite.js build` 通过。
- **prompt**: inject no drawing block when enhanced figures is off ([`f8e8dee`](https://github.com/xlbbb-cn/ai-chat/commit/f8e8dee6ee9e269a208fddf48f2faa366c67ff44))
  - 关闭「增强画图」后提示词里不再有任何画图说明：`mermaid` 从关闭路径上撤掉， 画图提示只存在于增强画图手册体（`figures::prompt_block()`）里，`mermaid` 仍排在 `flow` / `svg` / `carve` / `html-fig` 前面当最便宜的选项。
  - 删除 `figures::mermaid_prompt_block()` 与两个只服务于它的单测 (`mermaid_prompt_block_asks_for_mermaid` / `prompt_blocks_differ`)； `engine.rs` 的关闭分支改成空串。`prompt_block_names_every_markup` 继续覆盖 mermaid / caption。
  - 渲染不变：`mermaid` 围栏（含用户自己粘贴的）仍由 `mermaidDiagrams.ts` 画成卡片， 与开关无关。
  - 文档与界面说明同步：`lib.rs` / `types.ts` 字段注释、三语 `enhancedFiguresHint`、 DESIGN.md、workflow.md、wiki 中英文绘图表（新增 Mermaid 行）。
  - 验证：`node node_modules/typescript/bin/tsc --noEmit` 与 `cargo check --manifest-path src-tauri/Cargo.toml --lib --tests` 通过；运行中的应用 占着 target 锁，`cargo test` 二进制仍以 0xc0000139 起不来。
- **prompt**: list Mermaid in the enhanced figures manual, and gate background_task on a usable flag ([`8cb82f9`](https://github.com/xlbbb-cn/ai-chat/commit/8cb82f9cfd31e2a4d5608da7b63c78c5e600f3eb))
  - 增强画图提示词：`figures::prompt_block()` 增加 `mermaid` 一条（支持的图表类型、caption 约定、含 `()[]/` 的标签要加引号），并把 `flow` 的取舍改成“需要配色或边动画时才优先”；手册指针描述同步写成 `mermaid` / `flow` / `svg` / `carve` / `html-fig`。手册体在 `.data/manuals/enhanced-figures.md`，指纹变化后下次注入自动刷新并留备份。
  - 后台执行：`run_in_background` 由三处加上（本地工具、MCP 工具、`call_subagent`），所以新增 `tools::advertises_background` 与 `tools::prune_unreachable_background_control`，由 `build_turn_tools` 在整份工具表组装完成后调用——表里没有任何一个工具带这个参数时，`background_task` 不再插进提示词，避免模型面对一个什么都管不了的控制工具。
  - 文档同步：`docs/agents/workflow.md`、`docs/agents/interface-design.md`、wiki 中英文工具表。
  - 测试：新增 `background_control_tool_needs_a_tool_that_accepts_the_flag`，`prompt_block_names_every_markup` 增加 mermaid / caption 断言。本机运行中的应用会让测试二进制以 0xc0000139 起不来，改以 `cargo check --lib --tests` 验证编译。
- **env**: mount the app-data environment in run_shell too, and read whatever ready.json describes ([`5fef9cf`](https://github.com/xlbbb-cn/ai-chat/commit/5fef9cfd9c33c119540f88b9541132de9b403c63))
  - run_shell (and its `serve` processes) now mount the host environment like run_cmd: `<env root>/bin`, the uv directory the flag names and the venv's `bin/` (`Scripts/`) join the child's PATH, VIRTUAL_ENV names the venv. The workspace script library stays run_cmd's alone.
  - read_ready() takes the fields by name instead of a fixed struct, so a flag that spells `python` as an object (`{exe, venv, version}`), `created_at` and unknown keys (`schema_version`, `tools`, `notes`) is understood rather than read as unreadable. flagged_venv() derives the venv from the flagged interpreter and wins over the `<env root>/py313` + pyvenv.cfg convention.
  - publish() also exports AI_CHAT_PYTHON (the venv interpreter, when the flag names one) and refreshes on every prompt build, so an artifact re-execs under 3.13 without parsing the flag itself.
  - The prompts and tool descriptions stop explaining what the tool now does on its own: the ENVIRONMENT note, the setup-env manual and PYTHON_SECTION keep only what the model must decide (install there, record the inventory, stay stdlib-only), and use_venv() shrinks to a read of AI_CHAT_PYTHON.
  - process::build_command had only serve's tests left as callers; serve builds through build_command_with_path directly.
- **env**: install assistant software under app data/env and inventory it in ready.json ([`ffd192a`](https://github.com/xlbbb-cn/ai-chat/commit/ffd192a8cfa1fc295e1252eacabb42d772bda8a6))
  - `ready.json` 新增 `description`：每个安装项一行（路径 + 版本），提示词按原文引用； 自检重写 flag 时保留该字段，不会把清单清空。
  - 环境块只在 `run_cmd` / `run_shell` 开启时注入——没有 shell 工具就没有可运行的东西， 清单只会变成提示词噪声（关闭时返回空串，有测试）。
  - `setup-env` 与三本 create-* 手册改写：app data 是宿主安装根，装完必须更新 `description`；`AI_CHAT_ENV_ROOT` 仍是运行时入口。
  - 审查前 5 个提交时发现的同类问题一并修掉：挂载 venv 需清除 `PYTHONHOME`； 手册里「3.14」的表述改成与宿主无关的说法。
- **run_cmd**: mount the app-data Python 3.13 venv in its children ([`b18daa3`](https://github.com/xlbbb-cn/ai-chat/commit/b18daa35934a1c91659c4c483c751a85d547e371))
- **env**: self-check an existing venv and write the completion flag ([`d0c0f10`](https://github.com/xlbbb-cn/ai-chat/commit/d0c0f103072b85a022a9cf83eed8da95bec817f7))
- **env**: keep the host Python environment in app data behind a completion flag ([`fa4dfc1`](https://github.com/xlbbb-cn/ai-chat/commit/fa4dfc1883c25d9c70dee8e33259f0b19d923267))
- **prompt**: recommend Python plus a uv-managed 3.13 environment in the authoring manuals ([`6a0f529`](https://github.com/xlbbb-cn/ai-chat/commit/6a0f5298419f0974d278f305566b6f35c4573727))
- **agents**: identify sub-agent and cloud-agent traffic with a User-Agent ([`35923b0`](https://github.com/xlbbb-cn/ai-chat/commit/35923b08997079861243f5654732344b47932939))
  - `http.rs` 新增 `AGENT_USER_AGENT` 与 `build_agent_client()`；两个流式客户 端共用的超时策略抽成 `stream_policy()`，`build_stream_client` 行为不变。
  - `agents/planning.rs` 的 `build_agent_client()` 是全部子 Agent 请求的唯一 客户端（选择器、规划、任务执行、supervisor 都是 clone 它），一处改动覆盖 整条链路；顺带清掉 `agents.rs` 里随之失效的 `build_stream_client` 导入。
  - `agents/cloud.rs` 的面板探活 `probe` 与 `run` 两个客户端都带同一 UA，成果 媒体下载复用 `run` 的客户端，因此也带。
  - 单测锁定格式：小写、ASCII、版本等于 `CARGO_PKG_VERSION`。

### 修复

- **turn**: 一轮若从未发出终止事件，前后端各自收尾 ([`ad622c5`](https://github.com/xlbbb-cn/ai-chat/commit/ad622c5d62d202b2c92ceceb02919ff53b873680))
  - `LlmTurn` 新增 `announced`：`emit_done` / `emit_error` 置位；`chat_completion` 在 invoke 直接返回 `Err` 时 `mark_announced()`，因为前台已按 rejection 收尾，backstop 不该再为同一次失败报第二遍。
  - `TurnEndGuard` 改为持有 `Arc<LlmTurn>`，不再复制那一堆散字段。清理时若这一轮从未 announce，guard 自己发一条终止失败（`TURN_INTERRUPTED`），而不只是把自己从 registry 摘掉。
  - `chatCompletion` 返回 `TurnHandle`：调用方式与原来的 unlisten 完全一致，多一个 `abandon` 供对账使用。registry 里已经没有这一轮（按 turn id、宽限期后复查一次，因为 base 会先于事件被 unpublish 几毫秒）时，前台自己收尾；新增三语文案 `app.turnLostEvent`。
  - streaming 期间每 10s 主动对账一次：丢了终止事件的一轮和"很慢的一轮"看起来一模一样，只在 focus / 挂载 / 切会话时才对账，会把 Stop 一直卡在界面上，而用户盯着的那一轮正是唯一能靠这一眼救回来的情况。
- **dev**: 让 Vite 监听双栈地址，WebKitGTK 才能连上 devUrl ([`0e7b9b1`](https://github.com/xlbbb-cn/ai-chat/commit/0e7b9b1166a956e13d5e3470d49fa219ddff4b93))

### 重构

- **agents**: 把编排判断下沉成确定性代码 ([`7d54154`](https://github.com/xlbbb-cn/ai-chat/commit/7d541542ee0cd27e5ac80f7b93a563a5183e5a0c))
  - `OrchestrationMode`（新增 `agents/mode.rs`）：开关 × roster × bus 的组合只在一处判定，`engine` 用它替掉原来的 `planning_enabled` 与内层 `has_enabled` 两层嵌套，并在日志里直接给出本轮模式。
  - `execution_mode` 由依赖图派生：按最长路径分层，最宽的一层只有一个任务才判 sequential。模型填的值只在冲突时记一条 issue，不再采信——执行器本来按 wave 调度，让模型决定并发只会把菱形图的并行波一起杀掉。
  - `delegation_hint`：短、单行、无链接/路径/代码块的请求判 `No`，直接直答（省掉选择器与规划两次调用）；两个以上链接、成对代码块或多工标记判 `Yes`，跳过选择器用全量 roster；其余仍问模型。判 `No` 代价有限：主智能体自己握着全部工具，丢的只是并行度。
  - 选择器只回答"谁参与"，不再回答"要不要派"（老模型仍返回 `delegate` 时记 INFO 后忽略）；roster 内所有 agent 的能力签名完全相同时不调模型——那种选择没有信息量。
  - 规划两次解析失败时回落到单任务（能力最全的 agent），不再把整轮静默降级成直答；`MAX_PLAN_TASKS` 渲染进提示词，原来模型不知道上限、多出来的任务被静默截断。
  - `cwd` 在解析期做词法校验，越界路径清空并记 issue（不校验存在性：既有语义允许任务 scaffold 新目录）。
  - 监督器：所有任务已是终态时直接收工，不调模型；重复的 `mbus send` 由工具拒绝，那条"不要重复之前的指导"从请求变成强制。
  - 文档：`docs/prompt-sinking-review.md`（提示词层评审）、`docs/model-judgment-plan.md`（21 项全景清单、逐项改法与落地状态）。

### 文档

- **manuals**: describe the environment root as the install home, not only a venv ([`6afc3e3`](https://github.com/xlbbb-cn/ai-chat/commit/6afc3e3e3d75aa50cb32694fb8ba68635d37d130))

### 杂项

- bump version to 3.9.1 ([`4de9ce6`](https://github.com/xlbbb-cn/ai-chat/commit/4de9ce6aa14c9f9e57750236b1595aceb886b1cc))

### 其它

- Plugin creation manual: document the settings schema, and stop punishing a miss ([`cebbc3c`](https://github.com/xlbbb-cn/ai-chat/commit/cebbc3c887ade914efecd0d69379ab7e3e2e828e))
  - `create-plugin` 手册的「设置」从一段括号清单改成一节完整参考：`sections[] → fields[]` 两级、**section 与 field 都必须写 `key`**、可直接复制的 `config.schema.yaml` 示例（text / enum / integer / secret / advanced / reveal_when）、字段表，以及「解析失败怎么办」——把 `sections[0]: missing field 'key'`、`unknown variant`、`options: invalid type`、缩进类报错逐条对上修法。创建插件时反复踩的就是这一类：手册原先只列类型名，既没有示例，也没说 `key` 是必填。
  - 同样的示例进了 `docs/wiki/{en,zh}/plugins.md` 的「设置」小节（各 +36 行），那是面向用户的一份。
  - 手册里的 YAML 示例现在有测试兜底：`plugins::tests::the_creation_manual_settings_example_parses` 从 `prompt::plugin_manual()` 取出 ```yaml 块按 `ConfigSchema` 解析，并断言每个 section / field 都有 `key`，文档不会再漂成一份加载不了的形状。
  - 解析器对「差一点」的 schema 不再直接翻脸：`sections[].key` 可以省略（用标题 slug 派生，重名追加 `_2`，无 ASCII 的标题退化为 `section_<n>`），`label` / `help` 读作 `title` / `description` 的别名 —— 手写 schema 最容易漏这两处，而漏 `label` 从前只会静默变成空标签。字段缺 `key` 仍然报错：它是存储名，猜一个会让已存的值变孤儿。
  - 导出不再被坏 schema 卡死：`config.yaml` 留在工作区，`PluginExportReport.settings_note` 带解析器原文，前端提示改成「设置未随包导出：<原因>」。读不懂 schema 就无法证明哪个值是 secret，那就一个值都不打包 —— 不泄漏，也不阻断。
  - `docs/agents/architecture.md`：包与设置两条 bullet 补上 `settings_note` 以及 key / 别名的规则。
- Plugin manager: export and import plugin packages ([`256c0ba`](https://github.com/xlbbb-cn/ai-chat/commit/256c0ba4113501ce8394a700f5957e14beb29707))
  - 新增 `plugins/package.rs`：`export_plugin_package` 把单个插件文件夹打成 `.zip`（根目录 `plugin.json`），跳过隐藏文件、`*.bak.*`、`node_modules/` 与各类缓存目录；仅当插件声明 `config.schema.yaml` 时才带上 `config.yaml`，且先按 schema 删掉所有 `secret` 字段的值。`import_plugin_package` 接受这一格式或手工打的单层文件夹 zip，从清单推导 id，先解到 `.data/plugin-backups/.staging-<uuid>/`，校验清单与声明过的 `entry` / `config_schema`，把已安装副本移到 `.data/plugin-backups/<id>-<ms>/` 后再就位；加载器拒绝的清单会回滚整次导入。`safe_join` 防 zip-slip，`MAX_PACKAGE_FILES` / `MAX_PACKAGE_BYTES` 防 zip 炸弹；清单只从已读文本写一次，包里不会出现两个 `plugin.json`。
  - 重装运行中的插件：导入前先用 `package_id()`（只读中央目录与清单，不落盘）取出包要安装的 id 并停掉其实例，因为 Windows 不允许重命名仍被进程占用的目录；导入失败时把原先运行的插件重新拉起。为此 `package.rs` 抽出 `open_archive` / `survey` / `read_archive_manifest` / `derive_id`，由 `import_plugin` 与 `package_id` 共用。
  - 插件管理窗：工具栏新增“导入插件包”，Start/Stop 旁新增“导出”，保存对话框预填 `<id>-<version>.zip`。提示区分成功与失败，并报告文件数、旧副本位置、移除的密钥数、设置是否随包走；插件列表新增过滤框与 `shown of total` 计数，列表本身只留清单，不再放按钮。新增 `PluginExportReport` / `PluginImportReport` 类型与 `exportPluginPackage` / `importPluginPackage` 封装，三语文案补齐。
  - `PluginManagerPanel.css` 回归设计契约：删掉自建的 `.pm-button*` / `.pm-icon-button`，改用共享的 `.btn-primary` / `.btn-secondary` / `.close-btn` / `.panel-search-input`（只留 34px 的 `.pm-action` 尺寸修饰），字面色值换成 `--c-success` / `--c-danger` / `--c-warning`，6–14px 圆角与胶囊换成 `var(--r-sm)`，投影换成 `var(--shadow-lg)`，对话框面回到 `--c-surface` + `--c-border-i`，遮罩换成 `--c-bg` 混合加 `--glass-blur-scrim`，去掉全大写与字距，控件统一 34px。
  - `capabilities/plugin-manager.json` 增加 `dialog:allow-open` / `dialog:allow-save`：该窗口此前只有 `core:default`，包的打开/保存对话框在运行时被拒（`dialog.open not allowed on window "plugin-manager"`）。只多这两项，仍未授予任何 fs/shell 能力（`notify.json` 保持原样）。
  - 文档：`docs/agents/architecture.md`、`docs/wiki/{en,zh}/plugins.md` 记录包格式、密钥策略、备份目录、重装时先停实例与新的 IPC。
  - 验证：`cargo test --lib plugins::` 22 项通过，`cargo check --lib` 通过，`npx tsc --noEmit` 与 `npx vite build` 通过。
- Identify outbound requests as Rabbit Chat Studio with version ([`41cdac1`](https://github.com/xlbbb-cn/ai-chat/commit/41cdac15858563dd4e29052e544703f8e94f90e5))
  - 常量从 agent 专用提升为应用级出站身份 `rabbit-chat-studio/<版本>`， 版本仍由 `Cargo.toml` 编译期注入，测试锁定形态（小写 ASCII + 含版本）。
  - `update::build_client` 改用共享常量，GitHub 拒绝无 UA 的约束保留在注释里。
  - 云 Agent / 子 Agent 客户端沿用同一常量；聊天主链路依旧不发 UA， 网关才能区分后台 agent 流量与对话流量。
  - 模型目录（独立 crate）的 `rabbit-chat-studio-catalog/<版本>` 保持不动， 该后缀标识的是另一个子系统。

**完整对比**：[v3.9.0...v3.9.1](https://github.com/xlbbb-cn/ai-chat/compare/v3.9.0...v3.9.1)

## [v3.9.0](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.9.0) — 2026-11-27

### 新增

- **chat-notice**: slide the bar in and out of the toolbar band ([`f25a95e`](https://github.com/xlbbb-cn/ai-chat/commit/f25a95eb4b4e60355b1a483c0ba0c92574a14d2c))
- **chat-notice**: span the reading column and tone the bar ([`ca85b00`](https://github.com/xlbbb-cn/ai-chat/commit/ca85b00fcb171e1f99c3b0c865bcdc819500544b))
- **appearance**: drop the toolbar and composer hairlines ([`d9dad78`](https://github.com/xlbbb-cn/ai-chat/commit/d9dad78eee26d3b8102e65be3b7d15fb7ebfb921))
- **titlebar**: draw macOS traffic lights on macOS only ([`fe7b91b`](https://github.com/xlbbb-cn/ai-chat/commit/fe7b91b7e833494a991f90c4c7ba18e02af683e2))
  - macOS 的关闭 / 最小化 / 最大化换成系统交通灯：12px 圆点、8px 间距（原生 的 20px 节拍），颜色走 `--c-traffic-close` / `--c-traffic-minimize` / `--c-traffic-maximize`，另加 0.5px 的 `--c-traffic-edge` 内描边；圆点 不加深色填充、不加描边环、不放大，`:active` 只是 `brightness(.88)`。
  - 圆点里的符号（`×`、`−`、绿点的两个实心三角，`--c-traffic-glyph`）默认 `opacity: 0`：颜色本身就是提示，符号只在鼠标移入 `.titlebar-lights` 或 键盘 `:focus-visible` 时确认「哪个点做什么」，与 macOS 一致。
  - Windows / Linux 不动：仍是右侧 34×28 的 `.titlebar-btn` 图标按钮， `is-close` 的破坏性 hover 保留，`⋯` 菜单继续共用这套中性配方。 `TitleBar` 因此把控件拆成 `macControls` / `winControls` 两支。
  - 三个交通灯颜色写在 `:root` 的 token 块里，主题、调色板、毛玻璃档位都不 重指（macOS 明暗两种外观下就是这三个色）；圆点的 `50%` 是形状而不是 半径 token，这也是 chrome 里唯一的圆形控件。
  - `docs/agents/interface-design.md` 的 Window chrome 表格按平台拆行并补一段说明；中英文 wiki 的标题栏条目同步，不再说「窗口按钮在 macOS 在左、别处在右」。

### 杂项

- bump version to 3.9.0 ([`7e139e8`](https://github.com/xlbbb-cn/ai-chat/commit/7e139e8fae1af9710e43559cff0635069ff05392))

**完整对比**：[v3.8.3...v3.9.0](https://github.com/xlbbb-cn/ai-chat/compare/v3.8.3...v3.9.0)

## [v3.8.3](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.8.3) — 2026-11-27

### 新增

- **appearance**: make the side panel and the page sheets opaque ([`dce343c`](https://github.com/xlbbb-cn/ai-chat/commit/dce343c1fb0704dcd65fba96074f94e43213db76))
  - 侧栏面板与设置页不再是半透明：`--c-panel` = `--c-bg`、`--c-sheet` = `--c-surface`，在任何毛玻璃档位、任何平台上都是实底，13px 正文下面再也 透不出对话的字影（6% 透出时 `--c-muted` 只剩 4.6–6.0:1，三分之二只有 1.9–3.1:1，低于配色承诺的 4.5:1）。
  - `.sidebar` / `.panel-header` 改画画布对（`--c-panel` + `--c-bg-image`， 按 100vw 铺），Cream 的渐变仍从标题栏连续延伸，不会在 400px 盒子里重开。
  - 实底不需要滤镜：面板与其头部去掉 `backdrop-filter`，`--glass-blur-panel` / `--glass-saturate-panel` 一并删除；设置页与提示词编辑器也不再吃 scrim blur（`body:has()` 的淡出只为指针保留）。
  - `DESIGN.md` 补 PATCH v1.9 与所有受影响的 token/表格段落；wiki 的外观说明 同步（`off` 只让标题栏和工具栏变实，面板一直是实底）。

### 修复

- **llm**: release the upstream connection deterministically on Stop ([`1c450fd`](https://github.com/xlbbb-cn/ai-chat/commit/1c450fd8ce743d06d3297073e08dd3a2e5b1d474))
- **turns**: keep the Running badge tied to the turn that owns it ([`5ba6fa0`](https://github.com/xlbbb-cn/ai-chat/commit/5ba6fa0f1a117e8968d04a0e96cf296bfe880010))
  - the mount path seeded from list_active_turns() and subscribed to turn-state as two parallel IPC calls, so a turn that ended in between kept its badge forever;
  - a driver dropped a chat-done/chat-error that arrived between subscribe() and arm(), leaving it unsettled for the rest of the run;
  - the registry entry and its terminal event were cleaned up only after run_chat_turn() returned, so a panic leaked them (and release builds write no log, so the leak left no trace).
  - App: reconcileTurns() compares the local map with list_active_turns on mount (after the listener is registered, never before), on focus/visibilitychange and when a driver settles; ensureDriverFor() re-attaches a running turn that has no driver, and drops the badge plus loads the rows when the backend no longer has that turn.
  - App: handoffForegroundTurn() re-asks the backend right before arming, so a turn that ended during the subscribe round trip is never armed.
  - App: stopStreaming() clears the entry when the stop found no turn.
  - backgroundTurns: terminal events seen before arm() are replayed by arm(); idleFor()/settleExternally() let the sweep end a driver whose turn is gone instead of waiting for an event that will never arrive; stop() settles locally when the backend holds no turn.
  - turn: stop_chat_completion() returns whether it hit a turn, and TurnEndGuard publishes the terminal turn-state from Drop as well.

### 重构

- **prompts**: tighten P1/P2 prompt wording and manual seeding ([`ceced8d`](https://github.com/xlbbb-cn/ai-chat/commit/ceced8dcb7af2527a74cd3d585e79f79e72cecb4))
  - engine: add plan-confirmation rule and one shared WAIT_EVT wording; - planning: share the skills= clause between both prompts; - exchange: tell sub-agents to name the file the main agent should promote; - schema: soften the calculator mandate and clarify mission tasks; - skills: shorten the duplicated TRUST CALIBRATION block; - manuals: refresh seeded manuals on body drift, honour the pinned marker

### 文档

- move DESIGN.md into docs/ and repoint every reference ([`fe853e9`](https://github.com/xlbbb-cn/ai-chat/commit/fe853e92e8a7952c19df57a41b1a6441fe593dca))
  - `DESIGN.md` → `docs/agents/interface-design.md`（git mv，正文未改）：视觉规范与 docs/agents 五份开发文档同处 docs/，仓库根只剩 AGENTS.md（索引）与两个 README。
  - 引用同步 23 处代码注释（src/App.css、App.tsx、components、notify、src-tauri/src）、AGENTS.md 的文档地图与硬规则行、docs/agents 四份正文与 `../DESIGN.md` 相对链接、docs/site/assets/site.css 头注释。
  - wiki en/zh：仓库树把 DESIGN.md 挪进 docs/ 分支，贡献指南与相关文档改用 docs/agents/interface-design.md；gen-wiki 40 页无断链。
  - 校验：npx tsc --noEmit ✅ / npx vite build ✅。
- **agents**: split AGENTS.md into docs/agents/ and keep it as the index ([`080d55f`](https://github.com/xlbbb-cn/ai-chat/commit/080d55fe2622aa2c585201dedc011da5faba1d8f))
  - AGENTS.md 从 162KB 收成索引：文档地图表（什么活读哪份）+ 永远适用的硬规则（DESIGN.md 契约、tsc/vite 校验、技能路径隔离、CHANGELOG 由脚本生成），外加「怎么加新规则」的维护条款。
  - 正文按主题搬到 docs/agents/：architecture.md（进程分工、插件总线、服务与管理器窗口、运行时文件、子 Agent 提示词、Tauri 2 特性）、tech-stack.md（命令与工具链、Cargo 镜像）、modules.md（src 与 src-tauri 文件地图、技能路径隔离、工具族与危险命令、回合守卫/并行/身份、附件）、interface-design.md（界面硬规则与 theme×palette×glass 检查矩阵）、workflow.md（发布、MSIX、站点、坑）。
  - 搬运逐行原样：463 行非空内容全部落地、无重复，只把 DESIGN.md 的相对链接补一级，每份文件带标题和指回索引的说明。
  - 引用同步：src/attachments.ts 的 file-part 注释指向 docs/agents/workflow.md，wiki en/zh 的仓库树与文档清单列出 docs/agents/，coding-plan 技能改为按任务查五份文档。

### 杂项

- bump version to 3.8.3 ([`66b8b6d`](https://github.com/xlbbb-cn/ai-chat/commit/66b8b6db1eb020a693a640bfe2d7cc8c391cd3e2))

**完整对比**：[v3.8.2...v3.8.3](https://github.com/xlbbb-cn/ai-chat/compare/v3.8.2...v3.8.3)

## [v3.8.2](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.8.2) — 2026-11-26

### CI

- **workflows**: pin node and rust to the local toolchain ([`4b425fe`](https://github.com/xlbbb-cn/ai-chat/commit/4b425fe8bf06c5fba9bcbae7c48392d9b9547efa))
  - Node 24.20.0 and Rust 1.99.0 in all three build workflows, matching the development machine instead of lts/*, stable and the stale 22.
  - Checkout, setup-node, upload-artifact, configure-pages, upload-pages-artifact, deploy-pages and microsoft-store-apppublisher on their newest major, so no step still runs on the deprecated Node 20 runtime.
  - winget-releaser pinned to v2 instead of the floating main branch.

**完整对比**：[v3.8.1...v3.8.2](https://github.com/xlbbb-cn/ai-chat/compare/v3.8.1...v3.8.2)

## [v3.8.1](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.8.1) — 2026-11-26

### 新增

- hand unreadable formats to the assistant, keep deliverables out of .data/tmp ([`84ab0d1`](https://github.com/xlbbb-cn/ai-chat/commit/84ab0d11a1b63731cdc49322576e04d7c0d01a18))
- **plugins**: label the start button "Restart" while a plugin runs ([`1b38c24`](https://github.com/xlbbb-cn/ai-chat/commit/1b38c246debe0b8b454fd4d90e9b3e8354acec4f))

### 修复

- **docs**: fence the plugin bus diagram as text ([`1dad3d0`](https://github.com/xlbbb-cn/ai-chat/commit/1dad3d03738ce284e9969f7650d4441d869ca4d4))

### 文档

- **wiki**: sync the pages with v3.3.4..v3.8.0 ([`84dc9f2`](https://github.com/xlbbb-cn/ai-chat/commit/84dc9f2c080dff2a91af07e200db02f463721d2e))
  - add Plugins, Appearance/chat background, notification card, memory hint, trust calibration and cross-workspace experience packages
  - document background turns in sessions/history and the turn guards
  - document plugin instances/tools, .data/plugins and backup exclusions
  - drop the removed Profiles feature and its profiles.json entries
  - rename export/restore to the current 'export backup'/'restore backup'
  - switch workspace selection to the title-bar switcher (Settings → Run for the self-evolution mode), bump the documented version to v3.8.0

### 杂项

- bump version to 3.8.1 ([`7c0f963`](https://github.com/xlbbb-cn/ai-chat/commit/7c0f963c9c1161009c2da6f62be60140ad0b6754))

### 其它

- update： icon ([`90e2dae`](https://github.com/xlbbb-cn/ai-chat/commit/90e2dae4179a2ab4d85046dedb0fc1761b7f7222))

**完整对比**：[v3.8.0...v3.8.1](https://github.com/xlbbb-cn/ai-chat/compare/v3.8.0...v3.8.1)

## [v3.8.0](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.8.0) — 2026-11-24

### 新增

- **settings**: fold the plugin switch into Run, hide its manager when off ([`de8073d`](https://github.com/xlbbb-cn/ai-chat/commit/de8073da4926139b3ef6bcc5a245b82af946a197))
  - the "enable the plugin system" toggle moves to the end of the Run section, and the plugin-manager row only renders while it is on
  - drop the Plugins section entirely: nav entry, section markup, `settings.sections.plugins`, the now unused `plugins.sectionHint` and its `.settings-plugins-hint` rule — the sheet is seven sections again
  - `settings.plugins.manager` label added in en / zh-CN / zh-TW; the enable hint says the manager is hidden instead of "plugins stay listed here", which no longer held once the section went away
  - comment and embedded-manual paths follow the move to `Settings → Run` (`prompt.rs` manual, `create-plugin.md`, `plugins_config`, `manager.rs` and the plugin-manager window header)
- **plugins**: plugin system on a message bus, manager window and creation manual ([`cf23b3c`](https://github.com/xlbbb-cn/ai-chat/commit/cf23b3c33abef8fef2a871c30e5e370d8a59ef26))
  - manifest + registry under `.data/plugins/<id>/`, the folder name is the id
  - plugin message bus: request/reply correlation, MQTT-style topics, bounded audit ring, expiry so a late reply is dropped instead of delivered
  - instances: spawned children (python/node/shell/exec, never a shell string) plus services that attach over the loopback link endpoint with a workspace token; one connection becomes one instance
  - per-plugin settings: `config.schema.yaml` drives a generic form, values live in `config.yaml`, validation returns field errors, secrets are masked on read and hot-pushed to the running instances on save
  - `plugin` control tool plus one `plugin_<id>_<tool>` per declared tool, gated on `plugins_enabled`; the payload is rebuilt with `mcp_revision` in the turn loop so a plugin created mid-turn is callable in the same turn
  - separate `plugin-manager` webview opened from Settings → Plugins, with its own capability; created on a blocking thread so WebView2 does not deadlock the main loop
  - plugin list, instance table, settings form, logs and a bus audit strip; the book icon next to the title opens the "creating a plugin" guide
  - `create-plugin` manual (prompt body + `Manual` registration) announced when the plugin system is enabled, seeded to `.data/manuals/create-plugin.md`

### 杂项

- bump version to 3.8.0 ([`89406db`](https://github.com/xlbbb-cn/ai-chat/commit/89406dbeea42bff64615a3dec2d5a4f653e0cdda))

**完整对比**：[v3.7.0...v3.8.0](https://github.com/xlbbb-cn/ai-chat/compare/v3.7.0...v3.8.0)

## [v3.7.0](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.7.0) — 2026-11-24

### 新增

- **history**: running badge shows this turn's elapsed time ([`12533be`](https://github.com/xlbbb-cn/ai-chat/commit/12533be386c03e0816388210f8ad6456a6ecd9d7))
  - App.tsx hands the whole `runningSessions` registry to HistoryPanel instead of just the ids, so the badge can read the turn's real `started_at_ms` (a reload mid-turn keeps counting instead of restarting at zero).
  - HistoryPanel ticks `nowMs` once a second, and only while a turn runs; the duration renders through `formatUptime`, tabular-nums so the badge does not twitch as the counter advances.
  - The badge is retoned to the success family (soft wash + 6px dot + 11px label), matching the state chips of the other panels. New token `--c-success-text` (#17702E light) is the text twin of `--c-success`, which only reaches 3.9:1 on its own wash an 11px label needs 5:1.
  - DESIGN.md documents the fill/label split for success; `--c-success-text` is defined in every palette block, light and dark, in App.css.
  - Drop the "· current" marker from the row footer — the active row already carries the highlight and the aria-current — plus `history.current` in en / zh-CN / zh-TW.
- **settings**: configurable max concurrent sessions ([`4e51a13`](https://github.com/xlbbb-cn/ai-chat/commit/4e51a13f2c6a8018682d6d89c6ccdd85b9531787))
  - types.ts: AppConfig.max_concurrent_turns (0 = unlimited, backend clamps to 16; same-session supersede never counts as a new slot).
  - SettingsPanel → Advanced: 'Max concurrent sessions' number input next to the turn-limit fields, same parseLimitInput semantics ('0' = unlimited, blank = backend default); handleSave's {...config} spread carries it.
  - i18n en / zh-CN / zh-TW keys + hint explaining the background-continuation behaviour the limit bounds.
- **multi-session**: reload re-attach for background turns, per-session drafts ([`ea3f2aa`](https://github.com/xlbbb-cn/ai-chat/commit/ea3f2aaa2c166bb241e8c8aa240e55d2240fe993))
  - Reload re-attach: on mount, the running-turn registry effect now rebuilds a BackgroundTurnDriver per still-running session from get_turn_snapshot (content, reasoning, settled tool rows, delivered injections, usage totals) plus the persisted DB rows, so a turn that kept running through a webview reload keeps streaming and its assistant row lands in the database — previously every listener died with the reload and nobody persisted the reply. A turn that settles in the gap between the two calls remains the known narrow window.
  - historyRows.ts: recordsToMessages / parseStoredContent / parseStoredAttachments moved out of the lazy HistoryPanel into a leaf module shared with the re-attach path (the boot graph stays main+App).
  - Shared driverHost (useMemo): one hook object feeds both the foreground handoff and the reload re-attach; notifications, undelivered-injection requeue and confirm records live in one place.
  - Per-session composer drafts: composerDraftRef is a Map keyed by session; switching conversations restores that conversation's draft (history load and driver-visible sessions), paste/mention splicing stays inside its own session, and resetConversation starts the fresh chat empty.
- **files**: cross-conversation race protection for file_actions ([`b3b4f31`](https://github.com/xlbbb-cn/ai-chat/commit/b3b4f31aaff22b6bf743e3fef1d75db410a89980))
  - tools/file_locks.rs: FileLockRegistry — per-path async write locks plus stale-write detection. A session writing a file that ANOTHER conversation modified after this session's last read is refused with an explicit 'STALE WRITE — re-read and retry' error instead of silently clobbering the other conversation's change. A session's own writes never count as stale; a fresh read clears the verdict; deleting/moving forgets the history so a recreated file starts clean; anonymous (panel) callers are never blocked.
  - Locks are taken in sorted path order (opposite-direction moves cannot deadlock) and the backup + write + record sequence runs entirely inside the guards, so two writers of the same path are serialised and the second one always sees the first one's change. Failed actions (Error-prefixed results, the tool_output_is_error convention) publish no 'last write'.
  - file_actions integration: read records the session's read stamp; write / patch / delete / move run backup+apply inside with_write_guard; a move locks src+dst together and forgets the source on success, a delete forgets the path.
  - Known boundary (documented): run_shell/run_cmd bypass the registry by design; patch's own context matching remains the second line of defence.
  - 5 unit tests: stale refusal + fresh-read recovery, own-writes never stale, delete/anonymous semantics, concurrent writes serialise (exactly one wins, guards never overlap), opposite moves lock in sorted order.
- **multi-session**: background turn driver, free session switching, per-chat confirm routing ([`b018bcf`](https://github.com/xlbbb-cn/ai-chat/commit/b018bcf28a0d123d63f9939e8adc8a58008fee17))
  - src/backgroundTurns.ts: BackgroundTurnDriver, the frontend mirror of the LlmTurn base. Handing off a streaming turn keeps it listening to its own chat-* / tool-call / agent-* / confirm-required events, accumulates the transcript (control markers stripped, retry tails rewound), tracks usage like settleTurnStats, settles running tool rows and persists the assistant row (done/error/stopped with the same saveHistory semantics; stopped notifies nothing, empty failures persist nothing).
  - App.tsx: handoffForegroundTurn publishes the minted turn id (chatCompletion exposes it via turnIdHolder) plus content/reasoning/tool rows/injections/ turn stats into a driver in one synchronous arm step, then resets the foreground; driver-owned visible sessions adopt the live transcript and route Enter/Stop through the driver; clearChat and History switching no longer stop a running reply — they hand it off.
  - Global listeners skip any session owned by a driver (chat-usage, tool-call, agent-*, chat-injected, confirm-required...), so foreground and driver never double-process.
  - HistoryPanel: disableSessionSwitch removed — switching is always allowed; running conversations show an accent 'Running' badge (turn-state event + list_active_turns seed, i18n en/zh-CN/zh-TW, tokens-only CSS, reduced-motion safe); the old switch-hint block is gone.
  - Per-chat confirmations: ConfirmRequired payloads carry session_id (request_tool_confirmation signature + run_shell/run_cmd callers); background conversations surface a waiting badge and their dialog opens only when that chat is visible; answered dialogs clear the pending record.
  - pendingAutoPrompts wait for a driver-owned session to settle before auto-sending, so a resume cannot open a second turn in the same session.
  - turnMarkers.ts: goal-loop / WAIT_EVT marker stripping shared by the foreground transcript and the driver.
- **agents**: pointer-style manuals and explicit sub-agent creation ([`0a0e47b`](https://github.com/xlbbb-cn/ai-chat/commit/0a0e47b5c495c3681db74e6b87d9a70acced2601))
  - centralize all concrete prompt/manual texts in new prompt.rs
  - manuals.rs seeds reference manuals into <workspace>/.data/manuals (never overwrites user edits) and builds the pointer block
  - enhanced figures: full syntax moves into the enhanced-figures manual; the prompt now only announces the manual until a figure is drawn
  - self-evolution: skill/mcp/sub-agent creation guidance becomes a pointer; full text is read on demand via file_actions before the action
  - new agent_admin tool (list/save/delete) lets the main agent explicitly create cli/llm/cloud sub-agents, reusing save/delete core functions extracted from agents.rs; only injected when multi-agent + self-evolution
  - fix mcp_self parent_dir legacy separator normalization (cfg(windows) -> always, restores failing test on Linux)

### 重构

- **turn**: funnel progress writes through LlmTurn, close inbox on every path ([`265aa29`](https://github.com/xlbbb-cn/ai-chat/commit/265aa290fbdbbe502e555d6bc990565890581052))
  - StreamOptions now holds &dyn turn::TurnProgressSink, implemented only by LlmTurn (append_content / append_reasoning / rewind_attempt). Engine writes go through record_tool_row / record_injection / record_usage; no public progress_handle remains.
  - emit_done / emit_error close the inbox before announcing the end, and an InboxGuard in the engine covers error and unwind paths that announce nothing.
  - Move end_turn_cleanup into turn/lifecycle.rs, next to the class it tears down; chat_completion calls it from the crate-level turn module.
  - Rename LlmTurn.turn_id: u64 to window_id and ui_turn_id to turn_id, so the registry/supersede id and the UI event id no longer share one name.
  - Snapshot tool rows use the frontend's ToolCallEntry shape; move the re-attach mapping into BackgroundTurnDriver.attach() and drop TurnSeed.userMsgId.
  - Rename llm_complete/turn.rs to engine.rs to avoid colliding with crate::turn.
- **turn**: LlmTurn base + class-organized turn tree, per-session turns ([`245601a`](https://github.com/xlbbb-cn/ai-chat/commit/245601a638b37f20589c7e08154dc7e79a51c44e))
  - New turn/ class family: LlmTurn base (identity, frozen config snapshot, cancel flag, live progress, injection inbox, budget, turn-scoped emission, private MCP pool), TurnRegistry (session -> base, concurrency admission, same-session supersede), progress DTOs, guard (ex turn_guard), commands.
  - AppState: single chat_cancelled/active_turn/turn_inbox slots retired; several sessions can now run a turn at once (max_concurrent_turns config, default 4, 0 = unlimited, clamped to 16).
  - chat_completion publishes the base before any side effect; stop/inject/ list/snapshot are session-addressed; turn-state event + list_active_turns/ get_turn_snapshot commands back the History running badge and re-attach.
  - Engine (llm_complete) runs on the base: config/cancel/injections/budget/ emission come from it; progress snapshot accumulates tokens (retry rewinds the failed attempt's tail), settled tool rows, deliveries and usage totals.
  - MCP independence: AgentMcpSession -> McpSession; chat turns list/call through their OWN stdio pool (get_server_tools_in / invoke_mcp_tool_in), killed at turn-end cleanup; panel warmup pool untouched.
  - Serve processes are session-scoped (shutdown_session); turn-end cleanup no longer kills another conversation's servers; delete_history and workspace switch guarded against running turns.
  - Frontend: stopChatCompletion(sessionId); ActiveTurnInfo/TurnSnapshot API.

### 文档

- **agents**: sync architecture notes with the multi-session turn base ([`57249c3`](https://github.com/xlbbb-cn/ai-chat/commit/57249c37d56cf8f8f8765d40e8a8fc50423b61f9))
  - Turn family: LlmTurn base (turn/ class tree: mod/progress/registry/ guard/commands) owns identity, frozen config, cancel flag, live TurnProgress, injection inbox, budget, turn-scoped emission and its private MCP pool; TurnRegistry is session-keyed with same-session supersede and concurrency admission.
  - Multi-session: max_concurrent_turns, begin_turn-before-side-effects, turn-state event + list_active_turns/get_turn_snapshot, delete_history and workspace-switch guards while ANY turn runs.
  - Injection inbox moved onto the base (close_inbox); confirm-required payloads carry session_id; Stop is session-addressed.
  - Serve processes are session-scoped (shutdown_session); turn-end cleanup is end_turn_cleanup(app, turn) keyed on the registry's superseded check; the private MCP pool dies with the turn.
  - MCP: AgentMcpSession -> McpSession (alias kept); chat turns and sub-agent tasks own per-owner pools via get_server_tools_in / invoke_mcp_tool_in; the panel warmup pool stays shared only for the panel.
  - file_actions race protection: tools/file_locks.rs path locks + stale-write rejection, documented with its run_shell/run_cmd boundary.
  - Frontend: backgroundTurns driver (handoff, re-attach after reload, per-session drafts, driver-owned listeners skip, per-chat confirms).
  - Project-layout tree gains src/turn/.

### 杂项

- bump version to 3.7.0 ([`9231a3d`](https://github.com/xlbbb-cn/ai-chat/commit/9231a3d4505fddbdf595451e0aae3b035e60660d))
- **files**: drop an unnecessary mut in file_locks ([`528b83d`](https://github.com/xlbbb-cn/ai-chat/commit/528b83dd44ce23b18958e95e8433e74d370e1d18))

**完整对比**：[v3.6.2...v3.7.0](https://github.com/xlbbb-cn/ai-chat/compare/v3.6.2...v3.7.0)

## [v3.6.2](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.6.2) — 2026-11-23

### 修复

- **skills**: drop skill identities the panel cannot toggle from the badge ([`f2f5395`](https://github.com/xlbbb-cn/ai-chat/commit/f2f539584f693a1555596b701f5486a029b38d32))
- **chat**: render user messages as plain text instead of markdown ([`5a753dc`](https://github.com/xlbbb-cn/ai-chat/commit/5a753dc308518873f4d9b60d3cc0aaf575b01004))

### 杂项

- bump version to 3.6.2 ([`a8bc6d5`](https://github.com/xlbbb-cn/ai-chat/commit/a8bc6d5c235762f03d40073216fa2dab1e2c29a8))

**完整对比**：[v3.6.1...v3.6.2](https://github.com/xlbbb-cn/ai-chat/compare/v3.6.1...v3.6.2)

## [v3.3.2](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.3.2) — 2026-11-14

### 新增

- **chat**: show turn cost and suspend open todos while waiting ([`58c910e`](https://github.com/xlbbb-cn/ai-chat/commit/58c910e4a0ddafa855294268fe5180694dea32de))
- **deliverables**: keep session deliverables and reveal them in the mission panel ([`d167e8c`](https://github.com/xlbbb-cn/ai-chat/commit/d167e8c95c392d3de6d6409b6063a1a83e039604))

### 修复

- **chat**: route turn events to the session that emitted them ([`8fd5ed6`](https://github.com/xlbbb-cn/ai-chat/commit/8fd5ed6b6a687cdf7050de5b782e2dc6550f8b18))
  - Stop now ends the main tool loop before the request-boundary drains, so a cancelled turn never announces chat-injected / background results the model will not see; the UI re-sends undelivered items as the next turn instead.
  - Every turn-scoped event carries the publishing turn's session_id and the frontend drops a mismatched payload (a missing/null id passes — planner supervisor and evolution maintenance have no transcript to leak into): chat-injected, chat-usage (StreamOptions.session_id), chat-notice, tool-call, skill-loaded, agent-task-start/done/error/skipped, agent-task-token/reasoning/tool, agent-help-*, agent-selection, agent-plan-start, agent-aggregate-done. tool-call and skill-loaded payloads are now {session_id, text} / {session_id, skill_name} objects; emit_tool_progress takes the id as impl Into<Option<&str>> so handlers that already unwrapped it can pass a bare &str.
- **workspace**: land the switch on a fresh conversation ([`8342775`](https://github.com/xlbbb-cn/ai-chat/commit/83427756adb13aa903ff8204ae89c25efc3fe10c))

**完整对比**：[v3.3.1...v3.3.2](https://github.com/xlbbb-cn/ai-chat/compare/v3.3.1...v3.3.2)

## [v3.3.1](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.3.1) — 2026-11-13

### 修复

- **monitor**: read the interaction log after the turn, not on a timer ([`fa800b6`](https://github.com/xlbbb-cn/ai-chat/commit/fa800b6463a3836ab2c7fae294a1d31e34794890))
- **workspace**: fall back to the app-data workspace when the path is gone ([`d15ce1b`](https://github.com/xlbbb-cn/ai-chat/commit/d15ce1b3db1fb9c6691c764324d4433a990904e4))

### 其它

- **subagent**: break llm ([`c2de7f8`](https://github.com/xlbbb-cn/ai-chat/commit/c2de7f8d7213c96253614f20fc796b1823a5fa62))

**完整对比**：[v3.3.0...v3.3.1](https://github.com/xlbbb-cn/ai-chat/compare/v3.3.0...v3.3.1)

## [v3.3.0](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.3.0) — 2026-11-13

### 新增

- **site**: hero web create ([`ba26871`](https://github.com/xlbbb-cn/ai-chat/commit/ba2687183591658aa2017f9dc20b60c988afcdc2))
- **ui**: unify sidebar list rows and fold orchestration settings ([`d3ce53c`](https://github.com/xlbbb-cn/ai-chat/commit/d3ce53c0aadf9a655245072404f46084227bfba4))
  - Give History, Skills, Tools, MCP and Agents one flat row language: transparent rows, inset hairlines and a --c-hover hover/focus fill.
  - Share the 36x20 toggle switch, neutralise agent type/tool badges and flatten the Tools auto-accept footer.
  - Add a leading History search glyph and clear action, one segmented tab control, and relative timestamps with a full-date tooltip.
  - Fold the orchestration rows from smart selection through max concurrency behind a shared .section-toggle; Enable mode stays visible.
  - Document the side-panel list rows and disclosure primitive in DESIGN.md.
- **models**: store the catalogue flat and match normalised names exactly ([`89789ed`](https://github.com/xlbbb-cn/ai-chat/commit/89789ed835e9aa31ba0ef34fa2fb8f5229c010f8))
  - model_metadata.rs: the merge writes the normalisation key back into `model_name`, so every stored entry is lowercase and flattened (`gpt-4o`, `glm-5-3`) and the file holds one entry per normalised name; the three parsers stay shape-specific (models.dev's nested providers, OpenRouter's `data[]` with `architecture` / `top_provider`, llm-metadata's `{data:[...]}` with comma-separated `tags`)
  - the catalogue format is bumped to 2: an older file still parses and serves as the offline fallback, but `catalog_is_fresh` (and the memory cache) treat a version mismatch as expired, so a new build re-downloads instead of matching against pre-normalisation names for the rest of the TTL
  - modelMetadata.ts: `matchModelCatalog` indexes entries by normalised name and returns the direct hit with `match_score: 1`; only unknown ids reach the existing similarity scorer (`fallbackMatch`, MIN_MATCH_SCORE unchanged), so `deepseek-chat-v3.1` still finds `deepseek-chat`
  - SettingsPanel: the Fetch Models button shows a Font Awesome spinner plus `aria-busy` while the model list and the catalogue build load (the first build downloads ~7 MB), and `.settings-btn` gains a 6px gap for the icon
  - tests: the merged catalogue must equal its own normalisation with unique keys, llm-metadata is read wrapped or bare, OpenRouter falls back to `top_provider.context_length`, and a version-1 file never counts as fresh; the parser tests now assert the stored flattened names
  - Verified: `cargo test model_metadata::` 19 passed, the ignored live merge passes against the public feeds, `tsc --noEmit` clean, `vite build` succeeds.
- **models**: merge three capability catalogues into one weekly file ([`964cf20`](https://github.com/xlbbb-cn/ai-chat/commit/964cf20d57ec1434ba7d30766a7cbf3593bebde7))
  - `src-tauri/src/model_metadata.rs`: three parsers behind `build_catalog`, a `<app_data>/model_metadata.json` snapshot (`version`, `updated_at`, `entries`) with a 7-day TTL, an atomic `.json.tmp` + rename write and a `tokio::sync::Mutex` around the refresh so two Settings panels download once. Resolution is memory -> file -> network; a single failing feed logs a WARN and the merge continues, and when every feed fails the stale file is still served, so the model list never depends on this feature. `force` bypasses both caches.
  - Real data: 2930 entries (was ~370), 2806 with a context window and 2682 with a max-output limit, 1.2 MB on disk; llm-metadata keeps 62 entries the others miss.
  - OpenRouter writes `"hugging_face_id": ""` for closed models, so the parser must require a non-empty id -- `gpt-4o` was being flagged as open weights.
  - `src/types.ts`, `SettingsPanel.tsx`: `max_output_tokens` and `sources` are surfaced as an output-limit badge plus the source list in the match hint; en / zh-CN / zh-TW catalogues and the doc comments of `api.ts`, `modelMetadata.ts`, `ModelSelect.tsx` and `App.tsx` follow the merged feed.
  - AGENTS.md, config.example.md, the store privacy policy (three hosts instead of one), `docs/gen.py` + the generated architecture page and the wiki pages no longer describe the feature as a single llm-metadata download.
  - Verified: `cargo test` 406 passed / 2 ignored (live-network), the ignored `live_merge_produces_a_usable_catalogue` passes against the public feeds, `tsc --noEmit` clean, `vite build` succeeds.
- **agents**: let the planner run on its own model ([`6be2a48`](https://github.com/xlbbb-cn/ai-chat/commit/6be2a48f9ce84a95f01cebb6b54d23cea6ce6c23))
  - agents/config.rs: `AgentOrchestration.planner_model` (missing or blank = inherit) is normalized in `normalize_config`, so load and save agree, and `planner_model_or` is the single resolver for every planner call
  - agents/planning.rs: orchestrate() resolves the model once and hands the same one to select_agents, plan_tasks and the supervisor
  - AgentsPanel: a picker after "Smart agent selection" offers "Follow the main model" plus the composer's catalogue, and keeps a configured id that has since left the catalogue
  - AGENTS.md: document the field next to Agent orchestration
- **i18n**: adopt the OS UI language on first launch ([`47b3d53`](https://github.com/xlbbb-cn/ai-chat/commit/47b3d5341ed9674b32fee71ea8ce119f4a098f97))
  - src-tauri/src/system_locale.rs: detect() reads the OS user-interface language (Windows GetUserDefaultUILanguage -> LCIDToLocaleName, macOS `defaults read -g AppleLocale`, Linux LC_ALL / LC_MESSAGES / LANG) and maps it with the same rule as the frontend's detectSystemLocale() (Hant/TW/HK/MO -> zh-TW, any other Chinese tag -> zh-CN, else -> en)
  - lib.rs setup: when config.language is missing or not one of the three, claim the detected locale and persist it in the single startup write that already seeds workspace_history; a pick in Settings or an imported backup is never overwritten, and a shadow window writes only its own copy
  - detectSystemLocale() stays the fallback for the very first paint
  - AGENTS.md: document the rule next to Theming
- **site**: add web site ([`c3e42df`](https://github.com/xlbbb-cn/ai-chat/commit/c3e42df315bbd02b9e0ad5995cfa8dc377f26085))
- **settings**: fetch models before saving; workspace switcher polish ([`03d9bc4`](https://github.com/xlbbb-cn/ai-chat/commit/03d9bc4d7ce3bcf0a8f254541105cd6bf0a3be20))
  - `fetch_models` takes the endpoint the settings form currently holds (base url, api key, custom headers) instead of reading the saved config, so "Fetch Models From API" works before "Save Changes". Nothing is written back, and an empty base url fails with a clear message.
  - Titlebar workspace list: the folder name is never truncated (it is the identity of the row), the parent path is the only part allowed to ellipsize, and the popup ceiling grew to 480px so a whole name fits.
  - Switching workspace closes the sidebar first (`onBeforeWorkspaceSwitch`), so no panel repaints against the workspace being replaced.
- **ui**: switch workspaces from the titlebar, one dropdown, no named profiles ([`d7fd4fe`](https://github.com/xlbbb-cn/ai-chat/commit/d7fd4fe3d600973cf6aa34c101cfcbb531238038))
  - The workspace indicator is the picker now: clicking it lists the recent workspaces (`workspace_history_entries`, current/missing marked) and applies one immediately through `set_workspace_dir`, which writes that single field onto the live config and is refused while a reply is streaming. The menu also offers "choose another folder" and notes that a shadow window keeps its own settings copy while sharing the history.
  - `src/components/Dropdown.tsx` is the one listbox primitive (portal, viewport clamp, keyboard contract); ModelSelect, the agents panel and the MCP inspector use it instead of their bespoke selects, and the duplicated CSS is gone.
  - The workspace row is removed: the titlebar owns `workspace_dir`, and every save path (`handleSave`, `handleLanguageChange`, `applyMessageEditor`) takes it from a fresh `getConfig()`, so a switch made while the panel is open can no longer be rolled back by "Save Changes". Self-evolution mode moved to Runtime.
  - Named profiles deleted end to end: `list_profiles` / `save_profile_config` / `delete_profile_config` / `apply_profile_config`, `ProfilesFile`, `AppState::profiles_path`, `AppState::profiles.json`, the unused `materialize_agent`, the Settings section, `ProfilePanel`, the `Profile` type and the i18n keys.
  - The backup archive no longer packs or restores `profiles.json`, and the export/import wording, menu ids and default file name say "backup".

### 修复

- **site**: generate the architecture page in the Pages deploy ([`9287bac`](https://github.com/xlbbb-cn/ai-chat/commit/9287bac2e855066151b4669cb337dfd61892a1e4))
- **i18n**: the app menu entry opens the tmp folder, not deliverables ([`720a778`](https://github.com/xlbbb-cn/ai-chat/commit/720a7783839bb22c9c52dd7f67d04a47bffd0c43))
- **ui**: keep the orchestration picker off the row label ([`e1adb75`](https://github.com/xlbbb-cn/ai-chat/commit/e1adb7563a9bf9933b9225f529095113877316e1))

### 性能

- **chat**: stop re-rendering the whole transcript on every streamed token ([`b799225`](https://github.com/xlbbb-cn/ai-chat/commit/b79922541394589bc9f5589c1138c3af7c747aab))
  - 根因：流式 token 通过 `prev.map` 只替换增长的那一行（未变行对象身份不变），但 `ChatMessage` 没做 memo，且 `handleDeleteMessage` / `handleForkMessage` 的依赖数组里有 `messages`——每来一个 token 就换一次身份，于是整段历史每个 token 重建一次
  - 新增 `messagesDataRef`（`useLayoutEffect` 同步，handler 永远读不到比已提交渲染更旧的 transcript），两个 handler 改读它并从依赖数组里去掉 `messages`：删除/分叉的语义与原先的闭包取值一致，只是不再让回调身份跟着 token 变
  - `onRetry` 只传给真正会显示重试按钮的那一行（其余为 `undefined`），它的依赖里仍有 `messages`
  - `ChatMessage` 改成 `memo(ChatMessageRow)`，另两个 memo 化 props（`backgroundTasks`/`backgroundWaiting`）只在最新一行传入，`todoMessageId` 是字符串、`skillNames`/`agentTokens` 的依赖与流式无关
  - 逐项核对：delete [t]、fork [sessionId, resetEmbeddedAgents, t]、confirm [updateActiveAssistantToolCalls([]), t]、cancelBackground [input, streaming, sessionId, backupExporting]——流式期间都不变
  - 验证：`tsc --noEmit` 无错、`vite build` 通过；本机没有 jsdom / testing-library，故未做渲染次数量化，Memo 的安全前提（props 身份稳定）由上面的依赖数组审计保证
- **db**: index the two log tables ([`e05c0e3`](https://github.com/xlbbb-cn/ai-chat/commit/e05c0e3ee0f2f5eb223a7f012ba91d61d854a42f))
  - `api_requests` 与 `interaction_log` 只有表没有索引，而它们被三类查询反复扫：Monitor 列表按 session_id 取并按 id 倒序、会话报告按 session_id 取、保留策略按 timestamp 删。加 4 个幂等索引（每表 `(session_id, id)` 与 `timestamp`），`CREATE INDEX IF NOT EXISTS` 对老库同样安全
  - 20 万行 interaction_log 实测：Monitor 列表 32 ms → 1 ms（SCAN → SEARCH USING COVERING INDEX）；保留策略 DELETE 89 ms → 0.3 ms，而这条在每次启动都会跑（lib.rs prune_old_logs）；api_requests 按会话查询 5 ms → <0.5 ms
  - cargo test 389 passed / 1 ignored

### 重构

- **site**: move the landing page into docs/site/ ([`def58d7`](https://github.com/xlbbb-cn/ai-chat/commit/def58d7e190db33212d22a2d7341fac1fdd6669e))
  - site/* -> docs/site/* (everything inside the page uses relative paths, so no markup changed; git records the moves as renames)
  - pages.yml publishes docs/site and still copies docs/architecture.html in as docs/site/architecture.html; triggers now watch docs/site/** and docs/architecture.html
  - .gitignore: drop the local preview copy of architecture.html
  - AGENTS.md, READMEs: new paths, and the note that only docs/site/ is published
  - docs/store-publishing.md -> docs/store/store-publishing.md, with the Pages section corrected: the site is deployed by Actions from docs/site/, so the privacy policy needs its own public URL
- split the three god files into topic modules ([`6079d0a`](https://github.com/xlbbb-cn/ai-chat/commit/6079d0acfde547ee9dae3d4f96cec496edf8a7b0))
  - `agents.rs` 6613 → 656 行 + `agents/{config,mission,planning,execution,helper,tests}.rs`。`#[tauri::command]` 全部留在模块根：属性会同时生成 `__cmd__*` / `__tauri_command_name_*`，`generate_handler!` 按 `agents::<name>` 取名，搬走就连不上；公开类型保持 `pub`，只有原本私有的项放宽到 `pub(crate)`，crate 外可见性没变
  - `llm_complete.rs` 5677 → 342 行 + `llm_complete/{stream,background,context,conclusion,turn,tests}.rs`。`chat_completion` 同理留在根模块
  - `tools/mod.rs` 3499 → 74 行 + `execute.rs`（run_cmd 与分发）/ `schema.rs`（工具 JSON 目录）/ `tests.rs`；`split_command_line`、`machine_label` 等被兄弟模块引用的辅助函数从 `mod.rs` 重新导出，`super::name` 路径不变
  - `instance.rs` 的测试同样移出到 `instance/tests.rs`
  - 纯搬运，没有改一行逻辑：函数名集合逐模块比对前后完全一致（agents 364、llm_complete 123、tools 544、instance 38）；`cargo check --all-targets` 零 warning，`cargo test` 389 passed / 1 ignored
- finish the profile → backup rename and dedupe drifted helpers ([`d67b058`](https://github.com/xlbbb-cn/ai-chat/commit/d67b0585561c9934290e9a84f675a4906bdb179b))
  - `profile` → `backup` 收尾：命令 app_export_profile / app_import_profile → app_export_backup / app_import_backup（Rust 命令 + TitleBar/api 包装），事件 profile-export-* / profile-restored → backup-export-* / backup-restored，前端 exportProfileTo / importProfileFrom、profileExporting|Phase|Status、CSS .profile-export-progress* 一并改名，AGENTS.md 的命令清单同步；界面早就叫 Backup，代码里的旧名到此为止
  - 新增 src-tauri/src/util.rs：now_ms（原来 5 份拷贝，外加 mcp.rs 的 u64 变体 → now_ms_u64）、truncate_chars / truncate_with_ellipsis / truncate_with_trailing_ellipsis（三种语义此前共用 truncate_chars 一个名字，差异只写在各自的函数体里）、slugify(text, max)；agents/files.rs 与 tools/mcp_self.rs 只保留各自的空值兜底（agent-<uuid> / server）
  - 新增 src/utils/format.ts：formatBytes（MonitorPanel 固定 0/1 位小数、UpdatePanel 自适应，同一尺寸在两处读数不同）、formatDate、escapeHtml（markdownMath 与 printDocument 各一份）
  - 硬编码色进 token：App.css 六个 token 块补 --c-knob / --c-favorite，三个暗色块另加 --c-syn-* 八色；ChatMessage.css 的 hljs 覆盖、三处 toggle 滑块、收藏星、三处 mask 渐变全部改走 token

### 文档

- drop winget/brew/scoop install commands until the packages exist ([`403a747`](https://github.com/xlbbb-cn/ai-chat/commit/403a747c908f84213b0a05db9a658d8799311d18))
- **store**: link the Microsoft Store listing from README, site and wiki-facing docs ([`41fcebf`](https://github.com/xlbbb-cn/ai-chat/commit/41fcebf162efd5957f901f1cec748521db7d4bc9))
- redraw the README banner with the current product name ([`bdad7f7`](https://github.com/xlbbb-cn/ai-chat/commit/bdad7f7590b123c746c5dbda911728dab121b95d))
  - docs/banner.png 重绘为 1672×941、8-bit、193 KB：暗色渐变 + 强调色光晕 + 应用图标 + 新名称 + 中英副标题 + 版本页脚，配色取自界面 token（#141E38/#3E6AE1/#9DB7FF）
  - 生成脚本可重复运行：`.data/tmp/banner/build.sh`（先量文本宽度再排版，中文用 Noto Sans CJK）
  - store-publishing.md 的待办同步：banner 已处理，商店截图仍需在装好新名称窗口的机器上重拍

### 杂项

- **icons**: refresh the app, store and favicon artwork ([`a5bb7f7`](https://github.com/xlbbb-cn/ai-chat/commit/a5bb7f7dddeb196a4a9f49b6a41d4f9dff26dcb6))
- drop the dead CSS, IPC commands and exports left by the panel rework ([`0afdbaa`](https://github.com/xlbbb-cn/ai-chat/commit/0afdbaa18bedf3c53513ded9857ba188199e22e4))
  - 死 CSS：.message-export-*（ChatMessage，已被 .message-action-buttons 取代）、.history-delete-btn 五条（HistoryPanel，已由 .history-action-btn 取代）、AgentsPanel 里退役的 “CLI agents” 列表（.cli-agents-block / -header / -intro / -empty、.cli-agent-item / -info / -command / -hint / -probe-hint），保留仍在用的 .cli-agent-probe-row 与 -probe-result*
  - 不可达的 api_requests 监控通道：db.rs 的 ApiRequestRecord / ApiRequestDetail 与 list/get/delete/clear_api_requests 四个命令、lib.rs 注册、api.ts 的两个类型与四个包装。Monitor 面板改读 interaction_log 之后没有任何调用方；api_requests 表本身仍在（llm_complete 写入、会话统计与日志保留策略在读），因此只退通道不退表
  - db::delete_session_meta 与 api/db::clear_interactions 一并删除：命令注册齐全但前端没有入口，面板的“清除”走 clear_logs
  - 未引用导出清空（审计脚本现为 total: 0）：FILE_EXTENSIONS、getActiveLocale、LegacyCliAgent、AgentMbusDeliveredEvent
  - docs/gen.py 的实测计数同步为 92 命令 · 48 事件（删掉 6 个命令后的真实值），architecture.html 重新生成
  - 验证：tsc 无错、vite build 通过（主 chunk 1 908.71 kB / gzip 601.10 kB 不变）、cargo check --all-targets 零 warning、cargo test 389 passed / 1 ignored
- **build**: trim the main chunk and refresh stale docs after the merge ([`38851b1`](https://github.com/xlbbb-cn/ai-chat/commit/38851b1bf2989baf1c2b87e86296a67cb672ace4))
  - highlight.js 改走 lib/common，再补 12 个常用语法（dockerfile、powershell、nginx、cmake、dart、elixir 等）；主 chunk 2692 kB → 1909 kB，gzip 851 kB → 601 kB
  - 删掉无引用的字体资源：.eot/.svg/.ttf、重复的 RazerF5.ttf、Web Fonts Demo.html、react.svg，共 1.39 MB；@font-face 只留 woff2/woff
  - .gitignore 里的 docs\store\screenshots/ 用了反斜杠，任何平台都匹配不到，改成正斜杠
  - CHANGELOG 用 gen-changelog.cjs 补齐 v2.9.6 → v3.2.0 六个版本（共 150 行）
  - docs/gen.py 仍写着旧名 AI Chat 与 GPL-2.0-only，重跑会把 architecture.html 改回旧值；同步为 Rabbit Chat Studio / MIT，并按源码实测刷新计数

### 其它

- gitignore ([`b81e932`](https://github.com/xlbbb-cn/ai-chat/commit/b81e9320cac9efea3e32c6dc08fab2438c4b46db))

**完整对比**：[v3.2.0...v3.3.0](https://github.com/xlbbb-cn/ai-chat/compare/v3.2.0...v3.3.0)

## [v3.2.0](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.2.0) — 2026-11-12

### 新增

- add Microsoft Store (MSIX) packaging pipeline ([`88bedb5`](https://github.com/xlbbb-cn/ai-chat/commit/88bedb581601a21725941507bbb7753990fa4b9e))
  - scripts/build-msix.ps1 + 'npm run msix': makeappx packaging, 4-part version, optional dev cert
  - src-tauri/msix/: full-trust Desktop Bridge manifest, Partner Center identity in store.config.json
  - update: skip the GitHub updater on Store installs (WindowsApps path detection)
  - CI: build the .msix in the windows job, keep it as an Actions artifact only
  - docs/store-publishing.md + docs/store/: policy mapping, certification notes, privacy policy
  - scripts/capture-store-screenshots.ps1 for store screenshots

### 重构

- rename AI Chat to Rabbit Chat Studio, relicense to MIT ([`18e27e1`](https://github.com/xlbbb-cn/ai-chat/commit/18e27e100cd1296e0c471b791d8bac75d71225ce))
  - display name, productName, crate and binary become Rabbit Chat Studio / rabbit-chat-studio
  - MSIX identity target: XLBBB.RabbitChatStudio, CI stable assets renamed to Rabbit-Chat-Studio-*
  - identifier com.leonard.aichat, repo slug and the ai-chat.locale key stay put (user config continuity)
  - GPL-2.0-only -> MIT: LICENSE, Cargo/package manifests, README badges, architecture doc, store copy
  - winget id follows to XLBBB.RabbitChatStudio (winget-pkgs#458061 for Leonard.AIChat was closed)

**完整对比**：[v3.1.1...v3.2.0](https://github.com/xlbbb-cn/ai-chat/compare/v3.1.1...v3.2.0)

## [v3.1.1](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.1.1) — 2026-11-12

### 修复

- **figures**: keep a diagram out of the code path in the transcript ([`a513b0e`](https://github.com/xlbbb-cn/ai-chat/commit/a513b0e8abf1b187866c93b8796767976293fc6e))

### 杂项

- **icons**: regenerate the app icons ([`4ead3ca`](https://github.com/xlbbb-cn/ai-chat/commit/4ead3ca2884d8013b1f980d3b17fbcacbbb11129))

**完整对比**：[v3.1.0...v3.1.1](https://github.com/xlbbb-cn/ai-chat/compare/v3.1.0...v3.1.1)

## [v3.1.0](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.1.0) — 2026-11-12

### 新增

- **chat**: write a reply's PDF export to a file, not through the print dialog ([`9028336`](https://github.com/xlbbb-cn/ai-chat/commit/9028336c152640a299b44c885a02b4c2fce2a9b3))
- **markdown**: export the editor draft to a real PDF file ([`154b5f9`](https://github.com/xlbbb-cn/ai-chat/commit/154b5f9bf4f7deb2fcaa3e14db8720196cae0bd3))
- **tools**: fix run_shell's shell at build time and carry the host OS in its schema ([`2c56c61`](https://github.com/xlbbb-cn/ai-chat/commit/2c56c61a1b24acaf479dde3cca9b065ecc870be7))
- **figures**: declarative flow charts and scene-diagram vocabulary for carve ([`dbea81e`](https://github.com/xlbbb-cn/ai-chat/commit/dbea81e4fcbf477df9ced1ec712327caffe121c6))
  - `flow` fence (or raw <flow> tag): JSON spec of nodes (6 shapes, 5 tones), labelled edges, LR/TB direction. Node sizes are measured text, positions are dagre's, colours are baked interface tokens — light/dark and every palette follow on re-render. Wide graphs scroll past 2.5x the card; tall TB charts never letterbox. Lazy dagre chunk.
  - Motion without script: anim "flow" (dashes + an SMIL packet per edge) and "step" (rank-order reveal) play on the settle commit without the script-consent gate, honour prefers-reduced-motion twice (build time and inside the emitted style), and still save as PNG.
  - carve: `edge` objects (line + cone arrowhead, dashed option), `label` sprites with a surface halo, a soft contact shadow by default, and MeshStandardMaterial shading — a scene diagram, not floating solids.
  - prompt: flow is the flowchart path, html-fig narrows to touch/ interaction, carve documents edge/label/shadow; the prompt's own flow example is test-pinned as valid JSON. #name also parses at the end of a fence line.
- **figures**: render dynamic HTML5 figures as sandboxed html-fig cards ([`398e91a`](https://github.com/xlbbb-cn/ai-chat/commit/398e91adbce01b3fcde41b2d688bf1402a9a72fd))
  - utils/htmlFigure.ts (new): token projection into the frame document, the CSP, the height reporter, buildFrameDocument/buildStandaloneDocument
  - figures.rs: save_figure_html + check_html_document, dynamic-figure bullet in the drawing prompt
  - figureCard.ts: buildHtmlCard, the execution gate and the navigation guard, FigureHandle.beforeMount/dispose
  - ChatMessage.tsx: settle-commit rebuild so a deferred frame can mount
- **glass**: keep the frost on platforms with no window backdrop ([`2a01081`](https://github.com/xlbbb-cn/ai-chat/commit/2a01081d277b12a50a2cc2cefa5c7be04b015c2b))

### 修复

- **chat**: truncate the failed turn before retrying ([`b7d3d6b`](https://github.com/xlbbb-cn/ai-chat/commit/b7d3d6bce3d5fffa0d74297acc3f77d7b7b3e0b7))
- **ui**: keep the [goal:DONE] control marker out of the chat bubble ([`89f3c51`](https://github.com/xlbbb-cn/ai-chat/commit/89f3c51148f8a7c7681a77c25898d08bf24b8fc2))
- **llm**: stop the chat turn from dying silently mid-task ([`887519a`](https://github.com/xlbbb-cn/ai-chat/commit/887519a22305c365c2944441ebcdf559c81b9258))
  - stream requests without a total timeout (read_timeout 120s instead of the 300s wall that killed every long thinking stream)
  - execute streamed tool calls also when finish_reason is "stop"/absent (relay dialects); "length" truncations are regenerated, never executed
  - continue once or twice after finish_reason "length" instead of silently ending the turn with a half answer
  - treat a stream that closes without finish_reason/[DONE] as an error instead of truncating silently
  - retry transient HTTP statuses (429/5xx) honoring Retry-After
  - retry mid-stream disconnects even when tokens already streamed: a new chat-retry event lets the frontend drop the dead attempt tail first; after 3 attempts the turn fails with the error visible
  - goal loop: with the todos tool on, a final answer does not end the turn while the list has open items; the model ends explicitly with [goal:DONE] (bounded at 4 continuations)

### 杂项

- **figuers**: op figuers system prompt ([`f2a72a5`](https://github.com/xlbbb-cn/ai-chat/commit/f2a72a57a33719a276853d14c17d77473b69ec97))

**完整对比**：[v3.0.0...v3.1.0](https://github.com/xlbbb-cn/ai-chat/compare/v3.0.0...v3.1.0)

## [v3.0.0](https://github.com/xlbbb-cn/ai-chat/releases/tag/v3.0.0) — 2026-11-11

### 新增

- **composer**: embed a sub-agent role with +agent in a new conversation ([`f0f30d9`](https://github.com/xlbbb-cn/ai-chat/commit/f0f30d925d63ba343fe901d5d4f3f1530bd54e29))
- **figures**: draw with Mermaid when the enhanced toggle is off ([`260dfe9`](https://github.com/xlbbb-cn/ai-chat/commit/260dfe9fc9c4be5a922ee0e1dcb0a7200d529d04))
- **ui**: report an issue from the titlebar, above About ([`2c1c790`](https://github.com/xlbbb-cn/ai-chat/commit/2c1c790234a003cb9e2614036dd16f2b5ddb9b2a))
- **composer**: address tmp files as @@name and name attachments instead of listing them ([`00fc6a9`](https://github.com/xlbbb-cn/ai-chat/commit/00fc6a9dce17d257b270c345cae134b8c8234ef7))
- **composer**: a pasted or dropped file becomes an @ mention under .data/tmp ([`406edd5`](https://github.com/xlbbb-cn/ai-chat/commit/406edd5dda4a0e95623b8efca2ad42180bab4dbd))
- **ui**: the reply can draw, in two dimensions and in three ([`b895af2`](https://github.com/xlbbb-cn/ai-chat/commit/b895af20af3b5a25d515e7bb024753b5b178d372))
- **ui**: the transcript as glass under the desktop ([`bf865d7`](https://github.com/xlbbb-cn/ai-chat/commit/bf865d7a555f0ec0dd8292824290c9141ecccf3e))
- **ui**: spring-driven sidebar motion with framer-motion ([`1156002`](https://github.com/xlbbb-cn/ai-chat/commit/1156002e1b4adabe7ec6c04c135492cf67aa5817))
- **ui**: frosted glass as a window-level DWM backdrop ([`04553a5`](https://github.com/xlbbb-cn/ai-chat/commit/04553a5f1e480643d93f6192df91ea247a9ae95a))
  - the window is transparent and the desktop behind it is blurred by DWM, not by CSS: window-vibrancy applies the Windows 11 system backdrop DWMSBT_TRANSIENTWINDOW (Acrylic) rather than Mica, because Mica only samples the wallpaper and reads as a flat pane; Mica stays as the fallback, and apply_mica still runs first for DWMWA_USE_IMMERSIVE_DARK_MODE so the Acrylic tint follows the app theme instead of the system one
  - new set_window_vibrancy(level, dark) command, applied in setup and from Settings, returns the kind that is now in effect; <html data-vibrancy> is written only when a backdrop really is applied, so a host without one keeps the opaque canvas instead of showing a raw or black window
  - --c-window (24 / 40 / 58% of --c-surface for subtle / standard / strong) takes over --glass-backdrop under data-vibrancy: titlebar, sidebar, toolbar, input area and panel headers turn translucent over the blurred desktop while .messages keeps its opaque --c-bg, so reading and scrolling are untouched
  - Settings -> Appearance: the glass level drives the native backdrop live, and a theme change re-applies it so the Mica/Acrylic light-dark variant follows
  - docs: DESIGN.md (Window vibrancy section + the --c-window token row), config.example.md, AGENTS.md and the three i18n glass hints

### 修复

- **figures**: clean up a failed Mermaid draw and an export rejection ([`f076b32`](https://github.com/xlbbb-cn/ai-chat/commit/f076b3293a662aa1990bd2168a456639f0bde442))
- **figures**: keep a drawing inside its card and code out of the scan ([`23bbfba`](https://github.com/xlbbb-cn/ai-chat/commit/23bbfbafe61dc1fc91dd11535fdda0e4a50bd9ef))
- **chat**: broadcast the end of background tasks their turn tore down ([`aeba54c`](https://github.com/xlbbb-cn/ai-chat/commit/aeba54c877568ea51bfac7d54bf4ea53b88e8f28))
- **ui**: readable select rows and chevrons in the dark palettes ([`9c782bc`](https://github.com/xlbbb-cn/ai-chat/commit/9c782bcdfb28d097fa3a724507b74c82673fd4fb))

### 文档

- add a self-contained architecture map ([`8b0ea99`](https://github.com/xlbbb-cn/ai-chat/commit/8b0ea994391aee90084bb3430ae96e9917ab8a62))
  - docs/architecture.html: layers, one chat turn and the sub-agent pipeline as inline SVG, coloured by the design tokens in src/App.css
  - docs/gen.py: regenerates the page with no dependencies (python3 docs/gen.py)
  - README + README.zh.md: link the map from Documentation, Tech Stack and Architecture, and the project tree

### 其它

- add： update README ([`1c0fd8b`](https://github.com/xlbbb-cn/ai-chat/commit/1c0fd8bf3c32e62acaa51dee3741b8bcf11f9946))

**完整对比**：[v2.9.7...v3.0.0](https://github.com/xlbbb-cn/ai-chat/compare/v2.9.7...v3.0.0)

## [v2.9.7](https://github.com/xlbbb-cn/ai-chat/releases/tag/v2.9.7) — 2026-11-10

### 新增

- show maintenance progress and results on the empty state ([`49f7618`](https://github.com/xlbbb-cn/ai-chat/commit/49f7618e7eacffcd0f3f912ed969aa006ed1c67e))
  - running events carry phase/round/toolCalls and drive the status line (Dreaming Scene N/M) that replaces the empty-state greeting
  - a completed pass leaves a clickable result bubble with the model's report; clicking it restores the greeting
  - partial passes persist a resume note in the evolution memory scope and the next pass continues from it; budget wrap-up ends with a report instead of an error

### 杂项

- bump version to 2.9.7 ([`cff16d0`](https://github.com/xlbbb-cn/ai-chat/commit/cff16d0d0b96565ab0690019ff0622b8975955f0))

**完整对比**：[v2.9.6...v2.9.7](https://github.com/xlbbb-cn/ai-chat/compare/v2.9.6...v2.9.7)

## [v2.9.6](https://github.com/xlbbb-cn/ai-chat/releases/tag/v2.9.6) — 2026-11-10

### 新增

- add nap-face evolution maintenance with resumable progress ([`70a36a4`](https://github.com/xlbbb-cn/ai-chat/commit/70a36a499467f7ee41e86e71c9d1b7b9602f1902))
- **chat**: LLM-structured context compression with cross-turn replacement ([`0f52872`](https://github.com/xlbbb-cn/ai-chat/commit/0f52872502d953fd4dfc7dc0a56ddd72b471605c))
  - Summarize older context with a 9-section compact prompt (intent, concepts, files, errors/fixes, problem solving, all user messages, pending, current work, next step) via the main model; mechanical line summarizer stays as a fallback so compression never fails a turn.
  - Preserve tool traces: tool rounds render as a one-line ledger (name(args) -> result preview) in both the summarizer input and the fallback; the recent window only starts on a clean round boundary.
  - Inject the summary as a user message with continuation framing, placed before the remaining history (stable prompt-cache prefix).
  - Replace the covered history across turns: session_summaries now stores covered_messages + boundary_text; the next turn verifies the boundary and drops the summarized prefix (stale summaries are discarded safely).
  - Add a predictive pre-check (~4 chars/token, tools included, saturation guard) and reactive recovery on provider context-overflow errors (one hard compression + single retry).
  - db migration for the new coverage columns; 12 new unit tests.

### 文档

- update READMEs and CHANGELOG for v2.9.5 ([`e19dff4`](https://github.com/xlbbb-cn/ai-chat/commit/e19dff43b965809b8df27f3d234a9acb8fef88de))

### 杂项

- bump version to 2.9.6 ([`ec21d20`](https://github.com/xlbbb-cn/ai-chat/commit/ec21d209a5c178feb67d1126cbe9fd5ddb89dcd9))

**完整对比**：[v2.9.5...v2.9.6](https://github.com/xlbbb-cn/ai-chat/compare/v2.9.5...v2.9.6)

## [v2.9.5](https://github.com/xlbbb-cn/ai-chat/releases/tag/v2.9.5) — 2026-11-10

### 新增

- add hopping smiley face animation to the empty chat state ([`5b7b4a5`](https://github.com/xlbbb-cn/ai-chat/commit/5b7b4a5b265bf17dde7a25652a7b4246aac3650b))
- **monitor**: give the panel a light theme and a session report ([`5222b34`](https://github.com/xlbbb-cn/ai-chat/commit/5222b34549a0a04a270dae3d75c8aa3ae122a28a))
- **instance**: run extra windows on forked configs and scope timers per workspace ([`6db0fbc`](https://github.com/xlbbb-cn/ai-chat/commit/6db0fbcb83680f561fbb99d04929e15f61a8bd70))
  - shadow windows copy config.json into shadow/config-<ts>-<id>/ with a private workspace and merge only workspace_history back on exit
  - record workspace_history in apply_config and expose it as a Settings dropdown
  - move timers.json into <workspace>/.data and rebase the registry on workspace switch
  - fix the pre-Tauri app-data lookup to dirs::data_dir() (Roaming on Windows) so startup reads the real config.json again; setup re-claims if it ever diverges
  - keep a shadow's cleared workspace_dir inside its own fork

### 重构

- **palette**: rename the fig palette to sakura ([`26f083d`](https://github.com/xlbbb-cn/ai-chat/commit/26f083dcf4b146ef7d9b3d3607e30f24b8053e41))

### 杂项

- bump version to 2.9.5 ([`307624a`](https://github.com/xlbbb-cn/ai-chat/commit/307624a14221c4154e65dcc84fdfbe5f8122f2c6))

### 其它

- **chat**: reveal streamed replies character by character ([`65940df`](https://github.com/xlbbb-cn/ai-chat/commit/65940df786f433dd6c42f2445e575668111ae057))
- **panel**: unify the side panel header chrome ([`ddb3891`](https://github.com/xlbbb-cn/ai-chat/commit/ddb389152fe1947ff0b23177aa625ed7fb45aea9))
- **sidebar**: crossfade panels instead of sliding the frosted surface ([`a284336`](https://github.com/xlbbb-cn/ai-chat/commit/a284336501fb099ad5bc5c57f2b01ee5251ae174))
- **chat**: slide the panel selection and deepen the typewriter fade ([`2a7eb51`](https://github.com/xlbbb-cn/ai-chat/commit/2a7eb51787cc84b035b1494dee06b0e1d00e0fd5))
- **titlebar**: underline the active workspace label in red ([`04cd90a`](https://github.com/xlbbb-cn/ai-chat/commit/04cd90a676078b4a43537f925cdd59ebf83792e2))

**完整对比**：[v2.9.4...v2.9.5](https://github.com/xlbbb-cn/ai-chat/compare/v2.9.4...v2.9.5)

## [v2.9.4](https://github.com/xlbbb-cn/ai-chat/releases/tag/v2.9.4) — 2026-11-09

### 新增

- **release**: generate release notes and drop the Windows MSI bundle ([`4701f4b`](https://github.com/xlbbb-cn/ai-chat/commit/4701f4bcdbd50612affe9df1af377024bcc8ab41))
- **agent**: cap the turn budget and disable a failing tool for the session ([`fdf28bd`](https://github.com/xlbbb-cn/ai-chat/commit/fdf28bd26cbde4fd5eee20c3e19e1ecc2e1a0b0e))
  - turn_guard.rs: TurnBudget caps requests and tool calls per turn, ToolFailureGuard disables a tool after N consecutive failures for the rest of the session. Both are pure logic and unit tested.
  - The main loop, the sub-agent loop and run_main_agent_helper share the guard, so a tool the chat gave up on stays disabled for its sub-agents too.
  - When the budget is spent the turn sends one wrap-up request that keeps the identical tool list and only sets tool_choice=none, so the prompt prefix and its KV cache survive; a rejected wrap-up ends the turn with a fallback answer instead of an error.
  - Tools disabled mid-turn stay advertised until the next turn and are refused by the tool loop, for the same prefix-cache reason.
  - Settings -> Advanced gains main_agent_max_rounds (40), main_agent_max_tool_calls (120) and tool_failure_limit (3); 0 means unlimited and every value is clamped on save.

**完整对比**：[v2.9.3...v2.9.4](https://github.com/xlbbb-cn/ai-chat/compare/v2.9.3...v2.9.4)

## [v2.9.3](https://github.com/xlbbb-cn/ai-chat/releases/tag/v2.9.3) — 2026-11-08

### 新增

- **mcp**: let the assistant build and run its own MCP servers ([`9656a3c`](https://github.com/xlbbb-cn/ai-chat/commit/9656a3c0fa8a97d22d0a4053010152252964700d))
  - `mcp_self` tool (`tools/mcp_self.rs`): `list` / `write` / `enable` / `disable` / `test` / `restart` / `logs` / `remove`. The script lives in `<workspace>/.data/mcp/<slug>/` (`.bak.<n>` on update); the interpreter is picked by the backend from a whitelist (`python` / `node` / `shell`), never named by the model, so the tool can only turn workspace code into a server, not register an arbitrary command. Writes, enabling and removal ask the user once (`user_software`, pre-approvable via `auto_accept_confirm_kinds`).
  - Two rosters merged on read: manually created servers stay in the app-data `mcp_servers.json`, self-built ones live next to their script in `<workspace>/.data/mcp.conf` (YAML, JSON tolerated). `load_effective_servers` merges them with the panel entry winning on an id clash; panel save/delete route by provenance, so a self-built row is edited through the workspace file and is never duplicated into app data. Startup migrates entries an earlier build wrote into app data.
  - `AppState::mcp_revision` + `build_turn_tools`: the tool payload is rebuilt at each request boundary once the registry changed, so write -> enable -> call works inside one turn instead of the next conversation turn. Sub-agents and the main-agent helper drop `mcp_self` (`agents::drop_mcp_self`): they would race on the roster, an `AgentMcpSession` only reads servers at task start, and the confirmation dialog would block a mission.
  - A start that fails `tools/list` leaves the server disabled so it cannot stall later requests, and the error carries the log tail; `logs` returns the tail on demand so the model can fix its own script.
  - Profile export/import carries `workspace/mcp.conf` and now really restores the app-data `mcp_servers.json` (it was exported but ignored on import), then retires live stdio children so the restored roster takes effect.
  - Docs: AGENTS.md (tool family, `.data` layout, self-evolution bullets, MCP warmup), DESIGN.md (provenance badge spec), the self-evolution system prompt, and the MCP panel provenance badge plus a refresh on `mcp-servers-changed`.

### 性能

- **prompt**: shrink the first request and stop preloading evolution facts ([`2c29981`](https://github.com/xlbbb-cn/ai-chat/commit/2c29981521279a9c35a35acb9eff73dcf0737db7))
  - Tool schemas (`get_all_tools`, `mcp_self`, `skill_read`): rendered JSON for the 13 main-agent tools drops 28 731 -> ~23 600 characters (-18%) with the parameter shapes unchanged. `run_shell` reuses `run_cmd`'s risk-level wording, the MCP stdio contract is documented once in the `mcp_self` schema, and the timer/todo/background descriptions keep the mechanics while the system prompt keeps the policy.
  - System prompt: `self_evolution_prompt` 4 475 -> 3 175 characters (-29%), plus compacted skills/agents lists (one line per entry), memory/timer/todo guidance, the explicit-invocation line and the active-skill context.
  - Orchestration: selector, planner, supervisor and the sub-agent static/mission prompts lose duplicated sentences (-8%..-17%); the JSON contracts and the capability-fit rules stay verbatim.
  - Evolution memory is no longer preloaded into any request (it could take the whole ~4,000-character budget on every turn): the prompt only tells the model to search the scope when a problem needs earlier experience. `render_evolution_context` stays as the `#[cfg(test)]` reference renderer; `EVOLUTION_CONTEXT_BUDGET_CHARS` still drives the panel's top tier and the `consolidate` plan.
  - Memory panel and i18n (en / zh-CN / zh-TW): "in prompt" becomes "top tier"; AGENTS.md documents the on-demand policy instead of the VERIFIED FACTS block.

### 重构

- **kg**: extract the knowledge graph client into its own crate ([`fa6516f`](https://github.com/xlbbb-cn/ai-chat/commit/fa6516faa1ba7faa0058b7b399a4dec006a78b22))
  - The app crate drops `neo4rs` and `async-trait` (only that client used them), so the binary no longer links a Neo4j driver for code it never calls.
  - `lib.rs` stops declaring the module through `#[path = "utils/knowledge_graph/mod.rs"]`: `src/utils/` is a plain folder holding standalone crates, not a module.
  - The crate's tests are targeted by package name (`cargo test -p knowledge-graph`), because the app crate's default build only covers the root package.

### 文档

- **changelog**: add the v2.9.2 section ([`b77a190`](https://github.com/xlbbb-cn/ai-chat/commit/b77a190c4ef92830ebeaf3995c35bbb0c1531422))

**完整对比**：[v2.9.2...v2.9.3](https://github.com/xlbbb-cn/ai-chat/compare/v2.9.2...v2.9.3)

## [v2.9.2](https://github.com/xlbbb-cn/ai-chat/releases/tag/v2.9.2) — 2026-11-08

### 新增

- **release**: generate the changelog and release notes from commits ([`874a572`](https://github.com/xlbbb-cn/ai-chat/commit/874a572b3c4c83c9f42c4f61678ced6a43768bfd))
  - `--write` upserts the section into CHANGELOG.md and replaces a section for the same version, so re-running a release is idempotent.
  - `--format body --output <file>` produces the short list the workflow needs.
  - `release.yml` gains a "Generate release notes" step: it resolves the previous tag with `git describe --tags --abbrev=0 "${GITHUB_REF_NAME}^"`, renders the body, and hands it over through `$GITHUB_OUTPUT` with a heredoc delimiter (a plain `echo` would flatten the newlines). `releaseBody` embeds it above the install notes.

### 重构

- **tools**: retire the knowledge graph tool, keep its client in utils ([`fd38515`](https://github.com/xlbbb-cn/ai-chat/commit/fd38515e09b8fe3088000fb137b75630bf362cd8))
  - `src-tauri/src/utils/knowledge_graph/` is a self-contained module library: `mod.rs` (the `KnowledgeGraph` trait), `settings.rs` (`Engine` + `Settings`) and `neo4j.rs` (`Neo4jRepo`). It is registered from the crate root with `#[path]`, so `src/utils/` stays a plain folder next to the `pdf2md-rs` crate instead of growing a `mod.rs` of its own.
  - `Settings` owns the connection defaults (`bolt://localhost:7687`, user `neo4j`, empty password) that used to live in `AppConfig::default()`, so re-enabling the tool is a tool definition plus a dispatch arm calling `Neo4jRepo::connect(&Settings)`.
  - `AppConfig` loses `kg_engine` / `neo4j_uri` / `neo4j_user` / `neo4j_password`. A `config.json` written by an older version still parses — serde ignores the unknown keys — and the next save drops them.
  - `RETIRED_TOOL_IDS` with `AppConfig::strip_retired_tools()` prunes the stale id on startup, on every save, in `get_config` and in `effective_tools()`, so a selection carried over from an old config cannot reach the prompt.
  - The tool definition, the dispatch arm, the Tools-panel row, the engine selector, its CSS and the i18n keys are gone. `neo4rs` stays a dependency of the library, and `build_config` is split out so the settings → driver mapping is covered by a test that never touches the network.

### 杂项

- keep the local test book PDF out of the repository ([`5d108f2`](https://github.com/xlbbb-cn/ai-chat/commit/5d108f219b342e4792f55ccfc21294e64ece8447))

**完整对比**：[v2.9.1...v2.9.2](https://github.com/xlbbb-cn/ai-chat/compare/v2.9.1...v2.9.2)

## [v2.9.1](https://github.com/xlbbb-cn/ai-chat/releases/tag/v2.9.1) — 2026-11-08

### 新增

- **composer**: show PDF mention conversion progress, store it by path ([`850a6bd`](https://github.com/xlbbb-cn/ai-chat/commit/850a6bd784ff04913d0cbb3ac9fe81f617ac5d8f))
  - `convert_pdf_mention` takes a `tauri::ipc::Channel<PdfMentionProgress>` and forwards the pipeline's own ticks (stage, page/total, percent), deduped on stage + page + total so a fast conversion stays a few frames;
  - `convertPdfMention` / `resolveFileMentions` take an optional callback and tag every tick with the file it belongs to; `sendMessage` renders the strip and clears it in a `finally`, so a failed or cancelled mention leaves nothing behind;
  - the strip is one muted 12px row with a page counter and the same 2px accent track as the context bar, in flow next to the injection bar (DESIGN.md).
  - `compactAttachmentsForDb` drops `text_content` from any attachment that has a `path` — the Markdown already reaches every later request through the message `content` — so a stored PDF mention keeps one string plus the cache path;
  - live attachments keep their text, so sending never depends on a cache file that may since have been pruned, and a text slice without `path` is untouched.
- **composer**: convert `@paper.pdf#2` mentions to Markdown ([`c703f4e`](https://github.com/xlbbb-cn/ai-chat/commit/c703f4eaa28ca7421efbbe5f64adf2ab81ad2400))
  - `pdf_mentions.rs`: page planning (a bare mention converts a 60-page preview, `#2-` runs to the last page), 48 MiB and 60k-character guards, cache keyed by path + range + file size + converter version, and a provenance comment that names the cache file so a later tool call can read the rest. Conversion runs in `spawn_blocking`, so a hundred-page mention cannot freeze the UI.
  - The cache keeps the *full* conversion (`prompt_markdown` only budgets the copy that goes into the prompt, note included).
  - `pipeline::page_count` lets the range be clamped before converting, which is what makes "page 9 of 30" a better error than a failed range.
  - `supportsMentionName` keeps PDFs in the popup for models without `supports_files`; `fenceLanguage` fences the inlined Markdown as `markdown` instead of letting the `kk.pdf#2` label become the fence tag.
  - AGENTS.md documents the flow next to the other attachment rules.
- **pdf2md**: ship pdf2md-rs as an embeddable document library ([`1ce2257`](https://github.com/xlbbb-cn/ai-chat/commit/1ce2257e5978dc1a9f858f3ed93471e85eff464c))
  - read `/FirstChar`, `/Widths` and `/MissingWidth` and advance the pen by the font's own metrics. Runs that resume from an explicit `Tm` no longer overlap the text before them (`the GNU` used to interleave into `tGhNeU` on real papers).
  - decode literal strings that are valid multi-byte UTF-8 as UTF-8 before falling back to the font encoding, so bullets stop turning into `¢`.
  - group lines into paragraphs by the page's own leading (smallest gap in the column, capped) instead of a fixed fraction of the font size, and drop the "short line ends a paragraph" rule that split ragged-right text at every line break.
  - grow the measured text box to the mirrored margin so a centred title or equation no longer defines the right edge of the page — which is what the formula centring test compares against.
  - ruled tables assign words, not lines, to cells; all-empty trailing columns are trimmed and a grid with a single column is not a table.
  - aligned-text tables must repeat the same number of cells at the same x on most rows, so a schematic or a poster is no longer one giant table.
  - the "by A. Author" line becomes metadata only, and list markers are stripped before the IR keeps the item text.
  - inline math requires a short variable and one short subscript, so identifiers such as `Conn_02x10_Odd_Even` stay plain text; `*` and `/` are operators, which keeps `y[n] = h[n] * x[n]` in one math run.
- **pdf2md**: add the pdf2md-rs extractor crate as a workspace member ([`328a14a`](https://github.com/xlbbb-cn/ai-chat/commit/328a14acd59ebd57aeab3a527129d1f5e507e64e))
  - `src-tauri/Cargo.toml` gains `[workspace] members = ["src/utils/pdf2md-rs"]`, so the extractor is built and tested by the same toolchain as the app; the root `Cargo.lock` picks up its dependencies (lopdf, image/png, thiserror, serde, and the optional GROBID stack: ureq + quick-xml).
  - The crate holds the PDFOxide text-extraction layer (font tables and ToUnicode CMaps, image re-encoding, content-stream decoding), a line/word layout pass with reading-order sorting, the unified IR, a Markdown router with heading and table parsers, formula handling and optional GROBID layout backend.
  - Landing it as-is keeps the scaffolding reviewable: `src/lib.rs` is still the placeholder and declares none of the modules, and `src/parse/` has no `mod.rs`, so `cargo check -p pdf2md-rs` passes without compiling any of the new code. Wiring the module tree is the follow-up commit.
- **chat**: float warnings and errors above the transcript ([`2cf5104`](https://github.com/xlbbb-cn/ai-chat/commit/2cf51045575e13009096a231c5be8061e24383cb))
  - Warnings and errors were a bar inside the message flow: it pushed the conversation around and stayed on screen until the next request. `ChatNotice` renders them at the top-left of the chat window instead, in a zero-height anchor strip below the toolbar, so nothing is reserved and nothing shifts. A notice leaves on a click and on its own after five seconds (opacity on `--t-dur` / `--t-ease`); one that carries an action waits instead, so its button cannot vanish under the pointer reaching for it.
  - The failed turn's own failure row is gone — the notice is the only report, and it carries "continue" when the turn left something to resume. `resumeAction()` withholds that action from turns that produced nothing at all (an immediate rate limit has nothing to push forward). A failed turn also stops offering PDF export: there is no finished reply to hand out, and with the failure row gone that icon was all that remained at the bottom.
  - Injections longer than three lines fold to three with a measured `Show more` / `Show less` (the `.inline-edit-btn` primitive at message density), so one turn stays scannable. The fold is measured after paint rather than counted from newlines: a single long line wraps past three rows and a short note may sit on two, so a note that fits never gets a dead toggle.
  - Size overrides on `.inline-edit-btn` now use compound selectors (`.inline-edit-btn.xxx`): the bundled sheet emits App.css after the component CSS, so single-class overrides lost the specificity tie and rendered at the primitive's 28px / 13px.
  - New i18n keys `chat.foldMore`, `chat.foldLess`, `app.noticeDismiss`; `app.errorPrefix` dropped along with the row that used it. DESIGN.md documents the notice surface and the three-line fold.

### 修复

- **pdf2md**: read the font's own CMap, and fall forward when there is none ([`c9ac2ed`](https://github.com/xlbbb-cn/ai-chat/commit/c9ac2edbad30e8de2e34bc4b348228b1ef0b6a95))
  - `cmap.rs` reads `ToUnicode` itself, tolerantly: code space ranges, `bfchar`, all three `bfrange` forms, comments, odd-length hex, several sections per CMap, and headers that do not parse at all. Codes are matched longest-first; codes the CMap does not cover are counted, not fatal, so a partial map still decodes with holes instead of collapsing into mojibake.
  - `fallback.rs` covers fonts that genuinely carry no CMap. A predefined CMap name states the code space outright (`Uni*-UCS2/UTF16` → UTF-16BE, `GBK-EUC`/`GBK` → GBK, `BigFive`/`CNS`/`ETen` → Big5, `*RKSJ` → Shift_JIS, `EUC` → EUC-JP, `KSC*` → EUC-KR), and so does a `UCS` CID ordering, where the code *is* the code point. With neither, the CJK byte encodings are tried in the order the font name suggests and kept only when the text could not plausibly be anything else: ≥40% CJK under a CJK name, 100% without one, and never a replacement or control character — a Latin run is never "rescued".
  - `fonts.rs` folds that into one ladder: own CMap → declared code space → UTF-8 sniff for simple fonts → gated guess → `lopdf`'s table → Latin-1, so no byte is dropped silently.
  - `pdf2md-rs` 0.2.0: the PDF mention cache digests the converter version, and this changes what the converter returns, so conversions cached from the mojibake build are invalidated instead of replayed.
  - `encoding_rs` supplies the GBK/Big5/Shift_JIS/EUC-KR tables; it was already in the lock as a transitive dependency.
- **pdf-mentions**: expire cached conversions after a week ([`6ab8b27`](https://github.com/xlbbb-cn/ai-chat/commit/6ab8b27396f912087dbc29fe7f8598d7618b3797))
- **test**: refuse Windows paths on every host ([`1c8eea1`](https://github.com/xlbbb-cn/ai-chat/commit/1c8eea1d433bd0eaa01e4e756b08c5344a2b7c1f))

### 文档

- **pdf2md**: describe the crate as a library in its front page ([`7ba75a1`](https://github.com/xlbbb-cn/ai-chat/commit/7ba75a10605534e51430cc8301f2ed2c914e8e7e))

**完整对比**：[v2.9.0...v2.9.1](https://github.com/xlbbb-cn/ai-chat/compare/v2.9.0...v2.9.1)

## [v2.9.0](https://github.com/xlbbb-cn/ai-chat/releases/tag/v2.9.0) — 2026-11-07

### 新增

- **composer**: add a /skill picker beside @file mentions ([`111e228`](https://github.com/xlbbb-cn/ai-chat/commit/111e228a1aa93125ac8e23e9fd3107c882abbd92))
  - `src/slashMention.ts` mirrors the `@` grammar: the `/` must open the line or follow whitespace and may not cross whitespace, `@` or `#`, so at most one popup can be open.
  - The skill list is read from the workspace at most every 15s and ranked by relevance with enabled skills first. Nothing is filtered out: `use_skill` resolves any workspace skill, enabling only preloads its description.
  - Accepting inserts a plain `/skill-name` token and leaves resolution to the model. Known skill tokens in a user message wear the `@file` accent, so `/usr/bin` and `1/2` stay plain text.
  - Also threads the session id and the only-newest-assistant flag into the working-plan panel, which shares these two files.
- **chat**: mirror the session working plan in the transcript ([`9f3405c`](https://github.com/xlbbb-cn/ai-chat/commit/9f3405c1390b7a497e42973295dd2be01a1939f0))
  - Read the session's active list on mount (`get_active_todo_list`) and keep the event stream on top of it. A sequence guard stops an in-flight fetch from overwriting a fresher event snapshot, and events are filtered by session so parallel sessions cannot mirror each other's list.
  - Snapshot the list once per turn in `run_chat_turn` and feed both channels from that one snapshot: the `ACTIVE TODO LIST` prompt block and a single `todo-state` event. Finished lists are still pushed — that event is what makes a 100% panel disappear.
  - Collapsed panel is two lines: title with the completed/total counter, then the running task (or the first pending one when nothing is running). The description line is gone.
  - Nothing pending and nothing running hides the panel entirely, the same rule the prompt block already followed.
  - Only the newest assistant message mirrors the list; every other message renders nothing, which also stops historic replies from each drawing the same plan.
- **chat**: group background tasks and serve processes in the transcript ([`095b29d`](https://github.com/xlbbb-cn/ai-chat/commit/095b29dc9df998a7bdcbb5a1a8fa85420ba3caff))
- **chat**: keep background task results out of the transcript ([`7594a0f`](https://github.com/xlbbb-cn/ai-chat/commit/7594a0f684204d9f8dfe06ec0ef4de8520dc2a14))
- **chat**: accent the @file mention instead of listing attachments ([`3bbc0d1`](https://github.com/xlbbb-cn/ai-chat/commit/3bbc0d1d85cd903291222a87a325311bb6fffb9e))
- **composer**: @file mentions with line ranges in the input box ([`e1007d7`](https://github.com/xlbbb-cn/ai-chat/commit/e1007d7585cf21df90c957118708afa2450ffdd7))

### 修复

- **sleep-lock**: hold logind and the desktop screensaver ([`32b9a86`](https://github.com/xlbbb-cn/ai-chat/commit/32b9a8613882519dabe56e6647c36a5c6b199820))
- **window**: keep the native menu bar to macOS only ([`7cc145f`](https://github.com/xlbbb-cn/ai-chat/commit/7cc145ff0f675ab013ff4e85f3a0d7665542de24))

### 重构

- **composer**: drop the paperclip picker in favour of @file mentions ([`a6fa5eb`](https://github.com/xlbbb-cn/ai-chat/commit/a6fa5ebdf5d416f8ab426de742585f5d1d7d5763))

### 杂项

- **deps**: re-align package-lock with package.json ([`24aa10c`](https://github.com/xlbbb-cn/ai-chat/commit/24aa10c84fccccaf1907845789d3cf65b96e4572))

### 其它

- add .data git ignore ([`b9fb537`](https://github.com/xlbbb-cn/ai-chat/commit/b9fb537b10fb6f891b51e664c37a29bef13e6ef8))

**完整对比**：[v2.8.9...v2.9.0](https://github.com/xlbbb-cn/ai-chat/compare/v2.8.9...v2.9.0)
