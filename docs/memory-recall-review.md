# 记忆召回评审：hint 与 search 的匹配质量

评审对象：`src-tauri/src/tools/memory.rs` 的整条召回链路 —— `build_memory_hint` /
`hint_candidates` / `keyword_match` / `hint_weight` / `rank_keyword_matches` / `relevance`
/ `render_hint`，以及注入点 `src-tauri/src/llm/engine.rs:700`。
问题：每轮注入的那一小块记忆，是否真把"讲的就是这个问题"的条目送到模型面前；`search`
是否只返回证据足够的条目。

评审方式：静态阅读 + 对真实工作区记忆库（evolution 85 条热条目、repo 笔记 133 条、user 笔记
2 条）回放查询 + 既有 692 个单测（当时全绿）。

---

## 0. 结论

1. **架构是对的，不需要换。** 唯一的 `tokenize`（jieba 切中文 + Snowball 词干 + 停用词），
   `EntryViews` 与 `entry_cache` 把"读文件→解析→分词"压成每轮一次 `metadata`，
   hint 严格只读（不写 `uses`/`confidence`，不会自我强化），tier 语义干净。
2. **有两处必须修：**
   - **R1 跨语言零重叠。** 匹配是"词元集合相等"，中文与英文之间没有桥。key 只有 12% 含中文、
     repo 笔记标题 **0%** 含中文，于是中文提问几乎只能落在 `body` 层，而 body 层还要命中
     ≥2 个不同关键词才被 `is_credible` 认账 —— 中文用户的 hint 命中率是系统性偏低的。
   - **R2 `search` 结果没有最低证据门槛。** `is_credible` 只决定"是否算一次使用"
     （`memory.rs:4143`），不决定"是否出现在结果里"。一个常见词偶然出现在正文（甚至出现在
     示例路径里）就会被列出来。
3. **其余是一批口径与预算问题**（R3–R12），单条都不致命，合起来让 hint 的信息密度和
   `search` 的精度打折。
4. 本文档第 5 节是分阶段计划；阶段 0（基线夹具）与阶段 1（口径清理）已随本次评审落地，
   见第 6 节。

---

## 1. 链路与参数

```
用户消息
  → hint_keywords(tokenize, 去停用词, 取最长 32 个)
  → hint_candidates(evolution 热条目 + user/repo 笔记)
  → keyword_match → tier(3 = key/title, 2 = tags, 1 = body) + hits
  → hint_weight: tier > 1 或 hits ≥ 2 才可信, 否则丢弃
  → 排序: confidence → weight → importance
  → render_hint: 200 字符预算, 只渲染标题
  → 拼到用户消息前(engine.rs:700)

memory search
  → rank_keyword_matches: 时间倒序为主序, TF-IDF(score) 为次键
  → EVOLUTION_SEARCH_MAX_MATCHES = 12
  → 正文摘要由 render_*_matches 渲染
```

| 参数 | 值 | 位置 |
|---|---|---|
| hint 总预算 | 200 字符 | `memory.rs:1030` |
| 单条渲染上限 | 80 字符 | `memory.rs:1033` |
| 查询关键词上限 | 32（按字符长度取最长） | `memory.rs:1036` / `1146` |
| tier 权重 | 3 / 2 / 1 | `memory.rs:1049-1051` |
| 可信判据 | `tier > 1 或 hits >= 2` | `memory.rs:1302` |
| 低信任过滤 | `confidence <= LOW_TRUST_CONFIDENCE` 不进 hint | `memory.rs:1183` |
| 文件笔记置信度 | 3（低于已确认的 c4/c5 条目） | `memory.rs:1040` |
| search 上限 | 12 条 | `memory.rs:1365` |
| idf | `ln((1+n)/(1+df))`，df 按字段出现次数累加 | `memory.rs:1378` / `1434` |

---

## 2. 实测证据

### 2.1 真实查询回放

| 查询 | 期望 | 实际 |
|---|---|---|
| `记忆召回匹配不准` | 召回链路相关条目 | evolution **0 条**；repo 3 条、user 2 条全部是 `body, 1 hit` 的无关噪声（只有"记忆""匹配"这类通用词重合） |
| `memory recall matching` | 同上 | evolution 3 条全为单次 body 命中；其中 `file-actions-stale-write` 的命中源是正文里的一句示例路径 `.data/tmp/commit-msg-memory-search.txt` |

