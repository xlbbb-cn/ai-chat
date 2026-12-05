/**
 * Welcome field — the dynamic background of the welcome page, as a React seat.
 *
 * The drawing itself lives in `utils/welcomeFieldPainter.ts`: a double helix
 * turning about its own axis, two particle strands and the rungs between them,
 * with a dust of stars over the top. Read that file for the model — a helix only
 * reads as a tube if its strands change depth as they turn, and depth is what a
 * flat SVG cannot fake. The halo behind it stays CSS: it is one radial wash, and
 * a gradient per frame would be the expensive way to say it.
 *
 * This file owns only what React has an opinion about: the canvas box, the
 * reduced-motion subscription, and remounting the painter when the frame it is
 * given changes (`waiting` is a different tempo, not a different drawing).
 */
import { useEffect, useRef, useState } from "react";
import { mountWelcomeField } from "../utils/welcomeFieldPainter";
import "./WelcomeField.css";

export interface WelcomeFieldProps {
  /** The launch-time database pass is working: the helix turns faster. */
  waiting: boolean;
}

/**
 * Decorative in full: one `aria-hidden` box, no text, no focus target,
 * `pointer-events: none` on the layer. Mounted by the veil only, and it leaves
 * with the band it is drawn on.
 */
export function WelcomeField({ waiting }: WelcomeFieldProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [reduced, setReduced] = useState(
    () =>
      typeof window !== "undefined" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches,
  );

  useEffect(() => {
    const query = window.matchMedia("(prefers-reduced-motion: reduce)");
    const sync = () => setReduced(query.matches);
    query.addEventListener("change", sync);
    return () => query.removeEventListener("change", sync);
  }, []);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    return mountWelcomeField(canvas, { waiting, reduced });
  }, [waiting, reduced]);

  return (
    <div className="welcome-field" aria-hidden="true">
      <div className="welcome-field-blob welcome-field-blob--one" />
      <div className="welcome-field-blob welcome-field-blob--two" />
      <canvas ref={canvasRef} className="welcome-field-helix" />
      {/* The pane the drawing is seen through: light frost plus a sheen. Last
          child, so its `backdrop-filter` has the whole field to work on. */}
      <div className="welcome-field-frost" />
    </div>
  );
}
