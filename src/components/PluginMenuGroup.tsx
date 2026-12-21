import { useCallback, useLayoutEffect, useMemo, useRef, useState } from "react";
import { FontAwesomeIcon, faEllipsis } from "../icons";
import { useI18n } from "../i18n";
import {
  fitToolbarMenus,
  pluginMenuKey,
  type ToolbarMenuSlot,
  type VisiblePluginMenu,
} from "../pluginMenus";
import type { PluginMenuAction } from "../types";
import { PluginMenuButton } from "./PluginMenuButton";
import { Portal } from "./Portal";
import { useMenuDropdown } from "./useMenuDropdown";

const GAP_FALLBACK = 2;
const MORE_WIDTH_FALLBACK = 34;

interface Props {
  menus: VisiblePluginMenu[];
  /** Accessible name of the group ("Plugin menus"). */
  label: string;
  onRun: (pluginId: string, action: PluginMenuAction) => void;
}

interface KeyedMenu {
  entry: VisiblePluginMenu;
  index: number;
}

function sameKeys(a: string[], b: string[]): boolean {
  return a.length === b.length && a.every((key, i) => key === b[i]);
}

const noop = () => {};

/**
 * The plugin menus in the toolbar, with a width budget.
 *
 * The group is the toolbar row's only shrinkable item: `PluginMenuGroup` measures
 * each menu button's natural width (a hidden mirror keeps that independent of
 * what is currently shown), reads how much room `.toolbar-actions` has left after
 * its fixed siblings (capability cluster, History, Settings), and lets
 * `fitToolbarMenus` keep the longest prefix that fits. Everything else collapses
 * into a trailing `⋯` dropdown, so a workspace with many menu-heavy plugins can
 * never push the built-in buttons off the row.
 */
export function PluginMenuGroup({ menus, label, onRun }: Props) {
  const groupRef = useRef<HTMLDivElement>(null);
  const measureRef = useRef<HTMLDivElement>(null);
  const [fit, setFit] = useState<{ visible: string[]; overflow: string[] } | null>(null);

  const keys = useMemo(
    () => menus.map((entry, index) => pluginMenuKey(entry, index)),
    [menus],
  );

  const measure = useCallback(() => {
    const group = groupRef.current;
    const mirror = measureRef.current;
    const actions = group?.parentElement;
    if (!group || !mirror || !actions) return;

    // Budget = the actions row minus every fixed sibling and the gaps between
    // the flex items. This group's own content is deliberately excluded, so
    // hiding items never changes the budget and the plan cannot oscillate.
    const actionsStyle = getComputedStyle(actions);
    const gap =
      parseFloat(actionsStyle.columnGap) || parseFloat(actionsStyle.gap) || GAP_FALLBACK;
    const actionsRect = actions.getBoundingClientRect();
    const padding =
      (parseFloat(actionsStyle.paddingLeft) || 0) +
      (parseFloat(actionsStyle.paddingRight) || 0);
    let siblings = 0;
    let siblingCount = 0;
    for (const child of Array.from(actions.children)) {
      if (child === group) continue;
      const el = child as HTMLElement;
      if (getComputedStyle(el).position === "absolute") continue;
      siblings += el.getBoundingClientRect().width;
      siblingCount += 1;
    }
    const budget =
      actionsRect.width -
      padding -
      siblings -
      gap * Math.max(0, siblingCount); // gaps between siblingCount + 1 items

    const slots: ToolbarMenuSlot[] = [];
    for (const node of Array.from(mirror.querySelectorAll<HTMLElement>("[data-menu-key]"))) {
      const child = node.firstElementChild as HTMLElement | null;
      slots.push({
        key: node.dataset.menuKey ?? "",
        width: child?.getBoundingClientRect().width ?? 0,
      });
    }
    const moreNode = mirror.querySelector<HTMLElement>("[data-menu-more]");
    const moreChild = moreNode?.firstElementChild as HTMLElement | null;
    const moreWidth = moreChild?.getBoundingClientRect().width || MORE_WIDTH_FALLBACK;

    const next = fitToolbarMenus(slots, budget, moreWidth, gap);
    setFit((prev) =>
      prev && sameKeys(prev.visible, next.visible) && sameKeys(prev.overflow, next.overflow)
        ? prev
        : next,
    );
  }, []);

  useLayoutEffect(() => {
    measure();
  }, [measure, keys]);

  // Re-plan whenever the row or a fixed sibling changes width: window resize,
  // locale, font load, a count appearing on a capability button.
  useLayoutEffect(() => {
    const group = groupRef.current;
    const actions = group?.parentElement;
    if (!group || !actions) return;
    const observer = new ResizeObserver(() => measure());
    observer.observe(actions);
    for (const child of Array.from(actions.children)) {
      if (child === group) continue;
      if (getComputedStyle(child as HTMLElement).position === "absolute") continue;
      observer.observe(child);
    }
    return () => observer.disconnect();
  }, [measure, keys]);

  const byKey = useMemo(() => {
    const map = new Map<string, KeyedMenu>();
    menus.forEach((entry, index) => map.set(pluginMenuKey(entry, index), { entry, index }));
    return map;
  }, [menus]);

  const pick = (list: string[]): KeyedMenu[] =>
    list
      .map((key) => byKey.get(key))
      .filter((value): value is KeyedMenu => value !== undefined);

  const visibleEntries = pick(fit ? fit.visible : keys);
  const overflowEntries = fit ? pick(fit.overflow) : [];

  return (
    <div className="toolbar-group plugin-menu-group" role="group" aria-label={label} ref={groupRef}>
      {/* Off-screen mirror: one wrapper per menu + the "more" button, only so
          `measure` can read their natural widths (never painted, never focusable). */}
      <div className="plugin-menu-measure" aria-hidden="true" ref={measureRef}>
        {menus.map((entry, index) => (
          <div className="plugin-menu-measure-item" data-menu-key={keys[index]} key={keys[index]}>
            <PluginMenuButton
              pluginId={entry.pluginId}
              pluginName={entry.pluginName}
              menu={entry.menu}
              onRun={noop}
            />
          </div>
        ))}
        <div className="plugin-menu-measure-item" data-menu-more="true">
          <button type="button" className="toolbar-btn plugin-menu-more" tabIndex={-1}>
            <FontAwesomeIcon icon={faEllipsis} />
          </button>
        </div>
      </div>

      {visibleEntries.length > 0 && (
        <div className="plugin-menu-items">
          {visibleEntries.map(({ entry, index }) => (
            <PluginMenuButton
              key={keys[index]}
              pluginId={entry.pluginId}
              pluginName={entry.pluginName}
              menu={entry.menu}
              onRun={onRun}
            />
          ))}
        </div>
      )}

      {overflowEntries.length > 0 && (
        <OverflowMenu entries={overflowEntries} label={label} onRun={onRun} />
      )}
    </div>
  );
}

