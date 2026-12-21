/**
 * Dev gallery for `DotMatrix` (served by `vite dev` at /dot-matrix.html, never
 * built — it is not one of the rollup inputs). Everything here is a call site,
 * not part of the control: the point is to see every pattern, every size and
 * both themes side by side, and to drive the props live.
 */
import { useEffect, useState } from "react";
import type { CSSProperties } from "react";
import ReactDOM from "react-dom/client";
import "./App.css";
import { DotMatrix } from "./components/DotMatrix";
import type { DotIcon, DotPattern } from "./components/DotMatrix";

const PATTERNS: DotPattern[] = ["thinking", "breathe", "scan", "orbit", "ripple", "blink"];
const ICONS: DotIcon[] = [
  "check",
  "cross",
  "ellipsis",
  "sparkle",
  "plus",
  "arrowUp",
  "pause",
  "wrench",
];
const SIZES = [16, 20, 24, 32, 48, 64];

/** A drawing, not a built-in: nine rows, `#` lit, `.` dark. */
const RABBIT = [
  "..#...#..",
  "..##.##..",
  "..#####..",
  ".#######.",
  ".#.###.#.",
  ".#######.",
  "..#####..",
  "...###...",
  ".........",
];

const HEART = [
  ".........",
  ".##...##.",
  "#########",
  "#########",
  ".#######.",
  "..#####..",
  "...###...",
  "....#....",
  ".........",
];

const Seg = <T extends string>({
  value,
  options,
  onChange,
}: {
  value: T;
  options: readonly T[];
  onChange: (next: T) => void;
}) => (
  <div className="seg" role="group">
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
);

const Gallery = () => {
  const [theme, setTheme] = useState<"light" | "dark">("light");
  const [palette, setPalette] = useState<"default" | "cream" | "macaron">("default");
  const [density, setDensity] = useState(0.67);
  const [glow, setGlow] = useState(1);
  const [speed, setSpeed] = useState(1);
  const [paused, setPaused] = useState(false);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
    document.documentElement.setAttribute("data-palette", palette);
  }, [theme, palette]);

  return (
    <div className="page">
      <div className="bar">
        <div className="bar-title">
          DotMatrix
          <small>9×9 particle icon — lit dots, dark dots, light in the gaps</small>
        </div>
        <Seg value={theme} options={["light", "dark"] as const} onChange={setTheme} />
        <Seg
          value={palette}
          options={["default", "cream", "macaron"] as const}
          onChange={setPalette}
        />
      </div>

      <section>
        <h2>Patterns</h2>
        <div className="row">
          {PATTERNS.map((pattern) => (
            <div className="tile" key={pattern}>
              <DotMatrix pattern={pattern} size={48} />
              <code>{pattern}</code>
            </div>
          ))}
          <div className="tile">
            <DotMatrix pattern="static" mask="check" size={48} />
            <code>static + check</code>
          </div>
        </div>
      </section>

      <section>
        <h2>Sizes</h2>
        <div className="row">
          {SIZES.map((size) => (
            <div className="tile" key={size}>
              <DotMatrix pattern="thinking" size={size} />
              <code>{size}px</code>
            </div>
          ))}
        </div>
      </section>

      <section>
        <h2>Built-in masks</h2>
        <div className="row">
          {ICONS.map((icon) => (
            <div className="tile" key={icon}>
              <DotMatrix pattern="static" mask={icon} size={32} />
              <code>{icon}</code>
            </div>
          ))}
        </div>
      </section>

      <section>
        <h2>Drawing</h2>
        <div className="row">
          <div className="tile">
            <DotMatrix pattern="static" mask={RABBIT} size={40} />
            <code>mask, static</code>
          </div>
          <div className="tile">
            <DotMatrix mask={RABBIT} size={40} />
            <code>mask, thinking</code>
          </div>
          <div className="tile">
            <DotMatrix mask={HEART} size={40} />
            <code>heart, thinking</code>
          </div>
          <div className="tile">
            <DotMatrix mask="ellipsis" pattern="blink" size={40} />
            <code>ellipsis, blink</code>
          </div>
        </div>
      </section>

      <section>
        <h2>Bench — live props</h2>
        <div className="bench">
          <DotMatrix id="bench-thinking" pattern="thinking" density={density} glow={glow} speed={speed} size={96} />
          <DotMatrix pattern="static" mask="check" size={96} id="bench-check" />
          <DotMatrix
            pattern="thinking"
            size={96}
            paused={paused}
            style={{ "--c-dot-lit": "var(--c-success)" } as CSSProperties}
            id="bench-success"
          />
          {/* glow 0 is the control case: the same lattice with no bleed, so the
              dots can be counted without their own light in the gaps. */}
          <DotMatrix pattern="thinking" glow={0} size={96} id="bench-bare" />
          <div className="knobs">
            <label>
              density
              <input
                type="range"
                min={0.05}
                max={1}
                step={0.01}
                value={density}
                onChange={(event) => setDensity(Number(event.target.value))}
              />
              <output>{density.toFixed(2)}</output>
            </label>
            <label>
              glow
              <input
                type="range"
                min={0}
                max={2}
                step={0.05}
                value={glow}
                onChange={(event) => setGlow(Number(event.target.value))}
              />
              <output>{glow.toFixed(2)}</output>
            </label>
            <label>
              speed
              <input
                type="range"
                min={0.2}
                max={3}
                step={0.1}
                value={speed}
                onChange={(event) => setSpeed(Number(event.target.value))}
              />
              <output>{speed.toFixed(1)}</output>
            </label>
            <label>
              paused
              <input
                type="checkbox"
                checked={paused}
                onChange={(event) => setPaused(event.target.checked)}
              />
              <output>{paused ? "yes" : "no"}</output>
            </label>
          </div>
        </div>
      </section>

      <section>
        <h2>In context</h2>
        <div className="row">
          <span className="status">
            <DotMatrix size={18} label="Thinking" />
            Thinking
          </span>
          <span className="status">
            <DotMatrix
              pattern="static"
              mask="check"
              size={18}
              style={{ "--c-dot-lit": "var(--c-success)" } as CSSProperties}
              label="Done"
            />
            Done
          </span>
          <span className="status">
            <DotMatrix
              pattern="ripple"
              mask="cross"
              size={18}
              style={{ "--c-dot-lit": "var(--c-danger)" } as CSSProperties}
              label="Failed"
            />
            Failed
          </span>
        </div>
      </section>
    </div>
  );
};

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(<Gallery />);
