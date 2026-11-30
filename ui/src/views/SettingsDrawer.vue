<script setup lang="ts">
import { RouterLink } from "vue-router";
import { settingsTabs } from "@/settingsTabs";
</script>

<template>
  <div class="space-y-3 p-3">
    <h2 class="text-sm font-semibold">
      Settings
    </h2>
    <nav
      aria-label="Settings sections"
      class="flex flex-col gap-0.5"
    >
      <RouterLink
        v-for="tab in settingsTabs"
        :key="tab.name"
        :to="{ name: tab.name }"
        class="rounded-md px-2 py-1.5 text-sm text-muted-foreground hover:bg-sidebar-accent/50 hover:text-sidebar-accent-foreground"
        exact-active-class="bg-sidebar-accent font-medium text-sidebar-accent-foreground"
      >
        {{ tab.label }}
      </RouterLink>
    </nav>
  </div>
</template>
