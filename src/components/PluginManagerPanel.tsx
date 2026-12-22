/**
 * The plugin manager: the plugin list, live instance state, bus traffic, logs
 * and one settings page per plugin.
 *
 * Rendered inside `PluginManagerModal`, a modal in the main window. Everything
 * it shows comes from the commands in `src-tauri/src/ipc/plugins_config.rs`;
 * nothing here talks to the bus directly — the panel is a viewer over
 * `PluginHost`.
 *
 * Settings pages come in two shapes, both served as `PluginConfigView.mode`:
 * `schema` renders the generic form built from `config.schema.yaml`, `page`
 * means the plugin ships its own HTML, shown in `PluginPageModal` (the values
 * it edits are the same `config.yaml`). `none` means the plugin declares no
 * settings.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { PluginPageModal } from "./PluginPageModal";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import {
    exportPluginPackage,
    getPluginBusRecords,
    getPluginConfig,
    getPluginLogs,
    getPluginManagerState,
    importPluginPackage,
    listIpcCapabilities,
    reloadPlugins,
    resetPluginConfig,
    savePluginConfig,
    savePluginIpc,
    startPlugin,
    stopPlugin,
} from "../api";
import type {
    PluginBusRecord,
    PluginConfigField,
    PluginConfigView,
    PluginEntry,
    PluginFieldError,
    PluginInstanceView,
    IpcCapabilityGroup,
    PluginIpcPolicy,
    PluginLogEntry,
    PluginManagerState,
    PluginExportReport,
    PluginTransport,
} from "../types";
import { useI18n, type MessageKey } from "../i18n";
import {
    FontAwesomeIcon,
    faBookOpen,
    faBoxOpen,
    faChevronDown,
    faChevronRight,
    faFileArrowDown,
    faXmark,
} from "../icons";
// Draft values, the `reveal_when` gate and the client-side copy of the Rust
// validator all live in `pluginForm.ts`, where `npm test` can reach them.
import {
    defaultsFromForm,
    dirtyKeys,
    draftIssues,
    fieldsOf,
    firstIssueKey,
    reveals,
    sameValue,
    valuesFromForm,
} from "../pluginForm";
import {
    CapabilityGroup,
    ImportedCapabilities,
    grants,
} from "./PluginCapabilities";
import { PluginHelpSheet } from "./PluginHelpSheet";
import { PluginField } from "./PluginField";
import { Portal } from "./Portal";
import "./PluginManagerPanel.css";

/** Bus audit ring shown in the footer. */
const BUS_LIMIT = 24;
/** Remembered fold state of the bus strip: a debugging view, not a default. */
const BUS_OPEN_KEY = "ai-chat.plugin-bus-open";
/** Log lines kept for the selected plugin. */
const LOG_LIMIT = 160;

/** Wire value → message key; keeps `t()` on the literal union. */
const TRANSPORT_LABEL: Record<PluginTransport, MessageKey> = {
    spawn: "plugins.transportSpawn",
    service: "plugins.transportService",
    both: "plugins.transportBoth",
};

const STATE_LABEL: Record<string, MessageKey> = {
    starting: "plugins.stateStarting",
    ready: "plugins.stateReady",
    failed: "plugins.stateFailed",
    stopped: "plugins.stateStopped",
};

