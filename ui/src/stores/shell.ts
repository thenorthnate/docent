import { useWindowSize } from "@vueuse/core";
import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { useRouter } from "vue-router";
import type { Area } from "@/router";
import { save, stored } from "@/lib/storage";

/** Where the drawer's width lives in `localStorage`. */
export const DRAWER_WIDTH_KEY = "docent.drawer.width";
/** Where the review page's right-hand panel being open lives in `localStorage`. */
export const REVIEW_PANEL_KEY = "docent.review.panelOpen";
/** Where the Review drawer's Open reviews being expanded lives in `localStorage`. */
export const OPEN_REVIEWS_KEY = "docent.review.openReviewsExpanded";

/**
 * The drawer's width in pixels. Narrower than `min`, the line counts leave no room for file names.
 * It also never takes more than half the window, unless that is under `min`.
 */
export const DRAWER_WIDTH = { min: 200, initial: 256, max: 640 };

function savedDrawerWidth() {
  const width = Number(stored(DRAWER_WIDTH_KEY) || NaN);
  return Number.isFinite(width) ? width : DRAWER_WIDTH.initial;
}

/** The review page's right-hand panel's tabs. */
export type PanelTab = "findings";

export const useShellStore = defineStore("shell", () => {
  const router = useRouter();
  const drawerOpen = ref(true);
  const { width: windowWidth } = useWindowSize();
  const drawerMaxWidth = computed(() =>
    Math.max(DRAWER_WIDTH.min, Math.min(DRAWER_WIDTH.max, Math.floor(windowWidth.value / 2))),
  );
  /** The width that was chosen, which a window made smaller since may have no room for. */
  const chosenDrawerWidth = ref(savedDrawerWidth());
  /** The width the drawer shows at, shared by every area. */
  const drawerWidth = computed(() => clampDrawerWidth(chosenDrawerWidth.value));
  /** The review page's right-hand panel, open unless it was collapsed. */
  const reviewPanelOpen = ref(stored(REVIEW_PANEL_KEY) !== "false");
  /** The Review drawer's Open reviews list, expanded unless it was collapsed. */
  const openReviewsExpanded = ref(stored(OPEN_REVIEWS_KEY) !== "false");
  /** The panel's tab being shown. */
  const panelTab = ref<PanelTab>("findings");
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

  function clampDrawerWidth(width: number) {
    return Math.min(drawerMaxWidth.value, Math.max(DRAWER_WIDTH.min, Math.round(width)));
  }

  function setDrawerWidth(width: number) {
    const next = clampDrawerWidth(width);
    // Pushing against a limit isn't a choice: it would lose the wider one a small window has no room for.
    if (next === drawerWidth.value) return;
    chosenDrawerWidth.value = next;
    save(DRAWER_WIDTH_KEY, String(next));
  }

  function setReviewPanelOpen(open: boolean) {
    reviewPanelOpen.value = open;
    save(REVIEW_PANEL_KEY, String(open));
  }

  function setOpenReviewsExpanded(expanded: boolean) {
    openReviewsExpanded.value = expanded;
    save(OPEN_REVIEWS_KEY, String(expanded));
  }

  /** Shows `tab` of the review page's panel, opening the panel if it was collapsed. */
  function showPanelTab(tab: PanelTab) {
    panelTab.value = tab;
    setReviewPanelOpen(true);
  }

  return {
    drawerOpen,
    drawerWidth,
    drawerMaxWidth,
    setDrawerWidth,
    activeArea,
    selectArea,
    reviewPanelOpen,
    setReviewPanelOpen,
    openReviewsExpanded,
    setOpenReviewsExpanded,
    panelTab,
    showPanelTab,
  };
});
