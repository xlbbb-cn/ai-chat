import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
    message as messageDialog,
    open as openDialog,
    save as saveDialog,
} from "@tauri-apps/plugin-dialog";
import {
    FontAwesomeIcon,
    faBell,
    faBolt,
    faClone,
    faEllipsis,
    faFolder,
    faHouse,
    faTrash,
    faWindowMaximize,
    faWindowMinimize,
    faWindowRestore,
    faXmark,
} from "../icons";
import {
    exportBackupTo,
    forgetWorkspace,
    getInstanceInfo,
    getWorkspaceDir,
    getWorkspaceHistory,
    importBackupFrom,
    openAppDataDir,
    openDeliverablesDir,
    openIssuePage,
    openMarkdownFile,
    openWorkspaceDir,
    setWorkspaceDir,
    showNotifyCard,
} from "../api";
import { useI18n } from "../i18n";
import { formatCountdown } from "../utils/time";
import type { SleepLockState, WorkspaceHistoryEntry } from "../types";

/**
 * The app ships frameless (`decorations: false`), so the drag region and the
 * window controls are ours. The bar sits above every overlay and uses the same
 * tokens as the rest of the chrome — see docs/agents/interface-design.md → Window chrome.
 */

/** `null` when the UI is opened in a plain browser (Vite preview). */
const APP_WINDOW =
    typeof window !== "undefined" && "__TAURI_INTERNALS__" in window
        ? getCurrentWindow()
        : null;

/** macOS puts the controls on the left, Windows/Linux on the right. */
const IS_MAC = navigator.userAgent.includes("Mac");

/** How long the workspace popup takes to fold up (`titlebar-menu-out` in
 *  `App.css`). The element stays mounted for exactly this long after a close
 *  request, so the collapse is seen instead of a snap. */
const CLOSE_MS = 140;

/** `…/workspaces/acme` → `acme`; falls back to the full path. */
function workspaceLabel(dir: string): string {
    return dir.split(/[\\/]/).filter(Boolean).pop() || dir;
}

/** `/home/leonard/projects/acme` → `/home/leonard/projects` (`""` at the root). */
function workspaceParent(dir: string): string {
    const index = Math.max(dir.lastIndexOf("/"), dir.lastIndexOf("\\"));
    return index > 0 ? dir.slice(0, index) : "";
}

interface Props {
    /** Backend "keep the machine awake" lock. The titlebar badge is its only
     *  surface: it is informational, not a control. */
    sleepLock: SleepLockState;
    /** Wall-clock start of the running turn (`null` while the chat is idle),
     *  so the badge counts the turn up instead of showing a static label. */
    turnStartedAt: number | null;
    /** 1 s heartbeat owned by the app shell (the delay timers use it too). */
    now: number;
    /** Runs right before a workspace switch is applied. Every sidebar panel
     *  reads workspace-scoped state (skills, memory, tools, MCP, history), so
     *  the shell closes them first instead of letting them repaint against the
     *  workspace that is being replaced. */
    onBeforeWorkspaceSwitch?: () => void;
}