function timeOf(ts: number): string {
    const d = new Date(ts);
    const pad = (n: number, w = 2) => String(n).padStart(w, "0");
    return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}.${pad(d.getMilliseconds(), 3)}`;
}

/**
 * The bridge policy as the editor holds it: the two lists stay *text* while the
 * user types, because joining `string[]` back on every keystroke swallows the
 * newline that was meant to start the next name.
 */
interface IpcDraft {
    enabled: boolean;
    allow: string;
    events: string;
    turns: boolean;
    calls: number;
    turnsPerMinute: number;
}

function ipcDraftFrom(policy: PluginIpcPolicy): IpcDraft {
    return {
        enabled: policy.enabled,
        allow: policy.allow.join("\n"),
        events: policy.events.join("\n"),
        turns: policy.turns,
        calls: policy.calls_per_minute,
        turnsPerMinute: policy.turns_per_minute,
    };
}

/** One name per line, blanks dropped — the shape the backend validates. */
function namesOf(text: string): string[] {
    return text
        .split("\n")
        .map((line) => line.trim())
        .filter((line) => line.length > 0);
}

/**
 * Flip one method in an allow list, keeping the text the user typed: a granted
 * name is removed by dropping the exact line (a `prefix.*` that covers it is
 * kept — it may cover other names too, and the hint says so); a missing one is
 * appended.
 */
function toggled(allow: string, method: string, on: boolean): string {
    const lines = allow.split("\n");
    if (on) {
        if (grants(namesOf(allow), method)) return allow;
        const text = lines.join("\n").replace(/\n+$/, "");
        return text.length === 0 ? method : text + "\n" + method;
    }
    return lines.filter((l) => l.trim() !== method).join("\n");
}


function ipcPolicyFrom(draft: IpcDraft): PluginIpcPolicy {
    return {
        enabled: draft.enabled,
        allow: namesOf(draft.allow),
        events: namesOf(draft.events),
        turns: draft.turns,
        calls_per_minute: Math.max(0, Math.trunc(draft.calls) || 0),
        turns_per_minute: Math.max(0, Math.trunc(draft.turnsPerMinute) || 0),
    };
}

interface Props {
    /** Plugin to select on open — a plugin toolbar menu names its own. */
    pluginId?: string | null;
    onClose: () => void;
}

export function PluginManagerPanel({ pluginId = null, onClose }: Props) {
    const { t } = useI18n();
    const [state, setState] = useState<PluginManagerState | null>(null);
    const [selected, setSelected] = useState<string | null>(pluginId);
    const [config, setConfig] = useState<PluginConfigView | null>(null);
    const [draft, setDraft] = useState<Record<string, unknown>>({});
    /** What the backend served: the baseline "unsaved changes" is measured from. */
    const [initial, setInitial] = useState<Record<string, unknown>>({});
    /** Defaults the schema declares, for the per-field reset. */
    const [defaults, setDefaults] = useState<Record<string, unknown>>({});
    /** `null` until the user edits: an untouched section owes the backend nothing. */
    const [ipcDraft, setIpcDraft] = useState<IpcDraft | null>(null);
    /** The bridge's method table: static, fetched once per mount. */
    const [capabilities, setCapabilities] = useState<IpcCapabilityGroup[]>([]);
    /** What the plugin the last import installed can reach, shown under the notice. */
    const [importedIpc, setImportedIpc] = useState<PluginIpcPolicy | null>(null);
    useEffect(() => {
        let alive = true;
        listIpcCapabilities()
            .then((groups) => alive && setCapabilities(groups))
            .catch(() => undefined);
        return () => {
            alive = false;
        };
    }, []);
    const [errors, setErrors] = useState<PluginFieldError[]>([]);
    const [logs, setLogs] = useState<PluginLogEntry[]>([]);
    const [bus, setBus] = useState<PluginBusRecord[]>([]);
    const [busy, setBusy] = useState<string | null>(null);
    const [helpOpen, setHelpOpen] = useState(false);
    const [notice, setNotice] = useState<string | null>(null);
    const [copied, setCopied] = useState<string | null>(null);
    const [search, setSearch] = useState("");
    const [noticeTone, setNoticeTone] = useState<"info" | "error">("info");
    /** The finished export, shown in its own dismissible dialog instead of the
     * one-line notice: the "left out" list alone can run to a dozen paths. */
    const [exportReport, setExportReport] = useState<PluginExportReport | null>(null);
    /** The selected plugin's own settings page, while its modal is open. */
    const [pageOpen, setPageOpen] = useState(false);
    /** The bus strip is 156px of a short window; it folds like any side panel. */
    const [busOpen, setBusOpen] = useState(() => {
        try {
            return window.localStorage.getItem(BUS_OPEN_KEY) !== "0";
        } catch {
            return true;
        }
    });
    const logTail = useRef<HTMLDivElement | null>(null);

    function toggleBus() {
        setBusOpen((open) => {
            const next = !open;
            try {
                window.localStorage.setItem(BUS_OPEN_KEY, next ? "1" : "0");
            } catch {
                /* storage can be unavailable (private mode) — the strip still folds */
            }
            return next;
        });
    }

    /**
     * Install a page the backend served: the draft, the baseline it is compared
     * against, and the defaults a single field can be reset to.
     */
    const adopt = useCallback((view: PluginConfigView) => {
        const next = valuesFromForm(view);
        setConfig(view);
        setDraft(next);
        setInitial(next);
        setDefaults(defaultsFromForm(view));
    }, []);

    /** One notice line, coloured by whether it reports success or failure. */
    function notify(message: string, tone: "info" | "error" = "info") {
        setNotice(message);
        setNoticeTone(tone);
    }

    const refresh = useCallback(async () => {
        try {
            const [next, records] = await Promise.all([
                getPluginManagerState(),
                getPluginBusRecords(BUS_LIMIT),
            ]);
            setState(next);
            // Newest first in the footer strip.
            setBus([...records].reverse());
            setSelected((prev) =>
                prev && next.plugins.some((plugin) => plugin.id === prev)
                    ? prev
                    : next.plugins[0]?.id ?? null
            );
        } catch (err) {
            notify(String(err), "error");
        }
    }, []);

    useEffect(() => {
        void refresh();
    }, [refresh]);

    // A plugin toolbar menu names the plugin it wants selected on open; an id
    // the roster does not know is replaced by the first one in `refresh()`.
    useEffect(() => {
        if (pluginId) setSelected(pluginId);
    }, [pluginId]);

    // Live updates: instance state flips and bus traffic. Cheap to listen to,
    // and the modal is only mounted while the user is looking at it.
    useEffect(() => {
        let disposed = false;
        const stops: Promise<UnlistenFn>[] = [
            listen("plugin-state", () => {
                if (!disposed) void refresh();
            }),
            // The bus ships its records in batches, newest last; the strip is
            // newest first and appends them straight from the payload, so one
            // message no longer costs a round trip that re-read the whole ring.
            listen<PluginBusRecord[]>("plugin-bus-batch", (event) => {
                if (disposed || !Array.isArray(event.payload)) return;
                const incoming = [...event.payload].reverse();
                setBus((current) => {
                    // A record may already be in the row set: the initial fetch
                    // and the first batch overlap. `seq` is monotonic, so only
                    // the newer ones are new.
                    const newest = current[0]?.seq ?? 0;
                    const fresh = incoming.filter((record) => record.seq > newest);
                    if (fresh.length === 0) return current;
                    return [...fresh, ...current].slice(0, BUS_LIMIT);
                });
            }),
        ];
        return () => {
            disposed = true;
            stops.forEach((p) => p.then((fn) => fn()).catch(() => {}));
        };
    }, [refresh]);

    // Load the selected plugin's settings page and log tail.
    useEffect(() => {
        // A different plugin has a different policy; the edit is per selection.
        setIpcDraft(null);
        // ...and a different page: the modal belongs to the selection it opened
        // for, never to the plugin picked next.
        setPageOpen(false);
        if (!selected) {
            setConfig(null);
            setLogs([]);
            return;
        }
        let disposed = false;
        Promise.all([getPluginConfig(selected), getPluginLogs(selected, LOG_LIMIT)])
            .then(([view, entries]) => {
                if (disposed) return;
                adopt(view);
                setErrors([]);
                setLogs(entries);
            })
            .catch((err) => {
                if (!disposed) notify(String(err), "error");
            });
        return () => {
            disposed = true;
        };
    }, [selected, adopt]);

    useEffect(() => {
        const tail = logTail.current;
        if (tail) tail.scrollTop = tail.scrollHeight;
    }, [logs]);

    const plugin = useMemo(
        () => state?.plugins.find((p) => p.id === selected) ?? null,
        [state, selected]
    );
    const instances = useMemo(
        () => state?.instances.filter((instance) => instance.plugin_id === selected) ?? [],
        [state, selected]
    );
    /** What the ipc section shows: the saved policy until the user touches it. */
    const ipc = useMemo(
        () => ipcDraft ?? (plugin ? ipcDraftFrom(plugin.ipc) : null),
        [ipcDraft, plugin]
    );
    // The column is short, but a workspace may hold a few dozen plugins once
    // they are importable; filtering by name, id, description or tool name
    // finds one faster than reading the list.
    const filtered = useMemo(() => {
        const list = state?.plugins ?? [];
        const query = search.trim().toLowerCase();
        if (!query) return list;
        return list.filter(
            (entry) =>
                entry.name.toLowerCase().includes(query) ||
                entry.id.toLowerCase().includes(query) ||
                entry.description.toLowerCase().includes(query) ||
                entry.tools.some((tool) => tool.toLowerCase().includes(query))
        );
    }, [state, search]);

    const setValue = useCallback((key: string, value: unknown) => {
        setDraft((prev) => ({ ...prev, [key]: value }));
        // The field changed, so the backend's verdict on the old value is
        // history: keeping it would leave a red line under a fixed input.
        setErrors((prev) =>
            prev.some((entry) => entry.key === key)
                ? prev.filter((entry) => entry.key !== key)
                : prev
        );
    }, []);

    /** Live validation: what the form already knows about itself. */
    const issues = useMemo(() => draftIssues(config?.form ?? null, draft), [config, draft]);
    const dirty = useMemo(
        () => dirtyKeys(config?.form ?? null, draft, initial),
        [config, draft, initial]
    );
    const dirtyCount = dirty.length;
    /** Errors on fields `reveal_when` hides: listed under the form, not dropped. */
    const hiddenErrors = useMemo(() => {
        if (!config?.form) return [];
        return errors.filter((entry) => {
            if (!entry.key) return false;
            const field = fieldsOf(config.form).find((candidate) => candidate.key === entry.key);
            return field ? !reveals(field, draft) : false;
        });
    }, [errors, config, draft]);

    function scrollToField(key: string | undefined) {
        if (!key) return;
        const node = document.querySelector(`[data-field-key="${CSS.escape(key)}"]`);
        node?.scrollIntoView({ block: "center", behavior: "smooth" });
    }

    function discardDraft() {
        setDraft(initial);
        setErrors([]);
    }

    /** One field, with its live issue and the default it can go back to. */
    function renderField(field: PluginConfigField) {
        const resettable =
            Object.prototype.hasOwnProperty.call(defaults, field.key) &&
            !sameValue(draft[field.key], defaults[field.key]);
        return (
            <div
                className={`pm-grid-cell ${field.span === 2 ? "pm-span-2" : ""}`}
                key={field.key}
            >
                <PluginField
                    field={field}
                    value={draft[field.key]}
                    error={errorFor(field.key)}
                    issue={issues.get(field.key) ?? null}
                    onChange={setValue}
                    onReset={
                        resettable
                            ? () => setValue(field.key, defaults[field.key])
                            : undefined
                    }
                />
            </div>
        );
    }

    async function handleSave() {
        if (!selected) return;
        // The backend's own rules, applied before the round trip: a field that
        // is already wrong must not cost the page its other errors.
        const blocked = config?.form
            ? firstIssueKey(config.form, draft, issues)
            : null;
        if (blocked) {
            scrollToField(blocked);
            return;
        }
        setBusy("save");
        setNotice(null);
        try {
            const view = await savePluginConfig(selected, draft);
            adopt(view);
            setErrors(view.errors ?? []);
            if (view.errors?.length) scrollToField(view.errors.find((entry) => entry.key)?.key);
            else notify(t("plugins.saved"));
            await refresh();
        } catch (err) {
            // A validation failure arrives as `[{ key, message }]`.
            if (Array.isArray(err)) {
                const failed = err as PluginFieldError[];
                setErrors(failed);
                scrollToField(failed.find((entry) => entry.key)?.key);
            } else notify(String(err), "error");
        } finally {
            setBusy(null);
        }
    }

    async function handleReset() {
        if (!selected) return;
        setBusy("reset");
        setNotice(null);
        try {
            const view = await resetPluginConfig(selected);
            adopt(view);
            setErrors([]);
            notify(t("plugins.saved"));
            await refresh();
        } catch (err) {
            notify(String(err), "error");
        } finally {
            setBusy(null);
        }
    }

    async function handleSaveIpc() {
        if (!plugin || !ipc) return;
        setBusy("ipc");
        setNotice(null);
        try {
            await savePluginIpc(plugin.id, ipcPolicyFrom(ipc));
            // Drop the draft: the section then shows what the backend stored,
            // which is also how a rejected rule surfaces.
            setIpcDraft(null);
            notify(t("plugins.saved"));
            await refresh();
        } catch (err) {
            notify(String(err), "error");
        } finally {
            setBusy(null);
        }
    }

    async function handleLifecycle(kind: "start" | "stop" | "reload") {
        setBusy(kind);
        setNotice(null);
        try {
            if (kind === "start" && selected) await startPlugin(selected);
            else if (kind === "stop" && selected) await stopPlugin(selected);
            else await reloadPlugins();
            await refresh();
        } catch (err) {
            notify(String(err), "error");
        } finally {
            setBusy(null);
        }
    }

    /**
     * Import a `.zip` package. The backend stages the folder, validates the
     * manifest, stops the instances of a plugin it replaces and keeps the old
     * copy under `.data/plugin-backups/`. It then checks the runtime the way a
     * spawn would (interpreter, declared dependencies) and installs what the
     * folder declares, so the notice says whether the plugin can start.
     */
    async function handleImport() {
        setBusy("import");
        setNotice(null);
        try {
            const picked = await openDialog({
                multiple: false,
                directory: false,
                title: t("plugins.package.importTitle"),
                filters: [{ name: t("plugins.package.filter"), extensions: ["zip"] }],
            });
            if (!picked || Array.isArray(picked)) return;
            const report = await importPluginPackage(picked);
            await refresh();
            setSelected(report.plugin.id);
            const policy = report.plugin.ipc;
            setImportedIpc(policy && policy.enabled ? policy : null);
            const parts = [
                t("plugins.package.imported", {
                    name: report.plugin.name || report.plugin.id,
                    files: report.files,
                }),
            ];
            if (report.replaced) {
                parts.push(t("plugins.package.importReplace", { dir: report.replaced }));
            }
            const runtime = report.runtime;
            if (runtime && runtime.problems.length > 0) {
                // Installed, but not startable: list every problem (each carries
                // its fix) and make the notice an error so it is not missed.
                parts.push(t("plugins.package.runtimeNotReady"));
                parts.push(...runtime.problems);
                notify(parts.join(" · "), "error");
                return;
            }
            if (runtime) {
                parts.push(t("plugins.package.runtimeReady"));
            }
            notify(parts.join(" · "));
        } catch (err) {
            notify(t("plugins.package.importFailed", { message: String(err) }), "error");
        } finally {
            setBusy(null);
        }
    }

    /** Export the selected plugin to the `.zip` the user names. */
    async function handleExport() {
        if (!plugin) return;
        setBusy("export");
        setNotice(null);
        try {
            const picked = await saveDialog({
                title: t("plugins.package.exportTitle", { name: plugin.name }),
                defaultPath: `${plugin.id}-${plugin.version || "0.0.0"}.zip`,
                filters: [{ name: t("plugins.package.filter"), extensions: ["zip"] }],
            });
            if (!picked || Array.isArray(picked)) return;
            const report = await exportPluginPackage(plugin.id, picked);
            setExportReport(report);
        } catch (err) {
            notify(t("plugins.package.exportFailed", { message: String(err) }), "error");
        } finally {
            setBusy(null);
        }
    }

    /** The result dialog closes on ×, Esc or a click on the scrim — unlike the
     * wait modal it is a finished report, nothing is running behind it. */
    useEffect(() => {
        if (!exportReport) return;
        const onKey = (event: KeyboardEvent) => {
            if (event.key === "Escape") setExportReport(null);
        };
        window.addEventListener("keydown", onKey);
        return () => window.removeEventListener("keydown", onKey);
    }, [exportReport]);

    /** Notes that ride along with a finished export, in the order they matter. */
    const exportNotes = useMemo(() => {
        const report = exportReport;
        if (!report) return [];
        const notes: string[] = [];
        if (report.secrets_removed > 0) {
            notes.push(t("plugins.package.exportedSecrets", { count: report.secrets_removed }));
        }
        if (report.settings_note) {
            notes.push(t("plugins.package.exportedSettingsSkipped", { reason: report.settings_note }));
        } else if (!report.settings_exported) {
            notes.push(t("plugins.package.exportedNoSettings"));
        }
        return notes;
    }, [exportReport, t]);

    // Hidden files, editor backups and symlinks never travel; say which, so
    // nobody assumes a `.env` went with the package.
    const exportLeftOut = exportReport?.skipped_names ?? [];
    const exportLeftOutEnv = exportLeftOut.some((name) => /(^|\/)\.env($|\.)/.test(name));

    async function copy(text: string, tag: string) {
        try {
            await navigator.clipboard.writeText(text);
            setCopied(tag);
            window.setTimeout(() => setCopied(null), 1200);
        } catch {
            notify(text);
        }
    }

    const globalError = errors.find((error) => !error.key);
    const errorFor = (key: string) => errors.find((error) => error.key === key)?.message;

    return (
        <div
            className="pm-root"
            onKeyDown={(event) => {
                // Ctrl/Cmd+S is muscle memory; while the modal is open it is
                // the surface the user works in, so the shortcut never
                // shadows a browser's own save.
                if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
                    event.preventDefault();
                    if (dirtyCount > 0 && busy === null) void handleSave();
                }
            }}
        >
            <header className="pm-header">
                <div className="pm-heading">
                    <div className="pm-title-row">
                        <h1>{t("plugins.windowTitle")}</h1>
                        <button
                            type="button"
                            className="close-btn"
                            onClick={() => setHelpOpen(true)}
                            aria-label={t("plugins.help.open")}
                            title={t("plugins.help.open")}
                        >
                            <FontAwesomeIcon icon={faBookOpen} />
                        </button>
                    </div>
                    <p>{t("plugins.subtitle")}</p>
                </div>
                <div className="pm-header-actions">
                    {/* The endpoint a service plugin dials. A `managed` one
                        gets it in its environment instead; this button is for
                        the process the user starts outside the app. */}
                    {state?.endpoint && (
                        <button
                            type="button"
                            className="btn-secondary pm-action"
                            onClick={() =>
                                void copy(
                                    JSON.stringify({
                                        address: state.endpoint!.address,
                                        token: state.endpoint!.token,
                                    }),
                                    "endpoint"
                                )
                            }
                            title={t("plugins.copyEndpointHint", {
                                address: state.endpoint.address,
                            })}
                        >
                            {copied === "endpoint"
                                ? t("plugins.copied")
                                : t("plugins.copyEndpoint")}
                        </button>
                    )}
                    <button
                        type="button"
                        className="btn-secondary pm-action"
                        onClick={() => void handleImport()}
                        disabled={busy !== null}
                        title={t("plugins.package.hint")}
                    >
                        <FontAwesomeIcon icon={faBoxOpen} aria-hidden="true" />
                        {busy === "import"
                            ? t("plugins.package.importPreparing")
                            : t("plugins.package.import")}
                    </button>
                    <button
                        type="button"
                        className="btn-secondary pm-action"
                        onClick={() => void refresh()}
                        disabled={busy !== null}
                    >
                        {t("plugins.refresh")}
                    </button>
                    <button
                        type="button"
                        className="btn-secondary pm-action"
                        onClick={() => void handleLifecycle("reload")}
                        disabled={busy !== null}
                    >
                        {t("plugins.reload")}
                    </button>
                    <button
                        type="button"
                        className="close-btn"
                        onClick={onClose}
                        aria-label={t("common.close")}
                    >
                        <FontAwesomeIcon icon={faXmark} />
                    </button>
                </div>
            </header>

            {/* Package import / export run on a worker thread; the modal
                blocks the panel until the command answers. It has no close
                control on purpose: an import that is mid-rollback cannot be
                cancelled, and a dismissible "please wait" invites clicking. */}
            {(busy === "import" || busy === "export") && (
                <Portal>
                    <div
                        className="pm-sheet-backdrop pm-busy"
                        role="dialog"
                        aria-modal="true"
                        aria-busy="true"
                        aria-label={t("plugins.package.busyAria")}
                    >
                        <div className="pm-busy-card">
                            <span className="pm-busy-spinner" aria-hidden="true" />
                            <div>
                                <div className="pm-busy-title">
                                    {busy === "import"
                                        ? t("plugins.package.busyImporting")
                                        : t("plugins.package.busyExporting")}
                                </div>
                                <div className="pm-busy-hint">
                                    {busy === "import"
                                        ? t("plugins.package.importHint")
                                        : t("plugins.package.exportHint")}
                                </div>
                            </div>
                        </div>
                    </div>
                </Portal>
            )}

            {helpOpen && <PluginHelpSheet onClose={() => setHelpOpen(false)} />}

            {pageOpen && selected && (
                <Portal>
                    <PluginPageModal
                        pluginId={selected}
                        onClose={() => setPageOpen(false)}
                    />
                </Portal>
            )}

            {exportReport && (
                <Portal>
                    <div
                        className="pm-sheet-backdrop pm-result"
                        role="presentation"
                        onClick={() => setExportReport(null)}
                    >
                        <div
                            className="pm-result-card"
                            role="dialog"
                            aria-modal="true"
                            aria-labelledby="pm-export-done-title"
                            onClick={(event) => event.stopPropagation()}
                        >
                            <div className="pm-result-head">
                                <div className="pm-result-title" id="pm-export-done-title">
                                    {t("plugins.package.exportDoneTitle")}
                                </div>
                                <button
                                    type="button"
                                    className="pm-icon-btn pm-result-close"
                                    aria-label={t("common.close")}
                                    onClick={() => setExportReport(null)}
                                >
                                    <FontAwesomeIcon icon={faXmark} />
                                </button>
                            </div>
                            <div className="pm-result-body">
                                <p className="pm-result-line">
                                    {t("plugins.package.exportedCount", {
                                        count: exportReport.files,
                                    })}
                                </p>
                                <code className="pm-result-path">{exportReport.path}</code>
                                {exportNotes.length > 0 && (
                                    <ul className="pm-result-notes">
                                        {exportNotes.map((note) => (
                                            <li key={note}>{note}</li>
                                        ))}
                                    </ul>
                                )}
                                {exportLeftOut.length > 0 && (
                                    <div className="pm-result-skipped">
                                        <div className="pm-result-skipped-head">
                                            {t("plugins.package.exportedSkippedCount", {
                                                count: exportLeftOut.length,
                                            })}
                                        </div>
                                        <ul className="pm-result-skipped-list">
                                            {exportLeftOut.map((name) => (
                                                <li key={name}>
                                                    <code>{name}</code>
                                                </li>
                                            ))}
                                        </ul>
                                        {exportLeftOutEnv && (
                                            <div className="pm-result-skipped-env">
                                                {t("plugins.package.exportedSkippedEnv")}
                                            </div>
                                        )}
                                    </div>
                                )}
                            </div>
                            <div className="pm-result-actions">
                                <button
                                    type="button"
                                    className="btn-secondary"
                                    onClick={() => {
                                        void revealItemInDir(exportReport.path).catch(() => {});
                                    }}
                                >
                                    {t("plugins.package.revealExport")}
                                </button>
                                <button
                                    type="button"
                                    className="btn-primary"
                                    onClick={() => setExportReport(null)}
                                >
                                    {t("common.close")}
                                </button>
                            </div>
                        </div>
                    </div>
                </Portal>
            )}

            {state && state.issues.length > 0 && (
                <div className="pm-issues">
                    <strong>{t("plugins.issues")}</strong>
                    <ul>
                        {state.issues.map((issue) => (
                            <li key={issue.dir}>
                                <code>{issue.dir}</code> — {issue.error}
                            </li>
                        ))}
                    </ul>
                </div>
            )}

            {notice && (
                <div
                    className={`pm-notice pm-notice-${noticeTone}`}
                    role={noticeTone === "error" ? "alert" : "status"}
                >
                    {notice}
                    {importedIpc && capabilities.length > 0 && (
                        <ImportedCapabilities policy={importedIpc} groups={capabilities} />
                    )}
                </div>
            )}

            <div className="pm-body">
                <aside className="pm-list" aria-label={t("plugins.windowTitle")}>
                    <div className="pm-list-head">
                        <input
                            className="panel-search-input"
                            type="search"
                            value={search}
                            onChange={(event) => setSearch(event.target.value)}
                            placeholder={t("plugins.search")}
                            aria-label={t("plugins.search")}
                        />
                        <span className="pm-list-count">
                            {t("plugins.count", {
                                shown: filtered.length,
                                total: state?.plugins.length ?? 0,
                            })}
                        </span>
                    </div>
                    {state?.plugins.length === 0 && (
                        <div className="pm-empty">
                            <strong>{t("plugins.empty")}</strong>
                            <span>{t("plugins.emptyHint")}</span>
                        </div>
                    )}
                    {state && state.plugins.length > 0 && filtered.length === 0 && (
                        <div className="pm-empty">
                            <span>{t("plugins.searchEmpty", { query: search.trim() })}</span>
                        </div>
                    )}
                    {filtered.map((entry) => (
                        <PluginRow
                            key={entry.id}
                            entry={entry}
                            active={entry.id === selected}
                            onSelect={setSelected}
                        />
                    ))}
                </aside>

                <main className="pm-detail">
                    {!plugin && <div className="pm-empty pm-empty-main">{t("plugins.empty")}</div>}
                    {plugin && (
                        <>
                            <div className="pm-plugin-head">
                                <div className="pm-plugin-title">
                                    <h2>{plugin.name}</h2>
                                    <span className="pm-version">{plugin.version || "0.0.0"}</span>
                                    <span className={`pm-badge pm-badge-${plugin.transport}`}>
                                        {plugin.transport === "service"
                                            ? t("plugins.transportService")
                                            : plugin.transport === "both"
                                                ? t("plugins.transportBoth")
                                                : t("plugins.transportSpawn")}
                                    </span>
                                    {plugin.managed && (
                                        <span className="pm-badge pm-badge-managed">
                                            {t("plugins.transportManaged")}
                                        </span>
                                    )}
                                    <span className={`pm-badge ${plugin.running > 0 ? "pm-badge-on" : ""}`}>
                                        {plugin.running > 0 ? t("plugins.running") : t("plugins.stopped")}
                                    </span>
                                </div>
                                <p className="pm-plugin-desc">
                                    {plugin.description || <code>{plugin.id}</code>}
                                </p>
                                <div className="pm-plugin-actions">
                                    {/* `start` retires the pool first (`PluginHost::start`),
                                        so a live plugin says what the click actually does. */}
                                    <button
                                        type="button"
                                        className="btn-primary pm-action"
                                        onClick={() => void handleLifecycle("start")}
                                        disabled={busy !== null || !plugin.enabled}
                                    >
                                        {plugin.running > 0
                                            ? t("plugins.restart")
                                            : t("plugins.start")}
                                    </button>
                                    <button
                                        type="button"
                                        className="btn-secondary pm-action"
                                        onClick={() => void handleLifecycle("stop")}
                                        disabled={busy !== null}
                                    >
                                        {t("plugins.stop")}
                                    </button>
                                    <button
                                        type="button"
                                        className="btn-secondary pm-action"
                                        onClick={() => void handleExport()}
                                        disabled={busy !== null}
                                        title={t("plugins.package.hint")}
                                    >
                                        <FontAwesomeIcon icon={faFileArrowDown} aria-hidden="true" />
                                        {busy === "export"
                                            ? t("plugins.package.exporting")
                                            : t("plugins.package.export")}
                                    </button>
                                </div>
                            </div>

                            <section className="pm-section">
                                <h3>{t("plugins.instances")}</h3>
                                {instances.length === 0 ? (
                                    <p className="pm-hint">{t("plugins.noInstances")}</p>
                                ) : (
                                    <table className="pm-instances">
                                        <thead>
                                            <tr>
                                                <th>{t("plugins.instances")}</th>
                                                <th>{t("plugins.state")}</th>
                                                <th>pid</th>
                                                <th>{t("plugins.inflight")}</th>
                                            </tr>
                                        </thead>
                                        <tbody>
                                            {instances.map((instance) => (
                                                <InstanceRow key={instance.label} instance={instance} />
                                            ))}
                                        </tbody>
                                    </table>
                                )}
                            </section>

                            {/* One section of the manifest, not the whole file:
                                saving rewrites `ipc` and leaves tools and
                                settings alone. The gate reads the policy per
                                call, so a revoked method stops working on the
                                plugin's next `ipc/call` — no restart. */}
                            <section className="pm-section">
                                <h3>{t("plugins.ipcTitle")}</h3>
                                {ipc && (
                                    <>
                                        <div className="pm-field">
                                            <label className="pm-field-label">
                                                <input
                                                    type="checkbox"
                                                    checked={ipc.enabled}
                                                    onChange={(event) =>
                                                        setIpcDraft({
                                                            ...ipc,
                                                            enabled: event.target.checked,
                                                        })
                                                    }
                                                />
                                                {t("plugins.ipcEnable")}
                                            </label>
                                            <span className="pm-hint">
                                                {t("plugins.ipcEnableHint")}
                                            </span>
                                        </div>
                                        {ipc.enabled && (
                                            <>
                                                <div className="pm-field">
                                                    <span className="pm-field-label">
                                                        {t("plugins.ipcAllow")}
                                                    </span>
                                                    <span className="pm-hint">
                                                        {t("plugins.ipcAllowHint")}
                                                    </span>
                                                    {capabilities.length > 0 && (
                                                        <div className="pm-caps">
                                                            {capabilities.map((group) => (
                                                                <CapabilityGroup
                                                                    key={group.category}
                                                                    group={group}
                                                                    allow={ipc.allow}
                                                                    turns={ipc.turns}
                                                                    onToggle={(name, on) =>
                                                                        setIpcDraft({
                                                                            ...ipc,
                                                                            allow: toggled(ipc.allow, name, on),
                                                                        })
                                                                    }
                                                                />
                                                            ))}
                                                        </div>
                                                    )}
                                                    <textarea
                                                        rows={5}
                                                        spellCheck={false}
                                                        value={ipc.allow}
                                                        onChange={(event) =>
                                                            setIpcDraft({
                                                                ...ipc,
                                                                allow: event.target.value,
                                                            })
                                                        }
                                                    />
                                                </div>
                                                <div className="pm-field">
                                                    <span className="pm-field-label">
                                                        {t("plugins.ipcEvents")}
                                                    </span>
                                                    <span className="pm-hint">
                                                        {t("plugins.ipcEventsHint")}
                                                    </span>
                                                    <textarea
                                                        rows={3}
                                                        spellCheck={false}
                                                        value={ipc.events}
                                                        onChange={(event) =>
                                                            setIpcDraft({
                                                                ...ipc,
                                                                events: event.target.value,
                                                            })
                                                        }
                                                    />
                                                </div>
                                                <div className="pm-field">
                                                    <label className="pm-field-label">
                                                        <input
                                                            type="checkbox"
                                                            checked={ipc.turns}
                                                            onChange={(event) =>
                                                                setIpcDraft({
                                                                    ...ipc,
                                                                    turns: event.target.checked,
                                                                })
                                                            }
                                                        />
                                                        {t("plugins.ipcTurns")}
                                                    </label>
                                                    <span className="pm-hint">
                                                        {t("plugins.ipcTurnsHint")}
                                                    </span>
                                                </div>
                                                <div className="pm-field">
                                                    <span className="pm-field-label">
                                                        {t("plugins.ipcCallsPerMinute")}
                                                    </span>
                                                    <input
                                                        type="number"
                                                        min={0}
                                                        value={ipc.calls}
                                                        onChange={(event) =>
                                                            setIpcDraft({
                                                                ...ipc,
                                                                calls:
                                                                    Number.parseInt(
                                                                        event.target.value,
                                                                        10
                                                                    ) || 0,
                                                            })
                                                        }
                                                    />
                                                </div>
                                                <div className="pm-field">
                                                    <span className="pm-field-label">
                                                        {t("plugins.ipcTurnsPerMinute")}
                                                    </span>
                                                    <input
                                                        type="number"
                                                        min={0}
                                                        value={ipc.turnsPerMinute}
                                                        onChange={(event) =>
                                                            setIpcDraft({
                                                                ...ipc,
                                                                turnsPerMinute:
                                                                    Number.parseInt(
                                                                        event.target.value,
                                                                        10
                                                                    ) || 0,
                                                            })
                                                        }
                                                    />
                                                    <span className="pm-hint">
                                                        {t("plugins.ipcBudgetHint")}
                                                    </span>
                                                </div>
                                            </>
                                        )}
                                        <div className="pm-form-actions">
                                            <button
                                                type="button"
                                                className="btn-primary pm-action"
                                                onClick={() => void handleSaveIpc()}
                                                disabled={busy !== null || ipcDraft === null}
                                            >
                                                {busy === "ipc"
                                                    ? t("plugins.saving")
                                                    : t("plugins.save")}
                                            </button>
                                        </div>
                                    </>
                                )}
                            </section>

                            <section className="pm-section">
                                <h3>{t("plugins.settings")}</h3>
                                {globalError && <div className="pm-notice">{globalError.message}</div>}
                                {config?.schema_error && (
                                    <div className="pm-notice">{config.schema_error}</div>
                                )}
                                {config?.mode === "page" && (
                                    <>
                                        <p className="pm-hint">
                                            {t("plugins.pageHint", {
                                                page: config.page ?? "",
                                            })}
                                        </p>
                                        <div className="pm-form-actions">
                                            <button
                                                type="button"
                                                className="btn-primary pm-action"
                                                onClick={() => setPageOpen(true)}
                                            >
                                                {t("plugins.pageOpen")}
                                            </button>
                                        </div>
                                    </>
                                )}
                                {config?.mode === "none" && (
                                    <p className="pm-hint">{t("plugins.schemaMissing")}</p>
                                )}
                                {config?.form && (
                                    <>
                                        {config.form.sections.map((section) => {
                                            const visible = section.fields.filter((field) =>
                                                reveals(field, draft)
                                            );
                                            if (visible.length === 0) return null;
                                            const normal = visible.filter((field) => !field.advanced);
                                            const advanced = visible.filter((field) => field.advanced);
                                            const grid =
                                                section.columns === 2
                                                    ? "pm-form-grid pm-form-grid-2"
                                                    : "pm-form-grid";
                                            // A field that needs attention must not
                                            // stay folded away from the person
                                            // fixing it.
                                            const advancedOpen = advanced.some(
                                                (field) =>
                                                    Boolean(errorFor(field.key)) ||
                                                    issues.has(field.key)
                                            );
                                            const head = (
                                                <>
                                                    {section.description && (
                                                        <p className="pm-hint">{section.description}</p>
                                                    )}
                                                    {section.note && (
                                                        <p className="pm-hint pm-hint-note">
                                                            {section.note}
                                                        </p>
                                                    )}
                                                </>
                                            );
                                            const body = (
                                                <>
                                                    {normal.length > 0 && (
                                                        <div className={grid}>{normal.map(renderField)}</div>
                                                    )}
                                                    {advanced.length > 0 && (
                                                        <details
                                                            className="pm-advanced"
                                                            open={advancedOpen || undefined}
                                                        >
                                                            <summary>{t("plugins.advanced")}</summary>
                                                            <div className={grid}>{advanced.map(renderField)}</div>
                                                        </details>
                                                    )}
                                                </>
                                            );
                                            if (section.collapsed) {
                                                return (
                                                    <details
                                                        className="pm-form-section pm-form-fold"
                                                        key={section.key}
                                                    >
                                                        <summary>
                                                            <span className="pm-form-title">
                                                                {section.title || section.key}
                                                            </span>
                                                            <span className="pm-form-count">
                                                                {visible.length}
                                                            </span>
                                                        </summary>
                                                        {head}
                                                        {body}
                                                    </details>
                                                );
                                            }
                                            return (
                                                <div className="pm-form-section" key={section.key}>
                                                    <h4>{section.title || section.key}</h4>
                                                    {head}
                                                    {body}
                                                </div>
                                            );
                                        })}
                                        {/* Validated but not drawn: `reveal_when`
                                            hides a field, the backend still
                                            checks it, and a list nobody can
                                            click is worse than a line here. */}
                                        {hiddenErrors.length > 0 && (
                                            <div className="pm-notice">
                                                <strong>{t("plugins.hiddenIssues")}</strong>
                                                <ul>
                                                    {hiddenErrors.map((entry) => (
                                                        <li key={entry.key}>
                                                            <code>{entry.key}</code> — {entry.message}
                                                        </li>
                                                    ))}
                                                </ul>
                                            </div>
                                        )}
                                        {/* Sticky: a long schema scrolls, and the
                                            count is what says whether there is
                                            anything to save at all. */}
                                        <div className="pm-save-bar">
                                            <span className="pm-save-hint">
                                                {dirtyCount > 0
                                                    ? t("plugins.changes", { count: dirtyCount })
                                                    : t("plugins.saveHint")}
                                            </span>
                                            <div className="pm-save-actions">
                                                <button
                                                    type="button"
                                                    className="text-btn"
                                                    onClick={() => void handleReset()}
                                                    disabled={busy !== null}
                                                >
                                                    {t("plugins.reset")}
                                                </button>
                                                <button
                                                    type="button"
                                                    className="btn-secondary pm-action"
                                                    onClick={discardDraft}
                                                    disabled={busy !== null || dirtyCount === 0}
                                                >
                                                    {t("plugins.discard")}
                                                </button>
                                                <button
                                                    type="button"
                                                    className="btn-primary pm-action"
                                                    onClick={() => void handleSave()}
                                                    disabled={busy !== null || dirtyCount === 0}
                                                >
                                                    {busy === "save"
                                                        ? t("plugins.saving")
                                                        : t("plugins.save")}
                                                </button>
                                            </div>
                                        </div>
                                    </>
                                )}
                            </section>

                            <section className="pm-section">
                                <h3>{t("plugins.logs")}</h3>
                                {logs.length === 0 ? (
                                    <p className="pm-hint">{t("plugins.noLogs")}</p>
                                ) : (
                                    <div className="pm-logs" ref={logTail}>
                                        {logs.map((entry, index) => (
                                            <div className={`pm-log pm-log-${entry.level}`} key={index}>
                                                <span className="pm-log-ts">{timeOf(entry.ts_ms)}</span>
                                                <span className="pm-log-level">{entry.level}</span>
                                                <span className="pm-log-msg">{entry.message}</span>
                                            </div>
                                        ))}
                                    </div>
                                )}
                            </section>
                        </>
                    )}
                </main>
            </div>

            <footer className="pm-bus">
                <button
                    type="button"
                    className="pm-bus-head"
                    onClick={toggleBus}
                    aria-expanded={busOpen}
                    aria-controls="pm-bus-rows"
                >
                    <FontAwesomeIcon icon={busOpen ? faChevronDown : faChevronRight} />
                    <span>{t("plugins.bus")}</span>
                    {bus.length > 0 && <span className="pm-form-count">{bus.length}</span>}
                </button>
                {busOpen &&
                    (bus.length === 0 ? (
                        <p className="pm-hint">{t("plugins.noBus")}</p>
                    ) : (
                        <div className="pm-bus-rows" id="pm-bus-rows">
                            {bus.map((record) => (
                            <div className={`pm-bus-row pm-bus-${record.kind}`} key={record.seq}>
                                <span className="pm-log-ts">{timeOf(record.ts_ms)}</span>
                                <span className={`pm-kind pm-kind-${record.kind}`}>{record.kind}</span>
                                <span className="pm-bus-plugin">{record.plugin}</span>
                                <span className="pm-bus-topic">{record.topic}</span>
                                {record.tool && <span className="pm-bus-tool">{record.tool}</span>}
                                {record.ok !== null && record.ok !== undefined && (
                                    <span className={record.ok ? "pm-ok" : "pm-fail"}>
                                        {record.ok ? "ok" : "fail"}
                                    </span>
                                )}
                                {record.duration_ms !== null && record.duration_ms !== undefined && (
                                    <span className="pm-bus-dur">{record.duration_ms} ms</span>
                                )}
                                {record.detail && (
                                    <span className="pm-bus-detail">{record.detail}</span>
                                )}
                            </div>
                            ))}
                        </div>
                    ))}
            </footer>
        </div>
    );
}

function PluginRow({
    entry,
    active,
    onSelect,
}: {
    entry: PluginEntry;
    active: boolean;
    onSelect: (id: string) => void;
}) {
    const { t } = useI18n();
    return (
        <button
            type="button"
            className={`pm-row ${active ? "pm-row-active" : ""} ${entry.enabled ? "" : "pm-row-off"}`}
            onClick={() => onSelect(entry.id)}
        >
            <span className="pm-row-name">
                <span
                    className={`pm-dot ${entry.running > 0 ? "pm-dot-on" : ""}`}
                    aria-hidden="true"
                />
                {entry.name}
            </span>
            <span className="pm-row-meta">
                <code>{entry.id}</code>
                <span>
                    {entry.running}/{entry.instances}
                </span>
            </span>
            <span className="pm-row-modes">
                <span className="pm-chip">{t(TRANSPORT_LABEL[entry.transport])}</span>
                {entry.config_mode !== "none" && (
                    <span className="pm-chip">
                        {entry.config_mode === "page"
                            ? t("plugins.configModePage")
                            : t("plugins.configModeSchema")}
                    </span>
                )}
            </span>
        </button>
    );
}

function InstanceRow({ instance }: { instance: PluginInstanceView }) {
    const { t } = useI18n();
    return (
        <tr>
            <td>
                <code>{instance.label}</code>
            </td>
            <td>
                <span className={`pm-state pm-state-${instance.state}`}>
                    {t(STATE_LABEL[instance.state] ?? "plugins.stateStopped")}
                </span>
                {instance.last_error && <span className="pm-fail"> · {instance.last_error}</span>}
            </td>
            <td>{instance.pid ?? "—"}</td>
            <td>
                {t("plugins.instanceInflight", { count: instance.inflight })}
                {instance.restarts > 0 && ` · ${t("plugins.instanceRestarts", { count: instance.restarts })}`}
            </td>
        </tr>
    );
}

