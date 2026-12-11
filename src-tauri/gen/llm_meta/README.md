# Model metadata

`model-meta.json` is **generated** — do not hand-edit it. Regenerate with:

```
python scripts/gen-model-meta.py
```

| Field | Meaning | OpenRouter | models.dev (fallback) |
|---|---|---|---|
| `id` | Model id as sent to the API | `id` | `canonical_model_id` |
| `model_name` | Display name | `name` | `name` |
| `vendor` | Id prefix (`anthropic`, `openai`, …) | `id` prefix | provider key |
| `context_length` | Context window in tokens | `context_length` | `limit.context` |
| `max_output_tokens` | Max completion tokens | `top_provider.max_completion_tokens` | `limit.output` |
| `modalities` | `{input, output}` — `text`, `image`, `file`/`pdf`, `audio`, `video` | `architecture.*_modalities` | `modalities.*` |
| `reasoning.supported` | Whether the model can think | | |
| `reasoning.mode` | `effort` \| `budget_tokens` \| `toggle` \| `none` | `supported_efforts` → effort; `reasoning` param → toggle | `reasoning_options[].type` |
| `reasoning.mandatory` | `true` = thinking cannot be turned off | `reasoning.mandatory` | — |
| `reasoning.default_enabled` | Thinking is on unless disabled | `reasoning.default_enabled` | `true` when supported |
| `reasoning.default_effort` | Effort used when none is given | `reasoning.default_effort` | — |
| `reasoning.efforts` | **思考深度取值** — allowed effort levels | `supported_efforts` | `reasoning_options[type=effort].values` |
| `supports_tools` / `supports_vision` / `supports_files` / `supports_audio` | Derived from `supported_parameters` / input modalities | | |
| `open_weights` | Open-weight model | `is_open_weight` | `open_weights` |
| `knowledge_cutoff` | Knowledge cutoff | `knowledge_cutoff` | `knowledge` |
| `release_date` | `YYYY-MM-DD` | `created` (unix) | `release_date` |
| `pricing` | USD per 1M tokens: `input`, `output`, `cache_read` | per-token × 1e6 | already per million |
| `description` | Vendor description | | |
| `source` | Which catalogue produced the row | | |

Options: `-o PATH` (default `src-tauri/gen/llm_meta/model-meta.json`), `--format ts` (also writes a typed `ModelMeta[]` `.ts` twin), `--provider NAME`, `--fields a,b,c`, `--indent N`, `--source {auto,openrouter,modelsdev}`, `--offline snap.json` (no network).
