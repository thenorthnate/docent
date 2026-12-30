import type { OpenReview, PullOverview, ReviewEvent, ReviewVerdict } from "@/lib/review";
import type { Section } from "@/lib/sections";
import type { PullSummary } from "@/stores/inbox";
import type { Mocks } from "../core";
import { mocks as opened } from "../inbox-to-diff/mocks";

type SectionPulls = { pulls: PullSummary[]; failures: []; incomplete: [] };
type SubmitArgs = { review: { event: ReviewEvent; body: string } };

// Everything here is made up: the repos, the people and the code.
const open = (repo: string, number: number, title: string): OpenReview => ({ host: "github.com", owner: "parcel-demo", repo, number, title });

const REVIEWS: OpenReview[] = [
  open("dispatch", 128, "Count loading time in delivery estimates"),
  open("dispatch", 125, "Retry a depot lookup that times out"),
  open("dispatch", 117, "Print the depot code on every label"),
];

const VERDICTS: Record<ReviewEvent, ReviewVerdict> = { approve: "approved", request_changes: "changes_requested", comment: "commented" };

/** Your review of #128, once it's submitted. It's kept over a reload, as GitHub would. */
const KEY = "demo.review";
const submitted = () => JSON.parse(sessionStorage.getItem(KEY) ?? "null") as { verdict: ReviewVerdict; body: string; at: string } | null;

/** Set by the script when #128's author pushes a commit. */
let authorActed = false;
addEventListener("demo:author-pushes", () => (authorActed = true));

/** The same made-up PR as inbox-to-diff, among three open reviews. */
export const mocks: Mocks = {
  ...opened,
  list_open_reviews: () => REVIEWS,
  list_sections: (args: { sections: Section[] }) => {
    const found = opened.list_sections(args) as SectionPulls[];
    const [first] = found[0].pulls;
    return found.map((answer, i) => {
      const section = args.sections[i];
      // GitHub's search still lists #128 as it was, until its author pushes.
      if (section === "review_requested") return { ...answer, pulls: answer.pulls.map((pull) => (pull.number === 128 ? { ...pull, updated_since_review: authorActed } : pull)) };
      if (section === "waiting_on_author") return { ...answer, pulls: [{ ...first, number: 117, title: REVIEWS[2].title! }] };
      return answer;
    });
  },
  list_drafts: () => [],
  submit_review: ({ review: { event, body } }: SubmitArgs) => {
    sessionStorage.setItem(KEY, JSON.stringify({ verdict: VERDICTS[event], body, at: new Date().toISOString() }));
    return null;
  },
  pull_overview: (): PullOverview => {
    const overview = (opened.pull_overview as () => PullOverview)();
    const yours = submitted();
    if (!yours) return overview;
    return {
      ...overview,
      your_review: { verdict: yours.verdict, at: yours.at },
      timeline: [...overview.timeline, { kind: "review", author: "you-demo", ...yours }],
    };
  },
};
