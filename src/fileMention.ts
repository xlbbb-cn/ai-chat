/**
 * `@path#range` and `@@tmp-name#range` mentions in the composer.
 *
 * Grammar (one mention, `@` must start a word):
 *
 * ```text
 * @<relative path>[#<start>[-<end>]]
 * @@<path inside .data/tmp>[#<start>[-<end>]]
 * ```
 *
 * The double `@` addresses the workspace tmp folder, which is what makes a
 * pasted file's token short — `@@qa-items.json` instead of
 * `@.data/tmp/qa-items.json` — and says the file is scratch rather than project
 * content. It resolves to exactly the same path, so everything below (ranges,
 * PDF pages, images) behaves identically:
 *
 * - `@@qa-items.json`      → `.data/tmp/qa-items.json`
 * - `@@qa-items.json#5-9`  → the same file, lines 5…9
 * - `@@agents/<session>/<batch>/shared/out.md` → a sub-agent exchange file
 *
 * Text files count *lines*:
 *
 * - `@src/App.tsx`        → the whole file
 * - `@src/App.tsx#12`     → line 12 only
 * - `@src/App.tsx#12-24`  → lines 12…24
 * - `@src/App.tsx#12-`    → lines 12…EOF
 *
 * A PDF counts *pages*, because its text is not addressable by line:
 *
 * - `@paper.pdf#2`        → page 2, converted to Markdown
 * - `@paper.pdf#2-5`      → pages 2…5
 * - `@paper.pdf#2-`       → page 2 to the end
 *
 * An office document counts its own unit, with the same three forms:
 *
 * - `@report.docx#3`      → paragraph 3 (a table row is one paragraph)
 * - `@deck.pptx#2`        → slide 2
 * - `@book.xlsx#1`        → worksheet 1
 *
 * The token stays in the message body — the model then sees *which* file was
 * quoted — while the content travels through the normal attachment pipeline:
 * text is inlined into the prompt, images/audio become content parts. A PDF
 * becomes text too: the backend renders the page range to Markdown
 * (`convert_pdf_mention`), caches it under `.data/tmp/pdf/` and the Markdown is
 * inlined — so a PDF mention works with any model, no `supports_files` needed.
 * A `.docx`/`.odt`/`.pptx`/`.xlsx` mention takes the same road
 * (`convert_document_mention`, cached under `.data/tmp/doc/`); the other
 * containers keep the hand-off, because a wrong extraction is worse than a path
 * the assistant can parse itself.
 * A range on an image is ignored (with a warning) and the whole file is
 * attached.
 *
 * A mention whose file cannot travel as content is not a failure: its token is
 * replaced by a one-line lead-in plus the path it stands for, so the assistant
 * opens the file itself (`pathOnlyMentions`), and the composer says which
 * references were not attached. That is the whole contract — `@` always means
 * "this file", and
 * *how* it arrives (inlined text, a converted document, a content part, or just
 * the path) is decided when the message is sent, from the model's capabilities
 * and from whether the conversion succeeded. The composer used to have a second
 * token, `&path`, for the path-only case; the two merged because the right
 * behaviour depends on the moment, not on a character the user had to pick
 * before knowing.
 */
import {
  convertDocumentMention,
  convertPdfMention,
  convertibleExtensions,
  readWorkspaceFileBytes,
  readWorkspaceFileRange,
} from "./api";
import type { DocumentMentionResult, PdfMentionResult } from "./api";
import {
  classifyName,
  convertibleUnit,
  extensionOf,
  isConvertibleExtension,
  looksLikeBinaryText,
  mimeForName,
  setConvertibleExtensions,
  supportsAttachmentKind,
} from "./attachments";
import { t } from "./i18n";
import type { Attachment, ModelMetadata, WorkspaceFileEntry } from "./types";

/** `.data/tmp`, the folder the `@@` form is relative to. */
const TMP_REL = ".data/tmp";

