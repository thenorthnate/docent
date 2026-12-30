<script setup lang="ts">
import { computed, ref, shallowRef, watch } from "vue";
import { Button } from "@/components/ui/button";
import MarkdownView from "@/components/MarkdownView.vue";
import { formatAge } from "@/lib/age";
import type { ReplyToThread, ReviewThread, ThreadComment } from "@/lib/review";

/**
 * A review thread's comments, and a Reply box that posts right away (PLAN
 * §5.8). A resolved thread starts collapsed. With `withLine`, for one that
 * isn't under its line, the summary names the line even when it's one line,
 * and says if it's an old one. `mayBeMisplaced` marks one whose line was
 * counted in another diff. Without `reply`, or when the forge gave no comment
 * to reply under, there's no Reply box.
 */
const props = defineProps<{ thread: ReviewThread; withLine?: boolean; mayBeMisplaced?: boolean; reply?: ReplyToThread }>();

/** "Lines 10–12" for a range thread, "Line 12" or "Old line 12" when asked for, or nothing. */
const lines = computed(() => {
  const { start_line: start, line, side } = props.thread;
  if (line === null) return null;
  const [one, several] = props.withLine && side === "left" ? ["Old line", "Old lines"] : ["Line", "Lines"];
  if (start !== null && start !== line) return `${several} ${start}–${line}`;
  return props.withLine ? `${one} ${line}` : null;
});

/** The comments, with replies posted from this card after them. */
const comments = shallowRef<ThreadComment[]>(props.thread.comments);

const body = ref("");
const sending = ref(false);
/** Why the last reply couldn't be posted; its text stays in the box. */
const error = ref<string | null>(null);

// A list keyed by index can hand this card another thread: start afresh on it.
watch(
  () => props.thread,
  (next) => {
    comments.value = next.comments;
    body.value = "";
    error.value = null;
  },
);

async function send() {
  if (!props.reply || sending.value || !body.value.trim()) return;
  sending.value = true;
  error.value = null;
  try {
    const thread = props.thread;
    const result = await props.reply(thread, body.value);
    // Another thread arrived while this one was posting: what came back isn't its.
    if (props.thread !== thread) return;
    if (result.ok) {
      comments.value = [...comments.value, result.comment];
      body.value = "";
    } else {
      error.value = result.error;
    }
  } finally {
    sending.value = false;
  }
}
</script>

<template>
  <details
    data-testid="review-thread"
    class="rounded-md border bg-background font-sans text-sm"
    :open="!thread.resolved"
  >
    <summary class="cursor-pointer px-3 py-1.5 text-muted-foreground select-none">
      <template v-if="lines">
        {{ lines }} ·
      </template>
      <span class="font-medium text-foreground">{{ comments[0].author }}</span>
      <template v-if="comments.length > 1">
        · {{ comments.length }} comments
      </template>
      <span
        v-if="thread.resolved"
        class="ml-2 rounded-full border px-1.5 text-xs"
      >Resolved</span>
      <span
        v-if="mayBeMisplaced"
        class="ml-2 rounded-full border border-amber-600/50 px-1.5 text-xs text-amber-700 dark:text-amber-400"
      >Line may be wrong</span>
    </summary>
    <ol class="divide-y border-t">
      <li
        v-for="(comment, i) in comments"
        :key="i"
        class="space-y-1 px-3 py-2"
      >
        <p class="text-xs text-muted-foreground">
          <span
            data-testid="thread-author"
            class="font-medium text-foreground"
          >{{ comment.author }}</span>
          · <time :datetime="comment.at">{{ formatAge(comment.at) }}</time>
        </p>
        <MarkdownView :source="comment.body" />
      </li>
    </ol>
    <form
      v-if="reply && thread.reply_to !== null"
      data-testid="reply-box"
      class="space-y-2 border-t px-3 py-2"
      @submit.prevent="send"
    >
      <textarea
        v-model="body"
        aria-label="Reply"
        rows="2"
        class="w-full rounded-md border bg-background px-2 py-1 font-sans text-sm"
        placeholder="Reply"
        @keydown.meta.enter.prevent="send"
        @keydown.ctrl.enter.prevent="send"
      />
      <p
        v-if="error"
        role="alert"
        class="break-words text-destructive"
      >
        {{ error }}
      </p>
      <Button
        type="submit"
        size="xs"
        :disabled="sending || !body.trim()"
      >
        Reply
      </Button>
    </form>
  </details>
</template>
