/**
 * Dev gallery for `StartScreen` (served by `vite dev` at /start-screen.html,
 * never built — it is not one of the rollup inputs; see start-screen.html).
 *
 * The veil is the one surface you cannot normally look at: it is gone before
 * anyone can open the inspector, and it only says "tidying the database" on a
 * `chat.db` that needed a rewrite. This page re-hosts it in a fixed stage and
 * drives every axis it has — theme, palette, glass level, the two faces, and the
 * fade — plus a vibrancy toggle for the `--c-window` branch of
 * `--glass-backdrop`.
 *
 * Everything here is a call site. The point is to see the band, the face and the
 * pipeline side by side and to be able to freeze a phase and screenshot it.
 */
import { useEffect, useState } from "react";
import ReactDOM from "react-dom/client";
import "./App.css";
import { I18nProvider, useI18n } from "./i18n";
import type { Locale } from "./i18n";
import { StartScreen } from "./components/StartScreen";
import type { GlassEffect, Palette, ThemeMode } from "./types";

const THEMES: ThemeMode[] = ["light", "dark"];
const PALETTES: Palette[] = ["default", "cream", "macaron"];
const GLASS: GlassEffect[] = ["off", "subtle", "standard", "strong"];
const LOCALES: Locale[] = ["en", "zh-CN", "zh-TW"];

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

function Gallery() {
  const { locale, setLocale } = useI18n();
  const [theme, setTheme] = useState<ThemeMode>("light");
  const [palette, setPalette] = useState<Palette>("default");
  const [glass, setGlass] = useState<GlassEffect>("standard");
  const [vibrancy, setVibrancy] = useState(false);
  const [waiting, setWaiting] = useState(false);
  const [leaving, setLeaving] = useState(false);

  // The same two attributes `applyTheme` / `applyGlassEffect` write in App.tsx.
  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
    document.documentElement.setAttribute("data-palette", palette);
    document.documentElement.setAttribute("data-glass", glass);
    if (vibrancy) document.documentElement.setAttribute("data-vibrancy", "");
    else document.documentElement.removeAttribute("data-vibrancy");
  }, [theme, palette, glass, vibrancy]);

  return (
    <div className="page">
      <div className="bar">
        <div className="bar-title">
          Start screen — boot veil
          <small>the launch layer: frosted band, pipeline, one status line</small>
        </div>
      </div>

      <div className="bar">
        <Seg label="state" value={waiting ? "maintenance" : "booting"} options={["booting", "maintenance"] as const} onChange={(next) => setWaiting(next === "maintenance")} />
        <Seg label="theme" value={theme} options={THEMES} onChange={setTheme} />
        <Seg label="palette" value={palette} options={PALETTES} onChange={setPalette} />
        <Seg label="glass" value={glass} options={GLASS} onChange={setGlass} />
        <Seg label="vibrancy" value={vibrancy ? "on" : "off"} options={["off", "on"] as const} onChange={(next) => setVibrancy(next === "on")} />
        <Seg label="leaving" value={leaving ? "on" : "off"} options={["off", "on"] as const} onChange={(next) => setLeaving(next === "on")} />
        <Seg label="language" value={locale} options={LOCALES} onChange={setLocale} />
      </div>

      <div className="stage">
        <div className="stage-titlebar">
          <b>Rabbit Chat Studio</b>
          <span>workspace · probe</span>
        </div>
        <div className="stage-viewport">
          <StartScreen waiting={waiting} leaving={leaving} />
        </div>
      </div>

      <p className="note">
        The real veil covers the window below the titlebar and leaves when the shell has its
        config and the launch-time database pass has settled.
      </p>
    </div>
  );
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <I18nProvider>
    <Gallery />
  </I18nProvider>,
);
