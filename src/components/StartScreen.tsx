/**
 * Start screen — the boot veil.
 *
 * A launch shows this before the app itself: one frosted band, the titlebar's
 * own material, so the frame reads as one surface; the field drawn on it, with
 * the face over its focus; and one line that says what the launch is still
 * waiting for. What
 * the glass shows through is the window's backdrop, not the app: its stylesheet
 * hides the shell's layers while the veil is up, so a launch never leaks the
 * home page it is still preparing.
 *
 * It has no clock of its own. It leaves when both halves of a launch are done —
 * the shell has its configuration (`App.tsx` applies theme, palette and glass
 * before it calls itself ready) and the launch-time database pass has settled
 * (`startup-maintenance`, `db::startup_maintenance`). A launch that has nothing
 * to compact therefore crosses it in the time the app needs to come up, and a
 * launch that is rewriting `chat.db` stays exactly as long as that takes, with
 * the lattice alive and the field running fast.
 *
 * The face says one thing at a time, and never the product name: the titlebar
 * above is still there and still says it.
 */
import { useLayoutEffect } from "react";
import { DotMatrix } from "./DotMatrix";
import { WelcomeField } from "./WelcomeField";
import { useI18n } from "../i18n";
import "./StartScreen.css";

/**
 * The app's own mark — the rabbit the empty state opens with, handed to the
 * lattice as a drawing (nine rows of nine, `#` lit).
 */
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

export interface StartScreenProps {
  /** The launch-time database pass is working: the mark comes alive. */
  waiting: boolean;
  /** Both halves settled — fade out; the caller unmounts once the fade ends. */
  leaving: boolean;
}

export function StartScreen({ waiting, leaving }: StartScreenProps) {
  const { t } = useI18n();

  // `index.html` paints the same band before the bundle executes. Removing that
  // element here — in a layout effect, so before the browser paints this
  // commit — leaves exactly one frosted layer: no flash, no doubled tint.
  useLayoutEffect(() => {
    document.querySelector(".boot-veil")?.remove();
  }, []);

  return (
    <div
      className={leaving ? "start-screen is-leaving" : "start-screen"}
      aria-busy={!leaving}
    >
      <WelcomeField waiting={waiting} />
      <div className="start-face">
        {/* `breathe` while the app is only arriving; `thinking` once there is
            real work behind the wait — the lattice is a status, not a spinner. */}
        <DotMatrix
          mask={RABBIT}
          pattern={waiting ? "thinking" : "breathe"}
          size={48}
        />
        <p className="start-status" role="status">
          {waiting ? t("start.maintenance") : t("start.booting")}
        </p>
      </div>
    </div>
  );
}
