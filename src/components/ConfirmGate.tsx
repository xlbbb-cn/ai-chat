import { useState } from "react";
import { useI18n } from "../i18n";
import type { ConfirmRequest } from "../types";
import { TurnGate } from "./TurnGate";
import "./ConfirmGate.css";

interface ConfirmGateProps {
  /** The pending `confirm-required` payload of the visible conversation. */
  request: ConfirmRequest;
  /**
   * Answer the ask. `auth` carries the credentials a `sudo` command needs;
   * the backend ignores them for every other kind.
   */
  onAnswer: (allowed: boolean, auth?: { username: string; password: string }) => void;
}

/**
 * The approval half of the turn gate: a risky script (`run_shell`), sudo /
 * elevation, or an external agent that cannot run until the user decides.
 *
 * The card is the only place a command is approved — the inline allow/deny row
 * that used to live in the tool-call group is gone, so every confirmation has
 * one shape, one focus path and one place to answer. Credentials are local to
 * the dialog: `key={request_id}` on mount resets them for the next ask.
 */
export function ConfirmGate({ request, onAnswer }: ConfirmGateProps) {
  const { t } = useI18n();
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");

  const requiresSudo = request.requires_auth === "sudo";
  const requiresElevation = request.requires_auth === "elevation";
  const isExternalAgent = request.confirm_kind === "external_agent";

  // Risk figures arrive with the ask itself (the backend embeds the report of
  // *this* command), so there is nothing to correlate and nothing stale.
  const risk = request.risk ?? null;
  const riskLevel = risk?.risk_level;
  const riskScore = risk?.risk_score;
  const disposition = risk?.disposition;
  const blacklistHits = risk?.blacklist_hits ?? [];
  const penaltyItems = risk?.penalty_items ?? [];
  const hasRisk = riskLevel !== undefined && riskScore !== undefined;

  const title = requiresSudo
    ? t("app.confirm.titleSudo")
    : requiresElevation
      ? t("app.confirm.titleElevation")
      : isExternalAgent
        ? t("app.confirm.titleExternalAgent")
        : hasRisk
          ? t("app.confirm.titleRisk", { level: riskLevel ?? "" })
          : t("app.confirm.titleDangerous");
  const badge = requiresSudo
    ? t("app.confirm.badgeSudo")
    : requiresElevation
      ? t("app.confirm.badgeAdmin")
      : isExternalAgent
        ? t("app.confirm.badgeExternalAgent")
        : hasRisk
          ? riskLevel ?? t("app.confirm.badgeRisk")
          : t("app.confirm.badgeDangerous");
  const preview =
    request.code.length > 400 ? request.code.slice(0, 400) + "…" : request.code;
  const canAllow = !requiresSudo || password.trim().length > 0;

  return (
    <TurnGate
      kind="confirm"
      title={title}
      badge={badge}
      footer={
        <>
          <button type="button" className="btn-secondary" onClick={() => onAnswer(false)}>
            {t("app.confirm.deny")}
          </button>
          <button
            type="button"
            className="btn-primary"
            onClick={() => onAnswer(true, requiresSudo ? { username, password } : undefined)}
            disabled={!canAllow}
          >
            {t("app.confirm.allow")}
          </button>
        </>
      }
    >
      <div className="confirm-meta">
        <span>
          <strong>{t("app.confirm.reason")}</strong> {request.reason}
        </span>
        <span>
          <strong>{t("app.confirm.type")}</strong> {request.cmd_type}
        </span>
      </div>
      <div className="confirm-preview">
        <pre>{preview}</pre>
      </div>
      {requiresSudo && (
        <div className="confirm-credentials">
          <label>
            {t("app.confirm.username")}
            <input
              value={username}
              onChange={(e) => setUsername(e.target.value)}
              placeholder={t("app.confirm.usernamePlaceholder")}
            />
          </label>
          <label>
            {t("app.confirm.password")}
            <input
              type="password"
              // The password is the gate's real input: focus lands here, not on
              // the username field.
              data-autofocus="true"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              placeholder={t("app.confirm.passwordPlaceholder")}
            />
          </label>
          <p className="confirm-hint">{t("app.confirm.sudoHint")}</p>
        </div>
      )}
      {requiresElevation && <p className="confirm-hint">{t("app.confirm.elevationHint")}</p>}
      {isExternalAgent && (
        <p className="confirm-hint">{t("app.confirm.externalAgentHint")}</p>
      )}
      {hasRisk && (
        <div className="confirm-risk">
          <div className="confirm-risk-header">
            <span
              className={`confirm-risk-level confirm-risk-level-${String(riskLevel).toLowerCase()}`}
            >
              {riskLevel}
            </span>
            <span className="confirm-risk-score">
              {t("app.confirm.score", { score: riskScore ?? 0 })}
            </span>
            <span className="confirm-risk-disposition">{disposition}</span>
          </div>
          {blacklistHits.length > 0 && (
            <div className="confirm-risk-section">
              <strong>{t("app.confirm.blacklistHits")}:</strong>
              <ul>
                {blacklistHits.map((hit, i) => (
                  <li key={i}>
                    [{hit.rule_id}] ({hit.severity}) {hit.matched} — +{hit.contribution}
                  </li>
                ))}
              </ul>
            </div>
          )}
          {penaltyItems.length > 0 && (
            <div className="confirm-risk-section">
              <strong>{t("app.confirm.penaltyItems")}:</strong>
              <ul>
                {penaltyItems.map((item, i) => (
                  <li key={i}>
                    {item.name} — +{item.points}
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
      )}
    </TurnGate>
  );
}
