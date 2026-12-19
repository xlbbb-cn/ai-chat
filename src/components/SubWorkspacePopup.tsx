/**
 * Inline sub-workspace picker for the composer (`#folder`).
 *
 * Typing `#` at a word boundary in a **new** conversation opens this popup
 * above the input row; it lists the workspace's folders (one level at a time —
 * `#workspace/` lists that folder's children) and, when the typed name does not
 * exist yet, a "create this folder" row. Selecting one writes `#<path>` into
 * the draft; on the first send the backend freezes that folder into
 * `session_meta.sub_workspace` and confines the conversation's file tools to it
 * (see `src-tauri/src/tools/file_actions.rs`).
 *
 * Like the other three popups it is not a dialog: rows accept on `mousedown`
 * with `preventDefault`, so the caret stays in the textarea and the keyboard
 * handling in `App.tsx` keeps working. It reuses the `@file` popup surface
 * (`file-mention-*` in `FileMentionPopup.css` + the two deltas in
 * `SubWorkspacePopup.css`).
 */
import { FontAwesomeIcon } from "@fortawesome/react-fontawesome";
import { faFolder, faFolderOpen } from "../icons";
import { useI18n } from "../i18n";
import type { SubWorkspaceOption } from "../subWorkspaceMention";
import "./FileMentionPopup.css";
import "./SubWorkspacePopup.css";

interface SubWorkspacePopupProps {
  open: boolean;
  /** Already ranked by the caller and capped to the popup height. */
  items: SubWorkspaceOption[];
  activeIndex: number;
  loading: boolean;
  /** What the user typed after `#`, for the empty state. */
  query: string;
  onHover: (index: number) => void;
  onSelect: (item: SubWorkspaceOption) => void;
}

export function SubWorkspacePopup({
  open,
  items,
  activeIndex,
  loading,
  query,
  onHover,
  onSelect,
}: SubWorkspacePopupProps) {
  const { t } = useI18n();
  if (!open) return null;

  return (
    <div className="file-mention-popup" role="listbox" aria-label={t("app.subWorkspace.title")}>
      <div className="file-mention-header">{t("app.subWorkspace.hint")}</div>
      {loading && items.length === 0 ? (
        <div className="file-mention-empty">{t("app.subWorkspace.loading")}</div>
      ) : items.length === 0 ? (
        <div className="file-mention-empty">
          {query
            ? t("app.subWorkspace.noMatches", { query })
            : t("app.subWorkspace.noFolders")}
        </div>
      ) : (
        items.map((item, index) => (
          <button
            key={`${item.create ? "create:" : ""}${item.path}`}
            type="button"
            role="option"
            aria-selected={index === activeIndex}
            className={`file-mention-item sub-workspace-item${index === activeIndex ? " active" : ""}`}
            title={
              item.create
                ? t("app.subWorkspace.createTitle", { path: item.path })
                : `#${item.path}`
            }
            onMouseEnter={() => onHover(index)}
            // mousedown, not click: the textarea must keep the focus (and the
            // caret) for the inserted token to land in the right place.
            onMouseDown={(event) => {
              event.preventDefault();
              onSelect(item);
            }}
          >
            <span className="file-mention-icon sub-workspace-icon" aria-hidden="true">
              <FontAwesomeIcon icon={item.create ? faFolderOpen : faFolder} />
            </span>
            <span className="file-mention-name">{item.name}</span>
            <span className="file-mention-path">
              {item.create ? t("app.subWorkspace.create") : `#${item.path}`}
            </span>
          </button>
        ))
      )}
    </div>
  );
}
