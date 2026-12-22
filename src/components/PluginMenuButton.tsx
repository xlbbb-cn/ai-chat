import {
  FontAwesomeIcon,
  faBookOpen,
  faChevronDown,
  faClockRotateLeft,
  faFileLines,
  faGear,
  faGlobe,
  faLink,
  faPlug,
  faPuzzlePiece,
  faRobot,
  faScrewdriverWrench,
  type IconDefinition,
} from "../icons";
import type { PluginMenu, PluginMenuAction } from "../types";
import { Portal } from "./Portal";
import { useMenuDropdown } from "./useMenuDropdown";

/**
 * The fixed icon set a manifest may name. Anything else — including an empty
 * string — uses the plugin glyph, so a plugin can never pull an arbitrary
 * Font Awesome icon into the bundle.
 */
const MENU_ICONS: Record<string, IconDefinition> = {
  link: faLink,
  globe: faGlobe,
  book: faBookOpen,
  settings: faGear,
  file: faFileLines,
  history: faClockRotateLeft,
  tools: faScrewdriverWrench,
  robot: faRobot,
  plug: faPlug,
};

/** Resolve a manifest's icon name against the fixed set above. */
export function pluginMenuIcon(name: string | undefined): IconDefinition {
  const key = (name ?? "").trim().toLowerCase();
  return MENU_ICONS[key] ?? faPuzzlePiece;
}

interface Props {
  pluginId: string;
  pluginName: string;
  menu: PluginMenu;
  onRun: (pluginId: string, action: PluginMenuAction) => void;
  /**
   * Render the icon-only form (no label). The toolbar's hidden measuring
   * mirror uses it to read the compact width before `.is-compact` is applied;
   * the live row hides the label with CSS instead.
   */
  iconOnly?: boolean;
}

/**
 * One toolbar menu a plugin contributed.
 *
 * A menu with a single entry is a plain toolbar button (click runs it); a menu
 * with several opens a dropdown that reuses the titlebar menu's frame and rows
 * (`App.css` → `.titlebar-menu`). The menu is presentation only: the caller
 * decides what a click does via `onRun`, so the same dispatch path is testable
 * without a DOM (`pluginMenus.ts`).
 *
 * The dropdown mounts into `document.body` and is placed `fixed`: the strip it
 * hangs off (`.plugin-menu-items`) is `overflow: hidden`, which would clip an
 * absolutely positioned panel to the row's height. `useMenuDropdown` supplies
 * the coordinates.
 */
export function PluginMenuButton({ pluginId, pluginName, menu, onRun, iconOnly }: Props) {
  const { open, setOpen, wrapRef, triggerRef, menuRef, anchor, close } = useMenuDropdown();

  const items = menu.items ?? [];
  const title = menu.title?.trim() || menu.label;

  if (items.length === 0) return null;

  const run = (action: PluginMenuAction) => {
    close();
    onRun(pluginId, action);
  };

  if (items.length === 1) {
    const item = items[0];
    return (
      <button
        type="button"
        className="toolbar-btn"
        title={item.title?.trim() || title}
        onClick={() => run(item.action)}
      >
        <FontAwesomeIcon icon={pluginMenuIcon(menu.icon)} />
        {!iconOnly && <span className="plugin-menu-label">{menu.label}</span>}
      </button>
    );
  }

  return (
    <div className="titlebar-menu-wrap" ref={wrapRef}>
      <button
        ref={triggerRef}
        type="button"
        className={`toolbar-btn ${open ? "is-open" : ""}`}
        title={title}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
      >
        <FontAwesomeIcon icon={pluginMenuIcon(menu.icon)} />
        {!iconOnly && <span className="plugin-menu-label">{menu.label}</span>}
        <FontAwesomeIcon icon={faChevronDown} className="toolbar-btn-caret" aria-hidden="true" />
      </button>
      {open && anchor && (
        <Portal>
          <div
            ref={menuRef}
            className="titlebar-menu titlebar-menu--floating"
            role="menu"
            aria-label={pluginName}
            style={{
              right: anchor.right,
              top: anchor.top,
              bottom: anchor.bottom,
              maxHeight: anchor.maxHeight,
            }}
          >
            {items.map((item, index) => (
              <button
                key={`${pluginId}-${menu.label}-${index}`}
                type="button"
                role="menuitem"
                className="titlebar-menu-item"
                title={item.title?.trim() || item.label}
                onClick={() => run(item.action)}
              >
                {item.label}
              </button>
            ))}
          </div>
        </Portal>
      )}
    </div>
  );
}
