import { useMemo, useRef, useState } from "react";
import {
  formatShortcut,
  isModifierKey,
  parseShortcut,
  shortcutFromKeyboardEvent,
} from "../utils/shortcut";
import "./ShortcutRecorder.css";

/**
 * Settings control for one shortcut chord: click, press the combination, it
 * saves (`onChange`). Esc cancels recording, Backspace / Delete clears it
 * (= disabled), and bare modifier presses are ignored until the final key
 * arrives. Invalid combos (no Ctrl / Alt / Meta, unsupported key) keep the
 * control in recording mode and show `invalidText` until a valid one is
 * pressed.
 */
export function ShortcutRecorder({
  value,
  onChange,
  ariaLabel,
  idleText,
  recordingText,
  invalidText,
}: {
  value: string;
  onChange: (next: string) => void;
  ariaLabel: string;
  idleText: string;
  recordingText: string;
  invalidText: string;
}) {
  const [recording, setRecording] = useState(false);
  const [invalid, setInvalid] = useState(false);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const chord = useMemo(() => parseShortcut(value), [value]);

  const stop = () => {
    setRecording(false);
    setInvalid(false);
  };

  return (
    <button
      ref={buttonRef}
      type="button"
      className={`shortcut-recorder${recording ? " is-recording" : ""}${
        invalid ? " is-invalid" : ""
      }${!chord && !recording ? " is-empty" : ""}`}
      aria-label={ariaLabel}
      onClick={() => {
        setInvalid(false);
        setRecording(true);
        buttonRef.current?.focus();
      }}
      onBlur={stop}
      onKeyDown={(event) => {
        if (!recording) return;
        if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          stop();
          return;
        }
        if (isModifierKey(event)) {
          event.preventDefault();
          return;
        }
        if (
          (event.key === "Backspace" || event.key === "Delete") &&
          !event.ctrlKey &&
          !event.altKey &&
          !event.metaKey
        ) {
          event.preventDefault();
          onChange("");
          stop();
          return;
        }
        event.preventDefault();
        event.stopPropagation();
        const next = shortcutFromKeyboardEvent(event);
        if (!next) {
          setInvalid(true);
          return;
        }
        onChange(formatShortcut(next));
        stop();
      }}
    >
      {recording ? (
        invalid ? (
          invalidText
        ) : (
          recordingText
        )
      ) : chord ? (
        formatShortcut(chord)
          .split("+")
          .map((part, index) => (
            <span className="shortcut-recorder-part" key={`${part}-${index}`}>
              {index > 0 && <span className="shortcut-recorder-plus">+</span>}
              <kbd className="shortcut-recorder-key">{part}</kbd>
            </span>
          ))
      ) : (
        <span className="shortcut-recorder-idle">{idleText}</span>
      )}
    </button>
  );
}
