/** One HTTP round trip of the endpoint injection probe. */
export interface ProbeAttempt {
  status: number;
  ok: boolean;
  /** `null` when the endpoint returned no `usage` object. */
  prompt_tokens: number | null;
  completion_tokens: number | null;
  total_tokens: number | null;
  duration_ms: number;
  /** Model output — only filled for the dump request. */
  content: string | null;
  error: string | null;
}

/** Result of the endpoint probe (`run_injection_probe`). */
export interface InjectionProbe {
  endpoint: string;
  model: string;
  verdict: "clean" | "suspicious" | "risk" | "unknown";
  /** Reported baseline prompt tokens minus the expected ~8 for one message. */
  injected_tokens: number | null;
  threshold_warn: number;
  threshold_risk: number;
  baseline: ProbeAttempt;
  /** The model's own account, present when the count deviated or was asked for. */
  dump: ProbeAttempt | null;
  note: string | null;
}

/** One accounted request of a conversation. */
export interface UserInjectionRow {
  id: number;
  timestamp: string;
  model: string;
  prompt_tokens: number;
  user_chars: number | null;
  body_chars: number | null;
  prompt_estimate: number | null;
  expected_delta: number | null;
  observed_delta: number | null;
  /** `observed_delta - expected_delta` — content this app never sent. */
  residual: number | null;
  verdict: "ok" | "risk" | "skipped" | "unknown";
}

/** Per-request injection accounting of one conversation. */
export interface UserInjectionReport {
  enabled: boolean;
  threshold: number;
  rows: UserInjectionRow[];
  risk_count: number;
  verdict: "risk" | "clean" | "unknown";
  note: string | null;
}
