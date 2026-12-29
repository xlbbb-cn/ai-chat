import { useCallback, useEffect, useRef, useState } from "react";
import { callPluginPageTool, getPluginPage, savePluginConfig } from "../api";
import type { PluginPageView } from "../types";
import { useI18n } from "../i18n";
import { FontAwesomeIcon, faXmark } from "../icons";
import { readFigureTokens } from "../utils/htmlFigure";
import {
  currentTheme,
  parsePluginPageRequest,
  pluginPageErrors,
  pluginPageMessage,
} from "../utils/pluginPage";
import "./PluginPageModal.css";

interface Props {
  pluginId: string;
  onClose: () => void;
}

/**
 * A plugin's own settings page (`config_page`) in a modal.
 *
 * The document is served by the `pluginpage` scheme from the plugin's folder
 * (`src-tauri/src/plugins/page.rs`) under a per-plugin token, and rendered in
 * an `<iframe sandbox="allow-scripts">`: an opaque origin with no parent DOM,
 * no app storage and no Tauri IPC. Everything the page reads or asks for
 * crosses the tagged `postMessage` channel in `utils/pluginPage.ts`, and the
 * parent only listens to messages whose `source` is this frame's window.
 *
 * Saving goes through `save_plugin_config`, the command the settings form
 * already uses, so a page-mode plugin gets the same validation, the same
 * `config.yaml` write and the same hot-push to its running instances.
 */
export function PluginPageModal({ pluginId, onClose }: Props) {
  const { t } = useI18n();
  const [page, setPage] = useState<PluginPageView | null>(null);
  const [error, setError] = useState("");
  const frameRef = useRef<HTMLIFrameElement | null>(null);
  // The message handler and the theme observer run outside React's render, so
  // they read the page through a ref instead of a stale closure.
  const pageRef = useRef<PluginPageView | null>(null);
  const loadsRef = useRef(0);
  // `call` messages run one at a time, in the order the page asked: a settings
  // page has no reason to flood its own plugin, and serialising keeps replies
  // matched by id rather than by luck.
  const pendingRef = useRef<Promise<void>>(Promise.resolve());
  pageRef.current = page;

  useEffect(() => {
    let cancelled = false;
    setPage(null);
    setError("");
    loadsRef.current = 0;
    getPluginPage(pluginId)
      .then((view) => {
        if (!cancelled) setPage(view);
      })
      .catch((err: unknown) => {
        if (!cancelled) setError(String(err));
      });
    return () => {
      cancelled = true;
    };
  }, [pluginId]);

  /**
   * The settings payload, sent on `ready`.
   *
   * `targetOrigin` is `"*"` because the sandbox gives the frame an opaque
   * origin — there is no origin string to pin it to, and the frame is the only
   * document this element can be showing.
   */
  const postValues = useCallback(() => {
    const frame = frameRef.current;
    const view = pageRef.current;
    if (!frame?.contentWindow || !view) return;
    frame.contentWindow.postMessage(
      pluginPageMessage({
        type: "values",
        values: view.values,
        secrets: view.secrets,
        connect: view.connect,
        theme: currentTheme(),
        tokens: readFigureTokens(document.documentElement),
      }),
      "*",
    );
  }, []);

  // The page's only channel. `ready` answers with the values, `save` goes
  // through the settings command, `close` closes the modal.
  useEffect(() => {
    if (!page) return;
    let cancelled = false;
    const reply = (message: Record<string, unknown>): void => {
      frameRef.current?.contentWindow?.postMessage(message, "*");
    };
    const onMessage = (event: MessageEvent): void => {
      // App code is never driven by a message another frame posted.
      if (event.source !== frameRef.current?.contentWindow) return;
      const request = parsePluginPageRequest(event.data);
      if (!request) return;
      if (request.type === "ready") {
        postValues();
        return;
      }
      if (request.type === "call") {
        const { id, tool, args } = request;
        pendingRef.current = pendingRef.current
          .then(() => callPluginPageTool(pluginId, tool, args))
          .then(
            (value) => {
              if (!cancelled) {
                reply(pluginPageMessage({ type: "result", id, ok: true, value }));
              }
            },
            (err: unknown) => {
              if (!cancelled) {
                reply(
                  pluginPageMessage({ type: "result", id, ok: false, error: String(err) }),
                );
              }
            },
          );
        return;
      }
      if (request.type === "close") {
        onClose();
        return;
      }
      void savePluginConfig(pluginId, request.values)
        .then(() => {
          if (cancelled) return;
          reply(pluginPageMessage({ type: "saved", ok: true }));
        })
        .catch((err: unknown) => {
          if (cancelled) return;
          reply(
            pluginPageMessage({
              type: "saved",
              ok: false,
              errors: pluginPageErrors(err),
            }),
          );
        });
    };
    window.addEventListener("message", onMessage);
    return () => {
      cancelled = true;
      window.removeEventListener("message", onMessage);
    };
  }, [page, pluginId, onClose, postValues]);

  // A theme or palette switch is pushed as a `theme` message: CSS custom
  // properties do not inherit through a frame element, so the page cannot pick
  // the change up on its own, and re-sending `values` would look like a reset.
  useEffect(() => {
    if (!page) return;
    const observer = new MutationObserver(() => {
      const frame = frameRef.current;
      if (!frame?.contentWindow) return;
      frame.contentWindow.postMessage(
        pluginPageMessage({
          type: "theme",
          theme: currentTheme(),
          tokens: readFigureTokens(document.documentElement),
        }),
        "*",
      );
    });
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["data-theme", "data-palette"],
    });
    return () => observer.disconnect();
  }, [page]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent): void => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  /**
   * A second load means the document navigated away from the page it was
   * given. The sandbox keeps that document away from the app, but the modal
   * would now be showing wherever it went, so it closes instead — the same
   * rule `figureCard.ts` applies to a dynamic figure.
   */
  const handleLoad = (): void => {
    loadsRef.current += 1;
    if (loadsRef.current > 1) {
      console.warn("[plugin-page] the page navigated away from", page?.url);
      onClose();
    }
  };

  const title = page?.name ?? pluginId;

  return (
    <div
      className="plugin-page-overlay"
      role="dialog"
      aria-modal="true"
      aria-label={t("plugins.pageAria", { name: title })}
      onClick={onClose}
    >
      <div className="plugin-page-modal" onClick={(event) => event.stopPropagation()}>
        <div className="plugin-page-header">
          <div className="plugin-page-heading">
            <h2>{title}</h2>
            {page && <span title={page.page}>{page.page}</span>}
          </div>
          <button
            type="button"
            className="close-btn"
            onClick={onClose}
            aria-label={t("common.close")}
          >
            <FontAwesomeIcon icon={faXmark} />
          </button>
        </div>
        <div className="plugin-page-body">
          {error && (
            <p className="plugin-page-note">{t("plugins.pageFailed", { error })}</p>
          )}
          {!error && !page && (
            <p className="plugin-page-note">{t("plugins.pageLoading")}</p>
          )}
          {page && (
            <div className="plugin-page-frame-card">
              <iframe
                ref={frameRef}
                className="plugin-page-frame"
                src={page.url}
                title={title}
                sandbox="allow-scripts"
                onLoad={handleLoad}
              />
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
