import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { useRouter } from "vue-router";
import type { Area } from "@/router";
import { save, stored } from "@/lib/storage";

/** Where the review page's right-hand panel being open lives in `localStorage`. */
export const REVIEW_PANEL_KEY = "docent.review.panelOpen";

export const useShellStore = defineStore("shell", () => {
  const router = useRouter();
  const drawerOpen = ref(true);
  /** The review page's right-hand panel, open unless it was collapsed. */
  const reviewPanelOpen = ref(stored(REVIEW_PANEL_KEY) !== "false");
  const activeArea = computed(() => router.currentRoute.value.meta.area);

  /** Rail click: the active area toggles its drawer; another area opens with its drawer. */
  async function selectArea(area: Area) {
    if (activeArea.value === area) {
      drawerOpen.value = !drawerOpen.value;
      return;
    }
    await router.push({ name: area });
    drawerOpen.value = true;
  }

  function setReviewPanelOpen(open: boolean) {
    reviewPanelOpen.value = open;
    save(REVIEW_PANEL_KEY, String(open));
  }

  return { drawerOpen, activeArea, selectArea, reviewPanelOpen, setReviewPanelOpen };
});
