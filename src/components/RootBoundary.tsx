import { Component, type ReactNode } from "react";
import { t as text } from "../i18n";

/**
 * The window's last line of defence.
 *
 * `ChatMessageBoundary` keeps one broken message from taking the transcript
 * down; this keeps a throw *outside* a message — App's own render, an effect, a
 * panel — from taking the root down. React answers an uncaught render error by
 * unmounting the whole tree, which in a release build (no devtools) leaves an
 * empty window and no way to tell why: exactly what a `setState` updater reading
 * past the end of the staged transcript batches did on every session switch.
 * The error is shown instead, with a reload that starts the window over.
 *
 * It sits inside `I18nProvider` so the card is localised, and its classes
 * (`.boot-crash*`) are App-level primitives in `App.css` — this module is in the
 * boot chunk, so it cannot depend on `ChatMessage.css` or a sidebar stylesheet.
 */
export class RootBoundary extends Component<
  { children: ReactNode },
  { error: string | null }
> {
  state: { error: string | null } = { error: null };

  static getDerivedStateFromError(error: unknown): { error: string } {
    return { error: error instanceof Error ? error.message : String(error) };
  }

  componentDidCatch(error: unknown): void {
    console.error("Interface rendering failed", error);
  }

  render(): ReactNode {
    if (this.state.error === null) return this.props.children;
    return (
      <div className="boot-crash">
        <div className="boot-crash-card">
          <h1 className="boot-crash-title">{text("app.interfaceCrashed")}</h1>
          <pre className="markdown-fallback">{this.state.error}</pre>
          <p className="boot-crash-hint">{text("app.interfaceCrashedHint")}</p>
          <button
            type="button"
            className="btn-primary"
            onClick={() => window.location.reload()}
          >
            {text("app.reloadWindow")}
          </button>
        </div>
      </div>
    );
  }
}
