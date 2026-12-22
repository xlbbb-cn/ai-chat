import { FontAwesomeIcon, faEllipsis } from "../icons";
import { useI18n } from "../i18n";
import type { PluginMenuAction } from "../types";
import type { VisiblePluginMenu } from "../pluginMenus";
import { Portal } from "./Portal";
import { useMenuDropdown } from "./useMenuDropdown";
import { pluginMenuIcon } from "./PluginMenuButton";
import type { ToolbarBuiltinTool, ToolbarPanel } from "./Toolbar";

interface Props {
  /** Built-in tools the row folded away (the narrow-width tiers). */
  foldedBuiltin: ToolbarBuiltinTool[];
  /** Plugin menus folded away — past the row's three, or by width. */
  foldedMenus: VisiblePluginMenu[];
  onTogglePanel: (panel: ToolbarPanel) => void;
  onRunPluginMenu: (pluginId: string, action: PluginMenuAction) => void;
}

/**
 * The toolbar's `⋯` button: the folded card.
 *
 * It exists only while something has been folded away (width tiers or the
 * three-menu row cap) and lists exactly that — folded built-in tools and
 * folded plugin menus, grouped. It is not a complete index of the toolbar:
 * what already sits in the row is not repeated here, and History / Settings
 * never fold, so they never appear. The panel reuses the titlebar menu frame,
 * rows and the shared dropdown wiring; it mounts into `document.body` and is
 * placed `fixed` (`placeToolbarMenu`), like the plugin menus' own dropdowns.
 */
export function ToolbarMoreMenu({
  foldedBuiltin,
  foldedMenus,
  onTogglePanel,
  onRunPluginMenu,
}: Props) {
  const { t } = useI18n();
  const { open, setOpen, wrapRef, triggerRef, menuRef, anchor, close } = useMenuDropdown();
  const title = t("app.toolbarMore");

  const openPanel = (panel: ToolbarPanel) => {
    close();
    onTogglePanel(panel);
  };

  const run = (pluginId: string, action: PluginMenuAction) => {
    close();
    onRunPluginMenu(pluginId, action);
  };

  if (foldedBuiltin.length === 0 && foldedMenus.length === 0) return null;

  return (
    <div className="titlebar-menu-wrap" ref={wrapRef}>
      <button
        ref={triggerRef}
        type="button"
        className={`toolbar-btn toolbar-more${open ? " is-open" : ""}`}
        title={title}
        aria-label={title}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
      >
        <FontAwesomeIcon icon={faEllipsis} />
      </button>
      {open && anchor && (
        <Portal>
          <div
            ref={menuRef}
            className="titlebar-menu titlebar-menu--floating toolbar-more-panel"
            role="menu"
            aria-label={title}
            style={{
              right: anchor.right,
              top: anchor.top,
              bottom: anchor.bottom,
              maxHeight: anchor.maxHeight,
            }}
          >
            {foldedBuiltin.length > 0 && (
              <div className="toolbar-more-group" role="presentation">
                <div className="plugin-menu-heading">{t("app.toolbarMoreBuiltin")}</div>
                {foldedBuiltin.map((tool) => (
                  <button
                    key={tool.panel}
                    type="button"
                    role="menuitem"
                    className="titlebar-menu-item toolbar-more-row"
                    title={tool.title}
                    onClick={() => openPanel(tool.panel)}
                  >
                    <FontAwesomeIcon icon={tool.icon} />
                    <span className="toolbar-more-label">{tool.label}</span>
                    {tool.count > 0 && <span className="toolbar-btn-count">{tool.count}</span>}
                  </button>
                ))}
              </div>
            )}
            {foldedMenus.length > 0 && (
              <div className="toolbar-more-group" role="presentation">
                <div className="plugin-menu-heading">{t("app.toolbarMoreDynamic")}</div>
                {foldedMenus.map((entry, index) => {
                  const items = entry.menu.items ?? [];
                  const menuTitle = entry.menu.title?.trim() || entry.menu.label;
                  if (items.length === 1) {
                    const item = items[0];
                    return (
                      <button
                        key={`${entry.pluginId}-${index}`}
                        type="button"
                        role="menuitem"
                        className="titlebar-menu-item toolbar-more-row"
                        title={item.title?.trim() || menuTitle}
                        onClick={() => run(entry.pluginId, item.action)}
                      >
                        <FontAwesomeIcon icon={pluginMenuIcon(entry.menu.icon)} />
                        <span className="toolbar-more-label">{entry.menu.label}</span>
                      </button>
                    );
                  }
                  return (
                    <div key={`${entry.pluginId}-${index}`} role="presentation">
                      <div className="plugin-menu-heading" title={menuTitle}>
                        {entry.menu.label}
                      </div>
                      {items.map((item, itemIndex) => (
                        <button
                          key={`${entry.pluginId}-${index}-${itemIndex}`}
                          type="button"
                          role="menuitem"
                          className="titlebar-menu-item"
                          title={item.title?.trim() || item.label}
                          onClick={() => run(entry.pluginId, item.action)}
                        >
                          {item.label}
                        </button>
                      ))}
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        </Portal>
      )}
    </div>
  );
}
