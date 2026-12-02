/**
 * Syntax highlighting for the diff viewer (PLAN §5.4): Lezer grammars from
 * `@codemirror/language-data`, each loaded only when a file needs it.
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

/**
 * Highlighting for the file at `path` with sides `old` and `new`, its
 * grammar loaded on first use. Tokens get `tok-*` classes, which `style.css`
 * colours for the current theme. A file with a side over the limit, of an
 * unknown type, or whose grammar fails to load shows plain.
 */
export async function diffHighlighting(path: string, old: string, new_: string): Promise<DiffHighlighting> {
  if (exceedsHighlightLimit(old) || exceedsHighlightLimit(new_)) return { extension: [], tooLarge: true };
  const language = languageFor(path);
  const support = await language?.load().catch(() => null);
  return { extension: support ? [support, syntaxHighlighting(classHighlighter)] : [], tooLarge: false };
}
