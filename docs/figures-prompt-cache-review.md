# 增强画图与提示词缓存评审：内联 vs 手册按需读

评审对象：`enhanced_figures` 的画图语法（`figures::prompt_block()`，3.7 KB）到底应该常驻系统提示词，还是继续放在 `.data/manuals/enhanced-figures.md` 按需读取；顺带处理"会话中途换模型"造成的缓存损失。
数据来源：`.data/chat.db` 的 `api_requests`（`prompt_tokens` / `cached_tokens`）与 `history`，窗口 2026-11-16 → 11-30。

---

## 0. 结论

1. **命中率不是这两种方案的区分项。** 实测整体命中率 97.71%，把整块语法内联后是 97.72%（+0.01pp）。原因：组装出的系统提示是**单条 `system` message**，provider 只做整段前缀匹配，一条 message 内部**不存在部分命中**——决定命中率的是"这串字节稳不稳"，不是"这段文字放第几位 / 放系统提示词还是放手册"。
2. **区分项是谁必须为这 1k tokens 付费。** 内联 = 每个请求都带（14 天 +6.41M prefill，折算开销 **+0.88%**）；手册按需读 = 只有画图会话付（实测 3 次读取，**+0.069%**）。内联贵 **12.7×**。
3. **盈亏平衡点：约 67% 的会话会画图才该改回内联**（39.5 个画图会话 / 14 天，当前是 2 个）。
4. **真正的缓存损失不在这里。** 14 天 97 次"会话内缓存作废"烧掉 9.88M tokens = **全部未命中量的 66%**（≈总开销 12.5%），比画图这块大一个数量级。其中最可修的是**会话中途换模型**。
5. 因此落地两件事：**P0** 只内联"会静默失败"的短契约（≈190 tokens），全量语法仍走手册；**P2** 把模型切换变成硬规则——钉住（禁止切换）或强制压缩历史。

---

## 1. 数据底账

| 指标 | 值 |
|---|---|
| 请求 / 会话 | 6,319 / 59（451 req/天，会话中位 88 请求） |
| 整体命中率 | 97.71%（cached 638M / prompt 653M） |
| 平均 prefill | 104,060 tokens/请求 |
| 未命中量 | 14.98M tokens ≈ 1.07M/天 |
| 开销单位（未命中=1.0，命中=0.1） | 78.79M |
| 会话**首个**请求命中 | 仅 32%（avg cached 9,054）→ 跨会话可复用的静态前缀 ≈ **9k tokens** |
| 画图频率 | 手册读取 3 次 / 2 个会话；历史 19 个含图回合，钉住改造后（11-23 起）画图会话 2 个，**两个都先读了手册** |
| 内联时代的质量 | 11-11 的 `<svg>` 回合里 5 次含 `foreignObject` / `<script>`（被 `svgSanitize.ts` 静默剥掉）——全文内联并没有阻止误用 |

---

## 2. 为什么"放哪"不影响命中率

注入位置对缓存的真实影响只有两级，且与"系统提示词 vs 手册"无关：

| 注入点 | 变了之后谁会重付 | 现状 |
|---|---|---|
| 系统提示（单条 message）内任意位置 | **整段请求**（含全部 history） | 稳定文本，per-turn 内容已移出（`e6706c9`） |
| history 之前的独立 message（`loaded_skills_content`） | 该 message 之后的全部 history | 会话中途 `use_skill` 会走到这里，是结构性风险；实测 33 次作废里 0 次涉及它 |
| 尾部追加（工具返回值 / turn tail 块） | 只影响自己 | 手册读取走这条 → **最安全** |

排序：**尾部追加 > 系统提示内联 > history 之前的中间 message**。所以"手册放文件里用 `file_actions read` 取"这一条，在缓存上本来就优于任何中途注入方案。

## 3. 两种方案的成本

| | 内联整块语法 | 契约内联 + 手册懒加载（已采用） |
|---|---|---|
| 常驻体积 | 1,015 tokens/请求 | ≈190 tokens/请求（+ 一行指针 ≈60） |
| 14 天额外 prefill | +6.41M | +1.2M |
| 14 天额外开销 | +0.88% | +0.16% |
| 整体命中率 | 97.72% | 97.72%（无差） |
| 画图前额外轮次 | 0 | 0（简单图）/ 1（3D、动画、交互） |

