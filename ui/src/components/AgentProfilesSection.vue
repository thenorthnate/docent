<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import { messageOf } from "@/lib/ipc";

type EnvVar = { name: string; value: string };
/** How to launch an agent. `command` is a name on the `PATH` or a full path. */
type Profile = { name: string; command: string; args: string[]; env: EnvVar[] };
/** A saved profile. `agent` is the known agent it starts; null can't run yet. */
type SavedProfile = Profile & { id: number; agent: string | null };
/** An agent Docent can run. `foundAt` is null when it isn't on the `PATH`. */
type DetectedAgent = { agent: string; foundAt: string | null; install: string; profile: Profile };

const profiles = ref<SavedProfile[]>([]);
/** Null until the login shell's `PATH` has been searched. */
const detected = ref<DetectedAgent[] | null>(null);
/** The open form, or null. `id` is null for a new profile. */
const form = ref<{ id: number | null; name: string; command: string; args: string; env: string } | null>(null);
/** True while a change is being saved, so it can't be sent twice. */
const saving = ref(false);
const error = ref<string | null>(null);
/** The profile whose agent is being test launched, if any. */
const testing = ref<number | null>(null);
/** How the last test launch went. Gone once a profile changes. */
const launched = ref<{ id: number; works: boolean; text: string } | null>(null);

/** A profile that is in use, and what by, while the user is asked whether to delete it. */
const deleting = ref<{ id: number; uses: string[] } | null>(null);

/** Found agents that no profile starts yet. */
const offers = computed(() =>
  (detected.value ?? []).filter((a) => a.foundAt && !profiles.value.some((p) => p.agent === a.agent)),
);
/** Agents not on the `PATH`, unless a profile starts one by its full path. */
const missing = computed(() =>
  (detected.value ?? []).filter(
    (a) => !a.foundAt && !profiles.value.some((p) => p.agent === a.agent && p.command !== a.profile.command),
  ),
);

async function refresh() {
  try {
    profiles.value = await invoke<SavedProfile[]>("list_agent_profiles");
  } catch (err) {
    error.value = messageOf(err);
  }
}

/** Runs `change`, then lists the profiles again. False if the change failed. */
async function apply(change: () => Promise<unknown>): Promise<boolean> {
  saving.value = true;
  error.value = null;
  launched.value = null;
  deleting.value = null;
  try {
    await change();
    await refresh();
    return true;
  } catch (err) {
    error.value = messageOf(err);
    return false;
  } finally {
    saving.value = false;
  }
}

function add(profile: Profile) {
  return apply(() => invoke("create_agent_profile", { profile }));
}

/** Saves a found agent's profile, or opens it in the form if it was refused. */
async function addOffer(profile: Profile) {
  if ((await add(profile)) || form.value) return;
  const refused = error.value;
  openForm(profile);
  error.value = refused;
}

async function remove(id: number) {
  if ((await apply(() => invoke("delete_agent_profile", { id }))) && form.value?.id === id) form.value = null;
}

/** Deletes a profile, asking first if an account or repo uses it. */
async function askToRemove(id: number) {
  saving.value = true;
  error.value = null;
  deleting.value = null;
  try {
    const { accounts, repos } = await invoke<{ accounts: string[]; repos: string[] }>("agent_profile_uses", { id });
    const uses = [...accounts.map((host) => `${host} (account)`), ...repos];
    if (uses.length) deleting.value = { id, uses };
    else await remove(id);
  } catch (err) {
    error.value = messageOf(err);
  } finally {
    saving.value = false;
  }
}

/** Starts a profile's agent to see if it answers. The core stops it again. */
async function testLaunch(id: number) {
  testing.value = id;
  launched.value = null;
  try {
    const agent = await invoke<{ name: string; version: string } | null>("test_agent_profile", { id });
    const text = agent ? `It works: ${agent.name} ${agent.version}` : "It works. The agent didn't give its name.";
    launched.value = { id, works: true, text };
  } catch (err) {
    launched.value = { id, works: false, text: messageOf(err) };
  } finally {
    testing.value = null;
  }
}

