import { t } from "../i18n";
import { unwatchTheme, watchTheme } from "./figureCard";
import { renderMermaidSvg } from "./mermaidDiagrams";

/**
 * The plan editor's mermaid blocks.
 *
 * A ```mermaid fence stays a `<pre><code class="language-mermaid">` in the
 * document — that is what `renderFence` (`utils/htmlToMarkdown.ts`) writes
 * back to Markdown — and this module paints the diagram into a view child
 * beside it:
 *
 *   <pre class="plan-rt-mermaid" data-plan-mermaid data-mode="diagram|source">
 *     <code class="language-mermaid" contenteditable="false">source…</code>
 *     <div data-plan-mermaid-view contenteditable="false">svg…</div>
 *     <button class="plan-rt-mermaid-toggle" contenteditable="false">源码</button>
 *   </pre>
 *
 * The view and the toggle are editor chrome, not content: `normalizeBlockHtml`
 * (`utils/planDiffMarks.ts`) strips them, so an untouched block compares equal
 * to its load snapshot and is written back byte for byte. The drawing reuses
 * the chat's mermaid pipeline (`renderMermaidSvg`: the same queue, lazy
 * import, theme tokens and SVG pruning) and follows theme switches through
 * `watchTheme` — the callback is dropped again on dispose (`unwatchTheme`).
 */

/** The per-view draw counter: a stale render must not overwrite a newer one. */
const drawSeq = new WeakMap<Element, number>();

/**
 * Turn every rendered ```mermaid fence in `root` into an editor mermaid block.
 * Runs after the load snapshot was taken (the snapshot is what the block
 * looked like as a plain pre) and before `mountPlanMermaids` draws it.
 */
export function augmentMermaidBlocks(root: HTMLElement): void {
  root.querySelectorAll<HTMLElement>("pre > code.language-mermaid").forEach((code) => {
    const pre = code.parentElement;
    if (!pre || pre.hasAttribute("data-plan-mermaid")) return;
    pre.classList.add("plan-rt-mermaid");
    pre.setAttribute("data-plan-mermaid", "");
    pre.setAttribute("data-mode", "diagram");
    code.setAttribute("contenteditable", "false");

    const view = document.createElement("div");
    view.className = "plan-rt-mermaid-view";
    view.setAttribute("data-plan-mermaid-view", "");
    view.setAttribute("contenteditable", "false");
    view.setAttribute("data-state", "loading");
    pre.append(view);

    const toggle = document.createElement("button");
    toggle.type = "button";
    toggle.className = "plan-rt-mermaid-toggle";
    toggle.setAttribute("data-plan-mermaid-toggle", "");
    toggle.setAttribute("contenteditable", "false");
    toggle.textContent = t("app.planMode.rt.mermaidSource");
    pre.append(toggle);
  });
}

/**
 * Draw (or re-draw) one block's diagram from its current source. A block whose
 * source does not parse shows an error line; the source itself is never
 * touched, so the toggle back to source is always available.
 */
export function renderMermaidBlock(pre: Element): void {
  const view = pre.querySelector<HTMLElement>("[data-plan-mermaid-view]");
  const code = pre.querySelector<HTMLElement>(":scope > code");
  if (!view || !code) return;
  const seq = (drawSeq.get(view) ?? 0) + 1;
  drawSeq.set(view, seq);
  const source = (code.textContent ?? "").replace(/\n$/, "");
  if (!source.trim()) {
    view.dataset.state = "error";
    view.textContent = t("app.planMode.rt.mermaidFailed");
    return;
  }
  view.dataset.state = "loading";
  view.textContent = "";
  renderMermaidSvg(source, pre)
    .then((markup) => {
      if (!view.isConnected || drawSeq.get(view) !== seq) return;
      view.innerHTML = markup;
      const svg = view.querySelector("svg");
      svg?.setAttribute("role", "img");
      svg?.setAttribute("aria-label", t("app.planMode.rt.mermaidDiagram"));
      view.removeAttribute("data-state");
    })
    .catch(() => {
      if (!view.isConnected || drawSeq.get(view) !== seq) return;
      view.dataset.state = "error";
      view.textContent = t("app.planMode.rt.mermaidFailed");
    });
}

/**
 * Start drawing every diagram-mode mermaid block of `root`, and redraw them on
 * a theme switch. Returns the dispose function: an unmounted editor drops its
 * theme callback (and a later answer of an in-flight draw finds the view
 * disconnected).
 */
export function mountPlanMermaids(root: HTMLElement): () => void {
  let alive = true;
  const redraw = () => {
    if (!alive || !root.isConnected) {
      unwatchTheme(redraw);
      return;
    }
    root.querySelectorAll<HTMLElement>("[data-plan-mermaid]").forEach((pre) => {
      if (pre.getAttribute("data-mode") === "diagram") renderMermaidBlock(pre);
    });
  };
  redraw();
  watchTheme(redraw);
  return () => {
    alive = false;
    unwatchTheme(redraw);
  };
}

/**
 * Switch one block between the drawn diagram and its editable source.
 * Coming back to the diagram redraws from whatever the source now says.
 */
export function toggleMermaidSource(pre: Element): void {
  const code = pre.querySelector<HTMLElement>(":scope > code");
  if (!code) return;
  const toggle = pre.querySelector<HTMLElement>(".plan-rt-mermaid-toggle");
  const toSource = pre.getAttribute("data-mode") !== "source";
  pre.setAttribute("data-mode", toSource ? "source" : "diagram");
  if (toggle) {
    toggle.textContent = t(
      toSource ? "app.planMode.rt.mermaidPreview" : "app.planMode.rt.mermaidSource",
    );
  }
  if (toSource) {
    code.setAttribute("contenteditable", "true");
    code.focus();
  } else {
    code.setAttribute("contenteditable", "false");
    renderMermaidBlock(pre);
  }
}
