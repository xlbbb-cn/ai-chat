# 消息层专项评审 + 统一 message bus 抽象方案

- 日期：2026-12-08（HEAD `54b7d71`）
- 范围：`agents/mbus.rs`(2,320) · `plugins/bus.rs`(380) · `plugins/bridge.rs`(2,020，事件投递部分) · `events.rs`(901) · `agents/supervisor.rs`(978) · `agents/helper.rs`(1,605) · `agents/execution.rs`(1,132) · `src/components/AgentMissionPanel.tsx`
- 承接：review001（全局宽扫）、review002（结构/抽象/耦合）。本篇只做**消息层**，并且回答一个问题：**这些东西能不能抽象成一个 MQTT 式的 message bus。**
- 规则：**每条结论后面必须能指到 `文件:行`，或指到本目录里可直接运行的产物。** 推演的地方我会明写"推演"。

## 0. 方法与可复现产物

| 产物 | 作用 |
|---|---|
| `.data/tmp/r3/extract_topic.rs.py` | 按行号把 `agents/mbus.rs:1303-1372` 与 `plugins/bus.rs:321-380` 的源码**逐字**抽出来 |
| `.data/tmp/r3/topic_divergence.rs` | 上面两个块的机械拼装结果（5,389 字节），`rustc` 直接编译 |
| `.data/tmp/r3/td` | 可执行文件：把同一组 (filter, topic) 同时喂给两个实现，打印对比 |

也就是说 §3 那张表不是"我读代码觉得不一样"，而是**两个真实实现的输出对比**。

顺带一条现场记录（它本身是 review002 · AB1 的第二个独立复现）：本轮采集证据时，一条**没有任何 shell 控制流**的命令被语法闸门拒绝：

```text
$ echo "=== db row select for panel ==="; sed -n '1983,2035p' agents/mbus.rs | grep -n 'SELECT'
→ Error: Syntax gate blocked — Unclosed for loop: 1 'for' but only 0 'done'
   risk_level: "REJECTED", disposition: "Invalid syntax, refuse to rate"
```

触发原因是 echo 的文本里出现了 ` for `。这与 review002 记录的 4 例同源，不需要再补证据。

---

## 1. 结论（TL;DR）

**能抽，但能抽的只有 2 件机制 + 1 处语义统一（约 200 行），不能抽成一个 broker。**

| 判断 | 对象 | 依据 |
|---|---|---|
| ✅ 该抽 | **主题语法**（`Topic` / `Filter`：解析 + 匹配） | 现在是两份实现，**且有 4 处语义分叉**（§3 实测）。`plugins/bus.rs:12-13` 自己写着"Same semantics as the mission bus … two different wildcard grammars in one app would be a trap"——这句断言在 HEAD 上是**假的** |
| ✅ 该抽 | **有界环**（`Ring<T>`） | "满了丢最旧"的同一模式 **6 处**（`pop_front()` 全仓 10 处，另 4 处语义不同，§4.2） |
| ⚠️ 只统一语义 | **序号**（`Seq`），**唤醒机制保留三套** | 3 份 `next_seq` 语义不同（§4.3）；但 `Notify` / oneshot / mpsc 对应三种需求，不能合并 |
| ❌ 不该抽 | 投递契约（背压/失败语义） | 三套背压是**三种产品决策**，统一必然丢掉其中两种（§6） |
| ❌ 不该抽 | request/reply 关联（`PluginBus` 的 oneshot） | 它不是 pub/sub；塞进 bus trait 会让 trait 变成所有机制的并集 |
| ❌ 不该抽 | `MissionBus::publish` 的策略层 | 那 300 行里约 60% 是**反滥用策略**（pair budget / escalation / directive / terminal state），抽进 transport 等于把业务规则藏进基础设施（§5.3） |
| ❌ 不该抽 | 持久化 | `plugins/bus.rs:15` 明写"The bus never persists"；统一后每个 bus 都要背一个 DB 依赖（§5.4） |
| ❌ 不该抽 | 生命周期 | `MissionBus` 是**每 mission 一个**（`planning.rs:840`），`PluginBus`/`Bridge` 是进程级单例（§5.5） |

