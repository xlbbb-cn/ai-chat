# 思考深度目录化：需求、计划与进度

> 状态：**已完成，待提交**（2026-12-11）。改动全部在工作区，尚未提交。
> 最后一次核实：主 crate `cargo check` 无警告；思考深度相关测试 42 个全部通过（`llm_client` 12、`model_metadata` 8、`config` 22）；前端 `tsc --noEmit` 0 错误、`vite build` 成功。
> 另修复 `util::tests::walk_files_honours_depth_skip_and_sorts`（断言写死了 `/`，在 Windows 上失败，现 `util::tests` 4 个全过）；隐私政策已改为「目录随应用内置、不查询外部服务」。

## 一、需求

按时间顺序，每一次都调整了方向：

| # | 需求 | 来源 |
|---|---|---|---|
| 1 | 对照 DeepSeek、GLM、Kimi、千问、MiniMax 的官方文档，检查思考程度与思考正文是否符合规范 | 最初 |
| 2 | 思考程度按厂商适配，不写死在后端，改由 `scripts/gen-model-meta.py` 生成的目录驱动 | 第二轮 |
| 3 | `model_metadata.rs` 使用 `src-tauri/gen/llm_meta/model-meta.json`，不再联网 | 第三轮 |
| 4 | 范围：能力标记和思考档位**全部**改读该文件；接受模型覆盖从约 1000 降到 474 | 你的选择 |
| 5 | 分发方式：目录 JSON 随安装包，作为数据文件释放到 app data 目录 | 第四轮 |
| 6 | 目录字段尽可能多用上 | 第四轮 |
| 7 | **一切以目录为准**：目录与官方文档不一致之处，由你更新目录解决；后端不保留按厂商的特例 | 第四轮 |
| 8 | 分发方式改回**编译时嵌入**（`include_str!`），不再释放到 app data；`model-catalog` crate 删除 | 第五轮，覆盖第 5 项 |

## 二、最终方案

- **数据源**：`src-tauri/gen/llm_meta/model-meta.json`（OpenRouter 生成，474 个模型）。运行时**不联网**。
- **分发**：编译时 `include_str!` 嵌入（`model_metadata.rs:24`）。目录更新后需要重新构建。此前「随安装包释放到 app data」的决定已被第 8 项覆盖，`bundle.resources` 已去掉。
- **后端**：思考档位只从目录取。目录没有的模型，原样发送用户选择的档位（旧拼写归一化后发送）。
- **前端**：思考深度下拉对不可关闭的模型禁用「关闭」选项，并提示原因。其余档位不做限制，因为后端的换算规则会把它们映射到模型支持的档位。
- **`model-catalog` crate**：已删除，连同 `pages.yml` 里生成联网目录的 CI 步骤和每周定时任务。

### 档位换算规则（通用，不含厂商名）

| 用户选择 | 觢则 |
|---|---|
| 模型在目录里且列出了档位 | 按该模型的列表换算（见下） |
| 模型不在目录里，或目录没有档位 | 只做拼写归一化：`minimal`→`low`、`xhigh`→`max`；`low/medium/high/max/none` 原样发送 |
| 关闭 | 目录列出 `none` 才发送 `none`；模型 `mandatory=true`（不可关闭）则不发 |
| 低 / 中 / 高 / 最高 | 模型列出了该档位就原样发送 |
| 低（模型没有） | 取模型列出的最低档（**不会**变成关闭） |
| 中（模型没有） | 向上取「高」；没有「高」则取不低于「中」的最低档 |
| 最高（模型没有） | 取模型列出的最高档 |
| 用户拼写与档位同级 | 原样发送用户的拼写（模型同时列出 `low` 和 `minimal` 时，选哪个发哪个） |

其它规则：

- 同一个规范化名字下有多个模型 ID 时（如带 `:batch`、日期后缀的变体），取**档位列表最完整**的条目。
- `reasoning.mode` 为 `toggle` 的模型只发开关，不发档位。

### 仍然按厂商名判断的两处（目录里没有对应信息）

| 厂商 | 处理 | 依据 |
|---|---|---|
| Qwen | 面向 Qwen 的请求额外发送 `enable_thinking: true/false` | 官方文档 |
| Kimi | `max_tokens` 不低于 16000；不发送 `temperature` | 官方文档 |

## 三、目录字段的映射

`model-meta.json` 的字段 → 应用内 `ModelMetadata`：

