/**
 * Inline `/` capability picker for the composer.
 *
 * Typing `/` in the message box opens this popup above the input row; it lists
 * the three things a message can call on, and every row wears its kind as a
 * badge so the mixed list always says what each row is:
 *
 * - `tool`  — a built-in slash command (`/plan`, `/research`); accepting runs it;
 * - `skill` — a workspace skill; accepting inserts `/<name>`, the token the
 *   model resolves with `use_skill`;
 * - `agent` — an embeddable sub-agent; accepting inserts `+<token>` at the
 *   draft's head (a new conversation only — the role is frozen by the first
 *   send).
 *
 * The separate `+agent` picker merged into this one: `/` is the single
 * capability list.
 *
 * The popup is not a dialog: it never takes focus (rows accept on `mousedown`
 * with `preventDefault`), so the caret stays in the textarea and the keyboard
 * handling in `App.tsx` keeps working. It deliberately reuses the `@file`
 * popup surface (`file-mention-*` in `FileMentionPopup.css` + the deltas in
 * `SlashMentionPopup.css`) instead of declaring a second popup style.
 */
import { FontAwesomeIcon } from "@fortawesome/react-fontawesome";
import {
  faRobot,
  faScrewdriverWrench,
  faWandMagicSparkles,
} from "../icons";
import { useI18n } from "../i18n";
import type { CapabilityKind, CapabilityOption } from "../composerCapabilities";
import "./FileMentionPopup.css";
import "./SlashMentionPopup.css";

interface SlashMentionPopupProps {
  open: boolean;
  /** Already ranked by the caller and capped to the popup height. */
  items: CapabilityOption[];
  activeIndex: number;
  loading: boolean;
  /** What the user typed after `/`, for the empty state. */
  query: string;
  onHover: (index: number) => void;
  onSelect: (item: CapabilityOption) => void;
}

function iconFor(kind: CapabilityKind) {
  switch (kind) {
    case "agent":
      return faRobot;
    case "tool":
      return faScrewdriverWrench;
    default:
      return faWandMagicSparkles;
  }
}

export function SlashMentionPopup({
  open,
  items,
  activeIndex,
  loading,
  query,
  onHover,
  onSelect,
}: SlashMentionPopupProps) {
  const { t } = useI18n();
  if (!open) return null;

  return (
    <div className="file-mention-popup" role="listbox" aria-label={t("app.slashMention.title")}>
      <div className="file-mention-header">{t("app.slashMention.hint")}</div>
      {loading && items.length === 0 ? (
        <div className="file-mention-empty">{t("app.slashMention.loading")}</div>
      ) : items.length === 0 ? (
        <div className="file-mention-empty">{t("app.slashMention.noMatches", { query })}</div>
      ) : (
        items.map((item, index) => (
          <button
            key={`${item.kind}:${item.name}`}
            type="button"
            role="option"
            aria-selected={index === activeIndex}
            className={`file-mention-item slash-mention-item${index === activeIndex ? " active" : ""}`}
            title={item.description || `${item.kind} ${item.name}`}
            onMouseEnter={() => onHover(index)}
            // mousedown, not click: the textarea must keep the focus (and the
            // caret) for the inserted token to land in the right place.
            onMouseDown={(event) => {
              event.preventDefault();
              onSelect(item);
            }}
          >
            <span
              className={`file-mention-icon slash-mention-icon slash-mention-glyph-${item.kind}`}
              aria-hidden="true"
            >
              {item.kind === "agent" && item.agent?.emoji ? (
                // The emoji is authored content from the agent definition (the
                // Sub Agents panel shows it too), not a UI glyph.
                <span className="slash-mention-emoji">{item.agent.emoji}</span>
              ) : (
                <FontAwesomeIcon icon={iconFor(item.kind)} />
              )}
            </span>
            <span className="file-mention-name">{item.name}</span>
            <span className="file-mention-badge">{item.kind}</span>
            {item.description && (
              <span className="file-mention-path">{item.description}</span>
            )}
          </button>
        ))
      )}
    </div>
  );
}