两条查询都问不到"召回是怎么打分的"这件事本身 —— 恰好说明问题不在数据，而在匹配。

### 2.2 语料画像（脚本实测）

| 指标 | 数值 |
|---|---|
| evolution 热条目（`*.md`，非递归） | 85 |
| evolution 文件总数（含 `archive/` 子目录） | 111 |
| repo 笔记 | 133 |
| repo 笔记标题含中文 | **0**（标题全是英文 slug） |
| repo 笔记正文含中文 | 70 / 133 |
| evolution key 含中文 | 12% |
| evolution title 含中文 | 58% |
| evolution 标题平均长度 | 56.7 字符 |
| 标题超过 40 字符的条目 | 67 / 85 |
| 词表大小 / 最大 df | 1294 / 51（n = 85） |

### 2.3 预算的算术

头部 `MEMORY (confidence-ranked; verify before relying, +N more): ` 占 49–61 字符，
即预算的 25–30%。剩下的 ~150 字符要放标题：

- 文件笔记渲染 `# key`（均长 24 字符）→ 一次能放 4–5 条；
- evolution 条目渲染 `title`（均长 56.7 字符，可到 80）→ 一次最多 1–2 条。

也就是说，**最需要被想起的（结构化、已验证的）条目，反而是被预算挤掉的那批**。

---

## 3. 问题清单

级别：🔴 必须改 · 🟡 应当改 · 🟢 顺手改。

| # | 级别 | 位置 | 问题 |
|---|---|---|---|
| R1 | 🔴 | `hint_candidates` `memory.rs:1170` | 跨语言零重叠：中文查询对英文 slug 天然 0 命中；中文只能落 body 层，而 body 单命中不可信 → 中文用户实际上只能靠"正文撞上 ≥2 个中文词"才有提示 |
| R2 | 🔴 | `memory.rs:4114` / `1302` | `search` 结果无最低证据门槛；`is_credible` 只用于 `bump_uses`（`4143`），列表照单全收 |
| R3 | 🟡 | `memory.rs:1030/1033/1055` | 预算 200 与 56.7 字符标题不匹配；header 占 25%；evolution 条目与文件笔记的渲染形态不一致 |
| R4 | 🟡 | `memory.rs:1111` | hint 排序 confidence 主序：c5 的纯 body 命中压在 c3 的 title 命中之上，与"召回相关的那条"目标冲突 |
| R5 | 🟡 | `memory.rs:284` | ASCII 词元 < 3 字符直接丢弃 → `db/ui/ci/ai/os/ts/js/id/io/fs` 全不可检索 |
| R6 | 🟡 | `memory.rs:1413` | `relevance` 每次查询重新 `tokenize_multi` 四个字段（`EntryViews` 已缓存去重版）；且 `doc_len` 用"计重复"口径、`avg_len` 用"去重"口径 → 长度归一系统性偏斜 |
| R7 | 🟡 | `memory.rs:1378` | df 按字段累加（单条最多 +4）→ df 可 > n → `idf` 可为负，相关条目反被扣分；公式无下限保护 |
| R8 | 🟡 | `memory.rs:1235/1257` | 文件笔记完全不走缓存：每条用户消息重读 + 重分词 135 个文件 |
| R9 | 🟡 | `engine.rs:700` | 查询只取最后一条用户消息；追问（"继续""修一下那个"）→ 无关键词 → 提示完全消失 |
| R10 | 🟢 | `memory.rs:1146` | `hint_keywords` 按字符长度取前 32（长度 ≠ 特异性），长标识符/URL 会挤掉主题词 |
| R12 | 🟢 | `memory.rs:1309` | `hits` 只作次要 tie-break，没有"多词覆盖"加权 |

> **撤回一条。** 初稿把 `rank_keyword_matches` 末尾那次 `score` 比较当作死代码（R11）。重读后确认它比较的是
> `ScoredEntry.score`——`score_evolution_entry` 算出的排名分，与前面已经比较过的 `KeywordMatch.score`
> （TF-IDF）不是同一个字段。这是合法的末位 tie-break，不能删。

值得保留的部分：`tokenize`/`tokenize_multi` 是唯一入口（hint、search、去重、面板不会各说各话）；
`keyword_match` 的 tier 语义；`render_hint` 严格不超预算；hint 明确只读；
`search_orders_by_recency_then_relevance`、`the_hint_stays_within_the_budget` 等测试把契约钉住了。

