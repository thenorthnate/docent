import type { ChangedFile, Draft, FileDiff, Hunk, MovedBlock } from "@/lib/review";
import type { Mocks } from "../core";
import { mocks as opened } from "../inbox-to-diff/mocks";

// Everything here is made up, as in the demo it builds on.
const PATH = "src/delivery/zones.ts";
const FILE: ChangedFile = {
  path: PATH,
  old_path: null,
  status: "modified",
  lines: { added: 23, deleted: 23 },
  old_blob: "5".repeat(40),
  new_blob: "6".repeat(40),
};

const MOVED = `/** The zone a parcel falls back to when its address has none. */
export function fallbackZone(parcel: Parcel): string {
  const depot = nearestDepot(parcel.address);
  return depot.zones.find((zone) => zone.isDefault)?.name ?? "unzoned";
}
`.split("\n");

const ZONES = ["Harbour", "Market", "Station", "Mill", "Castle", "Orchard", "Quarry", "Abbey", "Canal", "Heath", "Bridge", "Tower", "Meadow", "Foundry", "Park", "Ferry", "Chapel"];

function zone(name: string, i: number, minutes: string): string[] {
  return [
    `/** Minutes to add for a stop in the ${name} zone. */`,
    `export function minutesIn${name}(stop: Stop): number {`,
    `  const parcels = stop.parcels * ${i + 2};`,
    `  const busy = isBusy("${name.toLowerCase()}", stop.at);`,
    `  return ${minutes};`,
    "}",
    "",
  ];
}

/** The new line that changes in zone `i`: the fifth of the seven `zone` returns. */
const changedLine = (i: number) => i * 7 + 5;

// One line changes in each zone, and `fallbackZone` moves from the top to the bottom.
const old = [...MOVED, ...ZONES.flatMap((name, i) => zone(name, i, "parcels"))];
const now = [...ZONES.flatMap((name, i) => zone(name, i, "busy ? parcels * 2 : parcels")), ...MOVED];
const hunks: Hunk[] = [
  { old_start: 1, old_lines: MOVED.length, new_start: 0, new_lines: 0 },
  ...ZONES.map((_, i) => ({ old_start: MOVED.length + changedLine(i), old_lines: 1, new_start: changedLine(i), new_lines: 1 })),
  { old_start: old.length, old_lines: 0, new_start: now.length - MOVED.length + 1, new_lines: MOVED.length },
];
const DIFF: FileDiff = { kind: "text", old: `${old.join("\n")}\n`, new: `${now.join("\n")}\n`, hunks };

const MOVE: MovedBlock = {
  old: { path: PATH, start: 1, lines: 5 },
  new: { path: PATH, start: now.length - MOVED.length + 1, lines: 5 },
  kind: "exact",
};

const DRAFTS: Draft[] = ZONES.slice(0, 10).map((name, i) => ({
  id: i + 1,
  path: PATH,
  anchor: { kind: "lines", side: "RIGHT", start: changedLine(i), end: changedLine(i) },
  body: `Does doubling hold for ${name}? The drivers' notes give it its own figure.`,
  head_sha: "4f1c9ae".padEnd(40, "0"),
  stale: false,
  kind: null,
}));

export const mocks: Mocks = {
  ...opened,
  changed_files: () => [FILE],
  file_diff: () => DIFF,
  moved_blocks: () => [MOVE],
  review_threads: () => ({ threads: [], truncated: false }),
  reanchor_drafts: () => DRAFTS,
};