一句话：**抽"语法与容器"，不抽"契约与策略"。** 判断标准也简单——若两份实现的差异是**参数**（大小写、上限、标记文案）→ 抽；若是**契约**（失败时给谁 `Err`、是否持久化、要不要回包、活多久）→ 不抽。

---

## 2. 现状：应用里已经有 5 套"总线"

| 机制 | 入口 | 寻址 | 投递 | 背压 | 保留 | 持久化 | 失败语义 |
|---|---|---|---|---|---|---|---|
| 事件 fanout | `events::emit` (`events.rs:35`) | 60 个事件名常量 | webview 广播 + 每插件实例 outbox | 512 帧/实例（`bridge.rs:56`），超出丢弃并计数 | 无 | 无 | 静默丢，`dropped: AtomicU64` 可读（`bridge.rs:864`） |
| 事件 → 插件 | `Bridge::publish` (`bridge.rs:693`) | 事件名 → `ipc.events` **后缀星**匹配（`bridge.rs:291-300`） | 每实例 `unbounded_channel` + 转发任务（`:723-790`） | 同上 | 审计环 200（`bridge.rs:51`） | 无 | 丢弃计数 |
| 插件总线 | `PluginBus` (`plugins/bus.rs`) | topic + **MQTT `+`/`#`** | request→reply（oneshot）+ 稀疏 publish | pending 表 256（`:34`），超出 `begin` 返回 `None` | 审计环 200（`:36`） | **无**（`:15` 明写） | `Err` 给模型 |
| 任务总线 | `MissionBus::publish` (`mbus.rs:554`) | topic + **MQTT `+`/`#`**（大小写敏感，见 §3） | 每 peer `VecDeque` inbox | 16/peer、64/bus、8/peer 发送、4/对（`mbus.rs:48-59`） | history 200 + activity 200 | sqlite，**best effort**（`:1696`） | `Err` 给模型（8 种文案） |
| 维护进度 | `db::logs::publish` (`db/logs.rs:633`) | 事件名 | 同 `emit` | 同 | — | 走 `emit` | — |

三个主题空间、四套匹配器、三套引擎：

| 匹配器 | 位置 | 语法 | 大小写 |
|---|---|---|---|
| `mbus::topic_matches` | `mbus.rs:1343` | MQTT `+` / `#` | **敏感** |
| `plugins::bus::topic_matches` | `plugins/bus.rs:359` | MQTT `+` / `#` | **不敏感** |
| `plugins::bridge::event_matches` | `bridge.rs:291` | 仅后缀 `*`（`chat-*`） | 敏感 |
| `plugins::bridge::allow_matches` | `bridge.rs:284` | 仅后缀 `*` | 敏感 |

（`turn/registry.rs:364` 的 `publish` 不是总线，是"把 turn 登记进注册表"；`env.rs:339` 的 `publish` 是写进程环境变量。**同一个词 `publish` 在本仓有 4 种词义**——不是 bug，是命名债。）

---

## 3. 实测：两个 topic 实现有 4 处语义分叉

`plugins/bus.rs:12-13` 的文档断言：

> `a/b/c` with MQTT-style `+` (one level) and `#` (the rest, terminal). **Same semantics as the mission bus** (`agents/mbus.rs`), because two different wildcard grammars in one app would be a trap.

把两份源码逐字编译在一起、跑同一组输入（`.data/tmp/r3/td`）：

