import type { ChangedFile, Draft, FileDiff, MovedBlock, PullThreads } from "@/lib/review";
import type { Mocks } from "../core";
import { mocks as inboxToDiff } from "../inbox-to-diff/mocks";

// Everything here is made up: the repo, the people and the code.
const PATH = "src/labels/print.ts";
const FILE: ChangedFile = {
  path: PATH,
  old_path: null,
  status: "modified",
  lines: { added: 12, deleted: 12 },
  old_blob: "4".repeat(40),
  new_blob: "5".repeat(40),
};

const joinAddress = (filled: string) => `/** Joins the parts of an address that are filled in. */
function joinAddress(parts: string[]): string {
  const filled = ${filled};
  return filled.join(", ");
}
`;

/** Unchanged code with long lines, enough of it to scroll. */
const UNCHANGED = `
/** Every stop on the route, in order, with how many parcels come off the van there, for the driver's printed sheet at the depot. */
export function routeSheet(stops: Stop[]): string[] {
  return stops.map((stop, i) => \`\${i + 1}. \${stop.depot.name}: \${stop.parcels} \${stop.parcels === 1 ? "parcel" : "parcels"} to unload\`);
}
${Array.from(
  { length: 12 },
  (_, i) => `
export function shelf${i + 1}(parcel: Parcel): boolean {
  return parcel.shelf === ${i + 1} && weightClass(parcel) !== "oversize" && !parcel.returned && parcel.labels.every((label) => label.printed);
}
`,
).join("")}`;

const file = (before: string, name: string, size: string, title: string, logo: string, width: number, printer: string, after: string) =>
  `import { type Parcel, type Stop, weightClass } from "./parcels";

${before}/** The label's title. */
export function labelTitle(parcel: Parcel): string {
  const name = ${name};
  const size = ${size};
  return \`${title}\`;
}

const LOGO = "data:image/png;base64,${logo}";
const LOGO_WIDTH = ${width};
${UNCHANGED}
export const PRINTER = "${printer}";
${after}`;

const OLD = file(
  `${joinAddress("parts.map((part) => part.trim()).filter((part) => part.length > 0)")}\n`,
  "parcel.recipient",
  "weightClass(parcel)",
  "${name} (${size})",
  "iVBORw0KGgo",
  120,
  "north-1",
  "",
);
const NEW = file(
  "",
  'parcel.recipient.trim() || parcel.company?.trim() || `Parcel ${parcel.id.slice(0, 8).toUpperCase()} (no recipient given)`',
  "weightClass(parcel, { roundUp: true })",
  "${name}, ${size}",
  "iVBORw0KGgoDEMOdemoDEMOdemo".repeat(7),
  160,
  "south-2",
  `\n${joinAddress('parts.map((part) => part.trim().replaceAll(/\\s+/g, " ")).filter((part) => part.length > 0 && part !== "-" && part !== "n/a")')}`,
);

const DIFF: FileDiff = {
  kind: "text",
  old: OLD,
  new: NEW,
  hunks: [
    { old_start: 3, old_lines: 6, new_start: 2, new_lines: 0 },
    { old_start: 11, old_lines: 3, new_start: 5, new_lines: 3 },
    { old_start: 16, old_lines: 2, new_start: 10, new_lines: 2 },
    { old_start: 72, old_lines: 1, new_start: 66, new_lines: 7 },
  ],
};

const MOVES: MovedBlock[] = [{ old: { path: PATH, start: 3, lines: 5 }, new: { path: PATH, start: 68, lines: 5 }, kind: "with_changes" }];

const THREADS: PullThreads = {
  threads: [
    {
      reply_to: 1,
      path: PATH,
      side: "right",
      line: 7,
      start_line: null,
      original_line: 7,
      subject: "line",
      resolved: false,
      diff_hunk: "",
      comments: [{ author: "lin-demo", body: "Should the size come first?", at: "2026-01-14T13:12:00Z" }],
    },
  ],
  truncated: false,
};

const DRAFTS: Draft[] = [
  { id: 1, path: PATH, anchor: { kind: "lines", side: "RIGHT", start: 10, end: 10 }, body: "Load this from a file?", head_sha: "4f1c9ae".padEnd(40, "0"), stale: false, kind: null },
];

export const mocks: Mocks = {
  ...inboxToDiff,
  changed_files: () => [FILE],
  moved_blocks: () => MOVES,
  review_threads: () => THREADS,
  reanchor_drafts: () => DRAFTS,
  file_diff: () => DIFF,
};
