/** Moves the keyboard to a comment's text field, and keeps it there when the diff's editor is remade. */
import { nextTick, onBeforeUnmount, type ShallowRef, watch } from "vue";
import type { CommentText } from "@/stores/review";

/** Gives `field`, which `text` is written in, the keyboard when the text wants it. */
export function useTextFocus(field: Readonly<ShallowRef<HTMLTextAreaElement | null>>, text: () => CommentText | null | undefined) {
  watch(
    [field, () => text()?.focus],
    async () => {
      // The field is made before CodeMirror puts it in the page.
      await nextTick();
      const element = field.value;
      const wanted = text()?.focus;
      if (!element?.isConnected || !wanted) return;
      text()!.focus = null;
      const active = document.activeElement;
      if (!wanted.asked && active && active !== document.body) return;
      // The diff scrolls to a new box itself, once it has made room for it.
      element.focus({ preventScroll: true });
      element.setSelectionRange(wanted.from, wanted.to);
    },
    { immediate: true, flush: "post" },
  );

  // The field that replaces this one goes on from here.
  onBeforeUnmount(() => {
    const element = field.value;
    const writing = text();
    if (!element || !writing || writing.focus || document.activeElement !== element) return;
    writing.focus = { from: element.selectionStart, to: element.selectionEnd, asked: false };
  });
}