| 目录字段 | 应用字段 | 状态 |
|---|---|---|
| `id` | `model_name`（规范化后）、`model_label`（显示名） | 已映射 |
| `vendor` | `vendor` | 已映射 |
| `modalities.input/output` | `supports_vision`、`supports_files`、`supports_audio`、`supports_video` | 已映射 |
| `context_length`、`max_output_tokens` | 同名 | 已映射 |
| `reasoning.supported` | `supports_reasoning` | 已映射 |
| `reasoning.efforts` | `reasoning_efforts` | 已映射，用于档位换算 |
| `reasoning.mandatory` | `reasoning_mandatory` | 已映射，用于「关闭」 |
| `reasoning.mode` | `reasoning_mode` | 已映射，用于 `toggle` 类模型 |
| `reasoning.default_enabled`、`default_effort` | 同名 | 已映射，**前端尚未使用** |
| `pricing` | `pricing` | 已映射，**前端尚未使用** |
| `release_date`、`knowledge_cutoff` | 同名 | 已映射，**前端尚未使用** |
| `description`、`open_weights`、`source` | `description`、`open_weights`、`sources` | 已映射 |

未映射：`model_name`（目录里的显示名已用作 `model_label`，不重复）。

## 四、进度

### 已完成（均按磁盘核实）

| 项 | 位置 | 验证 |
|---|---|---|
| 模型目录结构扩展到上表全部字段；编译时嵌入与解析，同键取最全条目 | `src-tauri/src/model_metadata.rs` | 8 个测试通过 |
| 档位换算改为目录驱动；删除厂商映射表和硬编码的「不可关闭」名单 | `src-tauri/src/llm_client.rs` | 12 个测试通过 |
| 修复两个真实问题：缺「低」时换算可能变成关闭；模型同时有 `low` 和 `minimal` 时总是发 `low` | `llm_client.rs` 的 `adapt_to_catalog` | 测试覆盖 |
| 数据文件纳入 git | `src-tauri/gen/llm_meta/model-meta.json`、`README.md` | 已暂存 |
| 生成脚本输出路径与说明一致 | `scripts/gen-model-meta.py` | 脚本可用 |
| 前端类型同步；同名条目取最全；下拉对不可关闭的模型禁用「关闭」并提示 | `src/types/models.ts`、`src/utils/modelMetadata.ts`、`App.tsx`、i18n | `tsc`、`vite build` 通过 |
| 删除 `model-catalog` crate 及其 CI 步骤 | `Cargo.toml`、`Cargo.lock`、`.github/workflows/pages.yml` | `cargo check` 通过 |
| 文档同步（AGENTS、架构、wiki 中英文、config.example） | 见提交 | — |

### 遗留

| # | 项 | 说明 |
|---|---|---|
| 1 | **尚未提交** | 全部改动在工作区。建议分两个提交：思考深度目录化（含数据文件与文档），删除 `model-catalog` |
| 2 | **隐私政策页面需要重新发布** | `docs/site/privacy-policy.html` 中英文两处已改为「目录随应用内置，不查询外部服务」，生效日期改为 2026-12-11；推送到 `main` 后 `pages.yml` 会自动部署 |
| 3 | **目录数据与官方文档不一致** | `kimi-k3`、`kimi-k3.1-pro` 在目录里可关闭（含 `none`、`mandatory=false`），官方文档写「始终开启」。按「一切以目录为准」，代码遵循目录；若文档才是对的，Kimi 上选「关闭」会返回 400，届时更新目录 |
| 4 | **DeepSeek 旧条目档位不全** | `deepseek-v4-pro`、`deepseek-v4-flash` 为 `high,none,xhigh`，缺 `low` 和 `max`；日期后缀的条目完整。代码取最全条目，不受影响；目录本身可更新 |

## 五、需要你知道的情况

1. **模型覆盖减少**：能力标记的模型数从约 1000 降到 474。不在目录里的模型，前端不再显示能力标记。
2. **目录更新需要重新构建**：分发方式是编译时嵌入，目录数据更新后要重新发版才生效。
3. **`default_effort`、`pricing`、`release_date`、`knowledge_cutoff` 已映射但界面未用**：这些字段目前只存在于类型和后端结构里。
4. **没有在运行中的应用里实际查看下拉**：前端只做了 `tsc` 和 `vite build`，禁用选项的界面效果没有人工确认。

## 六、下一步

1. 提交（见下方提交计划）。
2. 隐私政策页面随推送自动发布，无需手动操作。
3. 目录数据（Kimi、DeepSeek）由你在方便时重新生成。

### 提交计划

建议分成两个提交，便于以后回溯：

1. **思考深度目录化**：`model_metadata.rs`、`llm_client.rs`、`src-tauri/gen/`、前端类型与下拉、`gen-model-meta.py`、`.gitignore`、文档与隐私政策、`util.rs` 的测试修复。
2. **删除 `model-catalog`**：`Cargo.toml`、`Cargo.lock`、`pages.yml`、crate 目录的删除，以及 `AGENTS.md`、`architecture.md`、`modules.md` 中对应的段落。
