import AccountsSection from "@/components/AccountsSection.vue";
import AgentsSettings from "@/components/AgentsSettings.vue";
import AppearanceSection from "@/components/AppearanceSection.vue";
import DataStorageSettings from "@/components/DataStorageSettings.vue";
import RepositoriesSection from "@/components/RepositoriesSection.vue";

/** Settings' drawer tabs, in drawer order. Each is a nested route under `/settings`. */
export const settingsTabs = [
  { name: "settings-accounts", path: "accounts", label: "Accounts", component: AccountsSection },
  { name: "settings-repositories", path: "repositories", label: "Repositories", component: RepositoriesSection },
  { name: "settings-agents", path: "agents", label: "Agent profiles", component: AgentsSettings },
  { name: "settings-appearance", path: "appearance", label: "Appearance", component: AppearanceSection },
  { name: "settings-data", path: "data", label: "Data & storage", component: DataStorageSettings },
] as const;
