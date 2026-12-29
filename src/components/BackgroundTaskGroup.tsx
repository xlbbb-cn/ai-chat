import { memo, useEffect, useState } from "react";
import { FontAwesomeIcon, faChevronDown, faXmark } from "../icons";
import { listServeProcesses, stopServeProcess } from "../api";
import type { BackgroundTaskState, ServeProcessInfo } from "../types";
import { useI18n } from "../i18n";
import { toolKind, toolKindLabelKey } from "../toolKinds";
import { formatUptime } from "../utils/time";
import { stripAnsi } from "../utils/ansi";
import { DotMatrix } from "./DotMatrix";
import "./BackgroundTaskGroup.css";

interface Props {
    /** Session-scoped background tool tasks, live from `background-task-state`. */
    tasks: BackgroundTaskState[];
    /** Rounds currently blocked waiting on a background result. */
    waiting: number;
    /** The conversation this panel belongs to — it sits in that reply's
     *  transcript, so it shows that conversation's servers and nothing else.
     *  Absent only for a caller that has no session (then nothing is filtered:
     *  hiding a server the user cannot stop would be worse). */
    sessionId?: string;
    /** Stop a running task — its whole process tree is terminated. */
    onCancelTask?: (taskId: string) => void;
}

/** Poll fast while a serve process runs, idle slowly otherwise. */
const FAST_POLL_MS = 2000;
const SLOW_POLL_MS = 5000;

/**
 * Live background work: the tasks a turn started with `run_in_background` and
 * the serve processes `run_shell` keeps alive.
 *
 * Only what is *running right now* appears. A finished task delivers its result
 * to the model, and a stopped serve process is past tense — neither belongs in
 * a live monitor, so as the last of them ends the whole box unmounts.
 *
 * Scoped to the one conversation the panel is rendered in: the tasks are
 * filtered by `session_id` upstream and the serve processes here, because the
 * panel sits inside that reply's transcript and must not report work that
 * belongs to another chat.
 *
 * (This is the only place either is shown: the composer and the tools panel no
 * longer list them.)
 */
