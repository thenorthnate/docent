import type { Draft, DraftAnchor, ReviewThread } from "@/lib/review";
import type { Mocks } from "../core";
import { mocks as opened } from "../inbox-to-diff/mocks";

type PostArgs = { headSha: string; comment: { path: string; anchor: DraftAnchor; body: string } };

const PENDING: Draft = {
  id: 1,
  path: "src/delivery/estimate.test.ts",
  anchor: { kind: "lines", side: "RIGHT", start: 9, end: 9 },
  body: "Could this cover a one-hour delivery too?",
  head_sha: "4f1c9ae".padEnd(40, "0"),
  stale: false,
  kind: null,
};

/** The first try fails, so the demo can show the text being kept. */
let tries = 0;

/** The same made-up PR as inbox-to-diff, with one pending comment. */
export const mocks: Mocks = {
  ...opened,
  reanchor_drafts: () => [PENDING],
  post_comment: ({ comment: { path, anchor, body } }: PostArgs): ReviewThread => {
    if (++tries === 1) throw { kind: "unreachable", message: "Could not reach github.com: no answer in time." };
    const on = anchor.kind === "lines" ? anchor : null;
    return {
      reply_to: 100 + tries,
      path,
      side: on?.side === "LEFT" ? "left" : "right",
      line: on?.end ?? null,
      start_line: on && on.start !== on.end ? on.start : null,
      original_line: on?.end ?? null,
      subject: on ? "line" : "file",
      resolved: false,
      diff_hunk: "",
      comments: [{ author: "you-demo", body, at: new Date().toISOString() }],
    };
  },
};
