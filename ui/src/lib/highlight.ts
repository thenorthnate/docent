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
