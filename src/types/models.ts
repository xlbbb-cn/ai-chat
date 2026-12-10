import type {
  AppConfig,
} from "./config";

/**
 * Capability metadata for one model, merged from three public catalogues —
 * [`models.dev`](https://models.dev/api.json),
 * [`OpenRouter`](https://openrouter.ai/api/v1/models) and
 * [`basellm/llm-metadata`](https://github.com/basellm/llm-metadata) (in that
 * priority order, so models.dev supplies the numbers) — by
 * `fetch_model_metadata`, and — once matched — persisted per remote model id in
 * {@link AppConfig.model_metadata}.
 *
 * `model_name` is the catalogue entry the model was matched to, stored
 * normalised (lowercase, flattened — see `normalizeModelName` in
 * `src/utils/modelMetadata.ts`), so it is not necessarily identical to the
 * remote model id; `match_score` records how close the two names were
 * (1 = identical after normalisation). Mirrors the Rust `ModelMetadata` struct
 * in `src-tauri/src/model_metadata.rs`.
 */
export interface ModelMetadata {
  model_name: string;
  vendor?: string;
  description?: string;
  /**
   * Raw llm-metadata tags, e.g. `["Tools", "Reasoning", "1M"]`. Only that feed
   * publishes tags, so an entry known to the other two starts empty and is
   * filled from there.
   */
  tags?: string[];
  /** Context window in tokens (`limit.context`, `context_length`, size tag). */
  context_length?: number;
  /**
   * Largest completion the model accepts, when a source reports one
   * (`limit.output` on models.dev, `max_completion_tokens` on OpenRouter).
   */
  max_output_tokens?: number;
  supports_tools?: boolean;
  /** "Thinking" / chain-of-thought models. */
  supports_reasoning?: boolean;
  supports_vision?: boolean;
  supports_files?: boolean;
  supports_audio?: boolean;
  open_weights?: boolean;
  deprecated?: boolean;
  /**
   * Catalogues that contributed to this entry, in priority order:
   * `models.dev`, `openrouter`, `llm-metadata`.
   */
  sources?: string[];
  /** 0–1 name similarity; only present on persisted (matched) entries. */
  match_score?: number;
}