```text
filter           topic                  mission    plugin
build/web        build/web                 true      true
Build/Web        build/web                false      true     ← 分叉 1
build/+          build/web                 true      true
build/#          build                     true      true
a/#/b            a/x/b                     true     false    ← 分叉 2
#                anything/at/all           true      true
*                build/web                false     false

normalize(x)         mission                plugin
Build/Web            Build/Web              build/web         ← 分叉 1 的根因
*                    broadcast              Err(Topic level '*' may only use …)
all                  broadcast              all               ← 分叉 3
/build/              Err(topic segments cannot be empty)      build   ← 分叉 4
build//web           Err(topic segments cannot be empty)      Err(…empty level…)
ipc/emit/chat-token  ipc/emit/chat-token    ipc/emit/chat-token
```

| # | 分叉 | 后果（可达） |
|---|---|---|
| 1 | mission **保留大小写且匹配敏感**；plugin **规范化为小写且匹配不敏感**（`mbus.rs:1341` `Ok(topic.to_string())` vs `plugins/bus.rs:353` `to_ascii_lowercase()`；`mbus.rs:1359` `literal != topic_parts[ti]` vs `plugins/bus.rs:372` `eq_ignore_ascii_case`） | 子代理 `publish(topic:"Build/Web")`、同伴 `subscribe("build/web")` → **永远收不到**；同一对 topic 在插件总线上却能通。MQTT 规范本身规定 topic 大小写敏感，所以**错的是 plugin 一侧** |
| 2 | 非末尾 `#`：mission 贪婪返回 true，plugin 要求 `#` 必须收尾 | 目前不可达（`normalize` 在订阅时就拒非末尾 `#`），但两个 `topic_matches` 是 `pub` 的，任何新调用方都会踩 |
| 3 | `all` / `*`：mission 映射成 `broadcast` 别名，plugin 把 `all` 当普通字面量、把 `*` 判错 | 模型写 `subscribe("all")` 在 mission 里=广播，在 plugin 里=订阅一个叫 all 的 topic |
| 4 | 前后斜杠：mission 报错，plugin 静默 `trim_matches('/')` 吃掉 | 同一个拼写在一处失败一处成功 |

这不是"风格不同"，是**同名同参不同行为**。修法只有一条：**一个 `Topic`/`Filter` 类型，一个 `matches`**，`all`→`broadcast` 这种业务别名留在 `MissionBus` 里当 3 行包装。

---

## 4. 该抽的部分（约 200 行；第 3 件只统一语义）

### 4.1 `Topic` / `Filter`（纯函数，零依赖）