function openForm(from?: Profile & { id?: number }) {
  error.value = null;
  form.value = {
    id: from?.id ?? null,
    name: from?.name ?? "",
    command: from?.command ?? "",
    args: from?.args.join("\n") ?? "",
    env: from?.env.map((v) => `${v.name}=${v.value}`).join("\n") ?? "",
  };
}

/** The lines of `text` that have something on them. */
function lines(text: string) {
  return text.split("\n").filter((line) => line.trim());
}

async function save() {
  if (!form.value) return;
  const { id, name, command, args, env } = form.value;
  const malformed = lines(env).find((line) => !line.includes("="));
  if (malformed) {
    error.value = `Write each variable as NAME=value. "${malformed.trim()}" has no =.`;
    return;
  }
  const profile: Profile = {
    name,
    command,
    args: lines(args),
    env: lines(env).map((line) => {
      const at = line.indexOf("=");
      return { name: line.slice(0, at).trim(), value: line.slice(at + 1) };
    }),
  };
  const saved = id === null ? await add(profile) : await apply(() => invoke("update_agent_profile", { id, profile }));
  if (saved) form.value = null;
}

onMounted(() => {
  void refresh();
  // Separate, since asking the login shell for its `PATH` can take seconds.
  invoke<DetectedAgent[]>("detect_agents")
    .then((agents) => (detected.value = agents))
    .catch((err) => {
      detected.value = [];
      error.value = messageOf(err);
    });
});
</script>

