import type { ReactNode } from "react";

interface Props {
  children: ReactNode;
  /**
   * Let the panel scroll when its fixed header/footer may exceed a very short
   * viewport. Only the Tools panel needs this — its footer carries the
   * auto-confirm and parallel-call sections, which can grow taller than the
   * dock on a short screen.
   */
  scrollable?: boolean;
}

/**
 * Shared container for every panel that lives in the 400px sidebar dock.
 * Previously each panel stylesheet declared its own root with the same five
 * properties (`display: flex; flex-direction: column; height: 100%;
 * background: var(--glass-canvas); color: var(--c-body)`), so the last
 * stylesheet to load silently decided how all of them looked. This component
 * owns that container once; the panels render their content inside it.
 */
export function SidebarPanel({ children, scrollable }: Props) {
  return (
    <div className={`sidebar-panel${scrollable ? " scrollable" : ""}`}>
      {children}
    </div>
  );
}