---

## 4. 优化方案（按 ROI 排序）

| # | 治 | 改动 | 预期收益 | 成本 |
|---|---|---|---|---|
| P1 | R1 | 双语言别名：笔记/条目带中英别名，作为独立字段参与匹配（tier 2.5）；配一张 ~40 条领域术语表（记忆↔memory、召回↔recall、匹配↔matching…） | 直接补上中文召回缺口 | 中 |
| P2 | R2 | `search` 结果分层：可信命中在前，非可信折叠为 `weak matches`；同时把"≥2 hits"换成 IDF 加权证据（稀有词单命中也算强） | 噪声不再冒充命中 | 低 |
| P3 | R3/R12 | item 渲 `key + 截断标题(≤40)`；header 压到 `MEMORY[v,N]: `；hits 参与加权 | 同预算多放 1–2 条 | 低 |
| P4 | R4 | 排序融合：`tier`、`log(1+hits)`、命中词的 idf、`confidence` 加权求和，替代 confidence 主序 | hint 更贴"这件事" | 中 |
| P5 | R5 | 2 字符 ASCII 词元白名单 + CJK bigram 回退（条目有"召回率"时"召回"也能命中） | 开发场景词不再消失 | 低 |
| P6 | R6/R7 | `EntryViews` 增加 multi 词元缓存；df 按文档去重统计；`idf.max(0.0)` | 打分口径一致、去掉负权重 | 低 |
| P7 | R9 | 查询 = 最近 2–3 条用户消息；当前消息无关键词时才回退 | 追问不再断片 | 中 |
| P8 | R8 | 笔记复用 `entry_cache` 的 `(mtime,len)` 机制 | 每轮开销变常数 | 中 |

---

## 5. 实施计划

| 阶段 | 内容 | 风险 | 验证 |
|---|---|---|---|
| **0 基线** | 召回回归夹具：一组"提问 → 应命中的 key"，把中/英命中率打印出来并钉住下限 | 无（只加测试） | `cargo test --lib` |
| **1 口径清理** | P5 白名单 · P6 df/idf/缓存复用 · P3 中的死比较清理 | 低，纯内部 | 同上，逐条对齐阶段 0 基线 |
| **2 召回质量** | P2 分层 · P4 排序融合 · P3 预算与形态 | 中，改排序契约 → 同步修既有断言 | 同上 |
| **3 跨语言** | P1 别名 + 术语表 | 中，需定术语表落点 | 同上 + 中文命中率对比 |
| **4 上下文与成本** | P7 多轮查询 · P8 笔记缓存 | 中 | 同上 |

验证命令（本仓库）：

```powershell
& ./.data/scripts/cargo-test-lib.ps1          # cargo test --lib，约 16 s
cargo check --lib --tests --manifest-path src-tauri/Cargo.toml --message-format short
```

阶段 2 起会改动排序契约，必须同步 `search_orders_by_recency_then_relevance`、
`the_hint_stays_within_the_budget`、`a_keyword_hit_is_injected_and_ranked_by_confidence`
这几条断言，而不是绕开它们。

---

## 6. 本次落地（阶段 0 + 1）

### 阶段 0 · 基线夹具

`memory_recall_baseline_fixture` 把 5 条形态贴近真实库的条目写进临时工作区（英文 slug key、
中英混排标题），每件事用英文和中文各问一次。实测：

```
recall baseline — english 4/4 chinese 3/4:
  [hit]  which python interpreter should I use -> python-default
  [hit]  tauri build needs a tag -> build-tag-first
  [hit]  how does memory recall score a match -> memory-recall-matching
  [hit]  stopping a turn clears the todo plan -> stop-clears-todo-plan
  [hit]  python 解释器用哪个 -> python-default
  [hit]  记忆召回怎么打分 -> memory-recall-matching
  [hit]  数据库被锁时怎么复制 -> db-lock-copy
  [miss] 停止之后计划会不会清空 -> stop-clears-todo-plan
```

唯一漏项正是 R1 的样本：纯英文条目 + 中文提问。断言把英文 4/4 当下限、中文 3/4 记为待提升项
（阶段 3 的目标是 4/4），明细用 `cargo test --lib -- --nocapture` 打印。

### 阶段 1 · 口径清理

