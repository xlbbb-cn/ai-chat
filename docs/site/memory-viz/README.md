# 自进化 × 记忆系统 · 可视化

一个单页 HTML + Three.js（WebGL）页面，用**本工作区真实记忆库**的数据，把「它如何工作 / 如何存记忆 / 如何想起 / 如何进化」画成立体点阵并做过场。

站点位置：`docs/site/memory-viz/`（随 `docs/site/` 一起发布到 GitHub Pages，`pages.yml` 不改），线上地址 <https://xlbbb-cn.github.io/ai-chat/memory-viz/index.html>；入口在 Wiki 页「记忆、待办与定时器」的 [可交互可视化](../wiki/memory-todos-and-timers.html) 一节（源：`docs/wiki/zh/memory-todos-and-timers.md`）。

## 打开

双击 `docs/site/memory-viz/index.html` 即可（`file://` 直接可用，不需要服务器、不需要联网）。

| 文件 | 作用 |
|---|---|
| `index.html` | 页面骨架 + 样式（HUD 面板、舞台按钮、图例、tooltip） |
| `app.js` | 3D 场景 + 四个阶段 + 召回打分复算 + 进化示意动画 |
| `store.js` | 真实数据：`window.__STORE__`（298 条 evolution / 191 条 repo / 7 条 user、100 条 trace、pass log、63 组 TERM_GROUPS、9 个技能） |
| `three.bundle.js` | three 0.187 的 IIFE 打包（本地，无 CDN） |

## 四个阶段（底部按钮 / 键盘 1–4 / 空格自动巡演）

1. **① 工作循环** — 记忆在请求路径上的位置：hint 只是一条 ≤200 字符的单行「指针」，前缀到最新一条用户消息；正文由 `memory search/get` 按需取。真实数字：100 条轨迹、平均每轮注入 58.1 条、平均 56.0 步；三条硬规则（只读、无题消息回看最近 3 条、`confidence ≤ 2` 不进候选）。
2. **② 存储** — 三层作用域（session 内存 / user / repo 文件型 / evolution 可算分）+ 一份 frontmatter（`format_version/kind/tags/importance/confidence/contradictions/evidence/uses/pinned/source/*_at`），以及 kind、confidence、importance 的真实分布。点阵里**点越大 = importance 越高，越亮 = confidence 越高**，鼠标悬停看条目。
3. **③ 召回** — 管道：分词 → 63 组 TERM_GROUPS 双语别名桥（索引侧与查询侧同时展开）→ 三级匹配（title=3 / tag=2 / body=1，正文命中需 ≥2 个不同关键词）→ `tier×12 + min(hits,4)×4 + phrase?8 + confidence` → 200 字符预算裁剪 → 单行 `MEMORY (matched, verify before relying, +N more): …`。面板里可以输入任意查询，在真实候选池（`confidence > 2`）上复算，提示环上的亮点就是真正进了预算的那几条。
4. **④ 进化** — 维护回合：只开 `memory` / `file_actions` / `skill_merge` 三个工具，100 轮 / 300 次调用 / 15 分钟墙钟上限；每轮配额 10→4、40→15、10→4、10→4 随 pass 数退火 + 1 个 `exploration` 槽；信任校准（plain re-add → confidence+1；`conflict:true` → 删除被推翻记录并以 c2 重存）；`consolidate plan → apply` 归档成技能；`passes.jsonl` 是审计行。金色维护环每 1–2 秒撵走一个条目：合并重复 / 从核心长出新条目 / 冲突条目闪红消失后以 c2 重生（**示意动画**，真实数值在面板里）。

## 数据是真的，动画是示意

- 面板里出现的每个计数、分布、轨迹样本、审计行都由 `.data/scripts/memory-viz-data.cjs` 从 `.data/memory/**`、`.data/evolution/trace/*.json`、`.data/evolution/passes.jsonl`、`.data/skills/*/skill.md` 以及 `src-tauri/src/tools/memory/entry.rs` 的 `TERM_GROUPS` 直接抽取。
- ③ 的复算是**浏览器内的近似**：没有 jieba / Snowball，中文按词表最长匹配 + 二元组兜底、英文用轻量词干；公式、层级、200 字符预算规则与 `src-tauri/src/tools/memory/hint.rs` 一致。
- ④ 的粒子动画只表示「合并 / 新增 / 冲突重存」这三种动作的形态，不是逐条回放真实 pass。

## 重新生成数据

```powershell
node ./.data/scripts/memory-viz-data.cjs
```

重写 `store.js`（页面刷新即生效）。重建 three 包（一般不需要）：

```powershell
node -e "require('esbuild').build({entryPoints:['.data/tmp/three-entry.js'],bundle:true,minify:true,format:'iife',outfile:'docs/site/memory-viz/three.bundle.js',target:'es2020'})"
```

（`.data/tmp/three-entry.js` 只有一行：`import * as THREE from 'three'; window.THREE = THREE;`）

## 依据的源码

- `src-tauri/src/tools/memory/hint.rs` — `MEMORY_HINT_BUDGET_CHARS = 200`、`MEMORY_HINT_ITEM_CHARS = 48`、`HINT_TIER_SCORE/HIT_SCORE/PHRASE_SCORE = 12/4/8`、`HINT_HIT_SCORE_CAP = 4`、`render_hint` / `hint_header` / `hint_query`（`HINT_QUERY_MAX_HISTORY = 3`）
- `src-tauri/src/tools/memory/entry.rs` — `TERM_GROUPS`、`tokenize` / `tokenize_multi`（jieba + Snowball + 停用词 + 别名展开）
- `src-tauri/src/tools/memory/handler.rs` — `LOW_TRUST_CONFIDENCE = 2`
- `src-tauri/src/tools/memory/write.rs`、`consolidate.rs` — upsert / merge / 归档成技能
- `src-tauri/src/evolution_maintenance.rs` — 维护回合的工具白名单、天花板、退火配额、`passes.jsonl`
