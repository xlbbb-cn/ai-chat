/**
 * The meeting room (PATCH v2.24; live over the mbus route since v2.26): one
 * mission's sub-agents as seats, the group channel (mbus topic log) and each
 * seat's private thread.
 *
 * Data: seats and the bus come from `list_agent_missions` (filtered by
 * `bus_id`) and `list_mission_bus_messages`; a private thread is the agent's
 * P2 thread (`get_agent_thread`) drawn by the shared `AgentThreadLog`.
 *
 * Live (PATCH v2.26), no polling:
 *   - `agent-mbus-route` on the agent's thread route (`thread:<agent_id>`):
 *     `turn-start` opens a draft, `token` / `reasoning` feed it, `rewind`
 *     drops it for the retry, `row` appends the persisted thread row, and
 *     `turn-end` closes the draft (carrying the failure when it failed).
 *   - `agent-mbus-message` — a message recorded on this room's bus reloads
 *     the topic log.
 *   - `agent-task-*` — a task event of this session reloads the seats
 *     (mission rows are the source of seat state).
 *
 * Composer (P4):
 *   - 群聊 → `publish_room_message`: the user posts to the always-subscribed
 *     `broadcast` topic as the synthetic `user` sender; peers subscribed and
 *     able to receive now get it in their next inbox drain.
 *   - 私聊 → `send_agent_chat`: the message becomes a `chat` row of that
 *     agent's thread and a chat turn runs on it (its answer streams on the
 *     thread route).
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "../api/events";
import {
  getAgentThread,
  listAgentMissions,
  listMissionBusMessages,
  publishRoomMessage,
  sendAgentChat,
} from "../api";
import type {
  AgentBusMessage,
  AgentMbusMessageEvent,
  AgentMbusRouteEvent,
  AgentMissionSnapshot,
  AgentThreadMessage,
  AgentThreadView,
  SubAgent,
} from "../types";
import { useI18n } from "../i18n";
import { FontAwesomeIcon, faRobot, faXmark } from "../icons";
import { AgentThreadLog } from "./AgentThreadLog";
import "./AgentRoomPanel.css";

/** The user's group channel: every peer is subscribed to mbus `broadcast`. */
const ROOM_TOPIC = "broadcast";

/** Task events that can change a seat's state — each reloads the mission rows. */
const SEAT_EVENTS = [
  "agent-task-start",
  "agent-task-done",
  "agent-task-error",
  "agent-task-skipped",
  "agent-task-state",
  "agent-aggregate-done",
  "agent-plan-start",
];

/** The streaming draft of one chat turn (fed by the thread route). */
interface LiveTurn {
  active: boolean;
  text: string;
  reasoningChars: number;
  error: string | null;
}

const IDLE_TURN: LiveTurn = { active: false, text: "", reasoningChars: 0, error: null };

interface Props {
  sessionId: string;
  /** Mission bus of the room (the transcript card's `entry.bus_id`). */
  busId: string;
  /** Roster, for the seat emoji (`SubAgent.emoji`). */
  agents: SubAgent[];
  onClose: () => void;
}

interface Seat {
  id: string;
  name: string;
  status: "running" | "done" | "error";
}

function seatState(mission: AgentMissionSnapshot): Seat["status"] {
  if (mission.mission_accomplished) return "done";
  const raw = (mission.status || "").toLowerCase();
  if (raw === "error" || raw === "failed") return "error";
  if (raw === "completed" || raw === "done") return "done";
  return "running";
}