interface OverflowProps {
  entries: KeyedMenu[];
  label: string;
  onRun: (pluginId: string, action: PluginMenuAction) => void;
}

/**
 * The trailing `⋯` button: every collapsed menu, grouped. A menu with one entry
 * is a single row labelled with the menu's name; a menu with several shows its
 * name as a muted heading over its rows. Like the menus in the strip it mounts
 * into `document.body` and is placed `fixed` — one dropdown path for both.
 */
function OverflowMenu({ entries, label, onRun }: OverflowProps) {
  const { t } = useI18n();
  const { open, setOpen, wrapRef, triggerRef, menuRef, anchor, close } = useMenuDropdown();
  const title = t("app.pluginMenusMore", { count: entries.length });

  const run = (pluginId: string, action: PluginMenuAction) => {
    close();
    onRun(pluginId, action);
  };

  return (
    <div className="titlebar-menu-wrap" ref={wrapRef}>
      <button
        ref={triggerRef}
        type="button"
        className={`toolbar-btn plugin-menu-more ${open ? "is-open" : ""}`}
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
            className="titlebar-menu titlebar-menu--floating plugin-menu-overflow"
            role="menu"
            aria-label={label}
            style={{
              right: anchor.right,
              top: anchor.top,
              bottom: anchor.bottom,
              maxHeight: anchor.maxHeight,
            }}
          >
            {entries.map(({ entry, index }) => {
              const items = entry.menu.items ?? [];
              const menuTitle = entry.menu.title?.trim() || entry.menu.label;
              if (items.length === 1) {
                const item = items[0];
                return (
                  <button
                    key={`${entry.pluginId}-${index}`}
                    type="button"
                    role="menuitem"
                    className="titlebar-menu-item"
                    title={item.title?.trim() || menuTitle}
                    onClick={() => run(entry.pluginId, item.action)}
                  >
                    {entry.menu.label}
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
        </Portal>
      )}
    </div>
  );
}
