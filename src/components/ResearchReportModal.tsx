import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import type { ResearchView } from "../types";
import { useI18n } from "../i18n";
import {
  FontAwesomeIcon,
  faArrowUpRightFromSquare,
  faClone,
  faFileLines,
  faPrint,
  faXmark,
} from "../icons";
import { Portal } from "./Portal";
import { md, renderMarkdown } from "../utils/messageMarkdown";
import { openWebTarget } from "../api";
import { writeText as tauriWriteText } from "@tauri-apps/plugin-clipboard-manager";
import { exportHtmlAsPdf } from "../utils/pdfExport";
import {
  CITATION_RE,
  citationNumbers,
  parseResearchReport,
  sourceAnchor,
  SOURCES_ANCHOR,
  type ResearchBlock,
  type ResearchSection,
  type ResearchSource,
} from "../utils/researchReport";
import "./MarkdownPreview.css";
import "./ResearchReportModal.css";

interface Props {
  /** The report file as opened. Read-only; a fresher revision replaces it. */
  view: ResearchView;
  onClose: () => void;
  /** Report a failed copy / export upward (the app's shared notice slot). */
  onNotice?: (message: string, tone?: "info" | "warning" | "error") => void;
}

/** The report's own print rules (on top of `buildPrintDocumentHtml`'s shell). */
const REPORT_PRINT_CSS = `
  .rr-doc { max-width: 720px; margin: 0 auto; }
  .rr-title { font-size: 26px; line-height: 1.25; margin: 0 0 6px; color: #171a20; }
  .rr-deck { font-size: 15px; line-height: 1.55; color: #5c5e62; margin: 0 0 18px; }
  .rr-heading { font-size: 18px; line-height: 1.3; margin: 22px 0 8px; color: #171a20; }
  .rr-h3 { font-size: 15px; }
  .rr-prose { color: #2b2f36; }
  .rr-prose table { display: table; width: 100%; border-collapse: collapse; font-size: 13px; }
  .rr-prose th, .rr-prose td { border: 1px solid #d1d5db; padding: 7px 10px; text-align: left; vertical-align: top; }
  .rr-prose th { background: #f3f4f6; }
  .rr-kpi-row { display: flex; flex-wrap: wrap; gap: 10px; margin: 12px 0; break-inside: avoid; }
  .rr-kpi { flex: 1 1 130px; border: 1px solid #d1d5db; border-radius: 4px; padding: 10px 12px; }
  .rr-kpi-value { font-size: 22px; font-weight: 600; color: #171a20; }
  .rr-kpi-label { font-size: 12px; color: #5c5e62; }
  .rr-kpi-change { font-size: 11px; color: #5c5e62; }
  .rr-chart { margin: 12px 0; break-inside: avoid; }
  .rr-chart-title { font-size: 12px; color: #5c5e62; margin-bottom: 6px; }
  .rr-bars { list-style: none; padding: 0; margin: 0; }
  .rr-bar { margin-bottom: 8px; }
  .rr-bar-head { display: flex; justify-content: space-between; gap: 8px; font-size: 13px; }
  .rr-bar-label { color: #171a20; }
  .rr-bar-value { color: #2b2f36; }
  .rr-bar-track { height: 6px; margin-top: 4px; background: #e8ecf1; border-radius: 4px; }
  .rr-bar-fill { height: 100%; background: #2563eb; border-radius: 4px; }
  .rr-callout { border: 1px solid #d1d5db; border-radius: 4px; padding: 10px 12px; margin: 12px 0; break-inside: avoid; }
  .rr-callout-title { font-size: 13px; font-weight: 600; color: #171a20; margin-bottom: 4px; }
  .rr-callout-body { font-size: 13px; color: #2b2f36; }
  .rr-callout-body p { margin: 0 0 0.4em; }
  .rr-source-list { list-style: none; padding: 0; margin: 0; }
  .rr-source { display: flex; gap: 10px; padding: 8px 0; border-top: 1px solid #e8eaed; break-inside: avoid; }
  .rr-source-n { font-size: 12px; color: #5c5e62; min-width: 18px; text-align: right; }
  .rr-source-title { font-size: 13px; font-weight: 600; color: #171a20; }
  .rr-source-meta { font-size: 11px; color: #5c5e62; }
  .rr-source-note { font-size: 12px; color: #2b2f36; margin: 2px 0 0; }
  .rr-cite { font-size: 0.78em; font-weight: 600; color: #2563eb; background: transparent; border: 0; padding: 0 1px; vertical-align: super; }
`;

