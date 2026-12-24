import type {
  AppConfig,
} from "./config";

/** What a million tokens cost, in USD. */
export interface ModelPricing {
  input?: number;
  output?: number;
  cache_read?: number;
}

/**
 * Capability metadata for one model, from the generated catalogue
 * `src-tauri/llm_meta/model-meta.json` (built by
 * `scripts/gen-model-meta.py` from OpenRouter's public model list and
 * embedded in the binary — the app makes no network request for it).
 * Returned by `fetch_model_metadata` and, once matched, persisted per remote
 * model id in {@link AppConfig.model_metadata}.
 *
 * `model_name` is the catalogue entry the model was matched to, stored
 * normalised (lowercase, flattened — see `normalizeModelName` in
 * `src/utils/modelMetadata.ts`), so it is not necessarily identical to the
 * remote model id; `match_score` records how close the two names were
 * (1 = identical after normalisation). Mirrors the Rust `ModelMetadata` struct
 * in `src-tauri/src/providers/model_metadata.rs`.
 */
export interface ModelMetadata {
  model_name: string;
  /** Display name, e.g. `DeepSeek V4 Pro`. */
  model_label?: string;
  vendor?: string;
  description?: string;
  /**
   * Always empty: the catalogue publishes no tags. The field stays because
   * older configuration files carry entries that had some.
   */
  tags?: string[];
  /** Context window in tokens. */
  context_length?: number;
  /** Largest completion the model accepts, when reported. */
  max_output_tokens?: number;
  supports_tools?: boolean;
  /** "Thinking" / chain-of-thought models. */
  supports_reasoning?: boolean;
  /**
   * Reasoning depths the provider accepts as `reasoning_effort`, e.g.
   * `["low", "medium", "high"]`. Empty when the model takes none. The
   * thinking-depth control lists exactly these (see `reasoningDepthSupport`
   * in `src/utils/modelMetadata.ts`); the backend adapts the user's choice
   * against the same list before sending (`adapt_to_catalog`).
   */
  reasoning_efforts?: string[];
  /**
   * `effort` (a depth is chosen), `budget_tokens` (a token budget is chosen),
   * `toggle` (on or off only) or `none`.
   */
  reasoning_mode?: string;
  /** Thinking cannot be switched off: "Off" is not offered for the model. */
  reasoning_mandatory?: boolean;
  /** Thinking is on unless the request says otherwise. */
  reasoning_default_enabled?: boolean;
  /** Depth the provider applies when the request names none. */
  reasoning_default_effort?: string;
  supports_vision?: boolean;
  supports_files?: boolean;
  supports_audio?: boolean;
  supports_video?: boolean;
  open_weights?: boolean;
  deprecated?: boolean;
  /** Catalogue that produced the entry (`openrouter`); older files list more. */
  sources?: string[];
  /** 0–1 name similarity; only present on persisted (matched) entries. */
  match_score?: number;
  pricing?: ModelPricing;
  /** `YYYY-MM-DD`, when the provider states one. */
  release_date?: string;
  /** `YYYY-MM` or `YYYY-MM-DD`, when the provider states one. */
  knowledge_cutoff?: string;
}
