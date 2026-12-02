/**
 * DotMatrix — a 9×9 particle icon, as a React seat.
 *
 * The drawing itself lives in `utils/dotMatrixPainter.ts`, because the figure
 * card builds its DOM imperatively and cannot hold a React node; both entry
 * points paint through that one renderer, so a mask, a pattern or an ink is
 * spelled once. Read the painter's header for the design: a picture is data,
 * colour means on/off, and light leaks into the gaps.
 *
 * This file owns only what React has an opinion about — the props, the mask
 * array being compared by content (a fresh literal every render must not
 * restart the animation), the reduced-motion subscription, and the canvas box
 * and its accessible name.
 */
import { useEffect, useRef, useState } from "react";
import type { CSSProperties } from "react";
import { maskKeyOf, mountDotMatrix } from "../utils/dotMatrixPainter";
import type { DotIcon, DotPattern } from "../utils/dotMatrixPainter";
import "./DotMatrix.css";

export { DOT_GRID, DOT_ICONS } from "../utils/dotMatrixPainter";
export type { DotIcon, DotPattern } from "../utils/dotMatrixPainter";

export interface DotMatrixProps {
  pattern?: DotPattern;
  /** The picture: nine rows of nine characters, or the name of a built-in. */
  mask?: string[] | DotIcon;
  /** Fraction of eligible dots lit at any moment (`thinking`, default 2/3). */
  density?: number;
  /** Edge of the square, in CSS pixels. */
  size?: number;
  /** Animation rate multiplier (`2` is twice as fast). */
  speed?: number;
  /** Halo strength: `0` leaves bare dots, `1` is the default bleed. */
  glow?: number;
  /** Hold the current frame; the loop is not started. */
  paused?: boolean;
  /** Accessible name. Without one the icon is decorative and hidden. */
  label?: string;
  /** DOM id — for a probe, a tooltip anchor or an `aria-labelledby` partner. */
  id?: string;
  className?: string;
  style?: CSSProperties;
}

export function DotMatrix({
  pattern = "thinking",
  mask,
  density = 2 / 3,
  size = 20,
  speed = 1,
  glow = 1,
  paused = false,
  label,
  id,
  className,
  style,
}: DotMatrixProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [reduced, setReduced] = useState(
    () =>
      typeof window !== "undefined" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches,
  );

  // The mask is an array in most call sites, so it is compared by content: a
  // fresh literal every render must not restart the animation.
  const maskKey = maskKeyOf(mask);

  useEffect(() => {
    const query = window.matchMedia("(prefers-reduced-motion: reduce)");
    const sync = () => setReduced(query.matches);
    query.addEventListener("change", sync);
    return () => query.removeEventListener("change", sync);
  }, []);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    return mountDotMatrix(canvas, {
      pattern,
      maskKey,
      density,
      size,
      speed,
      glow,
      paused,
      reduced,
    });
  }, [size, pattern, maskKey, density, speed, glow, paused, reduced]);

  return (
    <canvas
      ref={canvasRef}
      id={id}
      className={className ? `dot-matrix ${className}` : "dot-matrix"}
      style={{ width: size, height: size, ...style }}
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
    />
  );
}