/**
 * Wrap `[n]` / `[1, 2]` citation markers inside rendered prose into chips
 * (`button.rr-cite[data-cite="n"]`). Runs once per content revision, after
 * React commits the HTML: the chips are plain OS DOM inside the
 * `dangerouslySetInnerHTML` subtree, and the article's click handler picks
 * the clicks up by delegation.
 */
function wrapCitations(root: HTMLElement): void {
  const doc = root.ownerDocument;
  const walker = doc.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  while (walker.nextNode()) {
    const node = walker.currentNode as Text;
    const value = node.nodeValue ?? "";
    if (!value.includes("[")) continue;
    const parent = node.parentElement;
    if (!parent) continue;
    if (parent.closest("a, code, pre, button, .rr-cite")) continue;
    nodes.push(node);
  }
  for (const node of nodes) {
    const value = node.nodeValue ?? "";
    const regex = new RegExp(CITATION_RE.source, "g");
    const fragment = doc.createDocumentFragment();
    let last = 0;
    let matched = false;
    let match: RegExpExecArray | null;
    while ((match = regex.exec(value)) !== null) {
      const numbers = citationNumbers(match[1]);
      if (numbers.length === 0) continue;
      matched = true;
      if (match.index > last) fragment.append(value.slice(last, match.index));
      numbers.forEach((n, index) => {
        if (index > 0) fragment.append(", ");
        const chip = doc.createElement("button");
        chip.type = "button";
        chip.className = "rr-cite";
        chip.dataset.cite = String(n);
        chip.textContent = String(n);
        chip.setAttribute("aria-label", `[${n}]`);
        fragment.append(chip);
      });
      last = match.index + match[0].length;
    }
    if (!matched) continue;
    if (last < value.length) fragment.append(value.slice(last));
    node.replaceWith(fragment);
  }
}

function prefersReducedMotion(): boolean {
  return window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
}

function BlockView({ block }: { block: ResearchBlock }) {
  switch (block.type) {
    case "prose":
      return (
        <div
          className="rr-prose md-preview"
          dangerouslySetInnerHTML={{ __html: renderMarkdown(md, block.markdown) }}
        />
      );
    case "kpi":
      return (
        <div className="rr-kpi-row">
          {block.items.map((item, index) => (
            <div className="rr-kpi" key={index}>
              <div className="rr-kpi-value">{item.value}</div>
              <div className="rr-kpi-label">{item.label}</div>
              {item.change && <div className="rr-kpi-change">{item.change}</div>}
            </div>
          ))}
        </div>
      );
    case "bars":
      return (
        <figure className="rr-chart">
          {block.chart.title && (
            <figcaption className="rr-chart-title">{block.chart.title}</figcaption>
          )}
          <ul className="rr-bars">
            {block.chart.bars.map((bar, index) => (
              <li className="rr-bar" key={index}>
                <div className="rr-bar-head">
                  <span className="rr-bar-label">{bar.label}</span>
                  <span className="rr-bar-value">{bar.value}</span>
                </div>
                <div className="rr-bar-track" aria-hidden="true">
                  <div className="rr-bar-fill" style={{ width: `${bar.pct}%` }} />
                </div>
              </li>
            ))}
          </ul>
        </figure>
      );
    case "callout":
      return (
        <aside className={`rr-callout${block.title ? " has-title" : ""}`}>
          {block.title && <div className="rr-callout-title">{block.title}</div>}
          <div
            className="rr-callout-body"
            dangerouslySetInnerHTML={{ __html: renderMarkdown(md, block.markdown) }}
          />
        </aside>
      );
  }
}

/**
 * The research report overlay: the conversation's report file (written by the
 * `research` tool, research mode) rendered as the structured report surface —
 * sticky scrollspy outline, title + deck, key findings, KPI cards, bar
 * charts, tables and callouts, the numbered bibliography with inline citation
 * chips that open a source preview card and jump to the entry, and the
 * copy-Markdown / print-PDF actions.
 *
 * Read-only: a revision the backend writes while the overlay is open replaces
 * the content it renders (never a stale, shorter one — the owner folds the
 * event monotonically), and the overlay never writes the file itself.
 */
