/**
 * Dev gallery for the 2026-12-29 UI refresh — served by `vite dev` at
 * /ui-refresh.html, never built (it is not one of the rollup inputs; see
 * ui-refresh.html).
 *
 * Three stages: the composer card in its four states, the transcript with a
 * real message pair (hover a reply to see its action row), and a tool round
 * that is still running. Everything is a call site: the real classes, the real
 * components, the real tokens — only the data is mock.
 */
import { useEffect, useState } from "react";
import ReactDOM from "react-dom/client";
import "./App.css";
import { I18nProvider, useI18n } from "./i18n";
import type { Locale } from "./i18n";
import { ChatMessage } from "./components/ChatMessage";
import { Dropdown } from "./components/Dropdown";
import { ToolCallGroup } from "./components/ToolCallGroup";
import { FontAwesomeIcon, faArrowUp, faBrain, faListCheck, faStop } from "./icons";
import type { GlassEffect, Palette, ThemeMode } from "./types";

const THEMES: ThemeMode[] = ["light", "dark"];
const PALETTES: Palette[] = ["default", "cream", "macaron"];
const GLASS: GlassEffect[] = ["off", "subtle", "standard", "strong"];
const LOCALES: Locale[] = ["en", "zh-CN"];

function Seg<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: T;
  options: readonly T[];
  onChange: (next: T) => void;
}) {
  return (
    <div className="group">
      <span>{label}</span>
      <div className="seg">
        {options.map((option) => (
          <button
            key={option}
            type="button"
            aria-pressed={option === value}
            onClick={() => onChange(option)}
          >
            {option}
          </button>
        ))}
      </div>
    </div>
  );
}

