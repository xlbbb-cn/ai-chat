import { useCallback, useEffect, useRef, useState } from "react";
import { getUserInjectionReport, runInjectionProbe } from "../api";
import type {
  AppConfig,
  InjectionProbe,
  SecurityConfig,
  UserInjectionReport,
} from "../types";
import { useI18n } from "../i18n";
import { FontAwesomeIcon, faSpinner } from "../icons";
import "./SecurityCheckCard.css";

/** What one probe costs when the count is clean: `hello` is a single token and
 * an OpenAI chat template wraps it in a few more. Mirrors `security.rs`. */
const EXPECTED_BASELINE = 8;

/** The last probe result survives closing Settings. It is a diagnostic, not
 * configuration: nothing here is written into `config.json`. */
const STORAGE_KEY = "security-probe-v1";

interface StoredProbe {
  probe: InjectionProbe;
  checkedAt: string;
}

interface Props {
  config: AppConfig;
  onChange: (next: AppConfig) => void;
  /** The conversation whose accounting is shown; `undefined` = no chat open. */
  sessionId?: string;
}

function readStoredProbe(): StoredProbe | null {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as StoredProbe;
    return parsed?.probe ? parsed : null;
  } catch {
    return null;
  }
}

/** `2026-12-05 03:12:44` (SQLite UTC) → `03:12:44`; unparseable stays whole. */
function clockOf(timestamp: string): string {
  const time = timestamp.slice(11, 19);
  return time.length === 8 ? time : timestamp;
}

function signed(value: number | null): string {
  if (value === null) return "—";
  return value > 0 ? `+${value}` : String(value);
}

/** Endpoint the probe would hit for the current form, without trailing slash. */
function endpointOf(config: AppConfig): string {
  return `${config.api_base_url.trim().replace(/\/+$/, "")}/chat/completions`;
}

