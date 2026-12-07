import { load, type Store } from "@tauri-apps/plugin-store";

let pending: Promise<Store> | null = null;

function settingsStore(): Promise<Store> {
  pending ??= load("settings.json", { autoSave: true });
  return pending;
}

export async function getApiKey(): Promise<string> {
  const store = await settingsStore();
  return (await store.get<string>("steamGridApiKey")) ?? "";
}

export async function setApiKey(value: string): Promise<void> {
  const store = await settingsStore();
  await store.set("steamGridApiKey", value.trim());
  await store.save();
}
