<script setup lang="ts">
import { RouterView } from "vue-router";
import ActivityBar from "@/components/ActivityBar.vue";
import DrawerResizer from "@/components/DrawerResizer.vue";
import { TooltipProvider } from "@/components/ui/tooltip";
import { useShellStore } from "@/stores/shell";

const shell = useShellStore();
</script>

<template>
  <TooltipProvider>
    <div class="flex h-screen bg-background text-foreground">
      <ActivityBar />
      <aside
        v-if="shell.drawerOpen"
        data-testid="drawer"
        class="shrink-0 overflow-y-auto border-r bg-sidebar text-sidebar-foreground"
        :style="{ width: `${shell.drawerWidth}px` }"
      >
        <RouterView name="drawer" />
      </aside>
      <DrawerResizer v-if="shell.drawerOpen" />
      <!-- `relative`, so it clips `sr-only` elements, which are absolute: otherwise they stretch the page past the window. -->
      <main class="relative min-w-0 flex-1 overflow-y-auto">
        <RouterView />
      </main>
    </div>
  </TooltipProvider>
</template>
