<script setup lang="ts">
import { useRoute } from "vue-router";
import ChangedFiles from "@/components/ChangedFiles.vue";
import OpenReviews from "@/components/OpenReviews.vue";

const route = useRoute();
</script>

<template>
  <div class="space-y-3 p-3">
    <h2 class="text-sm font-semibold">
      Review
    </h2>
    <OpenReviews />
    <ChangedFiles v-if="route.name === 'review-pr'" />
  </div>
</template>