export function ResearchReportModal({ view, onClose, onNotice }: Props) {
  const { t, locale } = useI18n();
  const report = useMemo(() => parseResearchReport(view.content), [view.content]);
  const articleRef = useRef<HTMLElement>(null);
  const scrollerRef = useRef<HTMLDivElement>(null);
  const cardRef = useRef<HTMLDivElement>(null);

  const [activeAnchor, setActiveAnchor] = useState("");
  const [activeCite, setActiveCite] = useState<{ n: number; rect: DOMRect } | null>(null);
  const [cardPos, setCardPos] = useState<{ left: number; top: number } | null>(null);
  const [notice, setNotice] = useState("");
  const [printing, setPrinting] = useState(false);

  const sourceByNumber = useMemo(
    () => new Map(report.sources.map((s) => [s.n, s])),
    [report.sources],
  );
  const outline = useMemo(
    () =>
      report.sections
        .filter((section) => section.heading !== "")
        .map((section) => ({ id: section.id, label: section.heading, level: section.level })),
    [report.sections],
  );
  const dateText = useMemo(() => {
    const ms = view.updated_at_ms > 0 ? view.updated_at_ms : Date.now();
    try {
      return new Date(ms).toLocaleDateString(locale, {
        year: "numeric",
        month: "short",
        day: "numeric",
      });
    } catch {
      return new Date(ms).toISOString().slice(0, 10);
    }
  }, [locale, view.updated_at_ms]);

  const dismiss = useCallback(() => {
    if (activeCite) {
      setActiveCite(null);
      return;
    }
    onClose();
  }, [activeCite, onClose]);

  // Esc closes the preview card first, then the overlay (like plan review).
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      dismiss();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [dismiss]);

  // A copy / export notice clears itself.
  useEffect(() => {
    if (!notice) return;
    const id = window.setTimeout(() => setNotice(""), 4000);
    return () => window.clearTimeout(id);
  }, [notice]);

  // Wrap citation markers after every content revision.
  useLayoutEffect(() => {
    const article = articleRef.current;
    if (!article) return;
    article.querySelectorAll<HTMLElement>(".rr-prose").forEach(wrapCitations);
  }, [report]);

  // Scrollspy: the outline marks the last heading scrolled past the top.
  useEffect(() => {
    const scroller = scrollerRef.current;
    if (!scroller) return;
    let frame = 0;
    const ids = outline.map((item) => item.id);
    if (report.sources.length > 0) ids.push(SOURCES_ANCHOR);
    const update = () => {
      frame = 0;
      const top = scroller.getBoundingClientRect().top;
      let current = ids[0] ?? "";
      for (const id of ids) {
        const el = scroller.querySelector<HTMLElement>(`[data-rr-anchor="${id}"]`);
        if (!el) continue;
        if (el.getBoundingClientRect().top - top <= 96) current = id;
        else break;
      }
      setActiveAnchor(current);
    };
    const onScroll = () => {
      if (!frame) frame = requestAnimationFrame(update);
    };
    scroller.addEventListener("scroll", onScroll, { passive: true });
    update();
    return () => {
      scroller.removeEventListener("scroll", onScroll);
      if (frame) cancelAnimationFrame(frame);
    };
  }, [outline, report.sources.length]);

  const scrollToAnchor = useCallback((id: string) => {
    const el = scrollerRef.current?.querySelector<HTMLElement>(`[data-rr-anchor="${id}"]`);
    if (!el) return;
    el.scrollIntoView({
      behavior: prefersReducedMotion() ? "auto" : "smooth",
      block: "start",
    });
    setActiveAnchor(id);
  }, []);

  const jumpToSource = useCallback((n: number) => {
    const el = articleRef.current?.querySelector<HTMLElement>(`[data-source="${n}"]`);
    setActiveCite(null);
    if (!el) return;
    el.scrollIntoView({
      behavior: prefersReducedMotion() ? "auto" : "smooth",
      block: "center",
    });
    el.classList.add("is-flash");
    window.setTimeout(() => el.classList.remove("is-flash"), 1400);
  }, []);

  // Position the preview card under its chip (above it near the bottom edge).
  useLayoutEffect(() => {
    if (!activeCite) {
      setCardPos(null);
      return;
    }
    const card = cardRef.current;
    if (!card) return;
    const rect = card.getBoundingClientRect();
    const margin = 12;
    const left = Math.max(
      margin,
      Math.min(activeCite.rect.left, window.innerWidth - rect.width - margin),
    );
    let top = activeCite.rect.bottom + 6;
    if (top + rect.height > window.innerHeight - margin) {
      top = Math.max(margin, activeCite.rect.top - rect.height - 6);
    }
    setCardPos({ left, top });
  }, [activeCite]);

  const handleArticleClick = useCallback(
    (event: React.MouseEvent<HTMLElement>) => {
      const target = event.target as HTMLElement;
      const anchor = target.closest<HTMLAnchorElement>("a[href]");
      if (anchor) {
        const href = anchor.getAttribute("href") ?? "";
        if (/^https?:\/\//i.test(href)) {
          event.preventDefault();
          void openWebTarget(href).catch((err) =>
            onNotice?.(t("chat.linkOpenFailed", { error: String(err) }), "warning"),
          );
          return;
        }
        if (href.startsWith("#")) {
          event.preventDefault();
          scrollToAnchor(href.slice(1));
          return;
        }
      }
      const chip = target.closest<HTMLElement>(".rr-cite");
      if (!chip) {
        setActiveCite(null);
        return;
      }
      const n = Number(chip.dataset.cite);
      if (!Number.isFinite(n) || !sourceByNumber.has(n)) return;
      setActiveCite({ n, rect: chip.getBoundingClientRect() });
    },
    [onNotice, scrollToAnchor, sourceByNumber, t],
  );

  const copyMarkdown = useCallback(async () => {
    try {
      await tauriWriteText(view.content);
      setNotice(t("app.research.copied"));
    } catch {
      try {
        await navigator.clipboard.writeText(view.content);
        setNotice(t("app.research.copied"));
      } catch {
        setNotice(t("app.research.copyFailed"));
      }
    }
  }, [t, view.content]);

  const printReport = useCallback(async () => {
    const article = articleRef.current;
    if (!article || printing) return;
    setPrinting(true);
    setNotice("");
    try {
      const base = (report.title || "research-report").replace(/[\\/:*?"<>|]+/g, " ").trim();
      const result = await exportHtmlAsPdf({
        title: report.title || t("app.research.modalAria"),
        bodyHtml: `<article class="rr-doc">${article.innerHTML}</article>`,
        extraCss: REPORT_PRINT_CSS,
        defaultPath: `${(base || "research-report").slice(0, 60)}.pdf`,
      });
      if (result === "saved") setNotice(t("app.research.pdfSaved"));
      else if (result === "printed") setNotice(t("app.pdfFallback"));
    } catch (err) {
      const message = t("app.pdfFailed", { error: String(err) });
      setNotice(message);
      onNotice?.(message, "warning");
    } finally {
      setPrinting(false);
    }
  }, [onNotice, printing, report.title, t]);

  const activeSource: ResearchSource | undefined = activeCite
    ? sourceByNumber.get(activeCite.n)
    : undefined;

  const renderSection = (section: ResearchSection): ReactNode => (
    <section
      key={section.id}
      id={section.id}
      data-rr-anchor={section.id}
      className={
        "rr-section" +
        (section.level === 3 ? " rr-subsection" : "") +
        (section.kind === "findings" ? " rr-findings" : "")
      }
    >
      {section.heading && (
        <h2 className={section.level === 3 ? "rr-heading rr-h3" : "rr-heading"}>
          {section.heading}
        </h2>
      )}
      {section.blocks.map((block, index) => (
        <BlockView key={`${section.id}:${index}`} block={block} />
      ))}
    </section>
  );

  return (
    <Portal>
      <div
        className="research-overlay"
        role="dialog"
        aria-modal="true"
        aria-label={t("app.research.modalAria")}
        onMouseDown={(event) => {
          if (event.target === event.currentTarget) dismiss();
        }}
      >
        <div className="research-card">
          <header className="research-head">
            <div className="research-head-meta">
              <FontAwesomeIcon icon={faFileLines} aria-hidden="true" />
              <span className="research-head-title" title={view.path}>
                {t("app.researchMode.modalTitle", { revision: view.revision })}
              </span>
              <span className="research-head-dot" aria-hidden="true">·</span>
              <span>{dateText}</span>
              {report.stats.sources > 0 && (
                <>
                  <span className="research-head-dot" aria-hidden="true">·</span>
                  <span>{t("app.research.sourcesCount", { count: report.stats.sources })}</span>
                </>
              )}
              <span className="research-head-dot" aria-hidden="true">·</span>
              <span>{t("app.research.minutes", { count: report.stats.minutes })}</span>
            </div>
            <div className="research-head-actions">
              <button
                type="button"
                className="research-head-btn"
                onClick={() => void copyMarkdown()}
                title={t("app.research.copyTitle")}
              >
                <FontAwesomeIcon icon={faClone} aria-hidden="true" />
                {t("app.research.copyMarkdown")}
              </button>
              <button
                type="button"
                className="research-head-btn"
                onClick={() => void printReport()}
                disabled={printing}
                title={t("app.research.printTitle")}
              >
                <FontAwesomeIcon icon={faPrint} aria-hidden="true" />
                {t("app.research.print")}
              </button>
              <button
                type="button"
                className="research-head-close"
                onClick={dismiss}
                aria-label={t("app.research.close")}
                title={t("app.research.close")}
              >
                <FontAwesomeIcon icon={faXmark} aria-hidden="true" />
              </button>
            </div>
          </header>
          <div className="research-body">
            <nav className="research-outline" aria-label={t("app.research.contents")}>
              <div className="research-outline-title">{t("app.research.contents")}</div>
              <ul>
                {outline.map((item) => (
                  <li key={item.id} className={item.level === 3 ? "rr-ol-3" : undefined}>
                    <button
                      type="button"
                      className={`research-outline-item${
                        activeAnchor === item.id ? " active" : ""
                      }`}
                      onClick={() => scrollToAnchor(item.id)}
                    >
                      {item.label}
                    </button>
                  </li>
                ))}
                {report.sources.length > 0 && (
                  <li>
                    <button
                      type="button"
                      className={`research-outline-item${
                        activeAnchor === SOURCES_ANCHOR ? " active" : ""
                      }`}
                      onClick={() => scrollToAnchor(SOURCES_ANCHOR)}
                    >
                      {t("app.research.sources")}
                      <span className="research-outline-count">{report.stats.sources}</span>
                    </button>
                  </li>
                )}
              </ul>
            </nav>
            <div className="research-doc-scroll" ref={scrollerRef}>
              <article className="research-doc" ref={articleRef} onClick={handleArticleClick}>
                {report.title && <h1 className="rr-title">{report.title}</h1>}
                {report.deck && <p className="rr-deck">{report.deck}</p>}
                {report.sections.map(renderSection)}
                {report.sources.length > 0 && (
                  <section
                    id={SOURCES_ANCHOR}
                    data-rr-anchor={SOURCES_ANCHOR}
                    className="rr-section rr-sources"
                  >
                    <h2 className="rr-heading">{t("app.research.sources")}</h2>
                    <ol className="rr-source-list">
                      {report.sources.map((source) => (
                        <li
                          key={source.n}
                          id={sourceAnchor(source.n)}
                          data-source={source.n}
                          className="rr-source"
                        >
                          <span className="rr-source-n">{source.n}</span>
                          <div className="rr-source-body">
                            <div className="rr-source-title">
                              {source.url ? (
                                <a href={source.url} title={source.url}>
                                  {source.title}
                                </a>
                              ) : (
                                source.title
                              )}
                            </div>
                            {(source.site || source.date) && (
                              <div className="rr-source-meta">
                                {[source.site, source.date].filter(Boolean).join(" · ")}
                              </div>
                            )}
                            {source.note && (
                              <div
                                className="rr-source-note"
                                dangerouslySetInnerHTML={{
                                  __html: renderMarkdown(md, source.note),
                                }}
                              />
                            )}
                          </div>
                        </li>
                      ))}
                    </ol>
                  </section>
                )}
              </article>
            </div>
          </div>
          {notice && (
            <div className="research-notice" role="status" aria-live="polite">
              {notice}
            </div>
          )}
        </div>
        {activeCite && activeSource && (
          <div
            ref={cardRef}
            className="rr-cite-card"
            role="dialog"
            aria-label={t("app.research.citeAria", { n: activeSource.n })}
            style={{
              left: cardPos ? cardPos.left : 0,
              top: cardPos ? cardPos.top : 0,
              visibility: cardPos ? "visible" : "hidden",
            }}
            onMouseDown={(event) => event.stopPropagation()}
          >
            <div className="rr-cite-card-head">
              <span className="rr-cite-card-n">[{activeSource.n}]</span>
              <span className="rr-cite-card-title">{activeSource.title}</span>
            </div>
            {(activeSource.site || activeSource.date) && (
              <div className="rr-cite-card-meta">
                {[activeSource.site, activeSource.date].filter(Boolean).join(" · ")}
              </div>
            )}
            {activeSource.note && <p className="rr-cite-card-note">{activeSource.note}</p>}
            <div className="rr-cite-card-actions">
              <button
                type="button"
                className="rr-cite-card-btn"
                onClick={() => jumpToSource(activeSource.n)}
              >
                {t("app.research.jumpToSource")}
              </button>
              {activeSource.url && (
                <button
                  type="button"
                  className="rr-cite-card-btn"
                  onClick={() => {
                    void openWebTarget(activeSource.url).catch((err) =>
                      onNotice?.(t("chat.linkOpenFailed", { error: String(err) }), "warning"),
                    );
                  }}
                >
                  {t("app.research.openLink")}
                  <FontAwesomeIcon icon={faArrowUpRightFromSquare} aria-hidden="true" />
                </button>
              )}
            </div>
          </div>
        )}
      </div>
    </Portal>
  );
}