| 改动 | 位置 |
|---|---|
| `SHORT_TOKEN_ALLOWLIST` 放行 2 字符 ASCII 技术词元（`ai/cd/ci/db/fs/id/io/js/os/ts/ui/ux/vm/ws`），条目与查询共用；白名单词保留原形，不做词干化 | `tokenize_multi` |
| `df` 改为按文档去重计数，`idf` 取 `max(0.0)` | `corpus_stats` / `relevance` |
| `EntryViews` 增加 `multi` 词元缓存，`from_texts` 成为四字段切分的唯一入口；`relevance` 不再重复分词；`avg_len` 与 `doc_len` 同口径 | `EntryViews` / `relevance` |
| 撤回 R11，无代码改动 | — |

新增单测：`memory_recall_baseline_fixture`、`two_letter_technical_tokens_are_indexed`、
`a_word_every_entry_carries_is_neutral_not_a_penalty`、`entry_views_cache_agrees_with_the_tokenizers`。

验证：`cargo test --lib` → **696 passed / 0 failed**（改动前 692），`cargo check --lib --tests` 无
error / warning。注意运行中的 app 仍是旧二进制，`memory` 工具的召回要等下次构建启动才切到新逻辑。

**未改动**：跨语言别名、笔记缓存、多轮查询（R1、R8、R9）—— 属阶段 3/4。

## 7. 阶段 2 落地（证据排序 / search 分层 / 预算）

### 7.1 hint 排序：证据优先，信任兜底（R4、R12）

`hint_weight`（只返回 tier）换成 `hint_score`：

```
score = tier × 12 + min(hits, 4) × 4 + phrase × 8 + confidence
```

| 候选 | score | 旧排序（confidence 主序） |
|---|---|---|
| 名字命中 `c3`，覆盖 2 词 | `36 + 8 + 8 + 3 = 55` | 第 2 位 |
| 正文命中 `c5`，覆盖 2 词 | `12 + 8 + 5 = 25` | **第 1 位** |

`confidence` 现在是最小项兼第一 tie-break，不再单独决定预算归谁。新增
`a_title_hit_outranks_a_higher_confidence_body_hit` 固定该行为；原
`a_keyword_hit_is_injected_and_ranked_by_confidence` 更名为 `..._by_evidence`。

### 7.2 search 结果分层（R2）

`render_search_matches` 与 `render_note_matches` 都改为：可信命中逐条列出（仍最多 12 条），
**弱命中**（tier = body 且只覆盖 1 个关键词）折叠成一行
`- weak (body word only — verify before use): key1, key2 … (+N more)`（最多列 6 个 key）。
外层标题由 "{n} evolution matches" 改为 "{n} credible evolution matches"，n 按 `is_credible` 计。

理由就是第 2 节的实测：`memory recall matching` 的 3 条结果全部是"单词恰好出现在正文里"。

### 7.3 预算形态（R3）

| 参数 | 旧 | 新 | 依据 |
|---|---|---|---|
| `MEMORY_HINT_ITEM_CHARS` | 80 | 48 | 真库标题均长 56.7 字符，80 时两条就占满 |
| 头部 | `MEMORY (confidence-ranked; verify before relying`（48） | `MEMORY (matched, verify before relying`（29） | 头部每 1 字符都从 200 里扣 |

200 字符下现在能放 **3 条**而不是 1–2 条（`the_hint_stays_within_the_budget` 断言 2–4 条）。

### 7.4 两条没有采纳的建议

- **"渲 key + 标题"**：现有一组测试显式钉住"只渲标题、不打印 key"（`!hint.text.contains("build-tag")`）。hint 直接拼在用户消息前，机器 key 读起来像噪音，所以只缩短条目长度、不换渲染形态。
- **用 IDF 稀有度提升弱命中的可信度**：在 85 条的小语料里几乎每个词都"稀有"——`memory` 只出现在 2 个条目里，却正是那条噪音的来源——提升规则会把刚折叠掉的噪音重新升成 credible。语料规模上去后值得重估。

验证：`cargo test --lib` → **697 passed / 0 failed**；召回基线仍是 english 4/4 / chinese 3/4，未回退。

**未改动**（阶段 4 已完成，见第 9 节）：笔记缓存（R8）、多轮查询（R9）、hint 的 IDF 关键词选择（R10）。

## 8. 阶段 3 落地（跨语言别名桥）

### 8.1 做法

