import {
  Fragment,
  useCallback,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type Ref,
} from "react";
import {
  FontAwesomeIcon,
  faClockRotateLeft,
  faEllipsis,
  faGear,
  faPlug,
  faRobot,
  faRotateRight,
  faScrewdriverWrench,
  faWandMagicSparkles,
  type IconDefinition,
} from "../icons";
import { useI18n } from "../i18n";
import type { PluginMenuAction } from "../types";
import { pluginMenuKey, splitRowPluginMenus, type VisiblePluginMenu } from "../pluginMenus";
import {
  planToolbarLayout,
  type ToolbarLayoutPlan,
  type ToolbarLayoutSlot,
} from "../toolbarLayout";
import { PluginMenuButton } from "./PluginMenuButton";
import { ToolbarMoreMenu } from "./ToolbarMoreMenu";

/** The sidebar panels the toolbar's buttons open. */
export type ToolbarPanel = "agents" | "skills" | "mcp" | "tools" | "history" | "settings";

/** One built-in tool: a capability button in the row and a row in the "more" panel. */
export interface ToolbarBuiltinTool {
  panel: ToolbarPanel;
  icon: IconDefinition;
  label: string;
  title: string;
  /** Muted figure after the label (active agents / skills / MCP servers / tools). */
  count: number;
  /** Conversations blocked on the user — the History button's warning figure. */
  waiting?: number;
}

interface Props {
  sidebar: ToolbarPanel | null;
  onTogglePanel: (panel: ToolbarPanel) => void;
  onNewChat: () => void;
  activeAgentCount: number;
  activeSkillCount: number;
  activeMcpCount: number;
  activeToolCount: number;
  useAgentsEnabled: boolean;
  runningSessionCount: number;
  waitingElsewhere: number;
  pluginMenus: VisiblePluginMenu[];
  onRunPluginMenu: (pluginId: string, action: PluginMenuAction) => void;
  /** The transcript scroll handler toggles `.is-scrolled` on this element. */
  headerRef?: Ref<HTMLElement>;
}

/**
 * Fold order when the row runs out of width: the plugin menus go first (the
 * last declared one first), then the capability buttons from the least to the
 * most fundamental — Tools, MCP, Skills, Agents. History and Settings never
 * fold; they only lose their labels.
 */
const BUILTIN_FOLD_RANK: Partial<Record<ToolbarPanel, number>> = {
  tools: 100,
  mcp: 110,
  skills: 120,
  agents: 130,
};

interface SlotDef {
  key: string;
  compactable: boolean;
  foldRank: number | null;
}

const noop = () => {};

function samePlan(a: ToolbarLayoutPlan, b: ToolbarLayoutPlan): boolean {
  return (
    a.compact === b.compact &&
    a.folded.length === b.folded.length &&
    a.folded.every((key, index) => key === b.folded[index])
  );
}

interface CapabilityButtonProps {
  tool: ToolbarBuiltinTool;
  active?: boolean;
  onClick?: () => void;
  iconOnly?: boolean;
  tabIndex?: number;
}

/** A capability / History / Settings button; `iconOnly` is the measuring mirror's form. */
function CapabilityButton({ tool, active, onClick, iconOnly, tabIndex }: CapabilityButtonProps) {
  return (
    <button
      type="button"
      className={`toolbar-btn${active ? " active" : ""}`}
      title={tool.title}
      onClick={onClick}
      tabIndex={tabIndex}
    >
      <FontAwesomeIcon icon={tool.icon} />
      {!iconOnly && <span className="toolbar-btn-label">{tool.label}</span>}
      {!iconOnly && tool.count > 0 && <span className="toolbar-btn-count">{tool.count}</span>}
      {!iconOnly && tool.waiting ? (
        <span className="toolbar-btn-count toolbar-btn-count--waiting">{tool.waiting}</span>
      ) : null}
    </button>
  );
}

/**
 * The main-window toolbar: fixed navigation (New Chat, History, Settings)
 * around the tool groups (capability cluster, plugin menus, the "more" panel).
 *
 * The row re-plans itself from its own available width (`ResizeObserver` on
 * `.toolbar-actions`, never the window size): every foldable entry is measured
 * in a hidden mirror in both forms — with its label and icon-only — and
 * `planToolbarLayout` picks the tier: labels, then icons, then whole entries
 * into the "more" panel. Nothing is ever hidden without a way back: a folded
 * entry is always listed in `ToolbarMoreMenu`, and that card shows only the
 * folded entries. Plugin menus are capped at three in the row regardless of
 * width; the rest are folded from the start.
 *
 * The sliding fill measures `offsetLeft` against `.toolbar-actions` — no
 * wrapper between it and a button may be positioned (the capability group and
 * plugin menu buttons are static, as before).
 */
