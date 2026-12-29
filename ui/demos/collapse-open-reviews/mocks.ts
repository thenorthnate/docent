import type { OpenReview } from "@/lib/review";
import type { Mocks } from "../core";
import { mocks as inboxToDiff } from "../inbox-to-diff/mocks";

// Everything here is made up: the repos, the people and the code.
const open = (repo: string, number: number, title: string): OpenReview => ({ host: "github.com", owner: "parcel-demo", repo, number, title });

const REVIEWS: OpenReview[] = [
  open("dispatch", 128, "Count loading time in delivery estimates"),
  open("dispatch", 125, "Retry a depot lookup that times out"),
  open("labels", 41, "Print the depot code on every label"),
  open("driver-app", 302, "Show the next stop on the lock screen"),
  open("dispatch", 119, "Drop the old label printer driver"),
  open("tracking", 77, "Send one message per delivery, not per parcel"),
];

/** Set by the script to make the next load of the list fail. */
let failing = false;
addEventListener("demo:fail-list", () => (failing = true));

export const mocks: Mocks = {
  ...inboxToDiff,
  list_open_reviews: () => {
    if (failing) throw { kind: "database", message: "Docent's database failed: database is locked" };
    return REVIEWS;
  },
};
