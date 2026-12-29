import { memo, useEffect } from "react";
import type {
  KeyboardEvent as ReactKeyboardEvent,
  PointerEvent as ReactPointerEvent,
} from "react";
import type { ToolCallEntry } from "../types";
import { useI18n, type MessageKey } from "../i18n";
import { FontAwesomeIcon, faAnglesRight } from "../icons";
import { toolKind, toolKindLabelKey } from "../toolKinds";
import { formatDuration } from "../utils/format";
import {
  clampInspectorWidth,
  INSPECTOR_WIDTH_MAX,
  INSPECTOR_WIDTH_MIN,
} from "../utils/inspectorWidth";
import { diffLines, formatPayload } from "../utils/payloadFormat";
import { stripAnsi } from "../utils/ansi";
import { AnsiText } from "./AnsiText";
import "./InspectorPanel.css";

interface Props {
  /**
   * The call being inspected. Resolved live by the caller out of the
   * transcript, so a call that is still running updates the panel the moment
   * its result lands rather than freezing the state of the click.
   */
  entry: ToolCallEntry;
  onClose: () => void;
  /**
   * The dock's width as a percentage of the message area (30–80). The caller
   * owns it, so it outlives the panel being closed; the drag strip reports a
   * value and the caller clamps, remembers and passes it back.
   */
  width: number;
  onResize: (pct: number) => void;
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
 * the line break it stands for). Shell colour is read too: `AnsiText` paints
 * the SGR sequences a result carries instead of printing them, and the failure
 * line drops them (`utils/ansi.ts`). They are recorded on every call — the
 * interaction-recording switch does not gate them — and a call that has
 * neither (an argument-less call, an empty result, a row written before the
 * inspector existed) says so instead of showing an empty box.
 *
 * A `file_actions` call is read as the file text it carried (`content`): the
 * text a `read` returned, what a `write` wrote, the patch a `patch` applied,
 * the diff a `diff` produced — shown under the action's own name, as the text
 * it is rather than as a JSON-escaped argument.
 *
 * A patch / diff is a unified diff and is laid out line by line, the leading
 * sign deciding the colour.
 *
 * The dock's left edge is the resize strip (`role="separator"`): dragging it
 * moves the panel's width, and the keyboard walks it in steps.
 *
 * No React outside this file: the panel is a plain reader of `ToolCallEntry`.
 */
function InspectorPanelRow({ entry, onClose, width, onResize }: Props) {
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

  /**
   * Drag the dock's left edge. The move handler writes the width straight to
   * the panel element: a React update per pointer move would re-render the
   * transcript, which already re-renders on every streamed token. The value is
   * committed once, on release.
   */
  function onResizePointerDown(event: ReactPointerEvent<HTMLDivElement>) {
    if (event.pointerType === "mouse" && event.button !== 0) return;
    const handle = event.currentTarget;
    const panel = handle.closest<HTMLElement>(".right-panel");
    const region = handle.closest<HTMLElement>(".transcript-region");
    if (!panel || !region) return;
    // Bind the narrowing: the move / stop closures below run after this frame.
    const dock = panel;
    event.preventDefault();
    const regionWidth = region.getBoundingClientRect().width;
    // The panel's right edge is fixed (the dock's inset); the pointer moves
    // its left edge, so the width is that edge's distance from the right one.
    const rightEdge = dock.getBoundingClientRect().right;
    let next = width;

    function move(moveEvent: PointerEvent) {
      next = clampInspectorWidth(((rightEdge - moveEvent.clientX) / regionWidth) * 100);
      dock.style.width = `${next}%`;
      handle.setAttribute("aria-valuenow", String(Math.round(next)));
    }
    function stop() {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", stop);
      window.removeEventListener("pointercancel", stop);
      handle.classList.remove("is-dragging");
      // The edge travels under the pointer: keep the resize cursor and stop
      // the transcript text being selected on the way.
      document.body.style.cursor = "";
      document.body.style.userSelect = "";
      onResize(next);
    }

    handle.classList.add("is-dragging");
    document.body.style.cursor = "col-resize";
    document.body.style.userSelect = "none";
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", stop);
    window.addEventListener("pointercancel", stop);
  }

  /**
   * The same edge from the keyboard: ← widens (the edge moves left), → narrows,
   * Home / End jump to the ends of the range, Shift takes bigger steps.
   */
  function onResizeKeyDown(event: ReactKeyboardEvent<HTMLDivElement>) {
    const step = event.shiftKey ? 10 : 2;
    let next: number;
    switch (event.key) {
      case "ArrowLeft":
        next = width + step;
        break;
      case "ArrowRight":
        next = width - step;
        break;
      case "Home":
        next = INSPECTOR_WIDTH_MIN;
        break;
      case "End":
        next = INSPECTOR_WIDTH_MAX;
        break;
      default:
        return;
    }
    event.preventDefault();
    onResize(clampInspectorWidth(next));
  }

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
  // A patch — and a diff's result — is a unified diff: the lines are rendered
  // one by one so the leading sign can colour the line. Other file text stays
  // as the text it is.
  const isDiff =
    entry.tool === "file_actions" && (entry.action === "patch" || entry.action === "diff");

  return (
    <>
      {/* The dock's left edge: a transparent strip that spans the height and
          reports where the edge was dragged to. It only shows a hairline while
          it is being used (hover, focus or the drag itself). */}
      <div
        className="inspector-resize"
        role="separator"
        aria-orientation="vertical"
        aria-label={t("inspector.resize")}
        aria-valuemin={INSPECTOR_WIDTH_MIN}
        aria-valuemax={INSPECTOR_WIDTH_MAX}
        aria-valuenow={Math.round(width)}
        tabIndex={0}
        onPointerDown={onResizePointerDown}
        onKeyDown={onResizeKeyDown}
      />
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
            <pre className={isDiff ? "inspector-pre inspector-pre--diff" : "inspector-pre"}>
              {isDiff ? (
                diffLines(content).map((line, index) => (
                  <span
                    key={index}
                    className={`inspector-diff-line inspector-diff-line--${line.kind}`}
                  >
                    {line.text === "" ? " " : line.text}
                  </span>
                ))
              ) : (
                content
              )}
            </pre>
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
            {failure && <p className="inspector-error">{stripAnsi(failure)}</p>}
            {showOutput ? (
              <pre className="inspector-pre">
                <AnsiText text={formatPayload(output)} />
              </pre>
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
