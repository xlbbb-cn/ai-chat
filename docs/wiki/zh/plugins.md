插件把一段**常驻程序**变成模型可以直接调用的工具。它补的是内置工具、脚本与 MCP 之外的位置：技能是提示词，脚本是一次性命令，MCP 是另一套协议；插件则是工作区里的一组常驻实例加一条消息总线。

链路是固定的：模型调用工具 → 工具把消息发到**插件消息总线** → 总线把请求交给该插件的某个实例 → 实例的回复沿同一个请求 id 回来。

## 打开与入口

| 位置 | 作用 |
| --- | --- |
| 工具侧边栏底部的 **插件系统** | `config.plugins_enabled`，默认关闭。开启后模型才会拿到 `plugin` 工具和每个插件声明的 `plugin_<id>_<tool>` |
| 工具侧边栏最下端的 **插件管理器** | 在主窗口里打开**插件管理器模态框**（不是设置面板里的分区）；关闭插件系统时这一行不显示 |
| 插件管理器内 | 带筛选框的插件列表、实例表、设置表单、日志尾部、总线审计条；标题旁的书籍图标打开「如何创建插件」说明，启动/停止旁的**导出**与工具栏的**导入插件包**见下文*导出与导入* |

由你自己启动的服务式插件，用工具栏的**复制端点信息**拿**服务端点**（`127.0.0.1:<端口>`）与**令牌**（令牌本身也存在 `.data/plugins/.link-token`）；管理器不再常驻显示这一对信息，而 `managed` 的服务式插件直接从环境变量里拿到。

插件是**工作区内容**：换工作区就换一整套插件，切走时运行中的实例全部停止（它们属于旧目录）。

## 目录与清单

```text
<workspace>/.data/plugins/<id>/plugin.json   # 清单；<id> 必须等于文件夹名
<workspace>/.data/plugins/<id>/<entry>       # 入口脚本（server.mjs / server.py / …）
<workspace>/.data/plugins/<id>/config.schema.yaml  # 可选：设置表单
<workspace>/.data/plugins/<id>/config.yaml         # 设置值（由管理器写入）
```

```json
{
  "name": "Clock",
  "version": "1.0.0",
  "description": "面板里的一行说明。",
  "runtime": "node",
  "entry": "server.mjs",
  "instances": 2,
  "enabled": true,
  "auto_start": true,
  "call_timeout_ms": 30000,
  "transport": "spawn",
  "subscriptions": ["clock/#"],
  "tools": [
    { "name": "now", "description": "当前时间。", "parameters": { "type": "object", "properties": {} } }
  ]
}
```

| 字段 | 说明 |
| --- | --- |
| `name` / `version` / `description` | 面板与工具描述展示用 |
| `runtime` | `auto` / `python` / `node` / `shell` / `exec`；`auto` 按 `entry` 后缀推断 |
| `entry` | 相对插件目录的入口文件 |
| `command` + `args` | 编译好的二进制或自带解释器时的逃生口，优先于 `runtime` |
| `env` | 追加给子进程的环境变量 |
| `instances` | 常驻实例数，默认 1，上限 8 |
| `enabled` | 是否参与加载；停用的插件既不占实例也不给工具 |
| `auto_start` | 打开工作区时是否预热实例池（不预热时**第一次调用**仍会拉起） |
| `call_timeout_ms` | 单次回复期限，`0` = 默认 30 秒，上限 600 秒 |
| `transport` | `spawn`（默认）/ `service` / `both`，见下文 |
| `managed` | 仅对 `service` 有效：由宿主启动进程，并把端点写进它的环境变量；始终没有拨入就判定启动失败 |
| `subscriptions` | 订阅的总线主题，支持 `+`（一级通配）与结尾 `#`；留空 = `<id>/#` |
| `tools` | 声明给模型的工具；每个都会变成 `plugin_<id>_<tool>`（单项可带 `topic`，留空 = 插件 id） |
| `menus` | 主窗口工具栏的菜单：每项打开插件给的地址，或窗口已有的其他打开动作（见「工具栏菜单」） |
| `config_page` | 自带设置页面时的 HTML 文件名（否则用 schema 表单） |
| `page_connect` | 自带页面允许连的 loopback 服务（最多 4 条，如 `http://127.0.0.1:8766`） |