<template>
  <section
    aria-labelledby="agent-profiles-heading"
    class="space-y-3"
  >
    <h2
      id="agent-profiles-heading"
      class="text-base font-semibold"
    >
      Agent profiles
    </h2>
    <p class="text-sm text-muted-foreground">
      A profile says how to launch a coding agent over ACP. Docent never installs an agent.
      Only Claude Code and Kiro will run for now; you can save profiles for others.
      Choose which one an account or a repo uses under Accounts and Repositories.
    </p>
    <ul
      v-if="profiles.length"
      class="divide-y rounded-lg border text-sm"
    >
      <li
        v-for="p in profiles"
        :key="p.id"
        data-testid="profile"
        class="space-y-1 px-3 py-2"
      >
        <div class="flex items-center justify-between gap-1">
          <span class="truncate font-medium">{{ p.name }}</span>
          <span class="flex shrink-0 gap-1">
            <Button
              v-if="p.agent"
              variant="ghost"
              size="xs"
              :aria-label="`Test launch ${p.name}`"
              :disabled="saving || testing !== null || form !== null"
              @click="testLaunch(p.id)"
            >
              {{ testing === p.id ? "Testing…" : "Test launch" }}
            </Button>
            <Button
              variant="ghost"
              size="xs"
              :aria-label="`Edit ${p.name}`"
              :disabled="saving || form !== null || testing === p.id"
              @click="openForm(p)"
            >
              Edit
            </Button>
            <Button
              variant="ghost"
              size="xs"
              :aria-label="`Delete ${p.name}`"
              :disabled="saving || testing === p.id"
              @click="askToRemove(p.id)"
            >
              Delete
            </Button>
          </span>
        </div>
        <p class="break-all font-mono text-xs text-muted-foreground">
          {{ [p.command, ...p.args].join(" ") }}
        </p>
        <p
          v-if="!p.agent"
          class="text-xs text-muted-foreground"
        >
          Docent can't run this agent yet.
        </p>
        <p
          v-if="launched?.id === p.id"
          data-testid="launch-result"
          :role="launched.works ? 'status' : 'alert'"
          class="break-words text-xs"
          :class="launched.works ? 'text-muted-foreground' : 'text-destructive'"
        >
          {{ launched.text }}
        </p>
        <div
          v-if="deleting?.id === p.id"
          data-testid="delete-warning"
          role="alert"
          class="space-y-1.5 rounded-md border border-destructive/40 p-2 text-xs"
        >
          <p>{{ p.name }} is in use. Deleting it also clears it from:</p>
          <ul class="list-disc pl-4">
            <li
              v-for="use in deleting.uses"
              :key="use"
              class="break-all"
            >
              {{ use }}
            </li>
          </ul>
          <p class="text-muted-foreground">
            A repo then uses its account's profile. With neither, no agent runs until you choose one.
          </p>
          <div class="flex justify-end gap-1">
            <Button
              variant="ghost"
              size="xs"
              :disabled="saving"
              @click="deleting = null"
            >
              Keep it
            </Button>
            <Button
              variant="destructive"
              size="xs"
              :disabled="saving || testing === p.id"
              @click="remove(p.id)"
            >
              Delete anyway
            </Button>
          </div>
        </div>
      </li>
    </ul>
    <ul
      v-if="offers.length || missing.length"
      aria-label="Agents Docent can run"
      class="divide-y rounded-lg border border-dashed text-sm"
    >
      <li
        v-for="a in offers"
        :key="a.agent"
        data-testid="found-agent"
        class="flex items-center justify-between gap-2 px-3 py-2"
      >
        <span class="min-w-0">
          <span class="font-medium">{{ a.profile.name }}</span>
          <span class="block break-all text-xs text-muted-foreground">Found at {{ a.foundAt }}</span>
        </span>
        <Button
          variant="outline"
          size="xs"
          :aria-label="`Add ${a.profile.name}`"
          :disabled="saving"
          @click="addOffer(a.profile)"
        >
          Add
        </Button>
      </li>
      <li
        v-for="a in missing"
        :key="a.agent"
        data-testid="missing-agent"
        class="px-3 py-2"
      >
        <span class="font-medium">{{ a.profile.name }}</span>
        <span class="block text-xs text-muted-foreground">
          <code>{{ a.profile.command }}</code> wasn't found on your PATH. To install it:
        </span>
        <span class="block select-all break-all font-mono text-xs">{{ a.install }}</span>
      </li>
    </ul>
    <p
      v-else-if="detected === null"
      class="text-sm text-muted-foreground"
    >
      Looking for agents…
    </p>
    <form
      v-if="form"
      class="space-y-3 rounded-lg border p-3 text-sm"
      @submit.prevent="save"
    >
      <label class="block space-y-1">
        <span class="font-medium">Name</span>
        <input
          v-model="form.name"
          name="name"
          type="text"
          autocomplete="off"
          class="h-8 w-full rounded-lg border bg-background px-2.5"
        >
      </label>
      <label class="block space-y-1">
        <span class="font-medium">Command</span>
        <input
          v-model="form.command"
          name="command"
          type="text"
          autocomplete="off"
          spellcheck="false"
          placeholder="A name on your PATH, or a full path"
          class="h-8 w-full rounded-lg border bg-background px-2.5 font-mono"
        >
      </label>
      <label class="block space-y-1">
        <span class="font-medium">Arguments, one per line</span>
        <textarea
          v-model="form.args"
          name="args"
          rows="2"
          spellcheck="false"
          class="w-full resize-y rounded-lg border bg-background px-2.5 py-1.5 font-mono"
        />
      </label>
      <div class="space-y-1">
        <label class="block space-y-1">
          <span class="font-medium">Environment, one NAME=value per line</span>
          <textarea
            v-model="form.env"
            name="env"
            rows="2"
            spellcheck="false"
            aria-describedby="agent-env-warning"
            class="w-full resize-y rounded-lg border bg-background px-2.5 py-1.5 font-mono"
          />
        </label>
        <p
          id="agent-env-warning"
          class="text-xs text-muted-foreground"
        >
          These values are stored unencrypted on this machine. Don't put secrets here, such as API keys or tokens.
        </p>
      </div>
      <div class="flex justify-end gap-2">
        <Button
          type="button"
          variant="ghost"
          size="sm"
          :disabled="saving"
          @click="form = null"
        >
          Cancel
        </Button>
        <Button
          type="submit"
          size="sm"
          :disabled="saving || !form.name.trim() || !form.command.trim()"
        >
          Save
        </Button>
      </div>
    </form>
    <Button
      v-else
      variant="outline"
      size="sm"
      @click="openForm()"
    >
      Add profile
    </Button>
    <p
      v-if="error"
      role="alert"
      class="text-sm text-destructive"
    >
      {{ error }}
    </p>
  </section>
</template>
