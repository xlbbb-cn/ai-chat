/**
 * Dev gallery for `WelcomeField` (served by `vite dev` at /welcome-field.html,
 * never built — it is not one of the rollup inputs; see welcome-field.html).
 *
 * The field only exists behind an empty chat, so it is normally unreviewable:
 * send one message and it is gone, and a browser without the Tauri IPC cannot
 * boot the app at all. This page re-hosts it on a transcript-shaped floor and
 * drives the ink axes — theme, palette, glass, vibrancy — so all six
 * combinations can be compared side by side. The greeting's face is an inline
 * drawing inside `App.tsx`; the app's own mark stands in at the same 48px so
 * the composition keeps its proportions.
 */
import { useEffect, useState } from "react";
import ReactDOM from "react-dom/client";
import "./App.css";
import { I18nProvider } from "./i18n";
import { DotMatrix, DOT_ICONS } from "./components/DotMatrix";
import { WelcomeField } from "./components/WelcomeField";
import type { GlassEffect, Palette, ThemeMode } from "./types";

const THEMES: ThemeMode[] = ["light", "dark"];
const PALETTES: Palette[] = ["default", "cream", "macaron"];
const GLASS: GlassEffect[] = ["off", "subtle", "standard", "strong"];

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
  const [theme, setTheme] = useState<ThemeMode>("light");
  const [palette, setPalette] = useState<Palette>("default");
  const [glass, setGlass] = useState<GlassEffect>("standard");
  const [vibrancy, setVibrancy] = useState(false);

  // The same three attributes `applyTheme` / `applyGlassEffect` write in App.tsx.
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
          Welcome field — empty chat background
          <small>halo · hyperbola particle waves · starlight</small>
        </div>
      </div>

      <div className="bar">
        <Seg label="theme" value={theme} options={THEMES} onChange={setTheme} />
        <Seg label="palette" value={palette} options={PALETTES} onChange={setPalette} />
        <Seg label="glass" value={glass} options={GLASS} onChange={setGlass} />
        <Seg
          label="vibrancy"
          value={vibrancy ? "on" : "off"}
          options={["off", "on"] as const}
          onChange={(next) => setVibrancy(next === "on")}
        />
      </div>

      <div className="stage">
        <WelcomeField />
        <div className="empty-state">
          <DotMatrix mask={DOT_ICONS.sparkle} pattern="static" size={48} />
          <div className="empty-tip">
            The greeting and its caption sit here in the real app; only the field
            behind them is under review.
          </div>
        </div>
      </div>

      <p className="note">
        Emulate `prefers-reduced-motion: reduce` in the inspector to see the still
        frame: same field, no march, no twinkle, no breathing.
      </p>
    </div>
  );
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <I18nProvider>
    <Gallery />
  </I18nProvider>,
);
