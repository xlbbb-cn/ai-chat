import { memo } from "react";
import { ansiClasses, ansiRuns } from "../utils/ansi";
import "./AnsiText.css";

/**
 * Text the terminal coloured: the SGR sequences a tool result carries are read
 * out (`ansiRuns`) and drawn the way the terminal would have drawn them,
 * instead of letting the ESC vanish and leaving `[7m` in the middle of the
 * words.
 *
 * It renders inline spans, so it sits inside the `<pre>` that already owns the
 * block: the inspector's output section, and the transcript row's expanded
 * result head. A one-line preview does not use this — a line has no room for
 * a fill, so it strips the sequences instead (`stripAnsi`).
 */
function AnsiTextRow({ text }: { text: string }) {
  return (
    <>
      {ansiRuns(text).map((run, index) =>
        run.style ? (
          <span key={index} className={ansiClasses(run.style)}>
            {run.text}
          </span>
        ) : (
          run.text
        ),
      )}
    </>
  );
}

/** Memoised: the parent re-renders on streamed tokens, the text does not. */
export const AnsiText = memo(AnsiTextRow);
