/**
 * The full-window view of one picture from a message.
 *
 * A reply's image is capped in the transcript (`ChatMessage.css`) so a long
 * screenshot cannot push the turn it belongs to out of view; the whole picture
 * is one click away, here. The frame follows interface-design.md → Overlays and
 * popups: the documented modal scrim, and a surface with one hairline and a 4px
 * radius — no elevation.
 *
 * Nothing is fetched: the source is the string the transcript already holds —
 * the remote URL, the inline raster, or the data URL the Rust sandbox handed
 * back for a workspace file. The layer goes through `Portal` for the reason
 * every other overlay does: a `backdrop-filter` ancestor (`.sidebar`) would
 * otherwise clip a `position: fixed` child to its own box.
 */
import { useCallback, useEffect } from "react";
import { Portal } from "./Portal";
import { FontAwesomeIcon, faXmark } from "../icons";
import { useI18n } from "../i18n";
import "./ImageLightbox.css";

export interface PreviewImage {
    /** What the `<img>` in the transcript is showing right now. */
    src: string;
    /** The markdown alt text, which also names the dialog. */
    alt: string;
    /** Workspace path of a local image, when there is one to reveal. */
    local?: string;
}

interface Props {
    image: PreviewImage;
    onClose: () => void;
    /** Reveal a workspace image in the file manager. */
    onReveal?: (path: string) => void;
}

export function ImageLightbox({ image, onClose, onReveal }: Props) {
    const { t } = useI18n();
    const reveal = image.local && onReveal ? image.local : null;

    // A picture is not focusable content, so the dialog hands the keyboard to
    // its close control (the element that opened the layer takes focus back on
    // close — see `closeImagePreview` in ChatMessage.tsx). This has to happen
    // when the button arrives rather than in a mount effect: `Portal` resolves
    // `document.body` in an effect of its own, so the dialog's children mount
    // one commit after the component does.
    const attachClose = useCallback((node: HTMLButtonElement | null) => {
        node?.focus();
    }, []);

    // Escape belongs to the layer while it is open. The listener sits in the
    // capture phase and stops there, so the composer's Escape (clear) and a
    // panel's Escape (close) do not also fire underneath a modal.
    useEffect(() => {
        const onKeyDown = (event: KeyboardEvent) => {
            if (event.key !== "Escape") return;
            event.stopPropagation();
            onClose();
        };
        window.addEventListener("keydown", onKeyDown, true);
        return () => window.removeEventListener("keydown", onKeyDown, true);
    }, [onClose]);

    return (
        <Portal>
            <div
                className="image-viewer-backdrop"
                role="presentation"
                onClick={onClose}
            >
                <div
                    className="image-viewer"
                    role="dialog"
                    aria-modal="true"
                    aria-label={image.alt || t("chat.imagePreview.title")}
                    onClick={(event) => event.stopPropagation()}
                >
                    <img
                        className="image-viewer-pic"
                        src={image.src}
                        alt={image.alt}
                        draggable={false}
                    />
                    <div className="image-viewer-bar">
                        {reveal && (
                            <button
                                type="button"
                                className="image-viewer-reveal"
                                title={reveal}
                                onClick={() => onReveal?.(reveal)}
                            >
                                {t("chat.imagePreview.reveal")}
                            </button>
                        )}
                        <button
                            ref={attachClose}
                            type="button"
                            className="close-btn"
                            onClick={onClose}
                            aria-label={t("chat.imagePreview.close")}
                        >
                            <FontAwesomeIcon icon={faXmark} />
                        </button>
                    </div>
                </div>
            </div>
        </Portal>
    );
}