清单损坏不会拖垮整个加载：这个插件变成管理器「无法加载的清单」里的一条，其它插件照常工作。

## 导出与导入

插件管理器用**一个 `.zip`** 在工作室之间搬运插件：

| 操作 | 实际行为 |
| --- | --- |
| **导出**（启动/停止旁） | 打包选中的插件：`plugin.json` 位于压缩包根目录，其后是入口脚本、设置架构与资源文件。隐藏文件、`*.bak.*`、`node_modules/` 与各类缓存目录不打包。只有插件声明了 `config.schema.yaml` 时才带上 `config.yaml`，且先移除所有 `secret` 字段——导入后需要重新填写令牌 |
| **导入插件包**（工具栏） | 选中一个 `.zip`（本应用导出的包，或手工压缩、内含单个 `plugin.json` 的文件夹），解包到当前工作区并选中新插件。若同名插件已安装，先停止它的实例，再把旧目录移到 `.data/plugin-backups/<id>-<时间戳>/` |
| 直接拒绝，不留痕迹 | 压缩包内没有 `plugin.json`、一个包里有两个插件、声明的 `entry` 或 `config_schema` 未随包携带，或工作区已有 32 个插件 |

插件包也是迁移手段：[配置与备份](配置与备份) 的备份包不含 `.data/plugins`，换工作区前先把需要的插件导出。

## 协议

stdio，**一行一个 JSON 对象**（不是 JSON-RPC 帧）：

```text
host -> {"type":"hello","plugin":"clock","name":"Clock","instance":0,"instances":2,
         "workspace":"…","dir":"…/.data/plugins/clock","topics":["clock/#"],"protocol":1}
node -> {"type":"ready","plugin":"clock","version":"1.0.0","tools":["now"]}
host -> {"type":"request","id":"r1","topic":"clock","tool":"now","args":{},"session_id":"…","timeout_ms":30000}
node -> {"type":"reply","id":"r1","ok":true,"result":{"time":"12:00"}}
node -> {"type":"reply","id":"r1","ok":false,"error":"失败原因"}
```

- `hello` 之后 **15 秒**内没有 `ready`，该实例判为失败；
- 宿主还会发 `event`（`{"type":"event","topic":"…","payload":{…}}`）、`ping`、`shutdown`；
- 实例可以主动发 `event`（进总线审计，管理器可见）、`log`（`{"level":"info","message":"…"}`）与 `pong`；
- **stdout 只写协议行**：非 JSON 行会被记日志并丢弃，`print` 不会让插件死掉；诊断信息写 stderr，进插件自己的日志环（保留最近 200 条）。

## 实例、调度与生命周期

- 一个插件跑 N 个长驻实例，**在飞请求最少的实例接单**，平局按轮询；一次请求写不进去时先失败转移到兄弟实例一次，再报错。
- 实例按需启动（`ensure_started`）：缺的补齐、死的剔除，下次调用重试整个池。
- 子进程以「解释器 + 入口路径」启动，**永远不是 shell 字符串**，工作目录是插件目录，环境里带 `PLUGIN_ID` / `PLUGIN_INSTANCE` / `PLUGIN_DIR` / `PLUGIN_WORKSPACE`。
- 子进程加入进程守卫（Windows job object / Unix 进程组），退出应用会杀掉整棵树。
- 切换工作区会 `stop_all()`；应用退出由守卫兜底。

## 服务式插件

`transport` 为 `service`（或 `both`）时，进程改走 loopback socket，而不是 stdio。端点每次启动都重新绑定、从不落盘；让进程拿到它有两种方式。

**由宿主启动**（`"managed": true`）：应用自己把进程拉起来（`instances` 个），环境里多两项：`PLUGIN_LINK_ADDRESS`（`127.0.0.1:<端口>`）与 `PLUGIN_LINK_TOKEN`（工作区密钥，也写在 `.data/plugins/.link-token`）。进程连上该地址，第一行发：

