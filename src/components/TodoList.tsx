import { memo, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getActiveTodoList } from "../api";
import type { TodoListSummary, TodoRecord, TodoStateEvent } from "../types";
import { useI18n } from "../i18n";
import { ActivityRail } from "./ActivityRail";
import "./TodoList.css";

interface TodoListProps {
    /** Session whose active list this panel mirrors. */
    sessionId?: string;
    /**
     * Only the newest assistant message mirrors the session's list. The panel is
     * mounted once per message, so mirroring in every message would draw the
     * same list again under each historic reply.
     */
    active?: boolean;
    /**
     * Whether the `todos` tool is enabled in config. With the tool off nothing
     * can advance the list, so the panel stays hidden rather than mirroring a
     * plan nobody is working on.
     */
    todosEnabled?: boolean;
    /**
     * Reports the plan's counts up to the activity panel head, whose summary
     * states "a/b 待办" (PATCH v2.18). `null` when the list is not on screen
     * (absent, finished, or the tool disabled).
     */
    onProgress?: (progress: { completed: number; total: number } | null) => void;
}

/**
 * The item's state mark — the demo's four 14px ring icons (PATCH v2.18):
 * a circle + check (completed), the dashed ring spinning (in progress), the
 * hollow ring (pending), the ring with a dash (cancelled). Ink comes from the
 * item's `data-status` in TodoList.css; only the icon's shape is chosen here.
 */
function TodoIcon({ status }: { status: string }) {
    if (status === "in_progress") {
        return (
            <svg className="g-spin" viewBox="0 0 24 24" width="14" height="14" fill="none">
                <circle
                    cx="12"
                    cy="12"
                    r="8.5"
                    stroke="currentColor"
                    strokeWidth="1.8"
                    strokeLinecap="round"
                    pathLength={1}
                    strokeDasharray="0.25 0.75"
                />
            </svg>
        );
    }
    if (status === "completed") {
        return (
            <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor">
                <circle cx="12" cy="12" r="8.5" strokeWidth="1.8" />
                <path
                    d="M8 12.4l2.6 2.6L16 9.4"
                    strokeWidth="1.8"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                />
            </svg>
        );
    }
    if (status === "cancelled") {
        return (
            <svg
                viewBox="0 0 24 24"
                width="14"
                height="14"
                fill="none"
                stroke="currentColor"
                strokeLinecap="round"
            >
                <circle cx="12" cy="12" r="8.5" strokeWidth="1.6" />
                <path d="M8 12h8" strokeWidth="1.8" />
            </svg>
        );
    }
    return (
        <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor">
            <circle cx="12" cy="12" r="8.5" strokeWidth="1.6" />
        </svg>
    );
}

function withTodos(list: TodoListSummary, todos: TodoRecord[]): TodoListSummary {
    const count = (status: string) => todos.filter(t => t.status === status).length;
    return {
        ...list,
        todos,
        total: todos.length,
        pending: count("pending"),
        in_progress: count("in_progress"),
        completed: count("completed"),
        cancelled: count("cancelled"),
    };
}

function applyTodoUpdate(
    prev: TodoListSummary | null,
    incoming: TodoRecord
): TodoListSummary | null {
    // Without a snapshot we cannot merge a single record — wait for the next
    // full state. Ignore updates belonging to another (older/newer) list.
    if (!prev) return prev;
    if (prev.list_id !== incoming.list_id) return prev;
    // Append when the item was never seen: these panels mount per message, so
    // they can miss the `todo_state` that introduced a parallel agent's item.
    const known = prev.todos.some(t => t.id === incoming.id);
    const todos = known
        ? prev.todos.map(t => (t.id === incoming.id ? incoming : t))
        : [...prev.todos, incoming];
    return withTodos(prev, todos);
}

function dropCompleted(prev: TodoListSummary): TodoListSummary {
    return withTodos(prev, prev.todos.filter(t => t.status !== "completed"));
}

/** Session an event belongs to, when its payload carries one. */
function eventSessionId(event: TodoStateEvent): string | undefined {
    return event.summary?.session_id ?? event.todo?.session_id ?? event.session_id;
}

