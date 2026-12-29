import type { ChangedFile, Draft, DraftAnchor } from "@/lib/review";
import type { Mocks } from "../core";
import { mocks as wrapLines } from "../wrap-lines/mocks";

// Everything here is made up, as in the demo it builds on.
const PATH = "src/labels/print.ts";
const HEAD_SHA = "4f1c9ae".padEnd(40, "0");
const LOGO: ChangedFile = { path: "assets/label-logo.png", old_path: null, status: "modified", lines: null, old_blob: "7".repeat(40), new_blob: "8".repeat(40) };

const draft = (id: number, anchor: DraftAnchor, body: string, more: Partial<Draft> = {}): Draft => ({ id, path: PATH, anchor, body, head_sha: HEAD_SHA, stale: false, kind: null, ...more });
const right = (start: number, end = start): DraftAnchor => ({ kind: "lines", side: "RIGHT", start, end });

const DRAFTS: Draft[] = [
  draft(1, right(10), "Load this from `assets/label-logo.png` instead?\n\nIt would keep the diff **readable**."),
  draft(2, { kind: "lines", side: "LEFT", start: 12, end: 12 }, "This weight was rounded down on purpose. Is that still needed?"),
  draft(3, right(40), "Does this shelf still exist?"),
  draft(4, right(22), "Say which unit this is in.", { stale: true }),
];

let nextId = 10;
let failNext = true;

export const mocks: Mocks = {
  ...wrapLines,
  changed_files: () => [...(wrapLines.changed_files({}) as ChangedFile[]), LOGO],
  file_diff: (args) => (args.blobs.old_blob === LOGO.old_blob ? { kind: "binary" } : wrapLines.file_diff(args)),
  reanchor_drafts: () => DRAFTS,
  create_draft: ({ draft: { path, anchor, body } }: { draft: Draft }) => {
    if (failNext) {
      failNext = false;
      throw { kind: "store", message: "The comment couldn't be saved: the disk is full." };
    }
    return draft(nextId++, anchor, body, { path });
  },
  edit_draft: ({ id, body }: { id: number; body: string }) => ({ ...DRAFTS.find((one) => one.id === id), body }),
  delete_draft: () => null,
};
