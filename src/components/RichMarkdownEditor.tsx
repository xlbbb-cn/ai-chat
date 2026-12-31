import {
  useCallback,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import type { ClipboardEvent, KeyboardEvent, MouseEvent, Ref } from "react";
import { useI18n } from "../i18n";
import {
  FontAwesomeIcon,
  faBold,
  faCode,
  faItalic,
  faListOl,
  faListUl,
  faMinus,
  faQuoteLeft,
  faRotateLeft,
  faRotateRight,
  faStrikethrough,
} from "../icons";
import type { IconDefinition } from "../icons";
import { escapeHtml } from "../utils/format";
import { serializePlan } from "../utils/htmlToMarkdown";
import { splitMarkdownBlocks } from "../utils/markdownBlocks";
import { planBlockOps } from "../utils/planDiff";
import { applyDiffMarks, clearDiffMarks } from "../utils/planDiffMarks";
import { planMd } from "../utils/planEditorMarkdown";
import { hydratePlanImages } from "../utils/planEditorImages";
import {
  augmentMermaidBlocks,
  mountPlanMermaids,
  toggleMermaidSource,
} from "../utils/planMermaid";
import { messageLinkFrom, openMessageLink } from "../utils/messageLink";
import "./MarkdownPreview.css";
import "./RichMarkdownEditor.css";

/** What a caller needs from the editor: the document as Markdown or HTML, right now. */
export interface RichMarkdownEditorHandle {
  getMarkdown(): string;
  /** The live document as HTML — what the editor shows (diff paint included). */
  getHtml(): string;
}

interface Props {
  /** The Markdown as opened — rendered once on mount. */
  content: string;
  /**
   * The previous revision's Markdown, when there is one (the plan review
   * overlay passes the newest `.bak.<n>`). On mount the editor paints the
   * difference between the two — additions green, deletions red — and the
   * paint clears on the first input.
   */
  previous?: string | null;
  /** The user edited the document (typing, paste, undo or a toolbar action). */
  onEdit?: () => void;
  /** Whether the diff marks are on screen right now (the footer legend). */
  onDiffChange?: (visible: boolean) => void;
  /** Accessible name of the editable document. */
  ariaLabel: string;
  /** Shown while the document is still empty (the prompt editors open on ""). */
  placeholder?: string;
  ref?: Ref<RichMarkdownEditorHandle>;
}

/** Commands whose pressed state the toolbar reflects. */
const STATE_COMMANDS = [
  "bold",
  "italic",
  "strikeThrough",
  "insertUnorderedList",
  "insertOrderedList",
];

/**
 * The shared rich-text Markdown editor: a Markdown document rendered by the
 * editor's own markdown-it (`utils/planEditorMarkdown.ts`) into one
 * contentEditable document, edited in place, serialized back to Markdown on
 * save. The plan review overlay mounts it (with `previous`, for the diff
 * paint), the prompt editor modal (`PromptEditorModal.tsx`) mounts it on an
 * empty or filled prompt, and so does the titlebar `⋯` Markdown editor.
 *
 * Saving is where the care sits (`utils/htmlToMarkdown.ts`): every top-level
 * block remembers the Markdown source it was rendered from and the markup it
 * had on load, so an untouched block is written back byte for byte and only
 * the blocks the user changed are serialized from the DOM.
 */
export function RichMarkdownEditor({
  content,
  previous,
  onEdit,
  onDiffChange,
  ariaLabel,
  placeholder,
  ref,
}: Props) {
  const { t } = useI18n();
  const docRef = useRef<HTMLDivElement>(null);
  /** Block provenance captured at load: original Markdown + original outerHTML. */
  const sourceRef = useRef<{ blocks: string[]; initialHtml: string[] }>({
    blocks: [],
    initialHtml: [],
  });
  /** True while the diff paint is still on screen (until the first input). */
  const diffShownRef = useRef(false);
  /** Stops the mermaid theme watch and in-flight redraws of this mount. */
  const mermaidDisposeRef = useRef<(() => void) | null>(null);
  const onDiffChangeRef = useRef(onDiffChange);
  onDiffChangeRef.current = onDiffChange;
  const [pressed, setPressed] = useState<Record<string, boolean>>({});

  // The document is rendered imperatively, once per mount: `content` is the
  // snapshot the modal opened with, and a later backend update must never
  // overwrite what the user is typing.
  useLayoutEffect(() => {
    const root = docRef.current;
    if (!root) return;
    root.innerHTML = planMd.render(content);
    const blocks = splitMarkdownBlocks(planMd, content);
    const children = Array.from(root.children);
    if (children.length !== blocks.length) {
      // Defensive: renderer and splitter disagreed (never observed — both walk
      // the same token stream). Every block is then serialized from its DOM on
      // save, so the document still round-trips, just without byte fidelity.
      sourceRef.current = { blocks: [], initialHtml: [] };
      return;
    }
    const initialHtml: string[] = [];
    children.forEach((child, index) => {
      child.setAttribute("data-md-idx", String(index));
      initialHtml.push(child.outerHTML);
    });
    sourceRef.current = { blocks, initialHtml };
    // The review aid: mark what changed against the previous revision. The
    // snapshot above is taken *before* the paint, so the serializer can still
    // recognise an untouched block underneath it.
    if (previous && previous !== content) {
      const applied = applyDiffMarks(root, planBlockOps(previous, content, planMd));
      diffShownRef.current = applied;
      onDiffChangeRef.current?.(applied);
    }
    // Stage 0: a ```mermaid fence becomes a drawn block and a workspace image
    // placeholder is filled from the sandbox. Both run *after* the snapshot —
    // the chrome and the hydrated src are stripped again by
    // `normalizeBlockHtml`, so an untouched block still compares equal.
    augmentMermaidBlocks(root);
    hydratePlanImages(root);
    mermaidDisposeRef.current?.();
    mermaidDisposeRef.current = mountPlanMermaids(root);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(
    () => () => {
      mermaidDisposeRef.current?.();
      mermaidDisposeRef.current = null;
    },
    [],
  );

  useImperativeHandle(
    ref,
    () => ({
      getMarkdown: () => {
        const root = docRef.current;
        if (!root) return content;
        const { blocks, initialHtml } = sourceRef.current;
        return serializePlan(root, blocks, initialHtml, content);
      },
      getHtml: () => docRef.current?.innerHTML ?? "",
    }),
    [content],
  );

  const markEdited = useCallback(() => {
    const root = docRef.current;
    if (root && diffShownRef.current) {
      // The paint is a review aid for the opened snapshot; the first edit
      // takes it off (a `del` ghost next to a caret is a trap).
      diffShownRef.current = false;
      clearDiffMarks(root);
      onDiffChangeRef.current?.(false);
    }
    onEdit?.();
  }, [onEdit]);

  const refreshPressed = useCallback(() => {
    const next: Record<string, boolean> = {};
    for (const command of STATE_COMMANDS) {
      try {
        next[command] = document.queryCommandState(command);
      } catch {
        next[command] = false;
      }
    }
    setPressed(next);
  }, []);

  /** Run one formatting command on the current selection. */
  const exec = useCallback(
    (command: string, value?: string) => {
      docRef.current?.focus();
      try {
        // Semantic tags (`<b>`, `<h2>`, …), never inline styles: the serializer reads tags.
        document.execCommand("styleWithCSS", false, "false");
        document.execCommand(command, false, value);
      } catch {
        // A command the engine does not know is a no-op, not a crash.
      }
      markEdited();
      refreshPressed();
    },
    [markEdited, refreshPressed],
  );

  /** Inline code has no execCommand of its own: re-insert the selection wrapped. */
  const wrapInlineCode = useCallback(() => {
    const selection = window.getSelection();
    const text = selection?.toString() ?? "";
    if (!text) return;
    docRef.current?.focus();
    try {
      document.execCommand("insertHTML", false, `<code>${escapeHtml(text)}</code>`);
    } catch {
      // ignore
    }
    markEdited();
    refreshPressed();
  }, [markEdited, refreshPressed]);

  const onFocus = useCallback(() => {
    try {
      // Enter should produce <p>, not <div> — the serializer reads both, but
      // the markup stays what CommonMark means.
      document.execCommand("defaultParagraphSeparator", false, "p");
    } catch {
      // ignore
    }
    refreshPressed();
  }, [refreshPressed]);

  const onInput = useCallback(() => {
    markEdited();
  }, [markEdited]);

  const onPaste = useCallback(
    (event: ClipboardEvent<HTMLDivElement>) => {
      // Plain text only: pasted HTML would smuggle foreign markup into the
      // document and the serializer would have to guess at it.
      event.preventDefault();
      const text = event.clipboardData.getData("text/plain");
      if (!text) return;
      document.execCommand("insertText", false, text);
      markEdited();
    },
    [markEdited],
  );

  const onDrop = useCallback((event: MouseEvent<HTMLDivElement>) => {
    event.preventDefault();
  }, []);

  // Delegated clicks inside the editable document: the mermaid source toggle,
  // and Ctrl/⌘+click on a whitelisted link (`messageLinkFrom` only answers
  // `.message-link` anchors). The anchor carries no href, so a plain click
  // just drops the caret into the text — the webview never navigates.
  const onDocClick = useCallback((event: MouseEvent<HTMLDivElement>) => {
    const target = event.target as Element | null;
    const toggle = target?.closest?.(".plan-rt-mermaid-toggle");
    if (toggle) {
      event.preventDefault();
      const pre = toggle.closest("[data-plan-mermaid]");
      if (pre) toggleMermaidSource(pre);
      return;
    }
    const anchor = target?.closest?.("a.message-link");
    if (!anchor || !(event.ctrlKey || event.metaKey)) return;
    const link = messageLinkFrom(event.target);
    if (!link) return;
    event.preventDefault();
    void openMessageLink(link).catch(() => {});
  }, []);

  const onKeyDown = useCallback(
    (event: KeyboardEvent<HTMLDivElement>) => {
      if (event.key === "Tab") {
        const selection = window.getSelection();
        const anchor = selection?.anchorNode ?? null;
        const element = anchor instanceof Element ? anchor : anchor?.parentElement ?? null;
        if (element && docRef.current?.contains(element) && element.closest("li")) {
          event.preventDefault();
          try {
            document.execCommand(event.shiftKey ? "outdent" : "indent", false);
          } catch {
            // ignore
          }
          markEdited();
        }
        return;
      }
      if (event.key !== "Enter" || event.shiftKey || event.nativeEvent.isComposing) return;
      const selection = window.getSelection();
      if (!selection || selection.rangeCount === 0 || !selection.isCollapsed) return;
      const range = selection.getRangeAt(0);
      const node = range.startContainer;
      const element = node instanceof Element ? node : node.parentElement;
      const heading = element?.closest("h1, h2, h3, h4, h5, h6");
      if (!heading || !docRef.current?.contains(heading)) return;
      // Only at the very end of the heading: anywhere else Enter splits the
      // heading's text. At the end the browser would clone the heading tag for
      // the next line; a paragraph is what the author means.
      const tail = document.createRange();
      tail.selectNodeContents(heading);
      tail.setStart(range.startContainer, range.startOffset);
      if (tail.toString().length > 0) return;
      event.preventDefault();
      const paragraph = document.createElement("p");
      paragraph.innerHTML = "<br>";
      heading.insertAdjacentElement("afterend", paragraph);
      const caret = document.createRange();
      caret.setStart(paragraph, 0);
      caret.collapse(true);
      selection.removeAllRanges();
      selection.addRange(caret);
      markEdited();
    },
    [markEdited],
  );

  const textButton = (label: string, value: string, title: string) => (
    <button
      type="button"
      className="plan-rt-btn plan-rt-btn-text"
      onMouseDown={(event) => event.preventDefault()}
      onClick={() => exec("formatBlock", value)}
      title={title}
      aria-label={title}
    >
      {label}
    </button>
  );

  const iconButton = (
    icon: IconDefinition,
    title: string,
    onClick: () => void,
    active?: boolean,
  ) => (
    <button
      type="button"
      className="plan-rt-btn"
      onMouseDown={(event) => event.preventDefault()}
      onClick={onClick}
      title={title}
      aria-label={title}
      aria-pressed={active === undefined ? undefined : active}
    >
      <FontAwesomeIcon icon={icon} aria-hidden="true" />
    </button>
  );

  return (
    <div className="plan-rt">
      <div className="plan-rt-toolbar" role="toolbar" aria-label={t("app.planMode.rt.toolbar")}>
        <div className="plan-rt-group" role="group">
          {textButton(
            t("app.planMode.rt.paragraph"),
            "<p>",
            t("app.planMode.rt.paragraph"),
          )}
          {textButton("H1", "<h1>", t("app.planMode.rt.heading1"))}
          {textButton("H2", "<h2>", t("app.planMode.rt.heading2"))}
          {textButton("H3", "<h3>", t("app.planMode.rt.heading3"))}
        </div>
        <span className="plan-rt-sep" aria-hidden="true" />
        <div className="plan-rt-group" role="group">
          {iconButton(faBold, t("app.planMode.rt.bold"), () => exec("bold"), pressed.bold)}
          {iconButton(faItalic, t("app.planMode.rt.italic"), () => exec("italic"), pressed.italic)}
          {iconButton(
            faStrikethrough,
            t("app.planMode.rt.strike"),
            () => exec("strikeThrough"),
            pressed.strikeThrough,
          )}
          {iconButton(faCode, t("app.planMode.rt.inlineCode"), wrapInlineCode)}
        </div>
        <span className="plan-rt-sep" aria-hidden="true" />
        <div className="plan-rt-group" role="group">
          {iconButton(
            faListUl,
            t("app.planMode.rt.bulletList"),
            () => exec("insertUnorderedList"),
            pressed.insertUnorderedList,
          )}
          {iconButton(
            faListOl,
            t("app.planMode.rt.numberedList"),
            () => exec("insertOrderedList"),
            pressed.insertOrderedList,
          )}
          {iconButton(faQuoteLeft, t("app.planMode.rt.quote"), () =>
            exec("formatBlock", "<blockquote>"),
          )}
        </div>
        <span className="plan-rt-sep" aria-hidden="true" />
        <div className="plan-rt-group" role="group">
          <button
            type="button"
            className="plan-rt-btn plan-rt-btn-text"
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => exec("formatBlock", "<pre>")}
            title={t("app.planMode.rt.codeBlock")}
            aria-label={t("app.planMode.rt.codeBlock")}
          >
            &#96;&#96;&#96;
          </button>
          {iconButton(faMinus, t("app.planMode.rt.hr"), () => exec("insertHorizontalRule"))}
        </div>
        <span className="plan-rt-sep" aria-hidden="true" />
        <div className="plan-rt-group" role="group">
          {iconButton(faRotateLeft, t("app.planMode.rt.undo"), () => exec("undo"))}
          {iconButton(faRotateRight, t("app.planMode.rt.redo"), () => exec("redo"))}
        </div>
      </div>
      <div
        ref={docRef}
        className="plan-rt-doc md-preview"
        contentEditable
        suppressContentEditableWarning
        role="textbox"
        aria-multiline="true"
        aria-label={ariaLabel}
        data-placeholder={placeholder}
        spellCheck={false}
        onFocus={onFocus}
        onInput={onInput}
        onPaste={onPaste}
        onDrop={onDrop}
        onKeyDown={onKeyDown}
        onKeyUp={refreshPressed}
        onMouseUp={refreshPressed}
        onClick={onDocClick}
      />
    </div>
  );
}
