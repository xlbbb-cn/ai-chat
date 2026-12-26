/**
 * Countdown label for the delay timers and the sleep-lock badge: `mm:ss`, or
 * `h:mm:ss` past an hour. Clamped at zero — the row that shows it disappears
 * as soon as the timer fires.
 */
export function formatCountdown(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const seconds = total % 60;
  const minutes = Math.floor(total / 60) % 60;
  const hours = Math.floor(total / 3600);
  const pad = (value: number) => String(value).padStart(2, "0");
  return hours > 0
    ? `${hours}:${pad(minutes)}:${pad(seconds)}`
    : `${pad(minutes)}:${pad(seconds)}`;
}

/**
 * Local wall-clock label of an absolute fire time: `2026-01-02 08:00:00`.
 * Mirrors the Rust `timer::format_fire_at`, so the time the timer chip's
 * tooltip shows is the one the tool result handed the model as `fires_at` —
 * the countdown alone cannot tell "tomorrow 8am" from "in 8 hours".
 */
export function formatFireAt(ms: number): string {
  const date = new Date(ms);
  const pad = (value: number) => String(value).padStart(2, "0");
  return (
    `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ` +
    `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`
  );
}

/**
 * Uptime / elapsed label: `75` → `1m 15s`, `3700` → `1h 1m`. Kept short so a
 * monitor row stays on one line even next to a process id and a state.
 */
export function formatUptime(totalSeconds: number): string {
  if (totalSeconds >= 3600) {
    return `${Math.floor(totalSeconds / 3600)}h ${Math.floor((totalSeconds % 3600) / 60)}m`;
  }
  if (totalSeconds >= 60) {
    return `${Math.floor(totalSeconds / 60)}m ${totalSeconds % 60}s`;
  }
  return `${Math.max(0, Math.floor(totalSeconds))}s`;
}
