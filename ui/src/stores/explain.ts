import { defineStore } from "pinia";
import { shallowRef, watch } from "vue";
import type { Hunk } from "@/lib/review";
import { useReviewStore } from "@/stores/review";
import { useShellStore } from "@/stores/shell";
import { useTrustStore } from "@/stores/trust";

/** The hunk of the open PR that the Explain tab is about (PLAN §5.5). */
export const useExplainStore = defineStore("explain", () => {
  const review = useReviewStore();
  const shell = useShellStore();
  const trust = useTrustStore();

  /** `null` until a `?` is clicked. */
  const subject = shallowRef<{ path: string; hunk: Hunk } | null>(null);
  // Another PR, or new commits on this one: the hunk may not be there.
  watch(
    () => review.range,
    () => (subject.value = null),
  );

  /** The `?` on `hunk` of the file at `path`: opens the Explain tab, and the trust dialog where trust is missing. */
  function ask(path: string, hunk: Hunk) {
    subject.value = { path, hunk };
    shell.showPanelTab("explain");
    trust.ask();
  }

  return { subject, ask };
});
