<script setup lang="ts">
import { computed, shallowRef, useTemplateRef } from "vue";
import { useResizeObserver } from "@vueuse/core";
import { EditorView } from "@codemirror/view";
import { span } from "@/lib/gitChunks";
import { changedLineAt, type DiffEditor, drawnLineOf, placeIn } from "@/lib/hunkAt";
import type { Hunk, LineAt } from "@/lib/review";

/**
 * Lays the `?` over the diff in its slot, at the far right of the hovered
 * changed line (PLAN §5.4). It isn't a CodeMirror widget, as CodeMirror owns
 * the unified view's deleted lines. It is one tab stop, which Up and Down
 * move between hunks: CodeMirror only draws what is near the screen, so a
 * button per hunk couldn't all be reached.
 */
const { hunks, editors } = defineProps<{
  hunks: readonly Hunk[];
  /** The editors now showing the diff, which are remade while this stays. */
  editors: () => readonly DiffEditor[];
}>();
const emit = defineEmits<{ explain: [hunk: Hunk, at: LineAt | null] }>();

const frame = useTemplateRef<HTMLElement>("frame");
const button = useTemplateRef<HTMLButtonElement>("button");

/** What the `?` is for: a hovered line, or a whole hunk (no `at`) from the keyboard. And where it is in the frame; `null` while it's hidden. */
const shown = shallowRef<{ hunk: Hunk; at: LineAt | null; editor: DiffEditor; line: HTMLElement | null; top: number; right: number } | null>(null);
/** The hunk the `?` was last for, for when focus comes back to it. */
let last: Hunk | null = null;
const label = computed(() => (shown.value ? `Ask about ${placeIn(shown.value.hunk, shown.value.at)}` : "Ask about a hunk"));

/** The mouse never focuses the button, so if it has focus, the keyboard put it there. */
function onKeyboard(): boolean {
  return document.activeElement === button.value;
}

/** Shows the `?` for `hunk` beside `line`, or where `hunk` is when none of its lines are drawn, as in a collapsed move. */
function show(hunk: Hunk, at: LineAt | null, editor: DiffEditor, line: HTMLElement | null) {
  const { view } = editor;
  const outer = frame.value?.getBoundingClientRect();
  if (!outer) return;
  last = hunk;
  const top = line ? line.getBoundingClientRect().top : view.documentTop + view.lineBlockAt(startOf(hunk, editor)).top;
  shown.value = { hunk, at, editor, line, top: top - outer.top, right: outer.right - view.dom.getBoundingClientRect().right };
}

/** Where `hunk` starts in `editor`. */
function startOf(hunk: Hunk, { view, side }: DiffEditor): number {
  const [start, lines] = side === "old" ? [hunk.old_start, hunk.old_lines] : [hunk.new_start, hunk.new_lines];
  return span(view.state.doc, start, lines)[0];
}

function onMove(event: MouseEvent) {
  const target = event.target;
  if (!(target instanceof Element) || button.value?.contains(target)) return;
  for (const editor of editors()) {
    const found = changedLineAt(target, editor, hunks);
    if (!found) continue;
    if (shown.value?.line !== found.line || !shown.value.at) show(found.hunk, found.at, editor, found.line);
    return;
  }
  hideUnlessFocused();
}

/** The pointer left the diff, or the button lost focus. It keeps focus when only the window lost it. */
function hideUnlessFocused() {
  if (!onKeyboard()) shown.value = null;
}

/** Scrolls to `hunk` and shows the `?` there. */
function goTo(hunk: Hunk) {
  const side = hunk.new_lines > 0 ? "new" : "old";
  const editor = editors().find((e) => e.side === undefined || e.side === side);
  if (!editor) return;
  show(hunk, null, editor, drawnLineOf(hunk, editor, hunks));
  editor.view.dispatch({ effects: EditorView.scrollIntoView(startOf(hunk, editor), { y: "nearest", yMargin: 80 }) });
  // One frame for the scroll, and one for the lines there to be drawn.
  requestAnimationFrame(() => requestAnimationFrame(replace));
}

function onFocus() {
  if (!shown.value) goTo(last ?? hunks[0]);
}

function step(by: 1 | -1) {
  const at = shown.value ? hunks.indexOf(shown.value.hunk) : -1;
  goTo(hunks[Math.min(Math.max(at + by, 0), hunks.length - 1)]);
}

/** Puts the `?` back beside its line after the diff's lines moved or were redrawn. */
function replace() {
  const now = shown.value;
  // The diff may have closed since this was scheduled, and its editors with it.
  if (!now || !frame.value) return;
  if (now.line?.isConnected) return show(now.hunk, now.at, now.editor, now.line);
  const editor = editors().find(({ side }) => side === now.editor.side);
  const line = editor ? drawnLineOf(now.hunk, editor, hunks, now.at) : null;
  if (editor && (line || onKeyboard())) show(now.hunk, now.at, editor, line);
  else shown.value = null;
}
useResizeObserver(frame, replace);

function onClick() {
  if (shown.value) emit("explain", shown.value.hunk, shown.value.at);
}
</script>

<template>
  <div
    ref="frame"
    class="relative"
    @mousemove="onMove"
    @mouseleave="hideUnlessFocused"
  >
    <!-- `tabindex` is spelled out because WebKit's Tab skips a button without one. -->
    <button
      v-if="hunks.length"
      ref="button"
      type="button"
      tabindex="0"
      data-testid="explain"
      :data-shown="shown !== null"
      :aria-label="label"
      :title="`${label} (↑ and ↓ move between hunks)`"
      class="absolute z-10 mr-1 flex h-4 w-5 cursor-pointer items-center justify-center rounded border bg-background font-sans text-xs font-semibold text-muted-foreground outline-none hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
      :class="{ 'pointer-events-none opacity-0': !shown }"
      :style="{ top: `${shown?.top ?? 0}px`, right: `${shown?.right ?? 0}px` }"
      @mousedown.prevent
      @click="onClick"
      @focus="onFocus"
      @blur="hideUnlessFocused"
      @keydown.down.prevent="step(1)"
      @keydown.up.prevent="step(-1)"
    >
      ?
    </button>
    <slot />
  </div>
</template>
