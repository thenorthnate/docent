<script setup lang="ts">
import { computed, useTemplateRef } from "vue";
import { Button } from "@/components/ui/button";
import type { Draft } from "@/lib/review";
import { useTextFocus } from "@/lib/textFocus";
import { useReviewStore } from "@/stores/review";

/** A pending comment's Edit and Delete, or the field its text is being edited in. */
const { draft } = defineProps<{ draft: Draft }>();

const review = useReviewStore();
const edit = computed(() => review.edits.get(draft.id));
const deleteError = computed(() => review.deleteErrors.get(draft.id));

const textarea = useTemplateRef<HTMLTextAreaElement>("textarea");
useTextFocus(textarea, () => edit.value);
</script>

<template>
  <form
    v-if="edit"
    class="space-y-2"
    @submit.prevent="review.saveEdit(draft.id)"
  >
    <textarea
      ref="textarea"
      v-model="edit.body"
      aria-label="Edit comment"
      rows="4"
      :readonly="edit.saving"
      class="block w-full rounded-md border bg-background px-2 py-1 font-sans text-sm"
    />
    <p
      v-if="edit.error"
      role="alert"
      class="break-words text-destructive"
    >
      {{ edit.error }}
    </p>
    <div class="flex gap-2">
      <Button
        type="submit"
        size="xs"
        :disabled="edit.saving || !edit.body.trim()"
      >
        Save
      </Button>
      <Button
        type="button"
        variant="ghost"
        size="xs"
        @click="review.cancelEdit(draft.id)"
      >
        Cancel
      </Button>
    </div>
  </form>
  <div
    v-else
    class="space-y-1"
  >
    <p
      v-if="deleteError"
      role="alert"
      class="break-words text-destructive"
    >
      {{ deleteError }}
    </p>
    <div class="flex gap-2">
      <Button
        variant="ghost"
        size="xs"
        data-testid="edit-draft"
        @click="review.startEdit(draft)"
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
  </div>
</template>