```json
{"type":"hello","plugin":"clock","token":"<PLUGIN_LINK_TOKEN>"}
```

在管理器里点启动，或第一次工具调用时自动启动。15 秒内没有拨入即判定启动失败：子进程被回收，报错里点明这两个变量。停止插件时进程连同 socket 一起结束。

**由你自己启动**：进程放在你自己的守护里，用工具栏的**复制端点信息**把 `{"address":"127.0.0.1:<端口>","token":"…"}` 复制出来——这是端口唯一可见的地方。

应用回 `{"type":"welcome","instance":"clock#link0","config":{…}}`，之后就是同一套协议。

- **一条连接 = 一个实例**：要 3 个 worker 就连 3 次；断开只移除对应实例。
- 清单里的 `instances` 约束的是应用启动的进程（spawn 与 `managed`），不约束额外的服务连接数。
- 关闭附着的实例只是断 socket；不是应用启动的进程**不会**被杀。

## 设置

两种方式，页面优先——两者同时声明时管理器打开页面，表单仍负责默认值与校验：

| 方式 | 做法 | 界面 |
| --- | --- | --- |
| 自带页面（首选） | 清单里写 `config_page` 指向插件目录里的 HTML | 主窗口模态框内嵌该页面（工具栏 `page` 动作或管理器设置区打开）；布局、流程和按钮由页面自己定 |
| 声明式表单 | 放一个 `config.schema.yaml`（`sections[] → fields[]`），只有几个平铺字段时才用 | 管理器按下表的字段类型渲染，支持 `default`、`required`、`min` / `max` / `step` / `max_length` / `max_items`、`options`、`advanced`、`reveal_when`、`presentation` |

### 自带页面（`config_page`）

`config_page` 指向插件目录内的 `.html` / `.htm` 文件（相对路径，越出插件目录的路径会被拒绝）。页面在 `<iframe sandbox="allow-scripts">` 里打开：不透明源，没有父文档、没有应用存储、没有 Tauri IPC；每个响应都把 CSP 钉在插件目录自身——同目录的样式表 / 脚本 / 图片能加载，网络只放行清单里 `page_connect` 声明的 loopback 服务（见下）。`config.yaml` 从不通过该通道提供，密钥只以掩码形式经下面的消息桥抵达页面。

**连自己的服务**：设置页通常要和插件已在跑的服务说话（状态、登录、预览）。`page_connect` 就是这条许可：最多四条 `scheme://host:port`，只接受 loopback 主机（`127.0.0.1`、`localhost`、`[::1]`）、必须显式写端口、不能带路径或凭据——它们被加进 frame 的 `connect-src`，其余一律不开；`http` / `https` / `ws` / `wss` 都允许。不合格的条目会被丢掉并出现在诊断里，所以"改了还是不通"通常是那里写错了。

放行之后仍有两个坑：frame 的源是不透明的，`fetch` 带的是 `Origin: null`，JSON 请求体还会触发预检——服务端必须回 `OPTIONS` 并带上 `Access-Control-Allow-Origin: *`；`WebSocket` 完全不受 CORS 约束（只看 CSP 与你自己服务端的校验），所以 `ws://` 是最短路径。地址会随 `values` 消息以 `connect` 字段下发，页面不要写死端口。

页面用带 `"plugin-page"` 标签的 `postMessage` 与宿主通信：

