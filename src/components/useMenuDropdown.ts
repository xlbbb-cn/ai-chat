import { useCallback, useEffect, useRef, useState } from "react";

/**
 * Open state and dismissal wiring shared by the toolbar's dropdown buttons
 * (a plugin menu with several items and the "more" overflow): outside
 * pointerdown closes, Escape closes and returns focus to the trigger, and
 * opening focuses the first row so Tab / Enter work without a mouse — the same
 * pattern as the workspace switcher in TitleBar.
 */
export function useMenuDropdown() {
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);

  const close = useCallback((refocus = false) => {
    setOpen(false);
    if (refocus) triggerRef.current?.focus();
  }, []);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      if (wrapRef.current?.contains(event.target as Node)) return;
      setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.stopPropagation();
      close(true);
    };
    document.addEventListener("pointerdown", onPointerDown, true);
    document.addEventListener("keydown", onKeyDown, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      document.removeEventListener("keydown", onKeyDown, true);
    };
  }, [open, close]);

  useEffect(() => {
    if (!open) return;
    const first = wrapRef.current?.querySelector<HTMLButtonElement>(
      ".titlebar-menu-item:not(:disabled)",
    );
    first?.focus();
  }, [open]);

  return { open, setOpen, wrapRef, triggerRef, close };
}
