/**
 * Syntax highlighting for the diff viewer (PLAN §5.4): Lezer grammars from
 * `@codemirror/language-data`, each loaded only when a file needs it.
 * Highlighting only parses text; nothing in the repo runs.
 */
import { LanguageDescription } from "@codemirror/language";
import { languages } from "@codemirror/language-data";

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
