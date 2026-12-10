Rabbit Chat Studio 的配置分两层：

- **应用级**：操作系统应用数据目录里的 `config.json`、`mcp_servers.json`、`sub_agents.json`。
- **工作区级**：`<工作区>/.data/`，含聊天数据库、技能、记忆、待办、定时器、技能状态、`.data/scripts` 脚本库与工作区 MCP 清单。

## 应用数据目录

| 平台 | 路径 |
| --- | --- |
| Windows | `%APPDATA%\com.leonard.aichat\`（Roaming） |
| macOS | `~/Library/Application Support/com.leonard.aichat/` |
| Linux | `~/.local/share/com.leonard.aichat/` |

> 商店（MSIX）安装会被 Windows 重定向到
> `%LOCALAPPDATA%\Packages\XLBBB.RabbitChatStudio\LocalCache\Roaming\com.leonard.aichat\`。

| 文件 | 内容 |
| --- | --- |
| `config.json` | 模型、API、工具、工作区、外观、日志保留、更新开关 |
| `mcp_servers.json` | MCP 服务器定义 |
| `sub_agents.json` | 子智能体 + 编排 |
| `agents/` | `llm` 智能体定义（Markdown）与 `index.yaml` 发现清单 |
| `model_metadata.json` | 合并后的模型目录（约 2900 条、约 1.2 MB），最多每周刷新一次 |
| `shadow/` | 单实例锁 + 每个额外窗口一份 `config-<时间戳>-<id>/`（见[多窗口](#多窗口)） |
| `app-<日期>.log` | 调试版日志，一天一个文件（发布版默认不写） |
| `workspace/` | 默认工作区 |

## `config.json` 字段

### 模型与 API

| 字段 | 类型 | 默认 | 说明 |
| --- | --- | --- | --- |
| `api_base_url` | string | `https://api.openai.com/v1` | OpenAI 兼容根地址 |
| `api_key` | string | 空 | Bearer 密钥，明文存储 |
| `model` | string | `gpt-4o-mini` | 默认模型 |
| `model_catalog` | string[] | `["gpt-4o-mini"]` | 模型选择器条目 |
| `model_context_lengths` | object | `{}` | 按模型的上下文窗口，如 `{"gpt-4o-mini": 128000}` |
| `model_metadata` | object | `{}` | 从合并目录匹配到的能力；仅本地 |
| `model_reasoning_effort` | object | `{}` | 按模型的思考深度：`minimal` / `low` / `medium` / `high` |
| `model_settings` | object | `{}` | 温度、Top P、补全上限等 |
| `ds_format` | boolean | `false` | 为 DeepSeek 思考模型补 `reasoning_content`（模型 id 命中 DeepSeek 时自动开启） |
| `system_message` | string | 空 | 你的基础系统提示 |
| `conversation_id_header` | string? | 空 | 携带会话 id 的额外请求头，如 `X-Conversation-Id` |
| `custom_headers` | `{name, value}[]` | `[]` | 加到每个聊天请求上的额外头 |

### 模型目录

"获取模型"不只拉一个源。应用下载**三个**源，按*规范化*后的名字合并成一条：

| 顺序 | 来源 | 为什么 |
| --- | --- | --- |
| 1 | `models.dev` | 覆盖最广，且是唯一提供精确 token 上限的源 |
| 2 | OpenRouter | 补充 id 与上下文提示 |
| 3 | `llm-metadata` | 唯一提供 `tags`（`Audio` / `Files` / `Open Weights` / `Deprecated`）的源 |

值得知道的规则：

- 低优先级源只填空字段，并补充其他源缺失的模型；
- 某个源失败或不再能解析就跳过，其余照常合并；只有**全部**无响应且本地无文件时才报错；
- 名字统一小写并扁平化，所以拉到的 id 走直接比对即可匹配目录；相似度打分只用于目录不认识的 id（设置行会显示 `Matched <名称> · N% 相似`）；
- 合并结果缓存在 `<应用数据>/model_metadata.json`，最多**每周**刷新一次，因此重启、断网重启、镜像慢都还能用；
- 拉取期间选择器显示转圈。

`model_settings` 字段：

