import { useRef } from "react";
import { useI18n } from "../i18n";
import { RichMarkdownEditor } from "./RichMarkdownEditor";
import type { RichMarkdownEditorHandle } from "./RichMarkdownEditor";
import { Portal } from "./Portal";
import "./PromptEditorModal.css";

interface Props {
  /** Dialog title (`h3`) — the target being edited: a skill prompt, an agent
   *  prompt, the system message or the personality definition. */
  title: string;
  /** Accessible name of the dialog. */
  ariaLabel: string;
  /** The Markdown the editor opens with: the snapshot the caller held when the
   *  dialog opened (the editor renders it once and never overwrites typing). */
  content: string;
  /** Shown while the document is still empty (the prompt editors open on ""). */
  placeholder: string;
  /** While a save is in flight: both buttons are disabled, the primary reads
   *  "Saving…". */
  saving?: boolean;
  onCancel: () => void;
  /** The document as Markdown at the moment "Done" was pressed. */
  onDone: (markdown: string) => void;
}

/**
 * The one prompt editor dialog. Every prompt editor in the app mounts this
 * component — the skill's system prompt, the agent's system prompt, and the
 * Settings system message + personality definition — so they share one layout
 * and one editor.
 *
 * It is the Halo card sheet the plan review overlay wears (masked scrim below
 * the titlebar, 88% of the viewport on both axes, the 1px `--halo-rim-card`
 * gradient ring, a flat `--c-panel` header band) around the shared rich-text
 * editor (`components/RichMarkdownEditor.tsx`) framed by the shared
 * `.plan-rt-mat` on `--c-surface`. No beam and no diff paint: nothing runs
 * while a prompt is written.
 *
 * The caller mounts it on open and unmounts it on close, so `content` is the
 * snapshot the dialog opened with.
 */
export function PromptEditorModal({
  title,
  ariaLabel,
  content,
  placeholder,
  saving = false,
  onCancel,
  onDone,
}: Props) {
  const { t } = useI18n();
  const editorRef = useRef<RichMarkdownEditorHandle>(null);

  return (
    <Portal>
      <div className="prompt-editor-overlay" role="dialog" aria-modal="true" aria-label={ariaLabel}>
        <div className="prompt-editor-card">
          <div className="prompt-editor-header">
            <h3>{title}</h3>
            <div className="prompt-editor-actions">
              <button type="button" className="btn-secondary" onClick={onCancel} disabled={saving}>
                {t("common.cancel")}
              </button>
              <button
                type="button"
                className="btn-primary"
                onClick={() => onDone(editorRef.current?.getMarkdown() ?? content)}
                disabled={saving}
              >
                {saving ? t("common.saving") : t("common.done")}
              </button>
            </div>
          </div>
          <div className="plan-rt-mat">
            <RichMarkdownEditor
              ref={editorRef}
              content={content}
              ariaLabel={title}
              placeholder={placeholder}
            />
          </div>
        </div>
      </div>
    </Portal>
  );
}