/** `HH:MM` from the SQLite timestamp, or the raw tail when it does not parse. */
function formatClock(value: string): string {
  if (!value) return "";
  const date = new Date(value.replace(" ", "T"));
  if (Number.isNaN(date.getTime())) return value.slice(-5) || value;
  return date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

function RoomMessage({
  message,
  emoji,
}: {
  message: AgentBusMessage;
  emoji?: string;
}) {
  const { t } = useI18n();
  const mine = message.from_id === "user";
  const name = mine
    ? t("room.you")
    : message.from_id === "planner"
      ? t("room.planner")
      : message.from_name;
  return (
    <li className={`agent-room-msg${mine ? " agent-room-msg--me" : ""}`}>
      <span className="agent-room-msg-mark" aria-hidden="true">
        {mine ? t("room.you") : emoji ?? <FontAwesomeIcon icon={faRobot} />}
      </span>
      <div className="agent-room-msg-main">
        <div className="agent-room-msg-head">
          <span className="agent-room-msg-name">{name}</span>
          <span className="agent-room-msg-chan">#{message.topic || ROOM_TOPIC}</span>
          <span className="agent-room-msg-time">{formatClock(message.created_at)}</span>
        </div>
        <p className="agent-room-msg-body">{message.body}</p>
      </div>
    </li>
  );
}

export function AgentRoomPanel({ sessionId, busId, agents, onClose }: Props) {
  const { t } = useI18n();
  const [missions, setMissions] = useState<AgentMissionSnapshot[]>([]);
  const [busMessages, setBusMessages] = useState<AgentBusMessage[]>([]);
  /** `"room"` (the group channel) or an agent id (that seat's private thread). */
  const [activeSeat, setActiveSeat] = useState<string>("room");
  const [threads, setThreads] = useState<Record<string, AgentThreadView | null>>({});
  const [threadLoading, setThreadLoading] = useState(false);
  /** The streaming draft of each agent's current chat turn (thread route). */
  const [streams, setStreams] = useState<Record<string, LiveTurn>>({});
  const [draft, setDraft] = useState("");
  const [sending, setSending] = useState(false);
  const [composerError, setComposerError] = useState<string | null>(null);
  const listRef = useRef<HTMLOListElement | null>(null);
  const threadRef = useRef<HTMLDivElement | null>(null);

  const loadMissions = useCallback(async () => {
    try {
      const data = await listAgentMissions(sessionId);
      setMissions(data.filter((mission) => mission.bus_id === busId));
    } catch (error) {
      console.error("Failed to load the meeting room missions:", error);
    }
  }, [sessionId, busId]);

  const seats = useMemo<Seat[]>(() => {
    const map = new Map<string, Seat>();
    for (const mission of missions) {
      const status = seatState(mission);
      const current = map.get(mission.agent_id);
      if (!current) {
        map.set(mission.agent_id, {
          id: mission.agent_id,
          name: mission.agent_name,
          status,
        });
      } else if (current.status === "done" && status !== "done") {
        // The same agent ran two tasks in the batch: one still in flight keeps
        // the seat awake.
        current.status = status;
      }
    }
    return [...map.values()];
  }, [missions]);

  const busMissionId = missions[0]?.mission_id ?? null;

  const loadBus = useCallback(async (missionId: string | null) => {
    if (!missionId) {
      setBusMessages([]);
      return;
    }
    try {
      setBusMessages(await listMissionBusMessages(missionId, 200));
    } catch (error) {
      console.error("Failed to load the room bus messages:", error);
    }
  }, []);

  const loadThread = useCallback(async (agentId: string) => {
    setThreadLoading(true);
    try {
      const view = await getAgentThread(agentId, 200);
      setThreads((prev) => ({ ...prev, [agentId]: view }));
    } catch (error) {
      console.error("Failed to load the agent thread:", error);
    } finally {
      setThreadLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadMissions();
  }, [loadMissions]);

  useEffect(() => {
    void loadBus(busMissionId);
  }, [loadBus, busMissionId]);

  // Opening a seat loads its thread; later rows arrive on the thread route.
  useEffect(() => {
    if (activeSeat !== "room") {
      void loadThread(activeSeat);
    }
  }, [activeSeat, loadThread]);

  // Live thread events on the mbus route (PATCH v2.26): deltas feed the draft
  // of that agent's chat turn, `row` appends the persisted rows, turn events
  // open and close the draft.
  useEffect(() => {
    let disposed = false;
    const unlisten: Array<() => void> = [];
    listen<AgentMbusRouteEvent>("agent-mbus-route", (event) => {
      const payload = event.payload;
      if (!payload || !payload.agent_id) return;
      if (payload.session_id && payload.session_id !== sessionId) return;
      const agentId = payload.agent_id;
      switch (payload.kind) {
        case "turn-start":
          setStreams((prev) => ({
            ...prev,
            [agentId]: { active: true, text: "", reasoningChars: 0, error: null },
          }));
          break;
        case "token": {
          const token = payload.token ?? "";
          if (!token) break;
          setStreams((prev) => {
            const cur = prev[agentId] ?? IDLE_TURN;
            return {
              ...prev,
              [agentId]: { ...cur, active: true, text: cur.text + token },
            };
          });
          break;
        }
        case "reasoning": {
          const token = payload.token ?? "";
          if (!token) break;
          setStreams((prev) => {
            const cur = prev[agentId] ?? IDLE_TURN;
            return {
              ...prev,
              [agentId]: {
                ...cur,
                active: true,
                reasoningChars: cur.reasoningChars + token.length,
              },
            };
          });
          break;
        }
        case "rewind":
          setStreams((prev) => {
            const cur = prev[agentId];
            return cur ? { ...prev, [agentId]: { ...cur, text: "", reasoningChars: 0 } } : prev;
          });
          break;
        case "row": {
          const row: AgentThreadMessage | undefined = payload.row;
          if (!row) break;
          setThreads((prev) => {
            const view = prev[agentId];
            if (!view) return prev;
            if (view.messages.some((message) => message.id === row.id)) return prev;
            return {
              ...prev,
              [agentId]: { ...view, messages: [...view.messages, row], total: view.total + 1 },
            };
          });
          if (row.role === "assistant") {
            // The round's own text has landed as a row: the draft it was
            // streaming is now redundant.
            setStreams((prev) => {
              const cur = prev[agentId];
              return cur ? { ...prev, [agentId]: { ...cur, text: "", reasoningChars: 0 } } : prev;
            });
          }
          break;
        }
        case "turn-end":
          setStreams((prev) => {
            return {
              ...prev,
              [agentId]: {
                active: false,
                text: "",
                reasoningChars: 0,
                error: payload.error ?? null,
              },
            };
          });
          if (agentId) {
            void loadThread(agentId);
          }
          break;
        default:
          break;
      }
    })
      .then((un) => {
        if (disposed) un();
        else unlisten.push(un);
      })
      .catch((error) => console.error("Failed to listen for the thread route:", error));
    return () => {
      disposed = true;
      for (const un of unlisten) un();
    };
  }, [sessionId, loadThread]);

  // Live bus traffic: a message recorded on this room's bus reloads the log
  // (the event carries no row id — it is the trigger, the row is the record,
  // same as the Missions monitor).
  useEffect(() => {
    let disposed = false;
    const unlisten: Array<() => void> = [];
    listen<AgentMbusMessageEvent>("agent-mbus-message", (event) => {
      if (event.payload?.bus_id === busId) {
        void loadBus(busMissionId);
      }
    })
      .then((un) => {
        if (disposed) un();
        else unlisten.push(un);
      })
      .catch((error) => console.error("Failed to listen for the room bus:", error));
    return () => {
      disposed = true;
      for (const un of unlisten) un();
    };
  }, [busId, busMissionId, loadBus]);

  // Seat state comes from the mission rows; any task event of this session
  // can change one, so reload them then. No polling.
  useEffect(() => {
    let disposed = false;
    const unlisten: Array<() => void> = [];
    for (const name of SEAT_EVENTS) {
      listen<{ session_id?: string }>(name, (event) => {
        const sid = event.payload?.session_id;
        if (sid && sid !== sessionId) return;
        void loadMissions();
      })
        .then((un) => {
          if (disposed) un();
          else unlisten.push(un);
        })
        .catch((error) => console.error("Failed to listen for task events:", error));
    }
    return () => {
      disposed = true;
      for (const un of unlisten) un();
    };
  }, [sessionId, loadMissions]);

  const groupMessages = useMemo(
    () => busMessages.filter((message) => message.target_kind === "topic"),
    [busMessages],
  );

  // Follow the newest group message.
  useEffect(() => {
    const list = listRef.current;
    if (list) list.scrollTop = list.scrollHeight;
  }, [groupMessages.length, activeSeat]);

  const emojiOf = useCallback(
    (agentId: string) => {
      const emoji = agents.find((agent) => agent.id === agentId)?.emoji;
      return emoji || undefined;
    },
    [agents],
  );

  const seat = seats.find((candidate) => candidate.id === activeSeat) ?? null;
  const threadView = activeSeat === "room" ? null : threads[activeSeat] ?? null;
  const live = activeSeat === "room" ? IDLE_TURN : streams[activeSeat] ?? IDLE_TURN;

  // Follow the newest row / streaming draft of the private thread.
  useEffect(() => {
    const scroller = threadRef.current;
    if (scroller) scroller.scrollTop = scroller.scrollHeight;
  }, [activeSeat, threadView?.messages.length, live.text.length, live.reasoningChars]);

  async function handleSend(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const text = draft.trim();
    if (!text || sending) return;
    setSending(true);
    setComposerError(null);
    try {
      if (activeSeat === "room") {
        await publishRoomMessage(busId, ROOM_TOPIC, text);
        setDraft("");
        void loadBus(busMissionId);
      } else {
        // The chat turn appends the `chat` row and streams its answer on the
        // thread route; the room listens and draws both.
        await sendAgentChat(activeSeat, text, sessionId);
        setDraft("");
      }
    } catch (error) {
      setComposerError(String(error));
    } finally {
      setSending(false);
    }
  }

  return (
    <div className="agent-room">
      <header className="agent-room-head">
        <div>
          <h2 className="agent-room-title">
            {t("room.title")}
            <span className="agent-room-badge">
              {t("room.seats", { count: seats.length })}
            </span>
          </h2>
          <p className="agent-room-sub">
            {t("room.subtitle")} · <span className="agent-room-chan">#{ROOM_TOPIC}</span>
          </p>
        </div>
        <button
          type="button"
          className="agent-room-close"
          onClick={onClose}
          title={t("room.close")}
          aria-label={t("room.close")}
        >
          <FontAwesomeIcon icon={faXmark} />
        </button>
      </header>

      <div className="agent-room-body">
        <aside className="agent-room-seats" aria-label={t("room.seatsAria")}>
          <div className="agent-room-seats-title">{t("room.seatsTitle")}</div>
          <button
            type="button"
            className={`agent-room-seat${activeSeat === "room" ? " is-active" : ""}`}
            onClick={() => setActiveSeat("room")}
            aria-pressed={activeSeat === "room"}
          >
            <span
              className="agent-room-seat-mark agent-room-seat-mark--group"
              aria-hidden="true"
            >
              #
            </span>
            <span className="agent-room-seat-main">
              <span className="agent-room-seat-name">
                <span>{t("room.group")}</span>
                <span className="agent-room-seat-chip">#{ROOM_TOPIC}</span>
              </span>
              <span className="agent-room-seat-state">
                {t("room.groupState", { count: groupMessages.length })}
              </span>
            </span>
          </button>
          {seats.map((item) => (
            <button
              key={item.id}
              type="button"
              className={`agent-room-seat${activeSeat === item.id ? " is-active" : ""}`}
              onClick={() => setActiveSeat(item.id)}
              aria-pressed={activeSeat === item.id}
            >
              <span className="agent-room-seat-mark" aria-hidden="true">
                {emojiOf(item.id) ?? <FontAwesomeIcon icon={faRobot} />}
              </span>
              <span className="agent-room-seat-main">
                <span className="agent-room-seat-name">
                  <span>{item.name}</span>
                  <span className="agent-room-seat-lamp">
                    <span
                      className={`agent-room-lamp agent-room-lamp--${item.status}`}
                      aria-hidden="true"
                    />
                  </span>
                </span>
                <span className="agent-room-seat-state">
                  {item.status === "done"
                    ? t("mission.statusCompleted")
                    : item.status === "error"
                      ? t("mission.statusFailed")
                      : t("mission.statusRunning")}
                </span>
              </span>
            </button>
          ))}
        </aside>

        <section className="agent-room-thread">
          <div className="agent-room-thread-head">
            <span className="agent-room-chan">
              {activeSeat === "room" ? `#${ROOM_TOPIC}` : seat?.name ?? ""}
            </span>
            <span className="agent-room-kind">
              {activeSeat === "room" ? t("room.group") : t("room.private")}
            </span>
            <span className="agent-room-hint">
              {activeSeat === "room" ? t("room.hintGroup") : t("room.hintPrivate")}
            </span>
          </div>

          {activeSeat === "room" ? (
            <ol className="agent-room-msgs" ref={listRef}>
              {groupMessages.length === 0 && (
                <li className="agent-room-empty">{t("room.emptyGroup")}</li>
              )}
              {groupMessages.map((message) => (
                <RoomMessage key={message.id} message={message} emoji={emojiOf(message.from_id)} />
              ))}
            </ol>
          ) : (
            <div className="agent-room-thread-scroll" ref={threadRef}>
              <div
                className="agent-conversation agent-room-thread-log"
                id={`agent-thread-room-${activeSeat}`}
              >
                <AgentThreadLog view={threadView} loading={threadLoading && !threadView} />
                {live.active && (
                  <div className="agent-conversation-entry text agent-room-stream">
                    <span className="agent-conversation-kind">
                      {t("agents.threadAssistant")}
                    </span>
                    <span className="agent-conversation-text">
                      {live.text ||
                        (live.reasoningChars > 0
                          ? t("room.thinking", { count: live.reasoningChars })
                          : t("room.streaming"))}
                    </span>
                  </div>
                )}
                {live.error && (
                  <div className="agent-room-turn-error" role="alert">
                    {t("room.turnFailed", { error: live.error })}
                  </div>
                )}
              </div>
            </div>
          )}

          <form className="agent-room-composer" onSubmit={handleSend}>
            <span className="agent-room-target">
              {activeSeat === "room"
                ? t("room.targetRoom", { topic: ROOM_TOPIC })
                : t("room.targetAgent", { name: seat?.name ?? "" })}
            </span>
            <input
              className="agent-room-input"
              value={draft}
              onChange={(event) => setDraft(event.target.value)}
              placeholder={
                activeSeat === "room"
                  ? t("room.placeholderGroup")
                  : t("room.placeholderPrivate")
              }
              disabled={sending}
              autoComplete="off"
            />
            <button type="submit" className="agent-room-send" disabled={sending || !draft.trim()}>
              {t("room.send")}
            </button>
          </form>
          {composerError && (
            <div className="agent-room-error" role="alert">
              {composerError}
            </div>
          )}
        </section>
      </div>
    </div>
  );
}
