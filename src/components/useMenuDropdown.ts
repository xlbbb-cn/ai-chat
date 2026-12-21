import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { placeToolbarMenu, type ToolbarMenuPlacement } from "../pluginMenus";

/**
 * Open state and dismissal wiring shared by the toolbar's dropdown buttons
 * (a plugin menu with several items and the "more" overflow): outside
 * pointerdown closes, Escape closes and returns focus to the trigger, and
 * opening focuses the first row so Tab / Enter work without a mouse — the same
 * pattern as the workspace switcher in TitleBar.
 *
 * The panel itself is rendered into `document.body` through `Portal`, because
 * `.plugin-menu-items` clips its own overflow and would cut an absolutely
 * positioned panel down to the row's height. So the panel is tracked by
 * `menuRef` (a state-backed callback ref) rather than by `wrapRef`: outside
 * clicks must count clicks in the panel as inside, the first row is focused
 * there, and its height drives `anchor` — the fixed-position coordinates from
 * `placeToolbarMenu`.
 */
export function useMenuDropdown() {
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const [menuEl, setMenuEl] = useState<HTMLDivElement | null>(null);
  const menuRef = useCallback((node: HTMLDivElement | null) => setMenuEl(node), []);
  const [anchor, setAnchor] = useState<ToolbarMenuPlacement | null>(null);

  const close = useCallback((refocus = false) => {
    setOpen(false);
    if (refocus) triggerRef.current?.focus();
  }, []);

  // Keep the panel glued to its button: the window resizes and the panel's own
  // height only arrives once it has mounted (`menuEl`), which re-runs this.
  useLayoutEffect(() => {
    if (!open) {
      setAnchor(null);
      return;
    }
    const place = () => {
      const rect = triggerRef.current?.getBoundingClientRect();
      if (!rect) return;
      setAnchor(
        placeToolbarMenu(
          { right: rect.right, top: rect.top, bottom: rect.bottom },
          { width: window.innerWidth, height: window.innerHeight },
          menuEl?.scrollHeight ?? 0,
        ),
      );
    };
    place();
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    return () => {
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
    };
  }, [open, menuEl]);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node;
      if (wrapRef.current?.contains(target)) return;
      if (menuEl?.contains(target)) return;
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
  }, [open, close, menuEl]);

  useEffect(() => {
    if (!open || !menuEl) return;
    const first = menuEl.querySelector<HTMLButtonElement>(
      ".titlebar-menu-item:not(:disabled)",
    );
    first?.focus();
  }, [open, menuEl]);

  return { open, setOpen, wrapRef, triggerRef, menuRef, anchor, close };
}
