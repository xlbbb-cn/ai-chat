/**
 * Inline file picker for the composer.
 *
 * Typing `@` in the message box opens this popup above the input row; it lists
 * workspace files ranked by file name first, path second. Selecting a file
 * inserts `@<path>`; appending `#12`, `#12-24` or `#12-` attaches only those
 * lines.
 *
 * One token, two outcomes — decided when the message is sent, not here:
 *
 * - **the content travels** (`text`, an image or audio the model takes) — the
 *   bytes are inlined or become a content part, and there is no badge;
 * - **the backend converts it** (a PDF, the office containers, a parser
 *   plugin's format) — the `text` badge, because the file is read for the model
 *   and `#2` counts its own unit (page, paragraph, slide, sheet);
 * - **nothing travels** (a binary this model cannot read) — the `path` badge:
 *   the token stays, the assistant gets the path and parses the file itself
 *   with a tool. This is the old `&path` reference, merged into `@` because the
 *   right behaviour depends on the file and the model, not on a character the
 *   user had to pick before knowing.
 *
 * The same surface serves the `/skill` picker (`SlashMentionPopup.tsx`, which
 * only adds its glyph colour and a left-to-right description row): one list, one
 * keyboard contract and one look.
 *
 * The popup is not a dialog: it never takes focus (rows accept on `mousedown`
 * with `preventDefault`), so the caret stays in the textarea and the keyboard
 * handling in `App.tsx` keeps working.
 */
import { FontAwesomeIcon } from "@fortawesome/react-fontawesome";
import {
  faFileLines,
  faFilePen,
  faImage,
  faVolumeHigh,
} from "@fortawesome/free-solid-svg-icons";
import {
  classifyName,
  extensionOf,
  isConvertibleExtension,
  supportsAttachmentKind,
} from "../attachments";
import { useI18n } from "../i18n";
import type { ModelMetadata, WorkspaceFileEntry } from "../types";
import "./FileMentionPopup.css";

interface FileMentionPopupProps {
  open: boolean;
  /** Already filtered (expressible paths) and ranked, capped by the caller. */
  items: WorkspaceFileEntry[];
  activeIndex: number;
  loading: boolean;
  /** What the user typed after `@`, for the empty state. */
  query: string;
  onHover: (index: number) => void;
  onSelect: (item: WorkspaceFileEntry) => void;
  /**
   * The model that will receive the message. Only the *badge* needs it: the
   * list itself is not filtered by capability any more, because a file the
   * model cannot read is still worth referencing by path.
   */
  metadata?: ModelMetadata;
}

function iconFor(kind: ReturnType<typeof classifyName>) {
  switch (kind) {
    case "image":
      return faImage;
    case "audio":
      return faVolumeHigh;
    case "file":
      return faFileLines;
    default:
      return faFilePen;
  }
}

/**
 * What will happen to one file when the mention is sent — `null` when the bytes
 * travel as they are (no badge: that is the plain case the popup always had).
 */
function outcomeFor(
  name: string,
  metadata: ModelMetadata | undefined,
): "text" | "path" | null {
  const extension = extensionOf(name);
  if (extension === "pdf" || isConvertibleExtension(extension)) return "text";
  return supportsAttachmentKind(metadata, classifyName(name)) ? null : "path";
}

function directoryOf(path: string): string {
  const slash = path.lastIndexOf("/");
  return slash > 0 ? path.slice(0, slash) : "";
}

export function FileMentionPopup({
  open,
  items,
  activeIndex,
  loading,
  query,
  onHover,
  onSelect,
  metadata,
}: FileMentionPopupProps) {
  const { t } = useI18n();
  if (!open) return null;

  const title = t("app.fileMention.title");
  const hint = t("app.fileMention.hint");

  return (
    <div className="file-mention-popup" role="listbox" aria-label={title}>
      <div className="file-mention-header">{hint}</div>
      {loading && items.length === 0 ? (
        <div className="file-mention-empty">{t("app.fileMention.loading")}</div>
      ) : items.length === 0 ? (
        <div className="file-mention-empty">
          {t("app.fileMention.noMatches", { query })}
        </div>
      ) : (
        items.map((item, index) => {
          const kind = classifyName(item.name);
          const directory = directoryOf(item.path);
          const outcome = outcomeFor(item.name, metadata);
          return (
            <button
              key={item.path}
              type="button"
              role="option"
              aria-selected={index === activeIndex}
              className={`file-mention-item${index === activeIndex ? " active" : ""}`}
              title={item.path}
              onMouseEnter={() => onHover(index)}
              // mousedown, not click: the textarea must keep the focus (and the
              // caret) for the inserted token to land in the right place.
              onMouseDown={(event) => {
                event.preventDefault();
                onSelect(item);
              }}
            >
              {/* The kind colour answers "will the model accept this?" — and the
                  badge answers what will actually happen to it. */}
              <span
                className={`file-mention-icon file-mention-kind-${kind}`}
                aria-hidden="true"
              >
                <FontAwesomeIcon icon={iconFor(kind)} />
              </span>
              <span className="file-mention-name">{item.name}</span>
              {outcome && (
                <span
                  className={`file-mention-badge file-mention-badge-${outcome}`}
                  title={
                    outcome === "text"
                      ? t("app.fileMention.convertsHint")
                      : t("app.fileMention.pathOnlyHint")
                  }
                >
                  {outcome === "text"
                    ? t("app.fileMention.converts")
                    : t("app.fileMention.pathOnly")}
                </span>
              )}
              {directory && <span className="file-mention-path">{directory}</span>}
            </button>
          );
        })
      )}
    </div>
  );
}
