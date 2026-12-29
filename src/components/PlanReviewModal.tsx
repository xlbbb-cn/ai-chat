import { useCallback, useEffect, useRef, useState } from "react";
import type { PlanView } from "../types";
import { useI18n } from "../i18n";
import { FontAwesomeIcon, faListCheck, faXmark } from "../icons";
import { RichMarkdownEditor } from "./RichMarkdownEditor";
import type { RichMarkdownEditorHandle } from "./RichMarkdownEditor";
import { Portal } from "./Portal";
import "./PlanReviewModal.css";

/** What the owner did with the submitted text. */
export type PlanSubmitResult =
  | { kind: "sent" }
  | { kind: "unchanged" }
  | { kind: "error"; message: string };

interface Props {
  /** The plan file as opened (a snapshot: a later backend update never rewrites
   *  what the user is typing). */
  view: PlanView;
  /** This conversation's turn is still running — submit / implement wait. */
  busy: boolean;
  /** Save the edit and send the diff back to the model. The owner closes the
   *  modal on `sent`. */
  onSubmit: (content: string) => Promise<PlanSubmitResult>;
  /** Save any pending edit, leave plan mode and send the implement prompt. */
  onImplement: (content: string) => Promise<PlanSubmitResult>;
  onClose: () => void;
}

/**
 * The plan review overlay: the conversation's plan file in a masked modal — a
 * rich-text editor (`RichMarkdownEditor`) over the three actions (close / start
 * implementation / submit the edit as feedback) in the header.
 *
 * The editor shows the plan as formatted text and edits it in place; on submit
 * the modal asks it for the document as Markdown (`getMarkdown`) — untouched
 * blocks come back byte for byte, so the unified diff the model receives
 * carries only what the user changed.
 *
 * The modal owns the dialog state (dirty / discard confirmation / notice); the
 * IPC and the message send stay in `App.tsx` (`onSubmit` / `onImplement`), and
 * it never writes `view` while the user is typing.
 */
export function PlanReviewModal({ view, busy, onSubmit, onImplement, onClose }: Props) {
  const { t } = useI18n();
  const editorRef = useRef<RichMarkdownEditorHandle>(null);
  const [dirty, setDirty] = useState(false);
  const [notice, setNotice] = useState("");
  const [working, setWorking] = useState<"submit" | "implement" | null>(null);
  // A masked overlay is easy to dismiss by accident: a click on the scrim or
  // Esc with unsaved edits arms the close first and says so.
  const [discardArmed, setDiscardArmed] = useState(false);
  // The editor paints the diff against the previous revision on mount; the
  // legend stays in the footer until the first edit clears the paint.
  const [diffVisible, setDiffVisible] = useState(
    Boolean(view.previous && view.previous !== view.content),
  );
  const locked = busy || working !== null;

  const handleEdit = useCallback(() => {
    setDirty(true);
    setDiscardArmed(false);
    setNotice("");
  }, []);

  const requestClose = useCallback(() => {
    if (working !== null) return;
    if (dirty && !discardArmed) {
      setDiscardArmed(true);
      setNotice(t("app.planMode.discardHint"));
      return;
    }
    onClose();
  }, [dirty, discardArmed, onClose, t, working]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      requestClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [requestClose]);

  const run = async (kind: "submit" | "implement") => {
    if (locked) return;
    setWorking(kind);
    setNotice("");
    try {
      const content = editorRef.current?.getMarkdown() ?? view.content;
      const result = kind === "submit" ? await onSubmit(content) : await onImplement(content);
      if (result.kind === "unchanged") {
        setNotice(t("app.planMode.unchanged"));
      } else if (result.kind === "error") {
        setNotice(result.message);
      }
      // `sent`: the owner closes the modal.
    } catch (err) {
      setNotice(String(err));
    } finally {
      setWorking(null);
    }
  };

  const lockReason = busy ? t("app.planMode.streamingLock") : undefined;

  return (
    <Portal>
      <div
        className="plan-review-overlay"
        role="dialog"
        aria-modal="true"
        aria-label={t("app.planMode.modalAria")}
        onMouseDown={(event) => {
          if (event.target === event.currentTarget) requestClose();
        }}
      >
        <div className={working !== null ? "plan-review-card is-busy" : "plan-review-card"}>
          <div className="plan-review-header">
            <div className="plan-review-heading">
              <h3>
                <FontAwesomeIcon icon={faListCheck} aria-hidden="true" />
                {t("app.planMode.modalTitle", { revision: view.revision })}
              </h3>
              <div className="plan-review-meta" title={view.path}>
                <span className="plan-review-path">{view.path}</span>
                <span>{t("app.planMode.lines", { lines: view.lines })}</span>
              </div>
            </div>
            <div className="plan-review-actions">
              <button
                type="button"
                className="toolbar-btn plan-review-close"
                onClick={requestClose}
                disabled={working !== null}
                aria-label={t("app.planMode.close")}
                title={t("app.planMode.close")}
              >
                <FontAwesomeIcon icon={faXmark} aria-hidden="true" />
                {t("app.planMode.close")}
              </button>
              <button
                type="button"
                className="plan-review-implement"
                onClick={() => void run("implement")}
                disabled={locked}
                title={lockReason ?? t("app.planMode.implementTitle")}
              >
                {working === "implement"
                  ? t("app.planMode.saving")
                  : t("app.planMode.implement")}
              </button>
              <button
                type="button"
                className="send-btn"
                onClick={() => void run("submit")}
                disabled={locked || !dirty}
                title={lockReason ?? t("app.planMode.submitTitle")}
              >
                {working === "submit"
                  ? t("app.planMode.saving")
                  : t("app.planMode.submit")}
              </button>
            </div>
          </div>
          <div className="plan-rt-mat">
            <RichMarkdownEditor
              ref={editorRef}
              content={view.content}
              previous={view.previous ?? null}
              ariaLabel={t("app.planMode.editorAria")}
              onEdit={handleEdit}
              onDiffChange={setDiffVisible}
            />
          </div>
          <div className="plan-review-footer" role="status" aria-live="polite">
            {notice ? (
              <span className="plan-review-notice">{notice}</span>
            ) : busy ? (
              <span className="plan-review-notice">{t("app.planMode.streamingLock")}</span>
            ) : diffVisible ? (
              <span className="plan-review-hint">{t("app.planMode.diffLegend")}</span>
            ) : (
              <span className="plan-review-hint">{t("app.planMode.modalHint")}</span>
            )}
          </div>
        </div>
      </div>
    </Portal>
  );
}