| 方向 | 消息 | 含义 |
| --- | --- | --- |
| 页面 → 应用 | `{"tag":"plugin-page","type":"ready"}` | 页面就绪，应用回一条 `values` |
| 应用 → 页面 | `{"tag":"plugin-page","type":"values","values":{…},"secrets":["token"],"connect":["http://127.0.0.1:8766"],"theme":"dark","tokens":{…}}` | 生效中的设置、被掩码的密钥键、可连的 loopback 服务、主题及其 CSS 自定义属性 |
| 页面 → 应用 | `{"tag":"plugin-page","type":"save","values":{…}}` | 校验并保存（与表单同一套规则） |
| 应用 → 页面 | `{"tag":"plugin-page","type":"saved","ok":true}` 或 `{…,"ok":false,"errors":[{"key":"…","message":"…"}]}` | 保存结果 |
| 页面 → 应用 | `{"tag":"plugin-page","type":"call","id":"1","tool":"status","args":{…}}` | 调用本插件自己的工具（清单 `tools` 里声明过的名字），应用回一条 `result` |
| 应用 → 页面 | `{"tag":"plugin-page","type":"result","id":"1","ok":true,"value":…}` 或 `{…,"ok":false,"error":"…"}` | 工具返回，按 `id` 对上；调用串行执行，按页面发送的顺序 |
| 应用 → 页面 | `{"tag":"plugin-page","type":"theme","theme":"light","tokens":{…}}` | 模态框打开期间主题 / 配色切换 |
| 页面 → 应用 | `{"tag":"plugin-page","type":"close"}` | 关闭模态框 |

`secret` 字段到达页面时是掩码并列在 `secrets` 里；原样回传掩码表示"保持不变"，空串表示清空。页面若自行导航离开，模态框会关闭。`call` 只能调本清单声明的工具，碰不到别的插件。

**样式**：frame 是独立文档，应用的样式表不会进入页面（页面的规则也不会影响应用），reset、字体、布局要自带；但 `color-scheme` 会继承进 frame，frame 底下的表面颜色也是应用的——所以不要写死十六进制颜色，也不要假设白底。把 `values` / `theme` 消息里的 `tokens`（应用自己的 CSS 自定义属性，实时读取）逐个 `setProperty` 挂到 `:root`，用 `var(--c-bg)`、`var(--c-text)`、`var(--c-muted)`、`var(--c-surface)`、`var(--c-border)`、`var(--c-accent)`、`var(--c-on-accent)`、`var(--fig-font)` 等；并把 `message.theme` 设到 `document.documentElement.style.colorScheme`，原生控件和滚动条才会跟着换。

**每个 section 和每个 field 都要写 `key`**：它是存进 `config.yaml` 的名字，也是表单里的锚点；`title` 才是用户读到的文字。下面这个形状是能加载的：

```yaml
title: 时钟设置                # 可选：表单标题
sections:
  - key: main                  # section 必填
    title: 时钟
    fields:
      - key: timezone          # field 必填 —— 存进 config.yaml 的名字
        type: text
        title: 时区
        default: UTC
      - key: format
        type: enum
        title: 制式
        options:
          - { value: 24h, label: 24 小时 }
          - { value: 12h, label: 12 小时 }
      - key: token
        type: secret           # 表单里打码，导出插件包时被剔除
        title: API 令牌
        advanced: true
```

schema 解析失败时，管理器会把解析器原文显示在表单的位置上，插件本身照常运行。报错带的是精确路径（按 `sections[<i>].fields[<j>]` 读）：

| 报错 | 含义 |
| --- | --- |
| `sections[0]: missing field 'key'` | 第一个 section 对象少了 `key:` 一行 |
| `sections[1].fields[2]: missing field 'key'` | 该 field 少了 `key`；只有 `title` 不算有身份 |
| `... .type: unknown variant 'textbox'` | `type` 不是下文列出的类型之一 |
| `... .options: invalid type: string` | `options` 是 `{value, label}` 映射的列表，不能写成裸字符串 |
| `did not find expected key` | YAML 缩进问题：每级两空格，`fields:` 挂在它的 section 下，不要用 Tab |

`label` / `help` 可以作为 `title` / `description` 的别名。

### 字段类型