```rust
// bus/topic.rs —— 无 crate 依赖，可单测
pub struct Topic(String);            // 已规范化：小写、非空段、无通配
pub enum Level { Literal(String), Plus, Hash }
pub struct Filter(Vec<Level>);

impl Topic  { pub fn parse(raw: &str) -> Result<Self, TopicError>; }
impl Filter {
    pub fn parse(raw: &str) -> Result<Self, TopicError>;   // `+`/`#` 合法，`#` 必须收尾
    pub fn matches(&self, topic: &Topic) -> bool;
}
```

吸收：`mbus.rs:1303-1372`（70 行）+ `plugins/bus.rs:321-380`（60 行）= **130 行 → 约 55 行**。迁移方式是最省事的那种：`MissionBus`/`PluginBus` 里的两个 `pub fn` 改成 2 行转发，现有 13 个 mbus 测试和 plugins 测试不用改（除了大小写那 1 个，需要人为决定保谁——建议按 MQTT 规范保 mission 的敏感语义，把 plugin 侧的 `to_ascii_lowercase` 挪到 manifest id 规范化上去）。

### 4.2 `Ring<T>`（有界环，"满了丢最旧"）

同一个模式出现 **10 处**（`grep -n pop_front`）：

```
agents/mbus.rs:1175   history (200)        agents/mbus.rs:1194   activity (200)
plugins/bus.rs:296    records (200)        plugins/bridge.rs:659 records (200)
plugins/mod.rs:805    log ring            plugins/mod.rs:889    log ring (第二处)
mcp.rs:110 / :1201    stderr 缓冲          tools/session_activity.rs:210  events
image_compress.rs:458 缓存淘汰（带 map，另算）
```

前 6 处是同一个东西：`VecDeque` + `while len > cap { pop_front() }` + 一个 `cap` 常量。抽成 `Ring<T>{ items, cap }`（约 25 行）后，每个调用点从 5 行变 1 行，并且"上限"从散落的 `const` 变成构造参数（现在 `MAX_HISTORY`/`MAX_ACTIVITY`/`MAX_BUS_RECORDS`/`MAX_RECORDS` 四个常量含义相同）。

### 4.3 `Seq`（只统一语义，唤醒保留三套）

- `mbus.rs:1157 next_seq` 同时推进 `seq` 和 `activity_seq`（两个字段共用一个计数器，见 `:1158-1162`）
- `plugins/bus.rs:150 next_seq` 是 `AtomicU64`
- `plugins/bridge.rs` 的 `self.next_seq()` 又是第三种

而"有新消息 → 唤醒等待者"只有 mission 总线做了（`mbus.rs:219 notify: tokio::sync::Notify`，`supervisor.rs:250 bus.notified()`）；插件总线靠 oneshot，事件 fanout 靠 mpsc。三者需求不同，**不要**抽成一个东西——这里只需要承认它们不同（见 §5.2）。

---

## 5. 不该抽的 5 件（逐条证据）

### 5.1 三套背压是三种产品决策

| 引擎 | 满了怎么办 | 代码 | 为什么这样对 |
|---|---|---|---|
| bridge outbox | **丢帧 + 计数** | `bridge.rs:769-776` `if queued >= MAX_QUEUED_FRAMES { dropped.fetch_add(1); return; }` | 事件流不能反压正在跑的用户回合；丢的是 UI 通知，可接受 |
| mission inbox | **拒收 + `Err` 给模型** | `mbus.rs:645-652` `"the inbox of '{}' is full ({} queued messages)"` | 模型能读到原因并改行为（少发/改用 direct）|
| plugin pending | **拒收 + "bus saturated"** | `plugins/bus.rs:158-160`、`mod.rs:1183-1186` | 同上 |

统一成一个 `publish() -> Result<(), BusError>` 会强迫三者选一种：选"丢"则模型永远不知道消息没送到（比今天差）；选"拒"则一个卡住的插件能让整个回合的工具调用失败（比今天差）。**今天的选择是对的，坏的是没有一处写着"这是三种不同的契约"。**

### 5.2 request/reply 不是 pub/sub

`PluginBus::begin` 造 oneshot（`bus.rs:154-194`）、`complete` 兑现（`:195`）、`expire` 记录超时（`:224`）。它需要的是"一次请求一次应答 + 超时"，而 pub/sub 需要的是"一次发布 N 个订阅者 + 不关心谁收到"。把两者塞进一个 trait，`subscribe()` 的签名就得带上 `Option<reply_channel>`——这就是 union of everything 的起点。

### 5.3 `MissionBus::publish` 的 300 行里 60% 是策略

`mbus.rs:554-865` 的顺序：body 长度校验 → closed → sender 存在 → **每 peer 发送上限**（`:588`，8/16）→ **总线总量上限**（`:597`，64）→ 解析 direct 目标 → 不能发给自己 → **每对上限**（`:613`，4，双向合并）→ **接收方状态机**（`can_accept_now` / `is_terminal`，`:629`）→ **inbox 满**（`:645`）→ topic 分支：订阅过滤 + 同样的 pair/inbox 检查（`:701-735`）→ 落库投递 → history/activity → **pair 计数 + 触发升级**（`:772-830`，给 planner 发一条自然语言指令）。

只有"落库投递 + seq + history/activity"是 transport。剩下的全是**反滥用规则**。这些规则的存在理由是产品性的（`mbus.rs:46-59` 那组常量就是"别让 agent 互相聊天聊到天荒地老"），一旦搬进共享总线，一个 `Bus` 的 `publish` 就要知道"什么叫一对 peer"、"谁是 planner"、"升级文案怎么写"——共享层立刻长出业务依赖。

### 5.4 持久化不是总线职责

`mbus.rs:1696-1701` 的落库是 best-effort（而且是静默的，见 §7 MB2）；`plugins/bus.rs:15` 明确写 "The bus never persists: a plugin's own state lives in its process"。两种选择都对，但**不能统一**：统一成"持久化"就给插件总线塞一个 sqlite 依赖，统一成"不持久化"就丢掉 Mission 面板的重放能力。

### 5.5 生命周期不同

`MissionBus::new` 只在 `planning.rs:840` 被调一次（每 mission 一个），带 `close()`/`is_closed()`（`mbus.rs:1133/1140`）；`PluginBus` 与 `Bridge` 挂在 `AppState` 上，进程级单例（`bridge.rs:1443` 从 `app.try_state` 取）。一个全局 broker 会让 mission 的隔离（关掉就没人能再发、上限随 mission 重置）失效。

---

## 6. 反方案：如果真做成"一个 MQTT broker"

| 统一后必须回答的问题 | 今天各引擎的答案 | 统一后 |
|---|---|---|
| 满了丢还是拒？ | 丢 / 拒 / 拒 | 只能选一种 |
| 失败通知谁？ | 计数 / 模型 / 模型 | 只能选一种 |
| 要不要回包？ | 不要 / 要 / 不要 | trait 被迫带 `Option<reply>` |
| 要不要落库？ | 不要 / 不要 / 要 | trait 被迫带 `Option<&Db>` |
| 活多久？ | 回合 / 进程 / mission | 只能选一种 |
| 订阅者在发布之后加入，要不要补发历史？ | 不要 / 不要 / 有 history 但不补发 | 需要引入 retained 语义，三处都要重测 |

六行里五行是**产品语义**，不是技术细节。所以"同一套 MQTT 语义"这个目标，和"保留现有三种投递保证"这个目标，在信息论上就不兼容。

**结论**：目标是"**一个内核 + 三层外壳**"，不是"一个 broker"。

```mermaid
graph TB
  subgraph 内核["共享内核（约 200 行，零业务依赖）"]
    T["Topic / Filter<br/>解析 + 匹配"]
    R["Ring&lt;T&gt;<br/>有界环"]
  end
  subgraph 外壳["各自保留的契约层"]
    M["MissionBus<br/>pair budget / escalation / directive / sqlite"]
    P["PluginBus<br/>request-reply / pending 256 / 审计环"]
    B["Bridge outbox<br/>丢帧计数 / 512 帧 / 实例重启自愈"]
  end
  M --> T
  M --> R
  P --> T
  P --> R
  B --> R