| 字段 | 说明 |
| --- | --- |
| `temperature` | 0–2 |
| `top_p` | 0–1 |
| `reasoning_effort` | 全局兜底；`model_reasoning_effort[模型]` 优先 |
| `max_complete_tokens` | 单条回复补全上限（推荐） |
| `max_tokens` | 旧字段；同时作为上下文窗口的兜底 |

### 工具与工作区

| 字段 | 类型 | 默认 | 说明 |
| --- | --- | --- | --- |
| `selected_tools` | string[] | `[]` | 启用的工具 id |
| `self_evolution_mode` | boolean | `false` | 允许助手演进自己的技能；强制开启 `file_actions` + `memory` |
| `plugins_enabled` | boolean | `false` | 插件系统（工具侧边栏底部的“插件系统”）。开启后强制把 `plugin` 工具放进本次生效的工具集，并为每个插件声明挂上 `plugin_<id>_<tool>`；关闭时插件管理器入口也隐藏。见 [插件](插件) |
| `background_tools` | boolean | `false` | 为 `run_shell` / `file_actions` 搜索 / MCP 工具 / `call_subagent` 下发 `run_in_background`（设置 → 运行 → 后台执行） |
| `parallel_tools` | boolean | `true` | 同一轮回复里的独立工具调用同时执行（工具侧边栏的“并行工具调用”）；`false` = 严格逐个执行 |
| `max_parallel_tools` | number | `4` | 单轮最多同时跑几个调用，限制在 1–8；`1` 等同关闭 `parallel_tools` |
| `max_concurrent_turns` | number | `4` | 同一窗口内允许同时生成回复的会话数（设置 → 高级 → 最大并发会话数）；`0` = 不限，硬上限 16。同一会话里的新回合会顶替旧的，不占新名额 |
| `memory_hint` | boolean | `true` | 在新用户消息前附一条按置信度排序的记忆提示（≤200 字符，只有标题）；`false` = 不注入。见 [记忆待办与定时器](记忆待办与定时器#请求时的记忆提示) |
| `image_compression_enabled` | boolean | `true` | 图片进入上游请求前先压缩（设置 → 高级 → 发送前压缩图片）：内联 base64 图片（粘贴截图、`@image` 提及、由 `file` 转成的 `image_url`）先降采样再重编码。消息里存的仍是原图，所以每轮都从原图重压、界面也照旧显示原图；`false` = 原样发送 |
| `image_compression_quality` | number | `88` | 重编码的 JPEG 质量，限制在 40–95；88 在 100% 缩放下与原文看不出差别，低于 ~75 截图里的文字开始糊。有真实透明的图不转 JPEG，只降采样成无损 PNG |
| `image_compression_max_dimension` | number | `1600` | 长边上限（像素），限制在 320–4096，用 Lanczos3 降采样；1600 已超过视觉编码器真正使用的尺寸。压缩结果必须至少小 3% 才替换原图，所以压缩永远不会让请求变大 |
| `workspace_dir` | string? | 空 | 工作区绝对路径；空 = 默认 |
| `workspace_history` | string[] | `[]` | 最近用过的工作区（新的在前，最多 10 个），在 设置 → 工作区 里作为选择器 |
| `main_agent_max_rounds` | number | `40` | 主智能体每轮可用请求数（设置 → 高级）；`0` 不限，上限 1000 |
| `main_agent_max_tool_calls` | number | `120` | 每轮工具调用数；`0` 不限，上限 5000 |
| `tool_failure_limit` | number | `3` | 连续失败多少次后该 **MCP** 工具在本次会话余下时间被禁用（内置工具不受此守卫）；`0` 关闭 |
| `auto_accept_confirm_kinds` | string[] | `[]` | 自动接受的确认类型；`"*"` 全部 |

`selected_tools` 取值：

```text
file_actions, run_shell, memory, todo_list, timer
```

别名 `todo`。`todo_list` 以 `todos` 名义暴露给模型。已废弃 id（例如 `knowledge_graph`）在加载与保存时会被剔除。

> `self_evolution_mode: true` 会**强制**把 `file_actions` 与 `memory` 写进 `selected_tools`。每次保存与启动都会重写选择，因此工具面板、备份恢复或手改 `config.json` 都无法在模式开启时关掉它们。它同时解锁 `evolution` 记忆作用域，并允许助手在 `<工作区>/.data/skills` 下安装、编辑、删除技能。

`auto_accept_confirm_kinds` 取值：

```text
dangerous, system_config, user_software, user_data, external_agent, *
```

内置命令按风险等级 L0–L3 在运行前询问；自动接受对应类型（或 `*`）可在本次会话余下时间跳过询问。`external_agent` 不在工具面板的快捷项里，需要在这里设置。

### 安全与注入检查

设置 → 安全检查（v3.13.0 起）验证两件事——端点有没有在请求之外往提示里塞东西：

| 字段 | 类型 | 默认 | 说明 |
| --- | --- | --- | --- |
| `user_injection_check` | boolean | `true` | 按轮记账的用户内容注入检查（设置 → 安全检查） |
| `user_injection_threshold` | number | `256` | 相邻请求「实测增量 − 估算增量」超过多少 token 即报注入风险；`0` 关闭 |

- **端点探针**（命令 `run_injection_probe`）：发一条不带 system、不带 tools、`max_tokens: 1` 的 hello，读 `usage.prompt_tokens` 判偏差；可疑或高风险时再发一次，让模型自述收到的指令与可调用工具——两次请求都声明零工具，所以自述里出现的任何工具名都是服务端塞进去的。
- **按轮记账**（命令 `get_user_injection_report`）：`api_requests` 新增 `user_chars` / `body_chars` / `prompt_estimate` 三列，相邻请求「实测增量 − 估算增量」超过阈值即报用户内容注入风险；压缩导致的负增长标 `skipped`。估算走 tiktoken cl100k（`chars/4` 会把中文低估四倍）；记账关闭时完全不计算。
- 探针不写 `api_requests`，不污染第二项检查的账。

### 外观、日志与更新

| 字段 | 类型 | 默认 | 说明 |
| --- | --- | --- | --- |
| `theme` | string? | `auto` | `auto` / `light` / `dark` |
| `palette` | string? | `default` | 配色：`default` / `cream` / `macaron`（马卡龙，粉白马卡龙色系，玫瑰粉强调色）；各有浅色与深色两套 token。旧配置中的 `sakura` 会在加载时迁移为 `default` |
| `glass_effect` | string? | `standard` | 毛玻璃强度：`off` / `subtle` / `standard` / `strong`（设置 → 外观 → 毛玻璃）；缺省按 `standard`，`off` 时标题栏、工具栏与面板头改为不透明 |
| `chat_background` | string? | 无 | 可选的聊天区背景照片，保存为应用数据目录下的相对路径，例如 `backgrounds/chat-background-<id>.png`。在「设置 → 外观 → 聊天区背景」选择后立即把文件复制到 `<应用数据目录>/backgrounds/` |
| `notify_when_hidden` | boolean | `true` | 窗口最小化或失去焦点时，回合结束（成功/失败）弹桌面通知卡并播放提示音（设置 → 运行 → 允许通知）；被用户停止的回合不通知。见 [界面与聊天](界面与聊天#通知卡) |
| `single_instance` | boolean | `false` | 仅发布版。开：第二次启动只聚焦已有窗口。关：每次启动都是一个窗口（见[多窗口](#多窗口)）。下次启动生效 |
| `language` | string? | 自动 | `en` / `zh-CN`（旧版保存的 `zh-TW` 按 `zh-CN` 读取） |
| `logger_output` | string | `file` | `file` / `println`；仅调试版 |
| `log_retention_days` | number | `90` | 请求/交互日志保留天数；`0` 永久 |
| `check_updates_on_startup` | boolean | `true` | 启动时检查更新 |
| `include_prerelease_updates` | boolean | `false` | 包含预发布 |

### 完整示例

```json
{
  "api_base_url": "https://api.openai.com/v1",
  "api_key": "sk-...",
  "model": "gpt-4o-mini",
  "model_catalog": ["gpt-4o-mini", "gpt-4.1-mini"],
  "model_context_lengths": {
    "gpt-4o-mini": 128000
  },
  "model_settings": {
    "temperature": 0.7,
    "top_p": 0.95,
    "max_complete_tokens": 4096
  },
  "system_message": "你是一个乐于助人的助手。",
  "selected_tools": ["file_actions", "memory", "todo_list", "timer"],
  "background_tools": true,
  "parallel_tools": true,
  "max_parallel_tools": 4,
  "image_compression_enabled": true,
  "image_compression_quality": 88,
  "image_compression_max_dimension": 1600,
  "workspace_dir": "D:/projects/my-repo",
  "main_agent_max_rounds": 40,
  "main_agent_max_tool_calls": 120,
  "tool_failure_limit": 3,
  "theme": "auto",
  "language": "zh-CN",
  "log_retention_days": 90,
  "check_updates_on_startup": true,
  "include_prerelease_updates": false
}
```

> 改 `config.json` 前请完全退出应用，否则设置面板可能用内存里的值把它覆盖掉。

## 配置档去哪了

旧版的**命名配置档（Profiles）**已经移除（`profiles.json` 不再写入，也不再读）。它当年只是"一套能力集"的快捷切换：`selected_tools` + 子智能体 + 编排 + MCP 服务器。现在这些都在 `config.json` 与 `mcp_servers.json` 里，需要多套组合时：

- 换**工作区**——每个工作区各有独立的 `.data`（技能、记忆、待办、脚本库），标题栏的工作区名称就能切；
- 或者**导出备份**留一份当前配置，想回到那套组合时恢复（见下）；
- 也可以直接把 `config.json`、`mcp_servers.json`、`sub_agents.json` 复制成几个文件，切换时覆盖——改之前请完全退出应用。

## 完整导出与恢复

入口：

- 标题栏 `⋯` → **导出备份…** / **恢复备份…**；
- macOS 原生文件菜单；
- 命令 `app_export_backup` / `app_import_backup`。

导出期间会锁住发送按钮并显示进度，保证快照期间数据库不被写入。

### 压缩包内容

```text
config.json             AppConfig
mcp_servers.json        MCP 服务器
sub_agents.json         子智能体 + 编排
agents/...              `llm` 智能体定义（应用级，Markdown）
backgrounds/...         聊天区背景照片（应用级）
experiences/...         全局经验包（应用级，`guide.md` + 可选的 skill/scripts/mcp/plugin 部件）
workspace/memory/...    当前工作区记忆
workspace/todos/...     当前工作区待办
workspace/skills/...    当前工作区技能
workspace/scripts/...   run_shell 脚本库
workspace/mcp/...       自建 MCP 服务器脚本（自我进化模式）
workspace/mcp.conf      这些服务器的清单
workspace/deliver/...   子智能体交付物，每个会话一个目录
workspace/skills.status 技能启用状态
chat.db                 SQLite 快照（VACUUM INTO）
```

子智能体的交付物交换区（`<工作区>/.data/deliver/<会话 id>/`）**会**导出；删除会话时一并清理。

`chat.db` 是一致性的 `VACUUM INTO` 快照；生成期间应用会短暂禁止发送。导入会把它写回当前工作区（见下），所以恢复备份确实能带回聊天记录。

**不在压缩包里**：`.data/plugins`（插件目录）与 `.data/timers.json`（待触发的延时定时器）。插件要迁移就手动复制整个 `plugins/` 目录；定时器属于本机的一次性等待，不值得带走。

### 导入行为

导入会：

1. 读取并应用 `config.json`（可能切换工作区）；
2. 写入 `sub_agents.json`；
3. **合并 `agents/**/*.md`** 到应用级 `agents/` 库（完全相同的文件不动）；
4. 合并 `experiences/`（应用级全局经验包，同名 slug 覆盖，旧副本留 `.bak.n`）；
5. 恢复 `backgrounds/`（替换整个目录），让 `config.json` 里的背景路径继续有效；
6. 把 `workspace/memory`、`workspace/todos`、`workspace/skills`、`workspace/scripts`、`workspace/mcp`、`workspace/mcp.conf` 恢复到**当前**工作区的 `.data`；
7. 恢复 `workspace/skills.status`；
8. **替换 `chat.db`**。包里的快照先写到运行中数据库旁边的暂存文件，在那里打开一次——旧版本写下的数据库就是在这一步升到当前 schema——然后才换进 `<工作区>/.data/chat.db`。被替换掉的那份留在旁边名为 `chat.before-restore-<时间戳>.db`：恢复是整份历史换掉，这份副本是唯一的退路。界面上的对话会重新开始，因为它属于刚刚被换掉的那个数据库。

包里 `chat.db` 打不开时（下载被截断，或这份库当前版本迁移不了），导入会返回这个错误而不是替换：上面第 6 步的目录已经恢复，但运行中的数据库一点没动。更早的备份包本来就没有 `chat.db`，那种情况历史原样保留。

导入也会写入应用数据目录的 `mcp_servers.json`。

> 这是当前行为，后续版本可能变化。升级后请核对导入结果。

### 手动完整备份

最可靠的做法是退出应用后把两处一起复制：

```text
<应用数据>/                    → config.json、mcp_servers.json、sub_agents.json、
                                 agents/、backgrounds/、experiences/、
                                 model_metadata.json、shadow/
<工作区>/.data/                → chat.db、memory/、todos/、skills/、skills.status、
                                 timers.json、scripts/、mcp/、mcp.conf、plugins/
```

先退出，避免 SQLite 还有未落盘的 WAL。

## 多窗口

`single_instance` 决定第二次启动能否存活：

- **开**：第二次启动把参数交给运行中的实例，已有窗口被显示并聚焦。
- **关**：每次启动都是一个窗口。第一个进程是**主窗口**，继续共用 `config.json`；之后每个窗口都是**影子窗口**：

  - 启动时把当前配置复制到 `<应用数据>/shadow/config-<时间戳>-<id>/config.json`；
  - 副本里的 `workspace_dir` 被改写到它自己的 `workspace/` 分叉——**两个窗口绝不共享工作区**，因此不会争用同一个 SQLite 数据库；
  - 影子窗口只写自己的分叉；退出时副本被删除，只有 `workspace_history` 合并回共享配置（影子的临时工作区被过滤掉）；
  - 在影子里清空 `workspace_dir` 会回到它自己的分叉，而不是共享默认工作区；
  - 分叉窗口会在 设置 → 工作区 里说明；崩溃遗留的副本在下次启动时清理。

设置 → 工作区 列出最近用过的目录（`workspace_history`，新的在前，最多 10 个）。选中只是*暂存*，**保存更改**才真正切换。标题栏的工作区名带一条细红下划线，分叉窗口一眼可辨。

## 换到新机器

1. 旧机器：完全退出应用。
2. 旧机器：复制应用数据目录与当前工作区的 `.data`。
3. 新机器：安装同版本或更新版本。
4. 新机器：启动一次以创建默认目录。
5. 新机器：退出应用。
6. 新机器：覆盖应用数据文件；把 `.data` 放到新工作区。
7. 启动并确认 **设置 → 工作区** 指向正确目录。
8. 检查模型/API 密钥、MCP 服务器、子智能体、技能开关。
9. 打开历史记录，确认 `chat.db` 已读到。

工作区路径变了就在设置里重新选，或改 `config.workspace_dir`。

## 安全

- `config.json` 里的 API 密钥是**明文**。
- `mcp_servers.json` 里的 `auth_token` 与 `env` 也是明文。
- 不要把应用数据目录提交到 Git。
- 共享机器上启用全盘加密；妥善保管导出的压缩包。
- 定期轮换密钥；泄露立即吊销。
- 不要把生产密钥放进工作区文件——模型能读到。

## 常见问题

| 现象 | 排查 |
| --- | --- |
| 改了配置不生效 | 完全退出再启动；设置面板是否覆盖了？ |
| 导入后 MCP 服务器没了 | 手动复制 `mcp_servers.json`，或用当前版本重新导出 |
| 导入后历史没了 | 导入会恢复 `chat.db`；看日志里有没有 "Restored chat.db from backup archive"，以及数据库旁有没有 `chat.before-restore-*.db` |
| 导入报 `chat.db` 相关错误 | 包里的库打不开或迁移不了；运行中的数据库未被替换，工作区目录已经恢复 |
| 导入后技能开关不对 | 压缩包里有 `skills.status` 吗？恢复到了正确的工作区吗？ |
| 导出的包很大 | `chat.db` 含请求体与日志；先压缩或调低保留天数 |
| 插件没跟着备份走 | 压缩包不含 `.data/plugins`；手动复制整个 `plugins/` 目录 |
| 模型能力信息缺失 | `model_metadata.json` 可能早于该模型；缓存每周刷新——再"获取模型"一次强制合并 |