| `type` | 控件 | 存成什么 |
| --- | --- | --- |
| `text` | 单行输入框（`max_length` 限制长度） | 字符串 |
| `multiline` | 多行文本域（`presentation: textarea` 也能把 `text` 变成它） | 字符串 |
| `code` | 等宽、不折行的文本域 —— 放片段，不写散文 | 字符串 |
| `number` / `integer` | 数字框，遵守 `min` / `max` / `step`；`presentation: slider` 加一条滑块（需要上下界都在） | 数字 |
| `boolean` | 应用统一的 36×20 开关 | `true` / `false` |
| `enum` | 选项不超过三个时是并排的选项条，否则用应用下拉框；`presentation: dropdown` 强制用下拉 | 某个 `options[].value` |
| `multiselect` | 同样的选项条，可多选；`max_items` 限制条目数 | `options[].value` 的数组 |
| `path` | 输入框 + 选择器；`presentation: directory` 选文件夹而不是文件 | 字符串 |
| `url` | 输入框 + 「在浏览器中打开」；必须以 `http://` 或 `https://` 开头 | 字符串 |
| `secret` | 密码框、眼睛切换、× 删除已保存的值；永不回显 | 字符串（打码） |
| `json` | 等宽文本域 + **格式化** 按钮 | 任意 JSON 值 |
| `list` | 标签编辑器：回车或 `,` 添加，退格删掉最后一个，× 删掉某一个 | `["a", "b"]` |
| `keyvalue` | 名称/值成对的行，可增可删；名称不能重复 | `{名称: 值}`，按名称排序 |
| `color` | 色块 + 十六进制输入框；`#abc` 会被接受并存成 `#aabbcc` | `#rrggbb` |

手写 YAML 时，`list` / `multiselect` 也接受一行 `a, b, c`：管理器会按逗号拆开、去掉空白与重复。`keyvalue` 接受映射、`名称=值` 的逐行写法，或表单里的行数组。

section 还有几个可选的排版提示：`columns: 2` 让字段两列排（某个字段写 `span: 2` 可以继续占满整行），`collapsed: true` 让这一节默认折叠，`note:` 是描述下面的一行静态说明。

参考插件 **`echo`** 在默认折叠的「Field showcase」一节里放了每种类型各一个字段 —— 在管理器里展开就能看到每个控件长什么样。

- 值存在插件目录的 `config.yaml` 里，插件因此是**自包含、可整体复制**的；
- `secret` 字段保存后只回显掩码，填同一掩码表示「不修改」；
- 保存时逐字段校验，失败把字段级错误还给表单；
- 保存成功后**热推送** `{"type":"config","config":{…}}` 给所有就绪实例，不用重启；实例也能在 `welcome.config` 或自己的 `config.yaml` / `PLUGIN_DIR` 里拿到设置。
- **模型没有写设置的入口**：`plugin` 工具刻意没有改配置的动作，避免被提示词注入的回合把插件指向别处。

## 反向调用应用（IPC）

前面几节都是「模型/宿主 → 插件」。IPC 桥是反方向：插件在自己进程里发一个**普通 `event` 帧**到 `ipc/call`，桥用同一种帧在 `ipc/reply` 上作答——没有新帧类型、没有第二条 socket，所以 `spawn` 与 `service` 都天然带它，`plugin` 动作 `publish` 还能手工重放一次调用。

默认**关闭**。在设置 → 插件管理器的 IPC 分区按行填写：

| 输入框 | 每行写什么 | 例子 |
| --- | --- | --- |
| 允许的方法 | 命令的 wire name，或以 `*` 结尾的前缀 | `ipc.status`、`load_session_*`、`chat.*` |
| 订阅事件 | 应用事件名，或以 `*` 结尾的前缀；命中的帧以 `ipc/emit/<name>` 推给该插件的**所有**实例 | `chat-*`、`turn-state` |
| 允许发起回合 | 开关；`chat.send` / `chat.stop` 除了在方法里点名，还要在这里打开 | — |

`allow` 与 `events` 共用一条通配规则：**只认结尾的 `*`**（`chat.*` 即全部 chat 动词，`chat-*` 即全部 chat 事件），没有 `?`、没有中间通配。方法名就是 `#[tauri::command]` 的 wire name（与 `src/api.ts` 里 `invoke` 用的是同一个），另有六个桥自带动词：

