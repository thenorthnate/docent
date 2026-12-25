<script setup lang="ts">
import { ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { messageOf } from "@/lib/ipc";
import { loadCodeLanguages, renderMarkdown } from "@/lib/markdown";

const props = defineProps<{ source: string }>();

const html = ref("");
const linkError = ref<string | null>(null);
/** Counts clicks and new sources, so a slow failure never shows after either. */
let latest = 0;

/**
 * Renders at once, with code blocks plain until their grammars load, then
 * again once they have. The second render reads the source as it is then, so
 * a grammar that finishes after the source changed never brings back old text.
 */
watch(
  () => props.source,
  (source) => {
    html.value = renderMarkdown(source);
    linkError.value = null;
    latest++;
    void loadCodeLanguages(source).then((loaded) => {
      if (loaded) html.value = renderMarkdown(props.source);
    });
  },
  { immediate: true },
);

/**
 * A link would navigate the app's own window away from Docent, so the click
 * never goes through. The core opens it in the browser instead, and decides
 * whether it may: the URL is hostile (PLAN §5.6).
 */
async function openLink(event: MouseEvent) {
  const link = (event.target as Element | null)?.closest("a");
  if (!link) return;
  event.preventDefault();
  linkError.value = null;
  const current = ++latest;
  try {
    // The attribute, not `link.href`, which resolves a relative link against the app's own address.
    await invoke("open_link", { link: link.getAttribute("href") ?? "" });
  } catch (err) {
    if (current === latest) linkError.value = messageOf(err);
  }
}

/** Each link's URL as its tooltip, once rendered. */
function titleLinks(el: Element | null) {
  el?.querySelectorAll("a[href]").forEach((a) => a.setAttribute("title", a.getAttribute("href") ?? ""));
}
</script>

<template>
  <div>
    <!-- The only v-html for forge content: renderMarkdown escapes raw HTML (see lib/markdown.ts). -->
    <!-- eslint-disable vue/no-v-html -->
    <div
      :ref="(el) => titleLinks(el as Element | null)"
      class="markdown text-sm break-words"
      @click="openLink"
      v-html="html"
    />
    <!-- eslint-enable vue/no-v-html -->
    <p
      v-if="linkError"
      role="alert"
      class="mt-2 text-sm text-destructive"
    >
      {{ linkError }}
    </p>
  </div>
</template>
