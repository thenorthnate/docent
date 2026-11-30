/** The inbox sections the Rust core can search, in the order the drawer lists them. */
export const SECTIONS = ["review_requested", "waiting_on_author", "assigned", "authored", "mentioned"] as const;

/** An inbox section, by the snake-case name the core takes. */
export type Section = (typeof SECTIONS)[number];

/** Each section's name, as the drawer and the list heading show it. */
export const SECTION_LABELS: Record<Section, string> = {
  review_requested: "Review requested",
  waiting_on_author: "Waiting on author",
  assigned: "Assigned",
  authored: "Authored by me",
  mentioned: "Mentioned",
};

/** What the list says when a section has no PRs and every host answered. */
export const SECTION_EMPTY: Record<Section, string> = {
  review_requested: "No review requests in your watched repos.",
  waiting_on_author: "No PRs you reviewed are waiting on their author.",
  assigned: "No PRs assigned to you in your watched repos.",
  authored: "You have no open PRs in your watched repos.",
  mentioned: "No PRs mention you in your watched repos.",
};

/** Quiet sections, listed indented under the section before them. */
export const QUIET_SECTIONS: ReadonlySet<Section> = new Set(["waiting_on_author"]);