/** One composer band, built from the same DOM the app builds. */
function ComposerCard({
  multiline = false,
  busy = false,
  disabled = false,
  value = "",
}: {
  multiline?: boolean;
  busy?: boolean;
  disabled?: boolean;
  value?: string;
}) {
  const { t } = useI18n();
  return (
    <div className="input-area">
      <div
        className={`input-row${multiline ? " composer-multiline" : ""}${
          busy ? " is-busy" : ""
        }`}
      >
        <button type="button" className="composer-plan-toggle" aria-pressed={false}>
          <FontAwesomeIcon icon={faListCheck} aria-hidden="true" />
          <span>{t("app.planMode.toggle")}</span>
        </button>
        <div className="composer-frame">
          <textarea
            className="chat-input"
            rows={multiline ? 3 : 1}
            defaultValue={value}
            placeholder={busy ? t("app.injections.placeholder") : t("app.inputPlaceholder")}
            disabled={disabled}
          />
          {multiline && (
            <div className="composer-tools">
              <button type="button" className="composer-tool">
                <span className="composer-tool-glyph" aria-hidden="true">
                  @
                </span>
                <span className="composer-tool-label">{t("app.composer.toolFile")}</span>
              </button>
              <button type="button" className="composer-tool">
                <span className="composer-tool-glyph" aria-hidden="true">
                  /
                </span>
                <span className="composer-tool-label">{t("app.composer.toolSkill")}</span>
              </button>
              <button type="button" className="composer-tool">
                <span className="composer-tool-glyph" aria-hidden="true">
                  +
                </span>
                <span className="composer-tool-label">{t("app.composer.toolAgent")}</span>
              </button>
            </div>
          )}
          <div className="composer-controls">
            <Dropdown
              className="model-select-trigger"
              options={[
                { value: "glm-4.6", label: "GLM-4.6" },
                { value: "claude-sonnet", label: "Claude Sonnet" },
              ]}
              value="glm-4.6"
              onChange={() => {}}
              label={t("app.selectModel")}
              compact
              placement="up"
              disabled={busy || disabled}
            />
            <Dropdown
              className="reasoning-select"
              options={[
                { value: "low", label: "low" },
                { value: "medium", label: "medium" },
                { value: "high", label: "high" },
              ]}
              value="medium"
              onChange={() => {}}
              label={t("app.reasoningDepth")}
              icon={faBrain}
              compact
              placement="up"
              disabled={busy || disabled}
            />
            <button
              type="button"
              className="send-btn send-btn--icon"
              aria-label={busy ? t("app.stop") : t("app.send")}
              title={busy ? t("app.stop") : t("app.send")}
              disabled={disabled}
            >
              <FontAwesomeIcon icon={busy ? faStop : faArrowUp} aria-hidden="true" />
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

function Caption({ state, note }: { state: string; note: string }) {
  return (
    <div className="caption-row">
      <span className="caption">{note}</span>
      <code>{state}</code>
    </div>
  );
}

/* The mock turn: one user bubble, one assistant flow with a thinking card, a
   finished tool round, two prose bodies and the action row. */
const userMessage = {
  id: "demo-user",
  role: "user",
  content: "把输入区做成一张 Halo 卡片，消息区收窄成阅读列，工具卡运行中换个描边。",
  streaming: false,
  status: "done",
};

const assistantMessage = {
  id: "demo-assistant",
  role: "assistant",
  content:
    "输入区现在是一张卡片：1px 描边就是 `.input-row` 的边框，圆角取自 `--r-sm`，textarea 不再自带框。\n\n```css\n.input-row {\n  border: 1px solid var(--c-border-i);\n  border-radius: var(--r-sm);\n}\n```\n\nHalo 只落在 1px 的描边与扫描线上——表面仍是平涂，没有投影，也没有第二个强调色。",
  reasoning_content:
    "先确认单行态是否已经有 1px 透明边框占位；再决定发送按钮要不要图标化；最后看工具卡的 running 类挂在哪儿。",
  streaming: false,
  status: "done",
  usage_meta: {
    duration_ms: 8420,
    prompt_tokens: 1840,
    completion_tokens: 512,
    total_tokens: 2352,
    cached_tokens: 900,
    hit_ratio: 0.489,
    reasoning_ms: 2600,
  },
  tool_calls: [
    {
      task_id: "d1",
      agent_name: "",
      kind: "tool",
      description: "src/App.css",
      status: "done",
      tool: "file_actions",
      action: "read",
      text_at: 0,
      outcome: {
        tool: "file_actions",
        duration_ms: 24,
        lines: 412,
        line_from: 3640,
        line_to: 3720,
        preview: ".input-row {\n  border: 1px solid transparent;\n  background: transparent;\n}",
      },
    },
    {
      task_id: "d2",
      agent_name: "",
      kind: "tool",
      description: "halo-* 令牌定义",
      status: "done",
      tool: "file_actions",
      action: "search",
      text_at: 0,
      outcome: { tool: "file_actions", duration_ms: 61, matches: 14, files: 3 },
    },
    {
      task_id: "d3",
      agent_name: "",
      kind: "tool",
      description: "node node_modules/typescript/bin/tsc --noEmit",
      status: "done",
      tool: "run_shell",
      action: "exec",
      text_at: 0,
      outcome: {
        tool: "run_shell",
        duration_ms: 18400,
        exit_code: 0,
        last_line: "",
      },
    },
  ],
};

const runningCalls = [
  {
    task_id: "r1",
    agent_name: "",
    kind: "tool",
    description: "node node_modules/vite/bin/vite.js build",
    status: "running",
    tool: "run_shell",
    action: "exec",
  },
  {
    task_id: "r2",
    agent_name: "",
    kind: "tool",
    description: "src/components/ToolCallGroup.css",
    status: "queued",
    tool: "file_actions",
    action: "read",
  },
];

function Gallery() {
  const { locale, setLocale } = useI18n();
  const [theme, setTheme] = useState<ThemeMode>("light");
  const [palette, setPalette] = useState<Palette>("default");
  const [glass, setGlass] = useState<GlassEffect>("standard");

  // The same attributes `applyTheme` / `applyGlassEffect` write in App.tsx.
  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
    document.documentElement.setAttribute("data-palette", palette);
    document.documentElement.setAttribute("data-glass", glass);
  }, [theme, palette, glass]);

  return (
    <div className="page">
      <div className="bar">
        <div className="bar-title">
          UI refresh — Halo composer · reading column · tool card
          <small>hover a reply for its actions; run the switches across every palette</small>
        </div>
      </div>

      <div className="bar">
        <Seg label="theme" value={theme} options={THEMES} onChange={setTheme} />
        <Seg label="palette" value={palette} options={PALETTES} onChange={setPalette} />
        <Seg label="glass" value={glass} options={GLASS} onChange={setGlass} />
        <Seg label="language" value={locale} options={LOCALES} onChange={setLocale} />
      </div>

      <div className="stage">
        <div className="stage-titlebar">
          <b>输入区 · Composer</b>
          <span>one card in every state — rim + scan line only while a turn runs</span>
        </div>
        <div className="stage-body">
          <Caption note="rest — the card, one line" state=".composer-frame" />
          <ComposerCard value="" />
          <Caption
            note="expanded — the same card, two lines"
            state=".input-row.composer-multiline"
          />
          <ComposerCard multiline value="把这一段拆成两条：描边常驻，扫描线只在回合进行时出现。" />
          <Caption
            note="busy — the Halo rim turns, the 1px band scans"
            state=".input-row.is-busy"
          />
          <ComposerCard busy value="" />
          <Caption note="disabled — nothing to send" state=".send-btn--icon:disabled" />
          <ComposerCard disabled value="" />
        </div>
      </div>

      <div className="stage">
        <div className="stage-titlebar">
          <b>消息区 · Transcript</b>
          <span>reading column · action row on hover / focus</span>
        </div>
        <div className="transcript-region" style={{ height: 620 }}>
          <div className="messages">
            <ChatMessage message={userMessage as never} />
            <ChatMessage
              message={assistantMessage as never}
              sessionId="demo-session"
              onNotice={() => {}}
            />
          </div>
        </div>
      </div>

      <div className="stage">
        <div className="stage-titlebar">
          <b>工具区 · Tool round</b>
          <span>running — quiet accent hairline + the same 1px scan line</span>
        </div>
        <div className="transcript-region" style={{ height: 180 }}>
          <div className="messages">
            <ToolCallGroup toolCalls={runningCalls as never} />
          </div>
        </div>
      </div>

      <p className="note">
        Everything here reads the app's own tokens: switch theme × palette × glass above and each
        rim, hairline and scan line resolves from that palette's accent.
      </p>
    </div>
  );
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <I18nProvider>
    <Gallery />
  </I18nProvider>,
);
