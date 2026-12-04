/**
 * Syntax highlighting for the diff viewer (PLAN §5.4) and Markdown code
 * blocks (PLAN §3.3): Lezer grammars from `@codemirror/language-data`, each
 * loaded only when something needs it.
 * Highlighting only parses text; nothing in the repo runs.
 */
import { LanguageDescription, syntaxHighlighting } from "@codemirror/language";
import { languages } from "@codemirror/language-data";
import type { Extension } from "@codemirror/state";
import { classHighlighter } from "@lezer/highlight";

/**
 * The language for a file at `path`, by its file name (`Dockerfile`) and then
 * its extension, or `null` to show it plain. Extensions are matched in any
 * case. CodeMirror has no Makefile grammar, so Makefiles show plain.
 */
export function languageFor(path: string): LanguageDescription | null {
  const name = path.slice(path.lastIndexOf("/") + 1);
  return LanguageDescription.matchFilename(languages, name) ?? LanguageDescription.matchFilename(languages, name.toLowerCase());
}

/** A side bigger than this many UTF-8 bytes shows plain. */
export const HIGHLIGHT_MAX_BYTES = 1024 * 1024;
/** A side with more lines than this shows plain. */
export const HIGHLIGHT_MAX_LINES = 20_000;

/** Whether a side is too big to parse, by its UTF-8 size or its line count. */
export function exceedsHighlightLimit(text: string): boolean {
  // Each code unit is at least one byte, so only text near the limit is encoded to measure it.
  if (text.length > HIGHLIGHT_MAX_BYTES) return true;
  if (text.length * 3 > HIGHLIGHT_MAX_BYTES && new TextEncoder().encode(text).length > HIGHLIGHT_MAX_BYTES) return true;
  let breaks = 0;
  for (let at = text.indexOf("\n"); at !== -1; at = text.indexOf("\n", at + 1)) {
    if (++breaks > HIGHLIGHT_MAX_LINES) return true;
  }
  const lines = breaks + (text.length > 0 && !text.endsWith("\n") ? 1 : 0);
  return lines > HIGHLIGHT_MAX_LINES;
}

/** How a file's diff is highlighted: `extension` goes on every side, and is empty for plain text. */
export type DiffHighlighting = { extension: Extension; tooLarge: boolean };

/** No highlighting, for a file shown plain. */
export const PLAIN: DiffHighlighting = { extension: [], tooLarge: false };

/**
 * Highlighting for the file at `path` with sides `oldText` and `newText`, its
 * grammar loaded on first use. Tokens get `tok-*` classes, which `style.css`
 * colours for the current theme. A file of an unknown type, with a side over
 * the limit, or whose grammar fails to load shows plain; only the limit is
 * noted, as a file with no grammar would be plain anyway.
 */
export async function diffHighlighting(path: string, oldText: string, newText: string): Promise<DiffHighlighting> {
  const language = languageFor(path);
  if (!language) return PLAIN;
  if (exceedsHighlightLimit(oldText) || exceedsHighlightLimit(newText)) return { extension: [], tooLarge: true };
  const support = await language.load().catch(() => null);
  return support ? { extension: [support, syntaxHighlighting(classHighlighter)], tooLarge: false } : PLAIN;
}

/** Fence languages that ask for plain text. `text` would otherwise be LaTeX, which claims the `.text` extension. */
const PLAIN_FENCES = new Set(["text", "plaintext", "plain", "txt"]);

/**
 * The language for a Markdown code block whose info string is `info`, by its
 * first word as a language name or alias (`rust`, `js`), matched exactly in
 * any case, and then as an extension (`rs`), or `null` to show it plain.
 */
export function languageForFence(info: string): LanguageDescription | null {
  const name = info.trim().split(/\s+/, 1)[0] ?? "";
  if (!/^[\w+#-]+$/.test(name) || PLAIN_FENCES.has(name.toLowerCase())) return null;
  // Not fuzzy: that finds an alias anywhere in the name, so `text` would be LaTeX.
  const byName = LanguageDescription.matchLanguageName(languages, name, false);
  // As a file name, so an extension like `rs` finds its language the way a diff's file would.
  return byName ?? languageFor(`code.${name}`);
}