## 4. 落地改动

**P0 — 画图语法分账**

- `src-tauri/src/prompt.rs::figures_contract_block()`：约 1,300 字符的祈使句规则，只写会**静默失败**的部分——`mermaid` 优先；`svg` 只能用 `var(--c-*)` / `currentColor`（hex 与 `<script>` `<foreignObject>` `<image>` `<a>` 会被 STRIPPED）；`flow` / `carve` 正文必须正好是一个 JSON object；`html-fig` 无外链且禁 `100vh`；`webbrowse` / `webfile` 是"用户点击才打开"的卡片。
- `llm_complete/engine.rs`：`enhanced_figures` 开 → 注入 = 契约 + 手册指针；`pointer_for` 因只读工作区返回空时只留契约（仍描述全部 fence）。
- `manuals.rs`：`EnhancedFigures` 指针描述改成 "read before a 3D, animated or interactive figure"，不再要求每会话首图必读——省掉简单图的一次往返。
- 回归测试 `manuals::tests::figures_guidance_is_split_between_inline_contract_and_manual`：字节稳定、六个 fence 名齐全、含 `STRIPPED` / `one JSON object`、**长度 <1,800 字符**（防止长回旧的 3.7 KB）、指针仍指向手册、手册仍含完整 `prompt_block()`。

**P2 — 模型切换规则**

- `session_meta.model`（懒加列）= 该会话被钉住的模型，首轮请求写入，fork 继承（`copy_session_model`）。
- `run_chat_turn`：`switched_model = 已有 assistant 回复 && 模型 ≠ 记录值`。
  - `pin_model` 开 → 直接 `Err`（提示"这条会话钉在 X，关掉钉住或新建会话"）。UI 已把选择器置灰，这条兜住旧客户端与手搓调用。
  - `pin_model` 关 → 先跑一次 `compressor.compress(...)`（历史太短返回 `None` 则放行），`apply_compression_outcome` 持久化 summary + coverage，回答开头 emit 一条 `[System] Model switched …`；此后每轮都只带"摘要块 + 短尾"，新模型的缓存从小前缀起步。
- 设置项 `AppConfig.pin_model`（默认 false）→ Settings → Advanced「按会话钉住模型」；`ModelSelect` 在 `pinModel && 会话已有回复` 时 `disabled`（复用 Dropdown 既有灰化）。
- `get_session_model` 命令 + App.tsx 恢复 effect：重启后重新打开会话时取回它自己的模型，否则选择器会退回全局默认、被后端误判为中途切换。**打开钉住时以记录值为准回正**（否则下一次发送必然被拒）。

## 5. 尚未修的缓存漏洞（按可省量排序）

| 归因 | 次数/14d | 浪费 | 可修性 |
|---|---|---|---|
| 空闲超过 provider 缓存 TTL | 31 | 2.86M | 否（外部约束） |
| 无 cache dialect 的模型（完全不报命中） | 16 | 1.73M | 可：长会话别路由到这类模型 |
| 纯追加轮次后 4–112s 仍 miss（同模型、未并发、未加载 skill） | 33 | 2.70M | 部分：100–250k 上下文的 LRU 回收，只能靠裁剪 |
| **会话内换模型** | **11** | **1.15M** | **已修（本轮 P2）** |
| prompt >180k 被逐出 | 8 | 1.44M | 可：更早摘要、更狠的工具输出截断 |

下一步最值得做的是给 `interaction_log.metadata` 补分段指纹（`system_sha` / `tools_sha` / `skills_len` / `tail_sha`）——现在只有一个整段 `prompt.fnv1a`，上表只能靠 model 与时间差猜。

## 6. 校验方法

```powershell
Copy-Item .data/chat.db .data/tmp/probe.db
python ./.data/scripts/cache-probe.py .data/tmp/probe.db 14
```

输出整体命中率、未命中/天、会话首请求命中、开销单位、以及**会话内作废事件**的次数与分桶归因。改动前后各跑 7 天比 `uncached/day`。

两个坑：`api_requests.timestamp` 是 TEXT，拿 epoch 整数比会匹配到全库（我第一次就把 19 天当成 14 天）；画图手册的读取次数要从 `history.tool_calls` 数，`file_locks` 里只有本轮。