export function TitleBar({
    sleepLock,
    turnStartedAt,
    now,
    onBeforeWorkspaceSwitch,
}: Props) {
    const { t } = useI18n();
    const [maximized, setMaximized] = useState(false);
    const [menuOpen, setMenuOpen] = useState(false);
    const [workspace, setWorkspace] = useState("");
    const [workspaceMenuOpen, setWorkspaceMenuOpen] = useState(false);
    /** The popup is folding away: still mounted so the collapse can be seen,
     *  already inert (its rows must not take a click or a focus target). */
    const [workspaceMenuClosing, setWorkspaceMenuClosing] = useState(false);
    const [workspaceEntries, setWorkspaceEntries] = useState<WorkspaceHistoryEntry[]>([]);
    /** A shadow window works on a temporary config copy (`instance.rs`), so
     *  its workspace switch is window-local and the switcher says so. */
    const [shadow, setShadow] = useState(false);
    const menuRef = useRef<HTMLDivElement>(null);
    const triggerRef = useRef<HTMLButtonElement>(null);
    const workspaceMenuRef = useRef<HTMLDivElement>(null);
    const workspaceTriggerRef = useRef<HTMLButtonElement>(null);
    /** Pending unmount of the collapsing popup (`CLOSE_MS`). */
    const workspaceCloseTimer = useRef<number | null>(null);
    // The maximize glyph must follow the real window state — it also changes
    // when the user double-clicks the drag region or uses the OS shortcut.
    useEffect(() => {
        if (!APP_WINDOW) return;
        let disposed = false;
        let unlisten: (() => void) | undefined;
        const sync = () => {
            APP_WINDOW?.isMaximized()
                .then((value) => {
                    if (!disposed) setMaximized(value);
                })
                .catch(() => { });
        };
        sync();
        APP_WINDOW.onResized(sync)
            .then((fn) => {
                if (disposed) fn();
                else unlisten = fn;
            })
            .catch(() => { });
        return () => {
            disposed = true;
            unlisten?.();
        };
    }, []);

    // The Rust side writes `Rabbit Chat Studio — <workspace>` into the native title (the
    // taskbar text). With no native titlebar, surface the workspace here.
    useEffect(() => {
        let disposed = false;
        const load = () => {
            getWorkspaceDir()
                .then((dir) => {
                    if (!disposed) setWorkspace(dir);
                })
                .catch(() => { });
        };
        load();
        // A shadow window (single-instance off) works on a temporary config
        // copy: switching its workspace only moves this window.
        getInstanceInfo()
            .then((info) => {
                if (!disposed) setShadow(info.role === "shadow");
            })
            .catch(() => { });
        const unlisten = listen<string>("workspace-changed", load);
        return () => {
            disposed = true;
            unlisten.then((fn) => fn()).catch(() => { });
        };
    }, []);

    const closeMenu = useCallback((refocus = false) => {
        setMenuOpen(false);
        if (refocus) triggerRef.current?.focus();
    }, []);

    /**
     * The popup folds up before it unmounts (`App.css` → `titlebar-menu-out`),
     * so closing is the visible reverse of opening instead of a snap. The
     * element stays mounted for exactly that long; `CLOSE_MS` is the one number
     * the CSS and this file share, and it is 0-length under
     * `prefers-reduced-motion` (the animation is off, the timer still ends it).
     */
    const closeWorkspaceMenu = useCallback((refocus = false) => {
        // The keyboard leaves *before* the rows go away, or focus falls back to
        // the body and the trigger loses the trail.
        if (refocus) workspaceTriggerRef.current?.focus();
        setWorkspaceMenuClosing(true);
        if (workspaceCloseTimer.current !== null) return;
        workspaceCloseTimer.current = window.setTimeout(() => {
            workspaceCloseTimer.current = null;
            setWorkspaceMenuClosing(false);
            setWorkspaceMenuOpen(false);
        }, CLOSE_MS);
    }, []);

    /** Abandon a pending collapse (the popup is re-opened or unmounted). */
    const cancelWorkspaceClose = useCallback(() => {
        if (workspaceCloseTimer.current === null) return;
        window.clearTimeout(workspaceCloseTimer.current);
        workspaceCloseTimer.current = null;
        setWorkspaceMenuClosing(false);
    }, []);

    useEffect(() => {
        return () => {
            if (workspaceCloseTimer.current !== null) {
                window.clearTimeout(workspaceCloseTimer.current);
            }
        };
    }, []);

    /**
     * A streaming reply owns the workspace it started in — its tool paths and
     * its database handle belong to that one — so switching waits for the turn
     * to end. The backend refuses the same case (`set_workspace_dir`).
     */
    const workspaceBusy = turnStartedAt !== null;

    /** Read the rows on open: another window (or Settings) may have changed
     *  the list since the last time the popup was shown. */
    const toggleWorkspaceMenu = useCallback(() => {
        if (workspaceMenuOpen) {
            // A second click during the fold means "gone now", not "wait for
            // the animation": the popup unmounts at once.
            if (workspaceMenuClosing) {
                cancelWorkspaceClose();
                setWorkspaceMenuOpen(false);
                return;
            }
            closeWorkspaceMenu();
            return;
        }
        setWorkspaceMenuOpen(true);
        getWorkspaceHistory()
            .then(setWorkspaceEntries)
            .catch(() => setWorkspaceEntries([]));
    }, [workspaceMenuOpen, workspaceMenuClosing, closeWorkspaceMenu, cancelWorkspaceClose]);

    // Keyboard path: opening lands on the current row, so Tab / Enter work
    // without a mouse and Escape hands focus back to the indicator.
    useEffect(() => {
        // A folding popup is inert: focusing a row that is about to disappear
        // would drop focus to the body.
        if (!workspaceMenuOpen || workspaceMenuClosing) return;
        const items = workspaceMenuRef.current?.querySelectorAll<HTMLButtonElement>(
            ".titlebar-menu-item:not(:disabled)"
        );
        if (!items || items.length === 0) return;
        const all = Array.from(items);
        (all.find((item) => item.classList.contains("is-current")) ?? all[0]).focus();
    }, [workspaceMenuOpen, workspaceMenuClosing]);

    // Dismiss on outside click / Escape while open (same pattern as ModelSelect).
    useEffect(() => {
        if (!menuOpen) return;
        const onPointerDown = (event: PointerEvent) => {
            if (menuRef.current?.contains(event.target as Node)) return;
            setMenuOpen(false);
        };
        const onKeyDown = (event: KeyboardEvent) => {
            if (event.key !== "Escape") return;
            event.stopPropagation();
            closeMenu(true);
        };
        document.addEventListener("pointerdown", onPointerDown, true);
        document.addEventListener("keydown", onKeyDown, true);
        return () => {
            document.removeEventListener("pointerdown", onPointerDown, true);
            document.removeEventListener("keydown", onKeyDown, true);
        };
    }, [menuOpen, closeMenu]);

    // The workspace popup dismisses the same way as the app menu.
    useEffect(() => {
        if (!workspaceMenuOpen || workspaceMenuClosing) return;
        const onPointerDown = (event: PointerEvent) => {
            if (workspaceMenuRef.current?.contains(event.target as Node)) return;
            closeWorkspaceMenu();
        };
        const onKeyDown = (event: KeyboardEvent) => {
            if (event.key !== "Escape") return;
            event.stopPropagation();
            closeWorkspaceMenu(true);
        };
        document.addEventListener("pointerdown", onPointerDown, true);
        document.addEventListener("keydown", onKeyDown, true);
        return () => {
            document.removeEventListener("pointerdown", onPointerDown, true);
            document.removeEventListener("keydown", onKeyDown, true);
        };
    }, [workspaceMenuOpen, workspaceMenuClosing, closeWorkspaceMenu]);

    /** Run a menu action, closing the popup first and surfacing failures. */
    const run = useCallback(
        async (action: () => Promise<void>) => {
            closeMenu();
            try {
                await action();
            } catch (err) {
                await messageDialog(String(err), { title: "Rabbit Chat Studio", kind: "error" })
                    .catch(() => { });
            }
        },
        [closeMenu],
    );

    /**
     * The switcher applies immediately — that is its whole point, unlike the
     * Settings form which stages `workspace_dir` behind "Save Changes". The
     * command touches only that one field and returns the resolved path, while
     * `workspace-changed` refreshes everything else in the window.
     */
    const switchWorkspace = async (dir: string | null) => {
        // The chosen row is about to fold away: hand focus back to the
        // indicator, or it would fall to the body when the row unmounts.
        closeWorkspaceMenu(true);
        onBeforeWorkspaceSwitch?.();
        try {
            setWorkspace(await setWorkspaceDir(dir));
        } catch (err) {
            await messageDialog(String(err), { title: "Rabbit Chat Studio", kind: "error" })
                .catch(() => { });
        }
    };

    /** "Choose another folder…" — the same native picker Settings uses. */
    const pickWorkspace = async () => {
        closeWorkspaceMenu(true);
        try {
            const selected = await openDialog({
                directory: true,
                multiple: false,
                title: t("app.workspacePickTitle"),
                defaultPath: workspace || undefined,
            });
            if (typeof selected === "string" && selected) await switchWorkspace(selected);
        } catch (err) {
            await messageDialog(String(err), { title: "Rabbit Chat Studio", kind: "error" })
                .catch(() => { });
        }
    };

    /**
     * The row's trailing action removes only the list entry — no filesystem
     * operation, no confirmation. Re-read the rows afterwards: `exists` /
     * `current` are derived on the backend, and the popup stays open so several
     * stale rows can be cleared in one go.
     */
    const forgetEntry = async (path: string) => {
        try {
            await forgetWorkspace(path);
            setWorkspaceEntries(await getWorkspaceHistory());
        } catch (err) {
            await messageDialog(String(err), { title: "Rabbit Chat Studio", kind: "error" })
                .catch(() => { });
        }
    };

    const handleOpenDataDir = () => run(openAppDataDir);

    const handleOpenWorkspaceDir = () => run(openWorkspaceDir);

    /** `<workspace>/.data/deliver` — the root of every session's deliverables. */
    const handleOpenDeliverablesDir = () => run(openDeliverablesDir);

    const handleSaveBackup = () =>
        run(async () => {
            const path = await saveDialog({
                defaultPath: "rabbit-chat-studio.backup.zip",
                filters: [{ name: "Backup", extensions: ["zip"] }],
            });
            if (path) await exportBackupTo(path);
        });

    const handleRestoreBackup = () =>
        run(async () => {
            const path = await openDialog({
                multiple: false,
                directory: false,
                filters: [{ name: "Backup", extensions: ["zip"] }],
            });
            if (typeof path === "string") await importBackupFrom(path);
        });

    const handleMarkdownEdit = () =>
        run(async () => {
            const path = await openDialog({
                multiple: false,
                directory: false,
                filters: [{ name: "Markdown", extensions: ["md", "markdown", "mdown", "mkd"] }],
            });
            if (typeof path === "string") await openMarkdownFile(path);
        });

    /** GitHub's new-issue page — the bug-report entry. */
    const handleReportIssue = () => run(openIssuePage);

    /** Dev builds only (`import.meta.env.DEV` gates the button): raise a real
     *  notification card through the command a settled turn uses, so the
     *  `notify` window can be exercised without waiting for a turn to finish.
     *  A plain click raises the 82px toast, Shift-click the taller card with
     *  a button row. Test copy, not UI text — it is never shipped. */
    const handleDevNotify = (withButton: boolean) => {
        showNotifyCard(
            withButton ? "Turn failed" : "Turn complete",
            withButton
                ? "A card with a Retry action — the taller 114px layout."
                : "A plain toast with no actions — the 82px layout.",
            withButton ? "error" : "done",
            undefined,
            undefined,
            withButton ? [{ id: "retry", label: "Retry" }] : undefined,
        ).catch(() => { });
    };

    /** macOS traffic lights — 12px dots in the native order (close / minimize /
     *  maximize), each carrying the platform's own glyph. A dot is its own
     *  affordance: no hover fill, no ring, no size change (App.css →
     *  `.titlebar-lights`). */
    const macControls = (
        <div className="titlebar-lights">
            <button
                type="button"
                className="titlebar-light is-close"
                onClick={() => void APP_WINDOW?.close()}
                title={t("app.windowClose")}
                aria-label={t("app.windowClose")}
                disabled={!APP_WINDOW}
            >
                <svg viewBox="0 0 12 12" aria-hidden="true">
                    <path d="M3.5 3.5 8.5 8.5M8.5 3.5 3.5 8.5" />
                </svg>
            </button>
            <button
                type="button"
                className="titlebar-light is-minimize"
                onClick={() => void APP_WINDOW?.minimize()}
                title={t("app.windowMinimize")}
                aria-label={t("app.windowMinimize")}
                disabled={!APP_WINDOW}
            >
                <svg viewBox="0 0 12 12" aria-hidden="true">
                    <path d="M3.4 6h5.2" />
                </svg>
            </button>
            <button
                type="button"
                className="titlebar-light is-maximize"
                onClick={() => void APP_WINDOW?.toggleMaximize()}
                title={maximized ? t("app.windowRestore") : t("app.windowMaximize")}
                aria-label={maximized ? t("app.windowRestore") : t("app.windowMaximize")}
                disabled={!APP_WINDOW}
            >
                <svg viewBox="0 0 12 12" aria-hidden="true">
                    <path className="solid" d="M3.9 3.9h3.5L3.9 7.4zM8.1 8.1H4.6l3.5-3.5z" />
                </svg>
            </button>
        </div>
    );

    /** The neutral icon buttons Windows and Linux keep: 34×28, muted glyph,
     *  hover fill — the OS convention on those platforms. */
    const winControls = (
        <div className="titlebar-controls">
            <button
                type="button"
                className="titlebar-btn"
                onClick={() => void APP_WINDOW?.minimize()}
                title={t("app.windowMinimize")}
                aria-label={t("app.windowMinimize")}
                disabled={!APP_WINDOW}
            >
                <FontAwesomeIcon icon={faWindowMinimize} />
            </button>
            <button
                type="button"
                className="titlebar-btn"
                onClick={() => void APP_WINDOW?.toggleMaximize()}
                title={maximized ? t("app.windowRestore") : t("app.windowMaximize")}
                aria-label={maximized ? t("app.windowRestore") : t("app.windowMaximize")}
                disabled={!APP_WINDOW}
            >
                <FontAwesomeIcon icon={maximized ? faWindowRestore : faWindowMaximize} />
            </button>
            <button
                type="button"
                className="titlebar-btn is-close"
                onClick={() => void APP_WINDOW?.close()}
                title={t("app.windowClose")}
                aria-label={t("app.windowClose")}
                disabled={!APP_WINDOW}
            >
                <FontAwesomeIcon icon={faXmark} />
            </button>
        </div>
    );

    return (
        <header className="titlebar" data-tauri-drag-region>
            {IS_MAC && macControls}
            <div className="titlebar-drag" data-tauri-drag-region>
                {/* Every window opens with a mark, never a word: the `[shadow]`
                    suffix welded to the wordmark read as part of the app's name,
                    and the leading glyph is where a titlebar states which window
                    this is — before the user saves settings that will not
                    survive. Primary window: the house, the one whose settings
                    and history are the real ones. Shadow window: the copy glyph,
                    a temporary config riding the shared history. One 10px box,
                    centred by this row the way the workspace folder glyph is, so
                    the title's own 12px × 1.4 line box — the one that lands the
                    left cluster on one ink line (interface-design.md, Window
                    chrome) — never moves, and the wordmark starts at the same x
                    in both roles. The words live in the tooltip. */}
                <span
                    className="titlebar-window-mark"
                    role="img"
                    aria-label={t(shadow ? "app.workspaceShadowNote" : "app.workspacePrimaryNote")}
                    title={t(shadow ? "app.workspaceShadowNote" : "app.workspacePrimaryNote")}
                    data-tauri-drag-region
                >
                    <FontAwesomeIcon icon={shadow ? faClone : faHouse} />
                </span>
                <span className="titlebar-title" data-tauri-drag-region>
                    {"Rabbit Chat Studio"}
                </span>
                {workspace && (
                    <div className="titlebar-workspace-wrap" ref={workspaceMenuRef}>
                        <button
                            ref={workspaceTriggerRef}
                            type="button"
                            className={`titlebar-workspace ${workspaceMenuOpen && !workspaceMenuClosing ? "is-open" : ""}`}
                            title={workspace}
                            aria-label={t("app.workspaceSwitchAria", {
                                workspace: workspaceLabel(workspace),
                            })}
                            aria-haspopup="menu"
                            aria-expanded={workspaceMenuOpen && !workspaceMenuClosing}
                            onClick={toggleWorkspaceMenu}
                        >
                            {/* The glyph says what the name cannot: this is a
                               directory, not a document or a session. It rides
                               the control's own ink (`--c-muted` at rest,
                               `--c-text` on hover), so the single colour change
                               still covers the whole control. */}
                            <span className="titlebar-workspace-icon" aria-hidden="true">
                                <FontAwesomeIcon icon={faFolder} />
                            </span>
                            <span className="titlebar-workspace-name">
                                {workspaceLabel(workspace)}
                            </span>
                        </button>
                        {workspaceMenuOpen && (
                            <div
                                className={`titlebar-menu titlebar-workspace-menu${workspaceMenuClosing ? " is-closing" : ""}`}
                                role="menu"
                                aria-label={t("app.workspaceSwitch")}
                            >
                                {workspaceEntries.map((entry) => (
                                    /* A row is the switch button plus an optional remove
                                       action. The wrapper keeps them separate: a button
                                       inside a button is invalid HTML, and the remove
                                       click must never trigger a switch. */
                                    <div className="titlebar-workspace-row" key={entry.path}>
                                        <button
                                            type="button"
                                            role="menuitemradio"
                                            aria-checked={entry.current}
                                            className={`titlebar-menu-item titlebar-workspace-item ${entry.current
                                                ? "is-current"
                                                : ""
                                                }`}
                                            title={entry.path}
                                            disabled={workspaceBusy}
                                            onClick={() => void switchWorkspace(entry.path)}
                                        >
                                            <span className="workspace-item-name">
                                                {workspaceLabel(entry.path)}
                                            </span>
                                            <span className="workspace-item-path">
                                                {workspaceParent(entry.path)}
                                            </span>
                                            {entry.current ? (
                                                <span className="workspace-item-note">
                                                    {t("app.workspaceCurrent")}
                                                </span>
                                            ) : (
                                                !entry.exists && (
                                                    <span className="workspace-item-note is-missing">
                                                        {t("app.workspaceMissing")}
                                                    </span>
                                                )
                                            )}
                                        </button>
                                        {!entry.current && !workspaceBusy && (
                                            <button
                                                type="button"
                                                className="workspace-item-remove"
                                                title={t("app.workspaceRemove")}
                                                aria-label={`${workspaceLabel(entry.path)} — ${t("app.workspaceRemove")}`}
                                                onClick={(event) => {
                                                    event.stopPropagation();
                                                    void forgetEntry(entry.path);
                                                }}
                                            >
                                                <FontAwesomeIcon icon={faTrash} />
                                            </button>
                                        )}
                                    </div>
                                ))}
                                {workspaceBusy && (
                                    <p className="titlebar-menu-note">
                                        {t("app.workspaceBusy")}
                                    </p>
                                )}
                                {workspaceEntries.length > 0 && (
                                    <div className="titlebar-menu-sep" role="separator" />
                                )}
                                <button
                                    type="button"
                                    role="menuitem"
                                    className="titlebar-menu-item"
                                    disabled={workspaceBusy}
                                    onClick={() => void pickWorkspace()}
                                >
                                    {t("app.workspacePickOther")}
                                </button>
                                {shadow && (
                                    <p className="titlebar-menu-note">
                                        {t("app.workspaceShadowNote")}
                                    </p>
                                )}
                            </div>
                        )}
                    </div>
                )}
                {sleepLock.active && (
                    <span
                        className="sleep-lock-badge"
                        title={t("app.timers.sleepLockHint")}
                        data-tauri-drag-region
                    >
                        <FontAwesomeIcon icon={faBolt} />
                        {turnStartedAt !== null
                            ? t("app.timers.sleepLockRunning", {
                                  time: formatCountdown(now - turnStartedAt),
                              })
                            : t("app.timers.sleepLock")}
                    </span>
                )}
            </div>
            {import.meta.env.DEV && (
                <button
                    type="button"
                    className="titlebar-btn"
                    onClick={(event) => handleDevNotify(event.shiftKey)}
                    title={t("app.devNotifyTitle")}
                    aria-label={t("app.devNotify")}
                >
                    <FontAwesomeIcon icon={faBell} />
                </button>
            )}
            <div className="titlebar-menu-wrap" ref={menuRef}>
                <button
                    ref={triggerRef}
                    type="button"
                    className={`titlebar-btn ${menuOpen ? "active" : ""}`}
                    onClick={() => setMenuOpen((open) => !open)}
                    title={t("app.appMenu")}
                    aria-label={t("app.appMenu")}
                    aria-haspopup="menu"
                    aria-expanded={menuOpen}
                >
                    <FontAwesomeIcon icon={faEllipsis} />
                </button>
                {menuOpen && (
                    <div className="titlebar-menu" role="menu">
                        <button
                            type="button"
                            role="menuitem"
                            className="titlebar-menu-item"
                            onClick={handleOpenDeliverablesDir}
                        >
                            {t("app.appMenuOpenDeliverables")}
                        </button>
                        <button
                            type="button"
                            role="menuitem"
                            className="titlebar-menu-item"
                            onClick={handleOpenWorkspaceDir}
                        >
                            {t("app.appMenuOpenWorkspaceDir")}
                        </button>
                        <button
                            type="button"
                            role="menuitem"
                            className="titlebar-menu-item"
                            onClick={handleOpenDataDir}
                        >
                            {t("app.appMenuOpenDataDir")}
                        </button>
                        <div className="titlebar-menu-sep" role="separator" />
                        <button
                            type="button"
                            role="menuitem"
                            className="titlebar-menu-item"
                            onClick={handleSaveBackup}
                        >
                            {t("app.appMenuSaveBackup")}
                        </button>
                        <button
                            type="button"
                            role="menuitem"
                            className="titlebar-menu-item"
                            onClick={handleRestoreBackup}
                        >
                            {t("app.appMenuRestoreBackup")}
                        </button>
                        <div className="titlebar-menu-sep" role="separator" />
                        <button
                            type="button"
                            role="menuitem"
                            className="titlebar-menu-item"
                            onClick={handleMarkdownEdit}
                        >
                            {t("app.appMenuMarkdownEdit")}
                        </button>
                        <div className="titlebar-menu-sep" role="separator" />
                        <button
                            type="button"
                            role="menuitem"
                            className="titlebar-menu-item"
                            onClick={handleReportIssue}
                        >
                            {t("app.appMenuReportIssue")}
                        </button>
                    </div>
                )}
            </div>
            {!IS_MAC && winControls}
        </header>
    );
}
