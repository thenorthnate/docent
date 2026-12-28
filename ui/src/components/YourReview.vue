<script setup lang="ts">
import { computed, nextTick, ref, useTemplateRef, watch } from "vue";
import { storeToRefs } from "pinia";
import MarkdownView from "@/components/MarkdownView.vue";
import { Button } from "@/components/ui/button";
import type { LineCommentRefusal } from "@/lib/commentable";
import { insertBlock, suggestionBlock } from "@/lib/suggestion";
import type { Draft, DraftAnchor } from "@/lib/review";
import { useDiffViewStore } from "@/stores/diffView";
import { useReviewStore } from "@/stores/review";

/**
 * The right-hand panel's Your review section (PLAN §5.8): the comment box at
 * the top, then the pending comments, each with edit and delete.
 */
const review = useReviewStore();
const { drafts, draftsError, target, files } = storeToRefs(review);
const { layout } = storeToRefs(useDiffViewStore());

const REFUSALS: Record<LineCommentRefusal, string> = {
  outside_hunk: "GitHub only takes line comments on changed lines and the 3 lines around them.",
  across_hunks: "GitHub only takes a range comment within one hunk.",
};

/** "src/a.rs, line 4", "src/a.rs, old lines 2–5", or the path alone for a file comment. */
function placeOf(path: string, anchor: DraftAnchor): string {
  if (anchor.kind === "file") return path;
  const side = anchor.side === "LEFT" ? "old " : "";
  const lines = anchor.start === anchor.end ? `line ${anchor.end}` : `lines ${anchor.start}–${anchor.end}`;
  return `${path}, ${side}${lines}`;
}

/** Shows the draft's file in the diff, if the PR still changes it. */
function show(draft: Draft) {
  const file = files.value?.find((changed) => changed.path === draft.path);
  if (file) review.select(file);
}

