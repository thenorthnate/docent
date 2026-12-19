<script setup lang="ts">
import { storeToRefs } from "pinia";
import { DRAWER_WIDTH, useShellStore } from "@/stores/shell";

const shell = useShellStore();
const { drawerWidth, drawerMaxWidth } = storeToRefs(shell);

/** How far an arrow key moves the edge, in pixels. */
const KEY_STEP = 16;

/** The drag in progress: where the pointer went down, and how wide the drawer was then. */
let drag: { x: number; width: number } | null = null;

function start(event: PointerEvent) {
  if (event.button !== 0) return;
  drag = { x: event.clientX, width: drawerWidth.value };
  // Keeps the moves coming here once the pointer is off this thin strip, or outside the window.
  (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
}

function move(event: PointerEvent) {
  if (drag) shell.setDrawerWidth(drag.width + event.clientX - drag.x);
}

function end() {
  drag = null;
}
</script>

<template>
  <!-- Takes no room of its own: it lies over the drawer's border, mostly on the page's side, clear of the drawer's scrollbar. -->
  <div class="relative z-10 w-0 shrink-0">
    <!-- `mousedown.prevent` stops a drag from selecting text. -->
    <div
      role="separator"
      aria-label="Resize drawer"
      aria-orientation="vertical"
      tabindex="0"
      :aria-valuenow="drawerWidth"
      :aria-valuemin="DRAWER_WIDTH.min"
      :aria-valuemax="drawerMaxWidth"
      class="absolute inset-y-0 -left-0.5 w-1.5 cursor-col-resize touch-none transition-colors outline-none hover:bg-ring focus-visible:bg-ring active:bg-ring"
      @keydown.left.prevent="shell.setDrawerWidth(drawerWidth - KEY_STEP)"
      @keydown.right.prevent="shell.setDrawerWidth(drawerWidth + KEY_STEP)"
      @mousedown.prevent
      @pointerdown="start"
      @pointermove="move"
      @pointerup="end"
      @lostpointercapture="end"
    />
  </div>
</template>
