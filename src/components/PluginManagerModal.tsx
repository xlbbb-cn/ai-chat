import { useEffect } from "react";
import { useI18n } from "../i18n";
import { PluginManagerPanel } from "./PluginManagerPanel";

interface Props {
    /** Plugin to select on open — a plugin toolbar menu names its own. */
    pluginId?: string | null;
    onClose: () => void;
}

/**
 * The plugin manager as a main-window modal: the Halo card sheet of the plugin
 * page modal (below the titlebar, 88% of the viewport on both axes, the 1px
 * `--halo-rim-card` gradient ring, scrim). `PluginPageModal.css` declares the
 * same `.plugin-page-overlay` / `.plugin-page-modal` pair; the
 * `.mission-monitor-*` classes carry the sheet's overlay too, but their
 * stylesheet ships with the lazily loaded AgentsPanel chunk, so the overlay
 * lives in `PluginManagerPanel.css` instead.
 *
 * The panel is rendered directly, not in an iframe: it is app code, so it uses
 * this window's i18n, theme and Tauri IPC (the main window's default
 * capability already carries `dialog:default` and `opener:default`). The one
 * iframe in the plugin system is `PluginPageModal`, which hosts a plugin's own
 * HTML.
 *
 * Closing: the ✕ in the panel's header, a click on the scrim, or Escape — the
 * last only while no sheet of the panel's own is open, because the help sheet,
 * the export result and the plugin settings page have their own Escape
 * handlers and the keydown that closes them must not also close this modal.
 */
export function PluginManagerModal({ pluginId = null, onClose }: Props) {
    const { t } = useI18n();

    useEffect(() => {
        const onKey = (event: KeyboardEvent): void => {
            if (event.key !== "Escape") return;
            if (document.querySelector(".pm-sheet-backdrop, .plugin-page-overlay")) return;
            onClose();
        };
        window.addEventListener("keydown", onKey);
        return () => window.removeEventListener("keydown", onKey);
    }, [onClose]);

    return (
        <div
            className="plugin-manager-overlay"
            role="dialog"
            aria-modal="true"
            aria-label={t("plugins.windowTitle")}
            onClick={onClose}
        >
            <div
                className="plugin-manager-modal"
                onClick={(event) => event.stopPropagation()}
            >
                <PluginManagerPanel pluginId={pluginId} onClose={onClose} />
            </div>
        </div>
    );
}
