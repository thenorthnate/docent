/**
 * GitHub `suggestion` blocks (PLAN §5.8): a fenced block in a line comment
 * whose contents replace the commented lines when the author applies it.
 */

/**
 * Lines `start..=end` of `doc`, counted from 1, split on `\n` as git does,
 * and joined with `\n` without any `\r`: a textarea holds LF only, so the
 * block matches what the reviewer would have typed.
 */
export function linesOf(doc: string, start: number, end: number): string {
  return doc
    .split("\n")
    .slice(start - 1, end)
    .map((line) => line.replace(/\r$/, ""))
    .join("\n");
}

/** `code` in a `suggestion` fence, longer than any run of backticks inside it so the code can't close it. */
export function suggestionBlock(code: string): string {
  const longest = Math.max(0, ...(code.match(/`+/g) ?? []).map((run) => run.length));
  const fence = "`".repeat(Math.max(3, longest + 1));
  return `${fence}suggestion\n${code}\n${fence}`;
}

/**
 * `text` with `block` in place of its characters `from..to`, on lines of its
 * own, and where the cursor goes after it: the start of the line that follows.
 */
export function insertBlock(text: string, from: number, to: number, block: string): { text: string; cursor: number } {
  const before = text.slice(0, from);
  const after = text.slice(to);
  const lead = before === "" || before.endsWith("\n") ? "" : "\n";
  const trail = after.startsWith("\n") ? "" : "\n";
  const head = `${before}${lead}${block}${trail}`;
  return { text: head + after, cursor: head.length + (trail ? 0 : 1) };
}