function TodoListPanel({
    sessionId,
    active = false,
    todosEnabled = true,
    onProgress,
}: TodoListProps) {
    const { t } = useI18n();
    const [todoList, setTodoList] = useState<TodoListSummary | null>(null);
    // Bumped on every event: an in-flight initial fetch must not overwrite a
    // snapshot that arrived while it was running.
    const eventSeq = useRef(0);

    const enabled = active && Boolean(sessionId) && todosEnabled;
    // The panel shows exactly while the list is live (the early returns below);
    // the head reads the same condition to decide whether "a/b 待办" is shown.
    const planVisible =
        enabled &&
        Boolean(todoList) &&
        todoList!.todos.length > 0 &&
        (todoList!.pending > 0 || todoList!.in_progress > 0);
    useEffect(() => {
        onProgress?.(
            planVisible && todoList
                ? { completed: todoList.completed, total: todoList.total }
                : null,
        );
    }, [onProgress, planVisible, todoList]);

    // Mount fetches the session's active list. The panel belongs to one
    // assistant message and has no state of its own, so without this a plan
    // created in an earlier turn (or before a reload) would stay invisible
    // until the model happened to touch the list again.
    useEffect(() => {
        if (!sessionId || !active) {
            setTodoList(null);
            return;
        }
        const seq = eventSeq.current;
        let cancelled = false;
        getActiveTodoList(sessionId)
            .then((list) => {
                if (cancelled || eventSeq.current !== seq) return;
                // A fully completed list stays visible (100% panel); only an
                // absent list hides the panel.
                setTodoList(list ?? null);
            })
            .catch(() => {
                // No active list, or the workspace is switching — stay hidden.
            });
        return () => {
            cancelled = true;
        };
    }, [sessionId, active]);

    useEffect(() => {
        if (!sessionId || !active) return;
        // Subscribe exactly once per (panel, session): re-registering per state
        // change opens a window where events are dropped (unlisten resolves
        // asynchronously). All handlers use functional updates, so no stale
        // closure is read.
        const unlisten = listen<TodoStateEvent>("todo-state", (e) => {
            const event = e.payload;

            // Parallel sessions share this broadcast: a panel must never mirror
            // another session's list.
            const owner = eventSessionId(event);
            if (owner && owner !== sessionId) return;
            eventSeq.current += 1;

            switch (event.type) {
                case "todo_state":
                    // Full snapshot — authoritative, may be null.
                    if (event.summary) {
                        setTodoList(event.summary);
                    }
                    break;

                case "todo_updated":
                    if (event.todo) {
                        const incoming = event.todo;
                        setTodoList(prev => applyTodoUpdate(prev, incoming));
                    }
                    break;

                case "todo_cleared":
                    // Prefer the snapshot shipped with the event; fall back to
                    // dropping completed items from the current list.
                    setTodoList(prev => {
                        if (event.summary) return event.summary;
                        if (!prev || prev.list_id !== event.list_id) return prev;
                        return dropCompleted(prev);
                    });
                    break;

                case "todo_list_changed":
                    // The active list was rotated (summary = the fresh list).
                    setTodoList(event.summary ?? null);
                    break;
            }
        });

        return () => {
            unlisten.then(fn => fn());
        };
    }, [sessionId, active]);

    if (!enabled || !todoList || todoList.todos.length === 0) {
        return null;
    }

    // Nothing left to track: the panel exists to show work in progress, so a
    // finished plan disappears instead of lingering at 100% — the same rule the
    // prompt block follows. "Finished" means nothing pending and nothing
    // running, which also covers a plan whose leftovers were all cancelled.
    if (todoList.pending === 0 && todoList.in_progress === 0) {
        return null;
    }

    const sortedTodos = [...todoList.todos].sort((a, b) => a.position - b.position);

    // The share of the plan that is done. Cancelled items count towards the
    // total but never towards progress, so a plan that drops items does not
    // read as finished; the track is the same figure the count states.
    const donePercent =
        todoList.total > 0
            ? Math.min(100, Math.round((todoList.completed / todoList.total) * 100))
            : 0;

    const state = todoList.in_progress > 0 ? "working" : "waiting";

    return (
        <li className="step todo-list-container" data-status={state}>
            <ActivityRail state={state} />
            <div className="step-body">
                <div className="step-title-row">
                    <span className="step-title">
                        {t("chat.todoPlanTitle", { title: todoList.title })}
                    </span>
                </div>
                <div className="todo-block">
                    {/* Progress first, the figure it explains second: the 3px
                        track answers "how far" at a glance, the count says how
                        many. The track carries the accessible name ("已完成
                        1/2 项任务") — a bare "1/2" reads as punctuation. */}
                    <div className="todo-progress-row">
                        <span
                            className="todo-track"
                            role="progressbar"
                            aria-valuemin={0}
                            aria-valuemax={todoList.total}
                            aria-valuenow={todoList.completed}
                            aria-label={t("chat.todoProgress", {
                                count: todoList.total,
                                done: todoList.completed,
                            })}
                        >
                            <span
                                className="todo-fill"
                                style={{ width: `${donePercent}%` }}
                            />
                        </span>
                        <span className="todo-count" aria-hidden="true">
                            {todoList.completed}/{todoList.total}
                        </span>
                    </div>
                    <ul className="todo-items">
                        {sortedTodos.map((todo) => (
                            <li
                                key={todo.id}
                                className="todo-item"
                                data-status={
                                    todo.status === "in_progress"
                                        ? "in-progress"
                                        : todo.status
                                }
                            >
                                <span className="todo-icon" aria-hidden="true">
                                    <TodoIcon status={todo.status} />
                                </span>
                                <span className="todo-text">
                                    <span className="todo-title">{todo.title}</span>
                                    {todo.description && (
                                        <span className="todo-item-description">
                                            {todo.description}
                                        </span>
                                    )}
                                </span>
                            </li>
                        ))}
                    </ul>
                </div>
            </div>
        </li>
    );
}

/**
 * Memoised on purpose: this panel is mounted under a message row that
 * re-renders on every streamed token, while its own inputs (a session id and
 * two flags) never change during the stream — the list itself arrives through
 * its `todo-state` subscription, not through props.
 */
export const TodoList = memo(TodoListPanel);
