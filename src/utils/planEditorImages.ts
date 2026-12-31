import { readWorkspaceImage } from "../api";
import { cacheLocalImage, localImageDataUrls } from "./messageHighlights";

/**
 * Fill the placeholder `<img>`s a workspace `![](path)` rendered in the plan
 * editor with data URLs from the Rust sandbox.
 *
 * The same cache and invoke as a chat reply (`utils/messageHighlights.ts::
 * hydrateLocalImages`), with one difference: a refusal does not throw the
 * source away. The `<img>` is replaced by a text span that keeps
 * `data-plan-image-src` / `data-plan-image-alt`, so the block's serializer
 * still writes the `![alt](src)` back (`utils/htmlToMarkdown.ts`) — a missing
 * picture is a display fallback, never a lost destination.
 */
export function hydratePlanImages(root: HTMLElement): void {
  root
    .querySelectorAll<HTMLImageElement>("img.plan-rt-image-local[data-local-src]")
    .forEach((img) => {
      const src = img.dataset.localSrc ?? "";
      if (!src || img.dataset.hydrated) return;
      const raw = img.dataset.planImageSrc ?? src;
      const alt = img.getAttribute("alt") ?? "";
      const cached = localImageDataUrls.get(src);
      if (cached === undefined) {
        // Reserve the slot so a rebuild mid-flight never re-reads the file.
        cacheLocalImage(src, null);
        readWorkspaceImage(src)
          .then((dataUrl) => {
            cacheLocalImage(src, dataUrl);
            if (img.isConnected && img.dataset.localSrc === src) {
              img.src = dataUrl;
              img.dataset.hydrated = "1";
            }
          })
          .catch(() => {
            cacheLocalImage(src, null);
            if (!img.isConnected || img.dataset.localSrc !== src) return;
            replaceWithMissing(img, raw, alt);
          });
        return;
      }
      if (cached) {
        img.src = cached;
        img.dataset.hydrated = "1";
      } else {
        replaceWithMissing(img, raw, alt);
      }
    });
}

/** The visible alt-text fallback, carrying the image source for serialization. */
function replaceWithMissing(img: HTMLImageElement, raw: string, alt: string): void {
  const span = document.createElement("span");
  span.className = "plan-rt-image-missing";
  span.setAttribute("contenteditable", "false");
  span.setAttribute("data-plan-image-src", raw);
  span.setAttribute("data-plan-image-alt", alt);
  span.textContent = alt || raw;
  img.replaceWith(span);
}