export function Toolbar({
  sidebar,
  onTogglePanel,
  onNewChat,
  activeAgentCount,
  activeSkillCount,
  activeMcpCount,
  activeToolCount,
  useAgentsEnabled,
  runningSessionCount,
  waitingElsewhere,
  pluginMenus,
  onRunPluginMenu,
  headerRef,
}: Props) {
  const { t, locale } = useI18n();
  const actionsRef = useRef<HTMLDivElement>(null);
  const mirrorRef = useRef<HTMLDivElement>(null);
  const [plan, setPlan] = useState<ToolbarLayoutPlan>({ compact: false, folded: [] });
  const [indicator, setIndicator] = useState<{ left: number; width: number } | null>(null);

  const builtin = useMemo<ToolbarBuiltinTool[]>(
    () => [
      {
        panel: "agents",
        icon: faRobot,
        label: t("app.toolbarAgents"),
        title: useAgentsEnabled
          ? t("app.toolbarAgentsTitleEnabled")
          : t("app.toolbarAgentsTitle"),
        count: useAgentsEnabled ? activeAgentCount : 0,
      },
      {
        panel: "skills",
        icon: faWandMagicSparkles,
        label: t("app.toolbarSkills"),
        title: t("app.toolbarSkills"),
        count: activeSkillCount,
      },
      {
        panel: "mcp",
        icon: faPlug,
        label: t("app.toolbarMcp"),
        title: t("app.toolbarMcpTitle"),
        count: activeMcpCount,
      },
      {
        panel: "tools",
        icon: faScrewdriverWrench,
        label: t("app.toolbarTools"),
        title: t("app.toolbarTools"),
        count: activeToolCount,
      },
    ],
    [t, useAgentsEnabled, activeAgentCount, activeSkillCount, activeMcpCount, activeToolCount],
  );

  const historyTool = useMemo<ToolbarBuiltinTool>(
    () => ({
      panel: "history",
      icon: faClockRotateLeft,
      label: t("app.toolbarHistory"),
      title: t("app.toolbarHistory"),
      count: runningSessionCount,
      waiting: waitingElsewhere,
    }),
    [t, runningSessionCount, waitingElsewhere],
  );

  const settingsTool = useMemo<ToolbarBuiltinTool>(
    () => ({
      panel: "settings",
      icon: faGear,
      label: t("app.toolbarSettings"),
      title: t("app.toolbarSettings"),
      count: 0,
    }),
    [t],
  );

  /** At most three plugin menus may sit in the row; the rest fold by policy. */
  const rowMenus = useMemo(() => splitRowPluginMenus(pluginMenus).row, [pluginMenus]);

  /** Planner slots in row order; widths are read from the mirror at measure time. */
  const slotDefs = useMemo<SlotDef[]>(
    () => [
      ...builtin.map((tool) => ({
        key: tool.panel as string,
        compactable: true,
        foldRank: BUILTIN_FOLD_RANK[tool.panel] ?? null,
      })),
      ...rowMenus.map((_, index) => ({
        key: `plugin:${index}`,
        compactable: true,
        foldRank: rowMenus.length - index,
      })),
      { key: "more", compactable: false, foldRank: null },
      { key: "sep", compactable: false, foldRank: null },
      { key: "history", compactable: true, foldRank: null },
      { key: "settings", compactable: true, foldRank: null },
    ],
    [builtin, rowMenus],
  );

  const measure = useCallback(() => {
    const actions = actionsRef.current;
    const mirror = mirrorRef.current;
    if (!actions || !mirror) return;

    const budget = actions.getBoundingClientRect().width;
    const styles = getComputedStyle(actions);
    const gap = parseFloat(styles.columnGap || styles.gap) || 2;

    const widths = new Map<string, { full: number; icon: number }>();
    mirror.querySelectorAll<HTMLElement>("[data-measure-key]").forEach((node) => {
      const key = node.dataset.measureKey ?? "";
      const entry = widths.get(key) ?? { full: 0, icon: 0 };
      const width = node.getBoundingClientRect().width;
      if (node.dataset.measureVariant === "icon") entry.icon = width;
      else entry.full = width;
      widths.set(key, entry);
    });

    const slots: ToolbarLayoutSlot[] = slotDefs.map((def) => {
      const measured = widths.get(def.key);
      const fullWidth = measured?.full ?? 0;
      const iconWidth = def.compactable ? measured?.icon || fullWidth : fullWidth;
      return { ...def, fullWidth, iconWidth };
    });

    const next = planToolbarLayout(slots, budget, gap);
    setPlan((prev) => (samePlan(prev, next) ? prev : next));
  }, [slotDefs]);

  // Everything that can change a measured width re-plans: the row itself, the
  // labels (locale), a count appearing, a plugin menu arriving. The mirror's
  // items are observed too — a webfont swap resizes them before the real row.
  const measureKey = `${locale}|${activeAgentCount}|${activeSkillCount}|${activeMcpCount}|${activeToolCount}|${useAgentsEnabled}|${runningSessionCount}|${waitingElsewhere}|${pluginMenus.length}`;

  useLayoutEffect(() => {
    measure();
    const actions = actionsRef.current;
    const mirror = mirrorRef.current;
    if (!actions || !mirror) return;
    const observer = new ResizeObserver(() => measure());
    observer.observe(actions);
    mirror
      .querySelectorAll<HTMLElement>(".toolbar-measure-item")
      .forEach((node) => observer.observe(node));
    return () => observer.disconnect();
  }, [measure, measureKey]);

  /**
   * Sliding toolbar selection.
   *
   * One fill travels between the panel buttons instead of every `.active`
   * button painting its own background. Geometry comes from the button, so a
   * locale change or a count badge widening a button is picked up; closing the
   * sidebar only fades the fill out, keeping its last position so reopening
   * the same panel does not make it jump in from the left. When the active
   * button itself has folded into the "more" panel its `.active` class is gone
   * from the row — the fill must not stay behind at a stale position, so
   * `activeShown` hides it.
   */
  useLayoutEffect(() => {
    const container = actionsRef.current;
    if (!container) return;

    const sync = () => {
      const active = container.querySelector<HTMLElement>(".toolbar-btn.active");
      if (active) {
        setIndicator({ left: active.offsetLeft, width: active.offsetWidth });
      }
    };

    sync();
    const observer = new ResizeObserver(sync);
    observer.observe(container);
    container
      .querySelectorAll<HTMLElement>(".toolbar-btn")
      .forEach((button) => observer.observe(button));
    return () => observer.disconnect();
  }, [sidebar, plan, measureKey]);

  const foldedSet = useMemo(() => {
    const set = new Set(plan.folded);
    // Plugin menus past the row cap are folded by policy, not by width.
    for (let index = rowMenus.length; index < pluginMenus.length; index += 1) {
      set.add(`plugin:${index}`);
    }
    return set;
  }, [plan, rowMenus.length, pluginMenus.length]);
  const activeShown = sidebar !== null && !foldedSet.has(sidebar);
  const visibleBuiltin = builtin.filter((tool) => !foldedSet.has(tool.panel));
  const visibleMenus = pluginMenus
    .map((entry, index) => ({ entry, index }))
    .filter(({ index }) => !foldedSet.has(`plugin:${index}`));
  const foldedBuiltin = builtin.filter((tool) => foldedSet.has(tool.panel));
  const foldedMenus = pluginMenus.filter((_, index) => foldedSet.has(`plugin:${index}`));
  const hasFolded = foldedBuiltin.length > 0 || foldedMenus.length > 0;

  return (
    <header className={`toolbar${plan.compact ? " is-compact" : ""}`} ref={headerRef}>
      <div className="toolbar-lead">
        <button
          type="button"
          className="toolbar-btn"
          onClick={onNewChat}
          title={t("app.newChatTitle")}
        >
          <FontAwesomeIcon icon={faRotateRight} />
          {t("app.newChat")}
        </button>
        <span className="toolbar-sep" aria-hidden="true" />
      </div>

      <div className="toolbar-actions" ref={actionsRef}>
        {indicator && (
          <span
            className={`toolbar-selection${activeShown ? " visible" : ""}`}
            aria-hidden="true"
            style={{
              transform: `translateX(${indicator.left}px)`,
              width: indicator.width,
            }}
          />
        )}
        {visibleBuiltin.length > 0 && (
          <div className="toolbar-group">
            {visibleBuiltin.map((tool) => (
              <CapabilityButton
                key={tool.panel}
                tool={tool}
                active={sidebar === tool.panel}
                onClick={() => onTogglePanel(tool.panel)}
              />
            ))}
          </div>
        )}
        {(visibleMenus.length > 0 || hasFolded) && (
          <div className="toolbar-group toolbar-group--plugins">
            {visibleMenus.map(({ entry, index }) => (
              <PluginMenuButton
                key={pluginMenuKey(entry, index)}
                pluginId={entry.pluginId}
                pluginName={entry.pluginName}
                menu={entry.menu}
                onRun={onRunPluginMenu}
              />
            ))}
            {hasFolded && (
              <ToolbarMoreMenu
                foldedBuiltin={foldedBuiltin}
                foldedMenus={foldedMenus}
                onTogglePanel={onTogglePanel}
                onRunPluginMenu={onRunPluginMenu}
              />
            )}
          </div>
        )}
        <span className="toolbar-sep" aria-hidden="true" />
        <CapabilityButton
          tool={historyTool}
          active={sidebar === "history"}
          onClick={() => onTogglePanel("history")}
        />
        <CapabilityButton
          tool={settingsTool}
          active={sidebar === "settings"}
          onClick={() => onTogglePanel("settings")}
        />
      </div>

      {/* Off-screen mirror: every foldable entry in both forms (label, icon
          only) plus the fixed chrome, only so `measure` can read their natural
          widths. It sits outside `.toolbar-actions` on purpose — the compact
          CSS hides labels only inside the real row. Never painted, never
          focusable. */}
      <div className="toolbar-measure" aria-hidden="true" ref={mirrorRef}>
        {builtin.map((tool) => (
          <Fragment key={`m-${tool.panel}`}>
            <div
              className="toolbar-measure-item"
              data-measure-key={tool.panel}
              data-measure-variant="full"
            >
              <CapabilityButton tool={tool} tabIndex={-1} />
            </div>
            <div
              className="toolbar-measure-item"
              data-measure-key={tool.panel}
              data-measure-variant="icon"
            >
              <CapabilityButton tool={tool} iconOnly tabIndex={-1} />
            </div>
          </Fragment>
        ))}
        {rowMenus.map((entry, index) => (
          <Fragment key={`mp-${index}`}>
            <div
              className="toolbar-measure-item"
              data-measure-key={`plugin:${index}`}
              data-measure-variant="full"
            >
              <PluginMenuButton
                pluginId={entry.pluginId}
                pluginName={entry.pluginName}
                menu={entry.menu}
                onRun={noop}
              />
            </div>
            <div
              className="toolbar-measure-item"
              data-measure-key={`plugin:${index}`}
              data-measure-variant="icon"
            >
              <PluginMenuButton
                pluginId={entry.pluginId}
                pluginName={entry.pluginName}
                menu={entry.menu}
                onRun={noop}
                iconOnly
              />
            </div>
          </Fragment>
        ))}
        <div className="toolbar-measure-item" data-measure-key="more" data-measure-variant="full">
          <button type="button" className="toolbar-btn" tabIndex={-1}>
            <FontAwesomeIcon icon={faEllipsis} />
          </button>
        </div>
        <div className="toolbar-measure-item" data-measure-key="sep" data-measure-variant="full">
          <span className="toolbar-sep" aria-hidden="true" />
        </div>
        <div className="toolbar-measure-item" data-measure-key="history" data-measure-variant="full">
          <CapabilityButton tool={historyTool} tabIndex={-1} />
        </div>
        <div className="toolbar-measure-item" data-measure-key="history" data-measure-variant="icon">
          <CapabilityButton tool={historyTool} iconOnly tabIndex={-1} />
        </div>
        <div
          className="toolbar-measure-item"
          data-measure-key="settings"
          data-measure-variant="full"
        >
          <CapabilityButton tool={settingsTool} tabIndex={-1} />
        </div>
        <div
          className="toolbar-measure-item"
          data-measure-key="settings"
          data-measure-variant="icon"
        >
          <CapabilityButton tool={settingsTool} iconOnly tabIndex={-1} />
        </div>
      </div>
    </header>
  );
}