`TERM_GROUPS`（约 60 组领域词汇，中英对照）+ `term_aliases()`（`OnceLock` 建一次双向索引）。
`tokenize_multi` 里每个原始词先过 `push_token`，再把它在本组内的等价词各过一遍：

- 扩展发生在**词干化之前**，所以表里只写基础形（`score`，不写 `scoring`）；`scoring` 由 Snowball
  归一到 `score` 后与中文别名 `打分` 自然相遇。
- 索引侧与查询侧共用同一条路径、对称扩展——不是"翻译查询"，而是让两种词表落进同一个空间。
- 别名同样受停用词、长度下限与 2 字符白名单约束：`push_token` 是唯一的切分规则，不能有第二份。
- `every_term_belongs_to_one_group`：一个词若出现在两组里，会把两组词表悄悄焊在一起，测试直接拒绝。

### 8.2 效果（基线夹具实测）

| | english | chinese |
|---|---|---|
| 阶段 2 后 | 4/4 | **3/4** |
| 阶段 3 后 | 4/4 | **4/4** |

唯一漏项 `停止之后计划会不会清空 → stop-clears-todo-plan` 现在经由 `停止`/`stop`、`计划`/`plan`、
`清空`/`clear` 命中。新增两条方向测试：中文提问命中英文 slug key
（`a_chinese_question_reaches_an_english_keyed_entry`）、英文提问命中中文标题
（`an_english_question_reaches_a_chinese_title`）。

对 `repo` 笔记同样生效：笔记标题 100% 是英文 slug，此前中文查询只能落到正文 tier，现在能命中标题层。

### 8.3 代价与风险

- 词表变长 → `doc_len` 与 `df` 增大，通用词 idf 下降（方向正确：概念越普遍越不区分）。
- 一个 `db` 现在同时产出 `db`/`database`/`数据库`，`two_letter_technical_tokens_are_indexed`
  因此从"等值"断言改为"包含"断言。
- 只扩展领域词汇；错误配对会**双向**放大，所以表里不放 `thing`/`stuff` 这类大词。以后若出现误召回，
  正确的修法是删配对，不是加启发式。

验证：`cargo test --lib` → **700 passed / 0 failed**（新增 3 条测试）。
`docs/agents/architecture.md` 已同步：hint 的证据排序、`TERM_GROUPS` 双语扩展、search 弱命中折叠、
条目 48 字符上限。

## 9. 阶段 4 落地（笔记缓存 / 追问继承 / 关键词按 IDF 选）

### 9.1 笔记缓存（R8）

`scan_entries` 一直按 `(mtime, len)` 缓存热条目，笔记没有：每条用户消息都要重读、重切分、重分词
135 个文件——这是请求路径上唯一无上限的开销，而笔记数量已经超过热条目。

新增 `note_cache` + `cached_scope_note` / `prune_note_cache`，与 `scan_entries` 同一套身份校验与
清理规则：已删除或清空的笔记不再应答，其他工作区的缓存不会被误清。测试
`note_views_are_reused_until_the_file_changes` 用 `Arc::ptr_eq` 固定「复用」与「文件变了就重解析」
两个方向。

### 9.2 追问继承上下文（R9）

`hint_query(current, previous)`：当前消息的关键词少于 2 个（「继续」「把它改一下」）时，把上一条
**用户**消息折进来；真正的提问保持自己的关键词，不继承旧话题。

`previous_user_text` 只取 `role == "user"`、跳过最新那条，因此既不会取到助手消息，也不会把当前
消息重复算一次；hint 本身只存在于请求副本里、从不进入历史，所以不存在层层累积。

### 9.3 关键词按 IDF 选（R10）

`hint_keywords` 不再按字符长度截断（返回类型仍是 `HashSet`，`search` 路径行为不变）；新增
`pick_hint_keywords`：只在超过 32 个关键词时才做一次候选集上的文档频率统计，按 idf 取最稀有的
32 个。`df = 0`（任何候选都不含）的词直接丢弃——否则它们在 idf 上「最稀有」会排在最前，却永远
匹配不到任何东西。

验证：`cargo test --lib` → **704 passed / 0 failed**（新增 4 条测试）。

评审提出的 **R1–R12 至此全部落地或已给出结论**。仍未采纳的两项（用 IDF 稀有度提升弱命中、
hint 渲染 key）记录在第 7 节；把 200 字符预算提高仍是一个待定的产品选择。