| 方法 | 等级 | 做什么 | 返回 |
| --- | --- | --- | --- |
| `ipc.status` | read | 这道门现在**实际**允许什么（始终可用，不必登记） | `{enabled, allow, events, turns, budget, methods[], denied[]}` |
| `chat.messages` | read | 读一个会话，模型看到的形状 | `{session_id, count, messages}` |
| `chat.new` | write | 建会话，或给已有 id 补标题 | `{session_id, title}` |
| `chat.append` | write | 只记一条消息，不启回合；未知 id 会被建成无标题会话 | `{session_id, row_id}` |
| `chat.send` | turn | 写一条 user 消息**并且**启回合 | `{session_id, turn_id, created, row_id}` |
| `chat.stop` | turn | 停掉正在跑的那个回合 | `{session_id, stopped}` |

五个动词按意图分工：`chat.messages` 只读；`chat.new` / `chat.append` 只写、不启任何东西（插件已经有文本时走这条，别用一个回合去「捎带」一句话）；`chat.send` 是唯一真让模型开口的方法；`chat.stop` 收尾。

**`chat.send` 的三种情况就是契约**：不给 `session_id` 就新建一个（标题取 `content` 前 40 字）；会话空闲就接上；会话**正在跑**则回 `session_busy: …`，一个字节都不写——`TurnRegistry::begin_exclusive` 在同一把锁里判定，插件永远抢不走用户正在进行的回合。

回答靠事件回来，`chat.send` 在第一个 token 出现之前就返回了：

- `ipc/emit/chat-token` = `{turn_id, text}`、`chat-done` = `{turn_id}`、`chat-error` = `{turn_id, error}`；
- 这三个帧里**没有 `session_id`**；
- 它们是**整个应用的**事件流：`"events": ["chat-*"]` 同时送来用户自己窗口里的回合，以及 `chat-reasoning-token` / `chat-usage` / `chat-retry` / `chat-notice` / `chat-injected`——只认 `chat.send` 交给你的 `turn_id`（`ipc:<插件 id>:<uuid>`），其余直接丢；
- `ipc.events` 不走总线：**无需在 `subscriptions` 里登记**，命中的帧直接推给该插件的每个实例。

```js
// 一次调用：普通 event 帧进，普通 event 帧出
send({ type: "event", topic: "ipc/call",
       payload: { id: "c1", method: "chat.send", args: { content: "…" } } });
// <- { type: "event", topic: "ipc/reply",
//      payload: { id: "c1", ok: true, result: { session_id, turn_id, … } } }
```

几条边界：

- 限流两道：`calls_per_minute`（默认 120）管全部调用，`turns_per_minute`（默认 2）只管**发起**回合的方法；`chat.stop` 故意不占回合预算（预算用完时「停下」必须还能用），两个 `0` 都是关掉上限。
- 每次调用进 200 条环形审计（事件名 `plugin-ipc`），管理器里能看。
- 有些方法**永远不开放**，清单里写了也没用：需要用户当场作答的 `confirm_command` / `todo_ask_reply`，配置 / 工作区 / 备份 / 更新 / 插件包相关命令，以及一切写「模型下一轮才加载的能力清单」的入口（技能、子代理、MCP、经验、探针）。
- 插件写的行会发 `history-changed`，历史列表与已打开的会话自动刷新；但**插件回合不直播到窗口**：token 只回到插件，用户在那个会话里看到的是回合结束后的结果。
- 它不是沙箱：插件进程本来就有你的权限，IPC 只是「最小权限 + 全程审计」的那条路。

## 转换文档

`@file` 提及会在**回合构建之前**被转成 Markdown，缓存在 `.data/tmp/doc/` 下，以文本形式内联——任何模型都能读，也不会产生 `file` part。内置四种容器（`.docx`、`.odt`、`.pptx`、`.xlsx`）；插件通过声明 converter 补上其余格式：

```json
{
  "tools": [{ "name": "rtf", "description": "RTF 转文本" }],
  "converters": [{ "extension": "rtf", "unit": "paragraph", "tool": "rtf" }]
}
```