```

---

## 7. 消息层深挖：6 个新问题

### MB1 🟡 P1 投递没有回执，`delivered_count` 是死字段

- 先说清正确的部分：发送方的工具结果**没有撒谎**——它写的是 `"Queued; each recipient receives it at its next reasoning round."`（`mbus.rs:1490`），而不是"已送达"。
- `take_inbox`（`mbus.rs:859-870`）是**破坏性读**：`drain(..take)` 直接把消息从队列里取走，同时 `delivered_count += n`（`:866`）。
- 全仓 grep：`delivered_count` 只有 **1 处写、0 处读**（`mbus.rs:170/192/866`）。`sent_count` 则被限流用到（`:588`、`:752`）。
- 所以问题是：**"到底送达没有"这个唯一算得出来的信号，被算出来后丢掉了**——planner 的 `status` 里没有它，面板里没有它，只有 `queued_messages`（`mbus.rs:979`，反映的是"还没被取走"）。
- 真实损失窗口：`helper.rs:795` drain 之后，任务还有 3 个 error 返回点（`:975`、`:1030`、`:1055`，均在 795 之后）。任务在那里结束时，已 drain 的消息**既没被行动、也不会回到队列**，而且没有任何一方知道。仓里没有任务级重试（`grep retry agents/` 只找到 planner 的 plan-repair 重试和两句文案）。
- 修法：`take_inbox` → `peek_inbox` + `commit(batch)`，任务正常结束才 commit；或最小版——任务以 `status:"error"` 收尾时把该批次 requeue。验收：新增测试"drain 后任务失败 → 消息仍在 inbox"。

### MB2 🟡 P1 持久化 best-effort 且完全静默 → 面板与模型不一致

```rust
// mbus.rs:1696-1701
if let Some(state) = app.try_state::<AppState>() {
    if let Ok(db) = state.db.lock() {
        let _ = save_bus_message_row(&db, bus, message, recipients);   // ← 三处静默
    }
}
```
三种失败都不留痕：`try_state` 为 None、锁被毒化（`if let Ok` 直接跳过）、SQL 错误（`let _`）。

而 Mission 面板**只读 sqlite**：`api.ts:1849 invoke("list_mission_bus_messages")` → `ipc/agents.rs:92` → `mbus::list_mission_bus_messages` → `db`（`AgentMissionPanel.tsx:99-105` 每次 refresh 重查 db）。同一时刻 `agent-mbus-message` 事件照常 emit（`mbus.rs:1723`），但面板的 7 个 listener 全部只做 `refresh`（`AgentMissionPanel.tsx:137-155`），不追加。

后果：**落库失败时，子代理确实收到了消息，Mission 面板里一条也没有，而且没有任何日志**。排查时表现是"模型说它收到过指令，界面空白"。

修法：至少 `log_agent_event(WARN)` + 一个 `persist_failed` 计数暴露到 `plugin`/`status` 面板；彻底一点让 `publish_and_record` 把落库失败当失败返回（现在是 `Ok`）。

### MB3 🟡 P1 两个 topic 实现的 4 处语义分叉

见 §3 实测表。这是本篇**唯一"同名同参不同行为"级别**的问题：`subscribe("Build/Web")` 与 `publish("build/web")` 在 mission 总线上永不相遇，而 `plugins/bus.rs:12` 声称两者语义相同。

### MB4 🟢 P2 `PluginBus` 的 pending 没有 RAII，泄漏即永久饱和

- `begin` 插入（`bus.rs:157-194`），只有 `complete`(`:195`)、`expire`(`:224`) 删除；`PendingRequest`（`:118-122`）**没有 `Drop`**。
- 上限 256（`:34`）。一旦调用方 future 被 drop，条目永久占用 → 256 次之后每次插件调用都返回 `"plugin message bus is saturated"`（`mod.rs:1183`）。
- **诚实标注**：我今天**找不到**这样的 drop 路径——Stop 只在段边界检查（review001 C1），工具 future 不会被取消；`llm_complete`/`turn` 里没有 `select!`/`abort()` 包住工具调用（grep 只命中 `instance.rs` 自己的读写任务）；超时分支会 `expire`。所以这是**潜在**风险，不是现行 bug。
- 但 review002 的 AB2（`ToolResult` 重构）与 CP4（前台驱动）都要动这块；一旦给工具加取消/超时，它就变成"取消 256 次插件调用 → 插件总线永久不可用"。修法 5 行：`PendingRequest` 持 `Arc<PluginBus>`，`Drop` 里 `expire`。

### MB5 🟢 P2 同一个"总线"层，锁毒化策略相反

- `MissionBus::lock`（`mbus.rs:1148-1152`）**恢复毒化**：`.unwrap_or_else(|poisoned| poisoned.into_inner())`。
- `PluginBus`（`plugins/bus.rs`）**9 处 `.lock().unwrap()`**：`:157/197/204/226/230/269/289/303/312`。

于是"一条持锁 panic 之后插件调用全崩、mission 总线继续工作"。这是 review001 C3（197 处 unwrap）在**同一层内自相矛盾**的具体样本，也是"抽内核"能顺手修掉的东西（内核自己持锁，一处策略）。

### MB6 🟢 P2 面板是"事件触发全量重查"，且 seq 从未离开总线

- `AgentMissionPanel.tsx:122-131`：每 2s 调 `loadMissions`/`loadDeliverables`/`loadBusMessages` 三个。
- `:134-157`：**7 个** `listen`（`agent-task-state/start/done/error/skipped`、`agent-mbus-message/delivered`）全部映射到同一个 `refresh`，即同样 3 个全量查询。
- 数据量上没问题（bus 上限 64 条/mission，查询 `ORDER BY id DESC LIMIT 200`）。问题是**一致性模型**：内存 bus 是权威，UI 读的是副本，而副本既没有 `seq` 也没有版本号——`AgentBusMessageView`（`mbus.rs:1934-1946`）只有 `id/created_at`，`save_bus_message_row` 的 INSERT（`mbus.rs:1962-1975`）也不写 `seq`，`record_message` 的事件 payload（`:1707-1721`）同样没有 `seq`。
- 而 `MissionBus` 内部明明有单调 `seq`（`mbus.rs:1157`），planner 侧的 `activity_since(seq)` 正是靠它做增量。**同一条总线，对内增量、对外全量。** 修法很便宜：`seq` 跟着事件和行一起出去，面板按 seq 去重/补洞，2s 轮询就能退化成事件驱动 + 断线重连时补一次。

---

## 8. 迁移路线（strangler，每步可独立合并）

| 步骤 | 动作 | 风险 | 验收 |
|---|---|---|---|
| 1 | 新建 `bus/topic.rs`（`Topic`/`Filter`），把两处实现改成转发；**统一为大小写敏感**（MQTT 规范），plugin 侧的 lowercase 挪去 manifest id 规范化 | 低（纯函数） | §3 那张对比表全部一致；mbus 13 个测试 + plugins 测试不改逻辑通过；新增 6 个大小写/空段/通配位置用例 |
| 2 | 新建 `bus/ring.rs`，替换 6 处 `pop_front` 模式 | 低 | 各环上限行为不变（现有测试 `history_is_scoped_for_agents_but_global_for_the_planner` 等） |
| 3 | MB1：`take_inbox` → `peek`+`commit`；MB2：落库失败 WARN + 计数 | 中（动 helper/execution/supervisor 三处 drain 点，共 4 个调用点） | 新增"drain 后任务失败 → 消息 requeue"测试；面板在一次注入 SQL 失败后仍能看到该消息 |
| 4 | MB4 的 `Drop` 守卫 + MB6 的 `seq` 出门（事件 + 表列 + 面板去重） | 中 | 取消 300 次插件调用后 pending 仍为 0；面板在丢事件的情况下靠 seq 补洞 |

**不做**：把 `MissionBus`/`PluginBus`/`Bridge` 合并成一个类型。§5/§6 的六行表就是不做它的理由。

---

## 9. 诚实边界

- **没有跑 UI**：MB2/MB6 的"面板看不见"是**代码路径**结论（api → ipc → db 查询），不是截图；建议手测一次"注入一次 DB 写失败 → 看 Mission 面板"。
- **MB1 的损失窗口是推演**：`helper.rs` 在 drain 之后有 3 个 error 返回点（行号已核），但"任务错误收尾后没有任何人重发"这一点是我 grep 得到的（无任务级 retry），没有构造运行时复现。
- **MB4 明确标为潜在**：我找不到 drop 路径，不主张它是现行 bug。
- **没有评估** `supervisor.rs` 的调度策略质量（只读了 bus 消费侧 `:122-152`、`:250`）；`plugins/bridge.rs` 只读了事件投递与 `record`，没读 110 个原生方法的实现。
- **§3 的产物是源码抽取 + 机械拼装**（`extract_topic.rs.py` 里有 assert 保证块边界），不是手工抄写；但它验证的是**这两个函数**，不是整条投递链。端到端语义（例如"两处 topic 各自被谁调用、传进来之前有没有被 lower"）我逐点核过调用方（`mod.rs:674/1170/1238`、`mbus.rs:661/886/907/927`），结论成立。