function BackgroundTaskGroupCard({ tasks, waiting, sessionId, onCancelTask }: Props) {
    const { t } = useI18n();
    const [open, setOpen] = useState(false);
    const [serves, setServes] = useState<ServeProcessInfo[]>([]);
    const [stopping, setStopping] = useState<string | null>(null);
    const [now, setNow] = useState(() => Date.now());

    // The registry is global; this panel is not. A serve process lives until
    // the turn that spawned it ends, so with several conversations running that
    // turn outlives a switch away — and its server was listed here, inside the
    // other conversation, as if it belonged to it.
    const runningServes = serves.filter(
        (process) =>
            process.state === "running" &&
            (!sessionId || process.session_id === sessionId),
    );
    const runningTasks = tasks.filter((task) => task.status === "running");
    const hasRunningServe = runningServes.length > 0;
    const live = hasRunningServe || runningTasks.length > 0 || waiting > 0;

    // Serve processes push no event — the model may launch one mid-turn and the
    // process may exit on its own — so the registry is polled. The cadence
    // follows what is happening: watch closely while one runs, idle otherwise.
    useEffect(() => {
        let cancelled = false;
        const refresh = async () => {
            try {
                const list = await listServeProcesses();
                if (!cancelled) setServes(list);
            } catch (err) {
                console.error("listServeProcesses failed", err);
            }
        };
        void refresh();
        const timer = window.setInterval(refresh, hasRunningServe ? FAST_POLL_MS : SLOW_POLL_MS);
        return () => {
            cancelled = true;
            window.clearInterval(timer);
        };
    }, [hasRunningServe]);

    // Keep the elapsed column counting while something is live: the backend
    // only reports elapsed when a task changes state.
    useEffect(() => {
        if (!live) return;
        setNow(Date.now());
        const id = window.setInterval(() => setNow(Date.now()), 1000);
        return () => window.clearInterval(id);
    }, [live]);

    async function stopServe(id: string) {
        setStopping(id);
        try {
            await stopServeProcess(id);
            setServes(await listServeProcesses());
        } catch (err) {
            console.error("stopServeProcess failed", err);
        } finally {
            setStopping(null);
        }
    }

    if (!live) return null;

    return (
        <section className="background-group" aria-label={t("backgroundGroup.title")}>
            <button
                type="button"
                className="background-group-header"
                onClick={() => setOpen((value) => !value)}
                aria-expanded={open}
            >
                {/* The group is only mounted while something works, so its
                    dot is always the live one: rings travelling out from the
                    centre, the group's own "still going" lattice. */}
                <span className="background-group-dot" aria-hidden="true">
                    <DotMatrix size={14} pattern="ripple" glow={0.85} speed={0.9} />
                </span>
                <span className="background-group-title">{t("backgroundGroup.title")}</span>
                {runningTasks.length > 0 && (
                    <span className="background-group-badge">
                        {t("backgroundGroup.running", { count: runningTasks.length })}
                    </span>
                )}
                {waiting > 0 && (
                    <span className="background-group-badge waiting">
                        {t("backgroundGroup.waiting", { count: waiting })}
                    </span>
                )}
                <span className="background-group-chevron">
                    {/* The chevron turns, it never swaps: one control, one motion,
                        the same as the thinking / tool / plan cards. */}
                    <FontAwesomeIcon icon={faChevronDown} />
                </span>
            </button>

            {open && (
                <div className="background-group-body">
                    {runningServes.length > 0 && (
                        <div className="background-group-section">
                            <div className="background-group-section-title">
                                {t("backgroundGroup.serves")}
                            </div>
                            <ul className="background-group-list">
                                {runningServes.map((process) => (
                                    <li key={process.id} className="background-entry">
                                        <div className="background-entry-row">
                                            {/* A serve process is steady work,
                                                not a burst: the row breathes
                                                instead of rippling. */}
                                            <span className="background-serve-dot" aria-hidden="true">
                                                <DotMatrix size={12} pattern="breathe" glow={0.8} speed={0.8} />
                                            </span>
                                            <span className="background-entry-name" title={process.id}>
                                                {process.id}
                                            </span>
                                            <span className="background-entry-meta">
                                                {t("backgroundGroup.serveMeta", {
                                                    pid: process.pid,
                                                    uptime: formatUptime(process.uptime_secs),
                                                })}
                                            </span>
                                            <button
                                                type="button"
                                                className="background-entry-action"
                                                onClick={() => void stopServe(process.id)}
                                                disabled={stopping === process.id}
                                                title={t("backgroundGroup.stopServe")}
                                                aria-label={t("backgroundGroup.stopServe")}
                                            >
                                                <FontAwesomeIcon icon={faXmark} />
                                            </button>
                                        </div>
                                        <code className="background-entry-code">
                                            {process.shell_type} · {process.code}
                                        </code>
                                        {process.recent_output.trim() !== "" && (
                                            <pre className="background-entry-output">
                                                {process.recent_output}
                                            </pre>
                                        )}
                                    </li>
                                ))}
                            </ul>
                        </div>
                    )}

                    {runningTasks.length > 0 && (
                        <div className="background-group-section">
                            <div className="background-group-section-title">
                                {t("backgroundGroup.tasks")}
                            </div>
                            <ul className="background-group-list">
                                {runningTasks.map((task) => {
                                    // The task runs one tool: the row wears that
                                    // tool's kind glyph, so "a shell is running
                                    // in the background" reads without the label.
                                    const kind = toolKind(task.tool);
                                    return (
                                    <li key={task.id} className="background-entry">
                                        <div className="background-entry-row">
                                            <span
                                                className={`background-entry-kind tool-kind--${kind.kind}`}
                                                title={t(toolKindLabelKey(kind.kind))}
                                                aria-hidden="true"
                                            >
                                                <FontAwesomeIcon icon={kind.icon} />
                                            </span>
                                            <span className="background-entry-name" title={task.label}>
                                                {task.label}
                                            </span>
                                            <span className="background-entry-meta">{task.tool}</span>
                                            <span className="background-entry-meta">
                                                {formatUptime(
                                                    Math.max(0, Math.round((now - task.started_at_ms) / 1000)),
                                                )}
                                            </span>
                                            {onCancelTask && (
                                                <button
                                                    type="button"
                                                    className="background-entry-action"
                                                    onClick={() => onCancelTask(task.id)}
                                                    title={t("backgroundGroup.cancelTask")}
                                                    aria-label={t("backgroundGroup.cancelTask")}
                                                >
                                                    <FontAwesomeIcon icon={faXmark} />
                                                </button>
                                            )}
                                        </div>
                                        {task.preview && stripAnsi(task.preview).trim() !== "" && (
                                            <div className="background-entry-preview">{stripAnsi(task.preview)}</div>
                                        )}
                                    </li>
                                    );
                                })}
                            </ul>
                        </div>
                    )}

                    {!hasRunningServe && runningTasks.length === 0 && (
                        <div className="background-group-hint">{t("backgroundGroup.hint")}</div>
                    )}
                </div>
            )}
        </section>
    );
}

/**
 * Memoised on purpose: mounted under the newest assistant row, which
 * re-renders on every streamed token. Its inputs are the task list (a state
 * array whose identity only changes with a real task event), the waiting
 * count and two stable callbacks, so a text flush leaves this card alone —
 * and with it the two-second serve poll and its own render work.
 */
export const BackgroundTaskGroup = memo(BackgroundTaskGroupCard);