- `@notes.rtf#2` 会调用声明的工具，参数是 `{path, extension, unit}`；文件由插件自己打开，字节不走总线。
- 回复就是文本。`split`（默认 `"\n\n"`）把它切成 `#N` 计数的单元，`unit` 是输入区显示的量词（不认识的词按原样显示）。
- **内置永远优先**：声明 `docx` 不会替换内置读取器——`@report.docx` 在每台机器上必须是同一个意思。
- 这份列表通过 `convertible_extensions` 到达输入区：启动时刷新，窗口重新获得焦点和关闭插件管理器时也刷新，所以新装的解析器**不用重启**就出现在 `@` 弹窗里。

## 工具栏菜单

插件可以在主窗口工具栏放自己的菜单：一个按钮，点击后打开插件提供的地址，或者执行窗口已有的其他打开动作。菜单写在 `plugin.json` 里（不需要实例在运行），在插件系统开启且插件 `enabled` 时显示，窗口重新获得焦点时刷新。

```json
{
  "config_page": "page.html",
  "menus": [
    {
      "label": "Dashboard",
      "title": "打开插件面板",
      "icon": "globe",
      "items": [
        { "label": "打开面板", "action": { "type": "url", "url": "http://localhost:8080" } }
      ]
    },
    {
      "label": "报告",
      "items": [
        { "label": "最新报告", "action": { "type": "file", "path": "reports/latest.html", "mode": "reveal" } },
        { "label": "工具面板", "action": { "type": "panel", "panel": "tools" } },
        { "label": "设置", "action": { "type": "page" } }
      ]
    }
  ]
}
```

- 只有一个 `items` 的菜单就是普通工具栏按钮，点击直接执行；多个 `items` 打开下拉列表（按钮上带 `⌄` 箭头）。
- `action.type` 是一个闭合集合：`page`（在主窗口模态框打开本插件自带的 `config_page`——**声明了 `config_page` 时，设置入口就给这个**；清单没声明时该项被丢弃）、`plugin`（在插件管理器打开本插件设置——没有自带页面时的回退，也是改清单 / IPC / 实例的地方）、`url`（外部地址，仅 `http(s)`，后端再次校验）、`panel`（主窗口侧栏：`settings` / `skills` / `history` / `tools` / `mcp` / `agents`）、`file`（工作区文件，`mode` 为 `open`（默认）或 `reveal`，后端沙箱校验）。
- `label` 必填（空标签丢弃该项），`title` 是悬停提示，`icon` 取固定集合 `link` / `globe` / `book` / `settings` / `file` / `history` / `tools` / `robot` / `plug`（其他值用插件图标）。上限：每个插件 8 个菜单、每个菜单 16 项、标签 40 字符。
- 工具栏里最多直接显示 3 个菜单，其余从开始就折叠；宽度不够时把放不下的菜单和内置工具按顺序收进 `⋯` 折叠卡片（只列被折叠的项：折叠的内置工具 / 插件菜单，不重复行内内容），文字保留到纯图标行已占可用宽度 80% 才改显示图标，整个工具集因此始终一键可达；过长标签以省略号截断，完整文字在悬停提示里；内置「历史 / 设置」永不被挤出，也不会出现在折叠卡片里。跨所有插件的菜单总数上限 32。
- 下拉浮在工具栏之上、挂在窗口层（`Portal` + 固定定位）：与按钮右对齐、窄窗口里向内夹取、窗口太矮时向上翻并在面板内滚动，不会被工具栏自身按宽度重排裁掉。
- 动作不合法时点击会被拒绝并提示，不会崩溃。

## 模型看到什么

两套工具面，一条总线：

- **`plugin` 控制工具**：`list`（先看这个）、`call`（`{plugin, tool, args}`，可带 `topic` / `timeout_ms`）、`publish`（向订阅某主题的所有实例扇出，无回复）、`events`（读实例主动推的事件，可选 `drain`）、`status`（实例状态、pid、在飞数、重启次数、最后错误）、`logs`（插件日志环）、`start` / `stop` / `reload`（生命周期）。
- **每个声明的工具**直接以 `plugin_<id>_<tool>` 出现在工具表里（上限 64 个，按函数名排序，因为它属于缓存的请求前缀）。两条路径最终都走 `PluginHost::call`。
- 清单在**回合中途**写入或 `reload` 后，下一次请求就能调用（与 MCP 的 `mcp_revision` 同样的重建条件）。
- **没有确认弹窗**：插件是你装进工作区的文件，信任级别同技能的脚本，而且它拿不到 shell；真正按风险打分并要求确认的仍是 `run_shell`。

