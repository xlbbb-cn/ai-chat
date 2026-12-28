import { memo, useEffect } from "react";
import type { ToolCallEntry } from "../types";
import { useI18n, type MessageKey } from "../i18n";
import { FontAwesomeIcon, faAnglesRight } from "../icons";
import { toolKind, toolKindLabelKey } from "../toolKinds";
import { formatDuration } from "../utils/format";
import { formatPayload } from "../utils/payloadFormat";
import "./InspectorPanel.css";

interface Props {
  /**
   * The call being inspected. Resolved live by the caller out of the
   * transcript, so a call that is still running updates the panel the moment
   * its result lands rather than freezing the state of the click.
   */
  entry: ToolCallEntry;
  onClose: () => void;
}

/**
 * The `file_actions` actions whose text the panel shows directly, and the
 * section each one puts it under: the text read, written, patched or diffed.
 * Every other file action (a list, a search, a delete) carries no text of its
 * own and keeps the generic input / output pair.
 */
const CONTENT_LABELS: Record<string, MessageKey> = {
  read: "inspector.contentRead",
  write: "inspector.contentWrite",
  patch: "inspector.contentPatch",
  diff: "inspector.contentDiff",
};

/**
 * What one tool call was asked to do and what came back.
 *
 * The transcript row carries a single line and a clipped head; the panel is
 * where the call itself is readable: the arguments the model wrote and the
 * head of the result the tool returned, laid out as the JSON they are
 * (`formatPayload`: it also turns a `\n` inside a script or a file body into
 * the line break it stands for). They are recorded on every call — the
 * interaction-recording switch does not gate them — and a call that has
 * neither (an argument-less call, an empty result, a row written before the
 * inspector existed) says so instead of showing an empty box.
 *
 * A `file_actions` call is read as the file text it carried (`content`): the
 * text a `read` returned, what a `write` wrote, the patch a `patch` applied,
 * the diff a `diff` produced — shown under the action's own name, as the text
 * it is rather than as a JSON-escaped argument.
 *
 * No React outside this file: the panel is a plain reader of `ToolCallEntry`.
 */
function InspectorPanelRow({ entry, onClose }: Props) {
  const { t } = useI18n();

  // Escape closes it, like every dialog in the app does. The row that opened
  // the panel is behind it, so a keyboard reader needs a way back.
  useEffect(() => {
    function onKeyDown(event: KeyboardEvent) {
      if (event.key !== "Escape") return;
      onClose();
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose]);

  const { kind, icon } = toolKind(entry.tool, entry.action, entry.kind);
  const outcome = entry.outcome;
  const failure = entry.error ?? outcome?.error ?? "";
  const input = outcome?.input ?? "";
  // An older row has only the transcript's own head (`preview`); showing it in
  // the output section beats an empty panel on a transcript written before the
  // inspector existed.
  const output = outcome?.output ?? outcome?.preview ?? "";
  const outputText = output.trim();
  // The error line is the head of the result itself; printing it again as the
  // output would say the same words twice.
  const showOutput = outputText !== "" && outputText !== failure.trim();
  const duration = outcome?.duration_ms ?? 0;
  // The file text a `file_actions` call carried. Not passed through
  // `formatPayload`: a file is read as the text it is, not as a payload.
  const content = outcome?.content ?? "";
  const contentLabel =
    entry.tool === "file_actions" ? CONTENT_LABELS[entry.action ?? ""] : undefined;
  const hasContent = content !== "" && contentLabel !== undefined;

  return (
    <>
      <div className="panel-header">
        <h2>{t("inspector.title")}</h2>
        <button
          type="button"
          className="close-btn"
          onClick={onClose}
          aria-label={t("inspector.close")}
          title={t("inspector.close")}
        >
          <FontAwesomeIcon icon={faAnglesRight} />
        </button>
      </div>
      <div className="inspector-body">
        <div className="inspector-ident">
          <span
            className={`inspector-kind tool-kind--${kind}`}
            title={t(toolKindLabelKey(kind))}
            aria-hidden="true"
          >
            <FontAwesomeIcon icon={icon} />
          </span>
          <span className="inspector-name">{t(toolKindLabelKey(kind))}</span>
          {duration > 0 && <span className="inspector-meta">{formatDuration(duration)}</span>}
        </div>
        <p className="inspector-desc">{entry.description}</p>

        {content && contentLabel && (
          <section className="inspector-section">
            <h3 className="inspector-section-title">{t(contentLabel)}</h3>
            <pre className="inspector-pre">{content}</pre>
            {content.endsWith("…") && (
              <p className="inspector-note">{t("inspector.truncated")}</p>
            )}
          </section>
        )}

        <section className="inspector-section">
          <h3 className="inspector-section-title">{t("inspector.input")}</h3>
          {input ? (
            <pre className="inspector-pre">{formatPayload(input)}</pre>
          ) : (
            <p className="inspector-empty">{t("inspector.noInput")}</p>
          )}
        </section>

        {/* With the content already on the panel, a `read` / `diff` has no
            result line left to show — the result *was* the content. */}
        {(failure || showOutput || !hasContent) && (
          <section className="inspector-section">
            <h3 className="inspector-section-title">{t("inspector.output")}</h3>
            {failure && <p className="inspector-error">{failure}</p>}
            {showOutput ? (
              <pre className="inspector-pre">{formatPayload(output)}</pre>
            ) : (
              !failure && <p className="inspector-empty">{t("inspector.noOutput")}</p>
            )}
          </section>
        )}
      </div>
    </>
  );
}

/**
 * Memoised: the panel hangs off the transcript, which re-renders on every
 * streamed token, while the call it shows changes only when that call does.
 */
export const InspectorPanel = memo(InspectorPanelRow);