export function SecurityCheckCard({ config, onChange, sessionId }: Props) {
  const { t } = useI18n();
  const security: SecurityConfig = config.security ?? {};
  const accountingEnabled = security.user_injection_check !== false;
  const threshold = security.user_injection_threshold ?? 256;

  const patchSecurity = (patch: Partial<SecurityConfig>) => {
    onChange({ ...config, security: { ...security, ...patch } });
  };

  const [stored, setStored] = useState<StoredProbe | null>(() => readStoredProbe());
  const [probeBusy, setProbeBusy] = useState(false);
  const [probeError, setProbeError] = useState<string | null>(null);

  const runProbe = async (includeDump: boolean) => {
    setProbeBusy(true);
    setProbeError(null);
    try {
      const probe = await runInjectionProbe({
        apiBaseUrl: config.api_base_url,
        apiKey: config.api_key,
        model: config.model,
        customHeaders: config.custom_headers,
        includeDump,
      });
      const next: StoredProbe = { probe, checkedAt: new Date().toISOString() };
      setStored(next);
      try {
        localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
      } catch {
        // A diagnostic that cannot be cached is still a valid result.
      }
    } catch (err) {
      setProbeError(String(err));
    } finally {
      setProbeBusy(false);
    }
  };

  const [report, setReport] = useState<UserInjectionReport | null>(null);
  const [reportBusy, setReportBusy] = useState(false);
  const [reportError, setReportError] = useState<string | null>(null);

  const thresholdRef = useRef(threshold);
  thresholdRef.current = threshold;

  const loadReport = useCallback(async () => {
    if (!sessionId) {
      setReport(null);
      return;
    }
    setReportBusy(true);
    setReportError(null);
    try {
      setReport(
        await getUserInjectionReport(sessionId, {
          limit: 20,
          // Read through a ref so typing a threshold does not fire a query per
          // keystroke; the refresh button (and opening the panel) re-reads it.
          threshold: thresholdRef.current,
        }),
      );
    } catch (err) {
      setReportError(String(err));
    } finally {
      setReportBusy(false);
    }
  }, [sessionId]);

  useEffect(() => {
    void loadReport();
  }, [loadReport]);

  const probe = stored?.probe ?? null;
  const baseline = probe?.baseline ?? null;
  const dump = probe?.dump ?? null;
  const stale =
    probe !== null && (probe.endpoint !== endpointOf(config) || probe.model !== config.model);

  const verdictClass =
    probe?.verdict === "risk"
      ? "risk"
      : probe?.verdict === "suspicious"
        ? "suspicious"
        : probe?.verdict === "clean"
          ? "clean"
          : "unknown";

  const verdictText = (() => {
    if (!probe) return "";
    switch (probe.verdict) {
      case "clean":
        return t("settings.security.probeClean");
      case "suspicious":
        return t("settings.security.probeSuspicious", {
          tokens: signed(probe.injected_tokens),
        });
      case "risk":
        return t("settings.security.probeRisk", {
          tokens: signed(probe.injected_tokens),
        });
      default:
        return probe.baseline.error
          ? t("settings.security.probeUnknown", { error: probe.baseline.error })
          : t("settings.security.probeNoUsage");
    }
  })();

  const comparedCount =
    report?.rows.filter((row) => row.verdict === "ok" || row.verdict === "risk").length ?? 0;

  return (
    <div className="settings-security">
      <div className="settings-security-block">
        <div className="settings-security-head">
          <h4>{t("settings.security.probeTitle")}</h4>
          <button
            type="button"
            className="settings-btn settings-btn-tinted"
            onClick={() => void runProbe(false)}
            disabled={probeBusy}
            aria-busy={probeBusy}
          >
            {probeBusy && <FontAwesomeIcon icon={faSpinner} spin aria-hidden="true" />}
            {probeBusy ? t("settings.security.probeRunning") : t("settings.security.probeRun")}
          </button>
        </div>
        <p className="settings-field-hint">
          {t("settings.security.probeHint", { expected: EXPECTED_BASELINE })}
        </p>

        {probeError && <div className="settings-error">{probeError}</div>}

        {probe && baseline && (
          <>
            {stale && (
              <small className="settings-field-hint settings-warning">
                {t("settings.security.probeStale", {
                  endpoint: probe.endpoint,
                  model: probe.model,
                })}
              </small>
            )}

            <div className="settings-security-metrics">
              <span>
                <small>{t("settings.security.probeBaseline")}</small>
                <strong>{baseline.prompt_tokens ?? "—"}</strong>
              </span>
              <span>
                <small>{t("settings.security.probeExpected")}</small>
                <strong>{EXPECTED_BASELINE}</strong>
              </span>
              <span>
                <small>{t("settings.security.probeInjected")}</small>
                <strong>{signed(probe.injected_tokens)}</strong>
              </span>
            </div>

            <div className={`settings-security-verdict ${verdictClass}`}>{verdictText}</div>

            <small className="settings-field-hint">
              {t("settings.security.probeStatus", {
                status: baseline.status,
                ms: baseline.duration_ms,
              })}
            </small>

            {probe.note && (
              <small className="settings-field-hint settings-warning">
                {t("settings.security.probeRetryNote")}
              </small>
            )}

            {!dump && (
              <div>
                <button
                  type="button"
                  className="settings-btn"
                  onClick={() => void runProbe(true)}
                  disabled={probeBusy}
                >
                  {t("settings.security.probeShowDump")}
                </button>
              </div>
            )}

            {dump && (
              <div className="settings-security-dump">
                <strong>{t("settings.security.probeDumpTitle")}</strong>
                <small className="settings-field-hint">
                  {t("settings.security.probeDumpHint")}
                </small>
                {dump.content?.trim() ? (
                  <pre>{dump.content}</pre>
                ) : dump.error ? (
                  <small className="settings-field-hint settings-warning">
                    {t("settings.security.probeDumpFailed", { error: dump.error })}
                  </small>
                ) : (
                  <small className="settings-field-hint">
                    {t("settings.security.probeDumpEmpty")}
                  </small>
                )}
              </div>
            )}

            <small className="settings-field-hint">{t("settings.security.probeNote")}</small>
          </>
        )}
      </div>

      <div className="settings-security-block">
        <h4>{t("settings.security.accountTitle")}</h4>
        <p className="settings-field-hint">{t("settings.security.accountHint")}</p>

        <label className="settings-checkbox">
          <input
            type="checkbox"
            checked={accountingEnabled}
            onChange={(e) => patchSecurity({ user_injection_check: e.target.checked })}
          />
          <div className="settings-checkbox-copy">
            <span>{t("settings.security.accountEnable")}</span>
            <small>{t("settings.security.accountEnableHint")}</small>
          </div>
        </label>

        <div className="settings-field-grid">
          <label className="settings-field-row settings-field-row-stacked">
            <span className="settings-field-label">
              {t("settings.security.accountThreshold")}
            </span>
            <input
              type="number"
              min={8}
              max={100000}
              step={8}
              value={threshold}
              disabled={!accountingEnabled}
              onChange={(e) => {
                const raw = Math.round(Number(e.target.value));
                patchSecurity({
                  user_injection_threshold:
                    Number.isFinite(raw) && raw > 0 ? raw : undefined,
                });
              }}
            />
            <small className="settings-field-hint">
              {t("settings.security.accountThresholdHint")}
            </small>
          </label>

          <div className="settings-field-row settings-field-row-stacked">
            <span className="settings-field-label">&nbsp;</span>
            <button
              type="button"
              className="settings-btn"
              onClick={() => void loadReport()}
              disabled={!sessionId || reportBusy}
              aria-busy={reportBusy}
            >
              {reportBusy && <FontAwesomeIcon icon={faSpinner} spin aria-hidden="true" />}
              {t("settings.security.accountRefresh")}
            </button>
          </div>
        </div>

        {!sessionId ? (
          <small className="settings-field-hint">
            {t("settings.security.accountNoSession")}
          </small>
        ) : (
          <>
            {!accountingEnabled && (
              <small className="settings-field-hint settings-warning">
                {t("settings.security.accountDisabled")}
              </small>
            )}
            {reportError && <div className="settings-error">{reportError}</div>}

            {report && report.rows.length > 0 && (
              <>
                <div
                  className={`settings-security-verdict ${
                    report.verdict === "risk"
                      ? "risk"
                      : report.verdict === "clean"
                        ? "clean"
                        : "unknown"
                  }`}
                >
                  {report.verdict === "risk"
                    ? t("settings.security.accountVerdictRisk", {
                        count: report.risk_count,
                      })
                    : report.verdict === "clean"
                      ? t("settings.security.accountVerdictClean", {
                          count: comparedCount,
                        })
                      : t("settings.security.accountVerdictUnknown")}
                </div>

                <table className="settings-security-table">
                  <thead>
                    <tr>
                      <th>{t("settings.security.accountColTime")}</th>
                      <th className="num">{t("settings.security.accountColUserChars")}</th>
                      <th className="num">{t("settings.security.accountColTokens")}</th>
                      <th className="num">{t("settings.security.accountColEstimate")}</th>
                      <th className="num">{t("settings.security.accountColResidual")}</th>
                      <th>{t("settings.security.accountColVerdict")}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {report.rows.map((row) => (
                      <tr key={row.id} className={row.verdict}>
                        <td>{clockOf(row.timestamp)}</td>
                        <td className="num">{row.user_chars ?? "—"}</td>
                        <td className="num">{row.prompt_tokens || "—"}</td>
                        <td className="num">{row.prompt_estimate ?? "—"}</td>
                        <td className="num">{signed(row.residual)}</td>
                        <td>
                          {row.verdict === "risk"
                            ? t("settings.security.accountRowRisk")
                            : row.verdict === "skipped"
                              ? t("settings.security.accountRowSkipped")
                              : t("settings.security.accountRowEmpty")}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </>
            )}

            {report && report.rows.length === 0 && (
              <small className="settings-field-hint">
                {t("settings.security.accountEmpty")}
              </small>
            )}
          </>
        )}
      </div>
    </div>
  );
}
