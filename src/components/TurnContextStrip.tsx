import { useI18n } from "../i18n";
import {
  FontAwesomeIcon,
  faFolderOpen,
  faRobot,
  faWandMagicSparkles,
} from "../icons";
import "./TurnContextStrip.css";

/** How many names a group prints before the rest fold into `+N`. */
export const TURN_CONTEXT_MAX_VALUES = 3;

export interface TurnContextStripProps {
  /** The `#` sub-workspace the turn is pinned to; `undefined` for the workspace root. */
  subWorkspace?: string;
  /** The `+agent` roles the turn carries. */
  roles: string[];
  /** The `/skill` names the turn invokes. */
  skills: string[];
}

/**
 * What the composer is set to, as a single quiet line above the field, in the
 * pickers' own glyphs and nothing else:
 *
 *     📁 project   🤖 代码审查员 · 架构师   ✨ code-plan
 *
 * The composer's `#folder` / `+agent` / `/skill` directives are hidden in the
 * user bubble, so the composer's status bar (`App.tsx`) states the same
 * choices: what the draft carries, or — once the conversation is under way —
 * the frozen session. The reply itself no longer prints the line. The glyph
 * carries the group, while the word behind it lives in the group's tooltip
 * and in the visually hidden label (`.turn-context-label`), so the line stays
 * a run of the turn's own choices. It used to stack a labelled row plus a
 * bulleted `<ul>` per group — up to six lines of list before every answer,
 * repeated on every reply. Past `TURN_CONTEXT_MAX_VALUES` names a group folds
 * into `+N` and the group's tooltip carries the whole list.
 */
export function TurnContextStrip({
  subWorkspace,
  roles,
  skills,
}: TurnContextStripProps) {
  const { t } = useI18n();
  const groups = [
    {
      key: "workspace",
      icon: faFolderOpen,
      label: t("chat.turnSubWorkspace"),
      values: subWorkspace ? [subWorkspace] : [],
    },
    { key: "roles", icon: faRobot, label: t("chat.turnRoles"), values: roles },
    {
      key: "skills",
      icon: faWandMagicSparkles,
      label: t("chat.turnSkills"),
      values: skills,
    },
  ].filter((group) => group.values.length > 0);
  if (groups.length === 0) return null;

  return (
    <div className="turn-context">
      {groups.map((group) => {
        const shown = group.values.slice(0, TURN_CONTEXT_MAX_VALUES);
        const rest = group.values.length - shown.length;
        const full = group.values.join(" · ");
        return (
          <span
            key={group.key}
            className="turn-context-group"
            title={`${group.label} ${full}`}
          >
            <span className="turn-context-mark" aria-hidden="true">
              <FontAwesomeIcon icon={group.icon} />
            </span>
            <span className="turn-context-label">{group.label}</span>
            <span className="turn-context-values">
              {shown.join(" · ")}
            </span>
            {rest > 0 && (
              <span className="turn-context-more">+{rest}</span>
            )}
          </span>
        );
      })}
    </div>
  );
}