## 写一个最小插件

```json
{ "name": "Echo", "version": "1.0.0", "runtime": "node", "entry": "server.mjs",
  "tools": [{ "name": "echo", "description": "原样返回文本。",
              "parameters": { "type": "object", "properties": { "text": { "type": "string" } } } }] }
```

```js
// server.mjs —— stdout 只写协议行，诊断写 stderr
import { createInterface } from "node:readline";

const send = (obj) => process.stdout.write(JSON.stringify(obj) + "\n");
createInterface({ input: process.stdin }).on("line", (line) => {
  const msg = JSON.parse(line);
  if (msg.type === "hello") return send({ type: "ready", version: "1.0.0" });
  if (msg.type === "request") {
    const text = msg.args?.text ?? "";
    return send({ type: "reply", id: msg.id, ok: true, result: { text } });
  }
  if (msg.type === "ping") send({ type: "pong" });
});
```

流程：

1. 用 `file_actions` 建目录与文件（工作区相对路径 `./.data/plugins/<id>/…`）；
2. `plugin` 动作 `reload` 重读清单，`list` 确认已加载，`start` 拉起实例池；
3. 聊天里直接调用 `plugin_<id>_<tool>`，或用 `plugin` 的 `call`；
4. 记得先在工具侧边栏底部**打开插件系统**，否则模型拿不到任何插件工具。

## 边界与禁忌

- 插件目录里**不要放凭证**：密钥读设置值（`secret` 字段）。
- 子进程不是 shell：需要 shell 语义请把逻辑写进脚本，由插件自己调用。
- `.js` 入口在 `"type": "module"` 的工作区里按 ESM 解释——用 `server.mjs`，或 `server.cjs` 走 CommonJS。
- 一个插件只做一件事：它的工具共享同一个实例池和同一张设置页。
- 回复是模型读的文本：保持小、结构化、不带 ANSI 噪声。
- **备份暂不含 `.data/plugins`**：换工作区前，先把需要的插件导出成插件包（见*导出与导入*）。

## 常见问题

| 现象 | 原因与处理 |
| --- | --- |
| 模型完全看不到插件工具 | 工具侧边栏里的插件系统没开；开启后不需要重启，下一次请求生效 |
| 管理器里插件显示「无法加载」 | `plugin.json` 解析失败或 `<id>` 与文件夹名不一致；看管理器的 issues 与日志 |
| 实例一直是「启动中」然后「失败」 | 15 秒内没收到 `ready`：入口脚本报错，或 stdout 被别的东西污染——看插件日志 |
| 调用超时 | 请求期限默认 30 秒（`call_timeout_ms`，上限 600 秒）；长任务自己做进度或拆调用 |
| 服务式插件连不上 | 端点/令牌过期或端口未监听；重新点**复制端点信息**，确认进程连的是当前工作区的 `127.0.0.1:<端口>`。`managed` 的从环境变量拿这两项——先确认它读了 `PLUGIN_LINK_ADDRESS` 与 `PLUGIN_LINK_TOKEN` 再拨号 |
| 设置改了但插件没反应 | 插件没有监听 `{"type":"config"}`，或实例当时不是就绪状态；`stop` 后 `start` 一次 |
| 换工作区后插件全没了 | 正常：插件按工作区隔离，新工作区需要自己那一份 |

## 相关页面

- [工具总览](工具总览) —— 工具开关与风险等级
- [MCP 服务器](MCP服务器) —— 另一种外部工具接入方式
- [工作区与本地数据](工作区与本地数据) —— `.data` 布局
- [配置与备份](配置与备份) —— 备份包内容与迁移
