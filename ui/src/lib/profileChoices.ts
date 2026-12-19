import { ref } from "vue";
import { invoke } from "@tauri-apps/api/core";

/** A saved agent profile to choose from. */
export type ProfileChoice = { id: number; name: string };

/** The saved agent profiles, and which one each account uses. Empty until `load`. */
export function useProfileChoices() {
  const profiles = ref<ProfileChoice[]>([]);
  const byHost = ref(new Map<string, number>());

  /** Rejects if either can't be read, keeping what was there. */
  async function load() {
    const [saved, assigned] = await Promise.all([
      invoke<ProfileChoice[]>("list_agent_profiles"),
      invoke<Array<{ host: string; profile_id: number }>>("list_account_profiles"),
    ]);
    byHost.value = new Map(assigned.map((a) => [a.host, a.profile_id]));
    profiles.value = saved;
  }

  /** The id of the profile the account on `host` uses, or null for none. */
  function accountProfile(host: string): number | null {
    return byHost.value.get(host) ?? null;
  }

  return { profiles, load, accountProfile };
}