const body = ref("");
const saving = ref(false);
/** The comment box shows its rendered Markdown instead of the text being written. */
const previewing = ref(false);
const textarea = useTemplateRef<HTMLTextAreaElement>("textarea");
/** Where the last suggestion block was inserted, which it would replace once posted. */
const suggestedAt = ref<string | null>(null);
/** The comment moved away from the lines its suggestion block holds, so posting it would overwrite other lines. */
const suggestionMoved = computed(() => {
  const at = suggestedAt.value;
  const now = target.value;
  return at !== null && now !== null && placeOf(now.path, now.anchor) !== at && /`{3,}suggestion/.test(body.value);
});
// Moving the comment to another line keeps its text; saving or cancelling clears it.
watch(target, (next) => {
  if (!next) {
    body.value = "";
    previewing.value = false;
    suggestedAt.value = null;
  }
});

const commentBox = useTemplateRef<HTMLElement>("commentBox");
// The panel may be scrolled down to the comments below.
watch(target, async () => {
  // Vue shows a hidden tab after its `post` watchers run, and a hidden box can't be scrolled to.
  await nextTick();
  commentBox.value?.scrollIntoView({ block: "nearest" });
});

/** Puts a `suggestion` block holding the commented lines at the cursor, replacing any selection. */
async function insertSuggestion() {
  const code = target.value?.suggestionLines;
  const box = textarea.value;
  if (code == null || !box) return;
  const inserted = insertBlock(body.value, box.selectionStart, box.selectionEnd, suggestionBlock(code));
  body.value = inserted.text;
  suggestedAt.value = target.value ? placeOf(target.value.path, target.value.anchor) : null;
  await nextTick();
  box.focus();
  box.setSelectionRange(inserted.cursor, inserted.cursor);
}

async function save() {
  if (saving.value || !body.value.trim()) return;
  saving.value = true;
  try {
    await review.saveComment(body.value);
  } finally {
    saving.value = false;
  }
}

/** The draft being edited, and its new text. */
const editing = ref<number | null>(null);
const edited = ref("");

function startEditing(draft: Draft) {
  editing.value = draft.id;
  edited.value = draft.body;
}

async function saveEdit(id: number) {
  if (!edited.value.trim()) return;
  if (await review.editDraft(id, edited.value)) editing.value = null;
}
</script>

<template>
  <section
    data-testid="your-review"
    class="space-y-2"
  >
    <h2 class="font-medium">
      Your review
      <span
        v-if="drafts?.length"
        class="text-muted-foreground tabular-nums"
      >{{ drafts.length }}</span>
    </h2>
    <p
      v-if="layout === 'unified'"
      class="text-xs text-muted-foreground"
    >
      Click a line number to comment, or shift-click a second for a range. To comment on a deleted line, switch to Split view.
    </p>
    <p
      v-else
      class="text-xs text-muted-foreground"
    >
      Click a line number to comment, or shift-click a second for a range.
    </p>

    <div
      v-if="target"
      ref="commentBox"
      data-testid="comment-box"
      class="scroll-my-4 space-y-2 rounded-md border p-2"
    >
      <p
        class="truncate font-mono text-xs text-muted-foreground"
        :title="placeOf(target.path, target.anchor)"
      >
        {{ placeOf(target.path, target.anchor) }}
      </p>
      <template v-if="target.refusal">
        <p>{{ REFUSALS[target.refusal] }} Comment on the whole file instead?</p>
        <div class="flex gap-2">
          <Button
            size="xs"
            data-testid="comment-on-file"
            @click="review.commentOnFile(target.path)"
          >
            Comment on file
          </Button>
          <Button
            variant="ghost"
            size="xs"
            @click="review.cancelComment()"
          >
            Cancel
          </Button>
        </div>
      </template>
      <form
        v-else
        class="space-y-2"
        @submit.prevent="save"
      >
        <div
          role="tablist"
          class="flex gap-1"
        >
          <Button
            type="button"
            role="tab"
            size="xs"
            data-testid="comment-write-tab"
            :variant="previewing ? 'ghost' : 'secondary'"
            :aria-selected="!previewing"
            @click="previewing = false"
          >
            Write
          </Button>
          <Button
            type="button"
            role="tab"
            size="xs"
            data-testid="comment-preview-tab"
            :variant="previewing ? 'secondary' : 'ghost'"
            :aria-selected="previewing"
            @click="previewing = true"
          >
            Preview
          </Button>
        </div>
        <div
          v-if="previewing"
          data-testid="comment-preview"
          class="min-h-24 rounded-md border px-2 py-1"
        >
          <MarkdownView
            v-if="body.trim()"
            :source="body"
          />
          <p
            v-else
            class="text-muted-foreground"
          >
            Nothing to preview.
          </p>
        </div>
        <textarea
          v-else
          ref="textarea"
          v-model="body"
          aria-label="Comment"
          rows="4"
          class="w-full rounded-md border bg-background px-2 py-1 font-sans text-sm"
          placeholder="Leave a comment"
        />
        <p
          v-if="suggestionMoved"
          role="alert"
          data-testid="suggestion-moved"
          class="text-xs text-amber-600 dark:text-amber-400"
        >
          The suggestion was written for {{ suggestedAt }}. Applied here, it would replace these lines instead.
        </p>
        <div class="flex gap-2">
          <Button
            v-if="target.suggestionLines !== null && !previewing"
            type="button"
            variant="outline"
            size="xs"
            data-testid="insert-suggestion"
            title="Suggest a change to these lines, which the author can apply on GitHub"
            @click="insertSuggestion"
          >
            Insert suggestion
          </Button>
          <Button
            type="submit"
            size="xs"
            :disabled="saving || !body.trim()"
          >
            Add to review
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="xs"
            @click="review.cancelComment()"
          >
            Cancel
          </Button>
        </div>
      </form>
    </div>

    <p
      v-if="draftsError"
      role="alert"
      class="break-words text-destructive"
    >
      {{ draftsError }}
    </p>
    <p
      v-else-if="drafts && drafts.length === 0 && !target"
      class="text-muted-foreground"
    >
      No pending comments.
    </p>
    <ol
      v-if="drafts?.length"
      class="space-y-2"
    >
      <li
        v-for="draft in drafts"
        :key="draft.id"
        data-testid="draft"
        class="space-y-1 rounded-md border p-2"
      >
        <div class="flex items-center gap-2">
          <button
            type="button"
            class="min-w-0 flex-1 truncate text-left font-mono text-xs text-muted-foreground hover:text-foreground hover:underline"
            :title="placeOf(draft.path, draft.anchor)"
            @click="show(draft)"
          >
            {{ placeOf(draft.path, draft.anchor) }}
          </button>
          <span
            v-if="draft.stale"
            class="shrink-0 rounded-full border border-amber-600 px-1.5 text-xs text-amber-600 dark:border-amber-400 dark:text-amber-400"
            title="Its lines or file changed after you wrote it. Comment again on the new version and delete this one before submitting."
          >Stale</span>
        </div>
        <form
          v-if="editing === draft.id"
          class="space-y-2"
          @submit.prevent="saveEdit(draft.id)"
        >
          <textarea
            v-model="edited"
            aria-label="Edit comment"
            rows="4"
            class="w-full rounded-md border bg-background px-2 py-1 font-sans text-sm"
          />
          <div class="flex gap-2">
            <Button
              type="submit"
              size="xs"
              :disabled="!edited.trim()"
            >
              Save
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="xs"
              @click="editing = null"
            >
              Cancel
            </Button>
          </div>
        </form>
        <template v-else>
          <p class="break-words whitespace-pre-wrap">
            {{ draft.body }}
          </p>
          <div class="flex gap-2">
            <Button
              variant="ghost"
              size="xs"
              data-testid="edit-draft"
              @click="startEditing(draft)"
            >
              Edit
            </Button>
            <Button
              variant="ghost"
              size="xs"
              data-testid="delete-draft"
              @click="review.deleteDraft(draft.id)"
            >
              Delete
            </Button>
          </div>
        </template>
      </li>
    </ol>
  </section>
</template>