/** `@path` / `@@tmp-name`, optionally followed by `#start`, `#start-end` or `#start-`. */
const MENTION_RE = /(@@?)([^\s@#]+)(?:#(\d+)(?:-(\d*))?)?/g;

/**
 * Characters {@link MENTION_RE} refuses inside a path — the two have to stay in
 * step, which is why the class lives next to the expression.
 */
export const MENTION_STOP = /[\s@#]/;

/**
 * Whether `path` can be written as one `@path` token.
 *
 * A path holding whitespace (or another stop character) would be cut in half by
 * the tokenizer — `@my file.md` reads as the path `my` and then prose — so such
 * files stay out of the popup instead of being offered as a reference that
 * resolves to the wrong file.
 */
export function isMentionExpressible(path: string): boolean {
  return path.length > 0 && !MENTION_STOP.test(path);
}

export interface FileMentionToken {
  /** Index of the `@` in the source text. */
  start: number;
  /** Index just past the token. */
  end: number;
  /** The whole token, e.g. `@src/App.tsx#12-24`. */
  raw: string;
  /** Workspace-relative path, e.g. `src/App.tsx`. */
  path: string;
  /** 1-based first line; `undefined` means from the top of the file. */
  startLine?: number;
  /** 1-based last line; `undefined` with `hasRange` means “to EOF”. */
  endLine?: number;
  hasRange: boolean;
}

/**
 * Find the mentions in `text`. An `@` only starts a mention at the beginning of
 * the text or after whitespace, so `user@example.com` is left alone.
 */
export function parseFileMentions(text: string): FileMentionToken[] {
  const tokens: FileMentionToken[] = [];
  for (const match of text.matchAll(MENTION_RE)) {
    const index = match.index ?? 0;
    const previous = index === 0 ? "" : text[index - 1];
    if (previous && !/\s/.test(previous)) continue;

    const raw = match[0];
    // `@@name` is the short form of `.data/tmp/name`; both become one path.
    const path = match[1] === "@@" ? `${TMP_REL}/${match[2]}` : match[2];
    const startText = match[3];
    const endText = match[4];
    const hasRange = startText !== undefined;

    let startLine: number | undefined;
    let endLine: number | undefined;
    if (hasRange) {
      startLine = Number(startText);
      if (endText === undefined) {
        // `#12` — a single line.
        endLine = startLine;
      } else if (endText === "") {
        // `#12-` — to the end of the file.
        endLine = undefined;
      } else {
        endLine = Number(endText);
      }
    }

    tokens.push({ start: index, end: index + raw.length, raw, path, startLine, endLine, hasRange });
  }
  return tokens;
}

/**
 * Rewrite the mentions of `paths` in `text` to a one-line hand-off — the lead-in
 * from `app.fileMention.handoffHint` plus the workspace path it stands for — and
 * leave every other character alone.
 *
 * This is what a hand-off message carries instead of an instruction paragraph:
 * `resolveFileMentions` could not attach the file, so the token — which is
 * rendered as a chip in the composer — is replaced by something a tool can open
 * verbatim (`@@BOOT.bin` → `检查参考文件: .data/tmp/BOOT.bin`). The lead-in is a
 * clause, not a paragraph: it says "this is a file to open" rather than staying
 * silent, and it is short enough to replay with the transcript. The range goes
 * with the token: it could not be honoured for an unreadable file (the composer
 * already said so), and a `#3-5` glued to a path a shell would take as part of
 * the name is worse than nothing.
 *
 * A mention of a file that is *not* in `paths` is content the model already
 * got, so its token stays as provenance. Rewriting walks backwards so the
 * indexes of `parseFileMentions` stay valid; the result is stable if applied
 * twice (the lead-in carries no `@`).
 */
export function pathOnlyMentions(text: string, paths: string[]): string {
  if (paths.length === 0) return text;
  const wanted = new Set(paths);
  let out = text;
  const tokens = parseFileMentions(text);
  for (let index = tokens.length - 1; index >= 0; index -= 1) {
    const token = tokens[index];
    if (!wanted.has(token.path)) continue;
    const hint = t("app.fileMention.handoffHint", { path: token.path });
    out = `${out.slice(0, token.start)}${hint}${out.slice(token.end)}`;
  }
  return out;
}

/**
 * The mention token that the caret currently sits in, if any.
 *
 * Used by the composer to decide whether the `@` popup stays open: the token
 * must start at a word boundary and must not yet contain whitespace or a second
 * `@`. A `#` closes the popup — the line range is typed by hand.
 */
export function activeMentionQuery(
  text: string,
  caret: number,
): { start: number; query: string } | null {
  const before = text.slice(0, caret);
  const at = before.lastIndexOf("@");
  if (at < 0) return null;
  const previous = at === 0 ? "" : before[at - 1];
  // A second `@` means the `@@` tmp form: it is typed (or inserted), never
  // completed from the workspace listing, so the popup stays closed.
  if (previous && !/\s/.test(previous)) return null;
  const query = before.slice(at + 1);
  // The same characters `MENTION_RE` refuses inside a path: a query holding one
  // can never be the start of a token, so there is nothing to complete. `&` is
  // deliberately *not* one of them any more — the old `&path` picker is gone
  // and `&` is a legal character in a file name.
  if (MENTION_STOP.test(query)) return null;
  return { start: at, query };
}

/** Popup ordering: file-name matches first, then path matches, then shorter paths. */
export function scoreWorkspaceFile(file: WorkspaceFileEntry, query: string): number | null {
  const needle = query.toLowerCase();
  const name = file.name.toLowerCase();
  const path = file.path.toLowerCase();
  if (needle === "") return 3;
  if (name.startsWith(needle)) return 0;
  if (name.includes(needle)) return 1;
  if (path.includes(needle)) return 2;
  return null;
}

export interface MentionResolution {
  attachments: Attachment[];
  /** Human-readable problems to surface in the error banner. */
  problems: string[];
  /**
   * Workspace-relative paths the selected model cannot be *given* the bytes of
   * (an image without vision, an audio clip without audio support, a binary
   * document at all, or a file that turned out to decode as binary). They are
   * deliberately not attached — there is no content part that could carry them
   * — so the send step rewrites their tokens to the plain paths themselves
   * (`pathOnlyMentions`) instead of dropping the reference silently.
   */
  handoff: string[];
}

/**
 * Live progress of the PDF conversions inside one {@link resolveFileMentions}
 * run.
 *
 * A 60-page mention spends seconds in the backend before the turn even starts,
 * so the composer renders these ticks ("converting kk.pdf — page 3 of 30")
 * while it waits. `page`/`total` are 0 for the stages that do not walk pages
 * (reading, parsing, rendering); `percent` covers the whole conversion and never
 * walks backwards, which is what a progress bar needs.
 */
export interface MentionProgress {
  /** Workspace path of the PDF being converted right now. */
  name: string;
  /**
   * Pipeline stage code: `reading`, `extracting`, `analysing`, `parsing`,
   * `cleaning`, `rendering` or `done`.
   */
  stage: string;
  /** Page being worked on; 0 outside the page stages. */
  page: number;
  /** Pages in the requested range; 0 outside the page stages. */
  total: number;
  /** Overall completion, 0–100. */
  percent: number;
}

/**
 * `true` when the mention names a PDF.
 *
 * A PDF is the one binary the composer can turn into *text*: sending it as a
 * `file` part cannot be sent at all, while its Markdown works
 * everywhere and is far cheaper to read.
 */
function isPdfMention(path: string): boolean {
  return extensionOf(path) === "pdf";
}

/**
 * Attachment label for a converted PDF, matching the token the user typed but
 * with the pages that were actually converted (the range may have been
 * clamped to the document).
 */
function pdfLabel(path: string, result: PdfMentionResult): string {
  return result.start_page === result.end_page
    ? `${path}#${result.start_page}`
    : `${path}#${result.start_page}-${result.end_page}`;
}

/**
 * `true` when the mention names a container the backend lifts text out of.
 *
 * Kept next to {@link isPdfMention} instead of in `attachments.ts` because the
 * two only make sense together: both are *converted* rather than attached as
 * bytes, which is why `supportsMentionName` offers them to every model.
 */
function isDocumentMention(path: string): boolean {
  return isConvertibleExtension(extensionOf(path));
}

/** Attachment label for a converted document, with the units actually taken. */
function documentLabel(path: string, result: DocumentMentionResult): string {
  return result.start_unit === result.end_unit
    ? `${path}#${result.start_unit}`
    : `${path}#${result.start_unit}-${result.end_unit}`;
}

/**
 * Which unit word the composer's progress line uses for `name`.
 *
 * The same `#N` is a page, a paragraph, a slide or a sheet depending on the
 * container: "第 2 / 30 页" over a `.pptx` would be wrong twice.
 */
export function mentionUnitKey(
  name: string,
):
  | "app.fileMention.unitPage"
  | "app.fileMention.unitParagraph"
  | "app.fileMention.unitSlide"
  | "app.fileMention.unitSheet"
  | "app.fileMention.unitPart" {
  const extension = extensionOf(name);
  // A PDF is not in the convertible registry — it has its own road
  // (`pdf_mentions.rs`) — but its `#N` is a page, the one unit the composer has
  // always known.
  if (extension === "pdf") return "app.fileMention.unitPage";
  // The unit comes from the registry, not from the extension: a plugin may
  // declare `entry` or `page` for an extension this build has never seen, and
  // the four built-in words are translated because the composer knows them.
  switch (convertibleUnit(extension)) {
    case "paragraph":
      return "app.fileMention.unitParagraph";
    case "slide":
      return "app.fileMention.unitSlide";
    case "sheet":
      return "app.fileMention.unitSheet";
    case "page":
      return "app.fileMention.unitPage";
    default:
      // A plugin's own word (`entry`, `section`, …): shown as written
      // (`unitPart`), because inventing a translation would be a guess.
      return "app.fileMention.unitPart";
  }
}

/**
 * Ask the backend which extensions it can convert right now and adopt the
 * answer — built-ins plus whatever an enabled parser plugin declared.
 *
 * Called at startup, on window focus and when the plugin manager modal closes
 * (it may have installed or disabled a parser).
 * Failures are swallowed on purpose: the seeded built-ins stay valid, and a
 * missing plugin format costs one mention, not the composer.
 */
export async function refreshConvertibleExtensions(): Promise<void> {
  try {
    setConvertibleExtensions(await convertibleExtensions());
  } catch (error) {
    console.warn("[mentions] could not refresh the convertible extension list", error);
  }
}

/**
 * Turn the mentions in `text` into attachments.
 *
 * Failures are collected instead of thrown: a mention that cannot be resolved
 * (missing file, unsupported type, out-of-range lines) must not swallow the
 * message the user typed.
 *
 * A mention whose kind the model cannot consume is neither attached nor
 * reported as a problem: it lands in {@link MentionResolution.handoff}, so the
 * composer can tell the assistant the path is there and let it parse the file
 * itself (`run_shell` / a converter) — the dropped-file behaviour that made a
 * pasted `.xlsx` vanish is exactly what this replaces.
 *
 * `onProgress` receives the conversion ticks of every PDF in the text, tagged
 * with the path it belongs to: resolving happens before the turn starts, so
 * without it a long document is a silent pause.
 */
export async function resolveFileMentions(
  text: string,
  metadata: ModelMetadata | undefined,
  onProgress?: (progress: MentionProgress) => void,
): Promise<MentionResolution> {
  const tokens = parseFileMentions(text);
  const attachments: Attachment[] = [];
  const problems: string[] = [];
  const handoff: string[] = [];
  const seen = new Set<string>();

  for (const token of tokens) {
    const key = `${token.path}#${token.startLine ?? ""}-${token.endLine ?? ""}`;
    if (seen.has(key)) continue;
    seen.add(key);

    // A PDF mention is a *text* attachment: the pages are rendered to Markdown
    // by the backend and cached, so no model capability is involved and the
    // provider never sees a file part.
    if (isPdfMention(token.path)) {
      try {
        const result = await convertPdfMention(
          token.path,
          {
            startPage: token.startLine,
            endPage: token.endLine,
          },
          (update) => onProgress?.({ name: token.path, ...update }),
        );
        attachments.push({
          name: pdfLabel(token.path, result),
          kind: "text",
          mime: "text/markdown",
          text_content: result.markdown,
          // The Markdown also goes into the message `content`; the stored
          // attachment keeps only this path (see `compactAttachmentsForDb`),
          // which is what the provenance comment points at too.
          path: result.path,
        });
      } catch (err) {
        problems.push(t("app.fileMention.pdfFailed", { name: token.path, error: String(err) }));
        // A conversion that failed is still a file in the workspace: the
        // assistant gets the path and can try with a tool, which beats
        // answering as if nothing had been mentioned.
        if (!handoff.includes(token.path)) handoff.push(token.path);
      }
      continue;
    }

    // An office document is the same deal as a PDF: the container cannot be
    // sent (no `file` part) and its text is what the model needs, so the
    // backend lifts it out and the mention arrives as Markdown.
    if (isDocumentMention(token.path)) {
      try {
        const result = await convertDocumentMention(
          token.path,
          { startUnit: token.startLine, endUnit: token.endLine },
          (update) => onProgress?.({ name: token.path, ...update }),
        );
        attachments.push({
          name: documentLabel(token.path, result),
          kind: "text",
          mime: "text/markdown",
          text_content: result.markdown,
          path: result.path,
        });
      } catch (err) {
        problems.push(t("app.fileMention.docFailed", { name: token.path, error: String(err) }));
        // Same reasoning as a failed PDF: hand the path over, drop nothing.
        if (!handoff.includes(token.path)) handoff.push(token.path);
      }
      continue;
    }

    const kind = classifyName(token.path);
    if (!supportsAttachmentKind(metadata, kind)) {
      // Not a failure: the file stays where it is and the send step rewrites
      // the token to its path (see `pathOnlyMentions`). This is the
      // merged token's other half — a file that cannot travel as content still
      // names itself, and a range it cannot honour is reported instead of
      // silently dropped.
      if (token.hasRange) {
        problems.push(t("app.fileMention.rangeIgnored", { name: token.path }));
      }
      if (!handoff.includes(token.path)) handoff.push(token.path);
      continue;
    }

    try {
      if (kind === "text") {
        const range = await readWorkspaceFileRange(token.path, {
          startLine: token.startLine,
          endLine: token.endLine,
        });
        // An unknown extension is treated as text (see `classifyName`); when
        // that guess was wrong the backend hands back lossy-decoded bytes.
        // Refusing here keeps mojibake out of the prompt and keeps the bytes
        // out of a `file` part, which is what a gateway rejects outright.
        if (looksLikeBinaryText(range.text)) {
          problems.push(t("app.fileMention.binaryRefused", { name: token.path }));
          // Same hand-off as an unsupported extension: the file cannot be
          // inlined, so the path travels instead of nothing at all.
          if (!handoff.includes(token.path)) handoff.push(token.path);
          continue;
        }
        const label =
          range.start_line === range.end_line && !token.hasRange
            ? token.path
            : range.start_line === range.end_line
              ? `${token.path}#${range.start_line}`
              : `${token.path}#${range.start_line}-${range.end_line}`;
        attachments.push({
          name: label,
          kind: "text",
          mime: mimeForName(token.path),
          text_content: range.text,
        });
      } else {
        // Images/binaries are attached whole: a line range has no meaning.
        if (token.hasRange) {
          problems.push(t("app.fileMention.rangeNotSupported", { name: token.path }));
        }
        const base64 = await readWorkspaceFileBytes(token.path);
        const mime = mimeForName(token.path);
        attachments.push({
          name: token.path,
          kind,
          mime,
          data_url: `data:${mime};base64,${base64}`,
        });
      }
    } catch (err) {
      problems.push(t("app.fileMention.readFailed", { name: token.path, error: String(err) }));
    }
  }

  return { attachments, problems, handoff };
}
