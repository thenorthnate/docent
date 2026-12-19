<script setup lang="ts">
import type { ProfileChoice } from "@/lib/profileChoices";

/**
 * Chooses the agent profile that an account or repo has. `assignee` is
 * its name, and `noneLabel` says what having no profile of its own means.
 */
const props = defineProps<{
  assignee: string;
  noneLabel: string;
  profiles: ProfileChoice[];
  /** The saved choice, or null for none. */
  selected: number | null;
  disabled?: boolean;
}>();
const emit = defineEmits<{ choose: [profile: number | null] }>();

/** Shows the saved choice until the new one is saved, in case that fails. */
function choose(event: Event) {
  const select = event.target as HTMLSelectElement;
  const chosen = select.value;
  select.value = String(props.selected ?? "");
  emit("choose", chosen ? Number(chosen) : null);
}
</script>

<template>
  <label class="flex items-center justify-between gap-2 text-xs text-muted-foreground">
    Agent profile
    <select
      :value="selected ?? ''"
      :aria-label="`Agent profile for ${assignee}`"
      :disabled="disabled"
      class="h-7 min-w-0 rounded-lg border bg-background px-2 text-foreground"
      @change="choose"
    >
      <option value="">
        {{ noneLabel }}
      </option>
      <option
        v-for="p in profiles"
        :key="p.id"
        :value="p.id"
      >
        {{ p.name }}
      </option>
    </select>
  </label>
</template>
