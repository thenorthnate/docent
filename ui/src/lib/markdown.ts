import { highlightCode, classHighlighter } from "@lezer/highlight";
import MarkdownIt from "markdown-it";
import { exceedsHighlightLimit, languageForFence } from "./highlight";

/** `text` with the characters HTML gives meaning to escaped. */
function escapeHtml(text: string): string {
  return text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

/**
 * `code` highlighted as the fence's language, with the diff's `tok-*` classes
 * and colours (PLAN §3.3), or `""` for markdown-it to show it plain: an
 * unknown or missing language, a grammar not loaded yet, or a block over the
 * diff's size limit. Every run of source text is escaped; only the spans are
 * markup.
 */
function highlightBlock(code: string, info: string): string {
  const support = languageForFence(info)?.support;
  if (!support || exceedsHighlightLimit(code)) return "";
  const tree = support.language.parser.parse(code);
  let html = "";
  highlightCode(
    code,
    tree,
    classHighlighter,
    (text, classes) => {
      html += classes ? `<span class="${escapeHtml(classes)}">${escapeHtml(text)}</span>` : escapeHtml(text);
    },
    () => {
      html += "\n";
    },
  );
  return html;
}

/**
 * Forge content (PR bodies, reviews, comments) is hostile (PLAN §5.6). With
 * `html: false`, raw HTML in the source is escaped and shown as text, and
 * markdown-it's own link check drops `javascript:`, `vbscript:`, `file:` and
 * non-image `data:` URLs. Code blocks go through `highlightBlock`, which
 * escapes them too. The CSP is the second line: no inline script runs even if
 * something slipped through.
 */
const md = new MarkdownIt({ html: false, linkify: true, highlight: highlightBlock });

/**
 * `source` as HTML that is safe to put in the page with `v-html`. Code blocks
 * are highlighted only in languages already loaded; see `loadCodeLanguages`.
 */
export function renderMarkdown(source: string): string {
  return md.render(source);
}

/**
 * Loads the grammars for `source`'s fenced code blocks, so the next
 * `renderMarkdown` highlights them. Resolves `true` if any grammar was newly
 * loaded, so a render already shown is worth redoing. A grammar that fails to
 * load leaves its blocks plain.
 */
export async function loadCodeLanguages(source: string): Promise<boolean> {
  const pending = new Set(
    md
      .parse(source, {})
      .filter((token) => token.type === "fence")
      .map((token) => languageForFence(token.info))
      .filter((language) => language !== null && !language.support),
  );
  const loaded = await Promise.all([...pending].map((language) => language!.load().then(() => true, () => false)));
  return loaded.includes(true);
}
