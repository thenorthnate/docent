/**
 * What changed in a block on its way from one place to another (PLAN §5.14):
 * the small diff shown with a move that has changes.
 *
 * The two ends are lined up as the core lines them up when it finds the move
 * (`docent-git`'s `moved.rs`): lines match when they are equal but for
 * leading and trailing whitespace, and up to 2 lines may be skipped on either
 * side between matches. So a re-indented block doesn't list every line.
 */

/** One end of a move: `lines` lines of the file `text` from line `start`, counted from 1. */
export type BlockEnd = { text: string; start: number; lines: number };

/** A line of a file and its number there. */
export type NumberedLine = { number: number; text: string };

/** Lines replaced, added or dropped together. */
export type Edit = { removed: NumberedLine[]; added: NumberedLine[] };

export type InnerDiff = {
  edits: Edit[];
  /** Some line kept its text but not its leading or trailing whitespace. */
  whitespace: boolean;
};

/** The most lines skipped on either side between two matches, as in the core. */
const MAX_GAP = 2;

/** How many lines to skip on each side to reach a match, fewest in all first, in the core's order. */
const SKIPS = Array.from({ length: MAX_GAP * 2 + 1 }, (_, total) =>
  Array.from({ length: total + 1 }, (_, removed) => ({ removed, added: total - removed })),
)
  .flat()
  .filter((skip) => skip.removed <= MAX_GAP && skip.added <= MAX_GAP);

function linesOf({ text, start, lines }: BlockEnd): NumberedLine[] {
  return text
    .split("\n")
    .slice(start - 1, start - 1 + lines)
    .map((line, i) => ({ number: start + i, text: line }));
}

/** What changed between a moved block's `from` and `to` ends. */
export function innerDiff(from: BlockEnd, to: BlockEnd): InnerDiff {
  const old = linesOf(from);
  const fresh = linesOf(to);
  const edits: Edit[] = [];
  let whitespace = false;
  let i = 0;
  let j = 0;
  while (i < old.length || j < fresh.length) {
    const skip = SKIPS.find(({ removed, added }) => {
      const [a, b] = [old[i + removed], fresh[j + added]];
      return a !== undefined && b !== undefined && a.text.trim() === b.text.trim();
    });
    // A block ends on a match, so the ends not lining up means the files aren't what the core read: list the rest.
    const { removed, added } = skip ?? { removed: old.length - i, added: fresh.length - j };
    if (removed > 0 || added > 0) edits.push({ removed: old.slice(i, i + removed), added: fresh.slice(j, j + added) });
    i += removed;
    j += added;
    if (!skip) break;
    whitespace ||= old[i].text !== fresh[j].text;
    i += 1;
    j += 1;
  }
  return { edits, whitespace };
}
