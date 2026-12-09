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

export type LaunchEffect = "full" | "low" | "reduced" | "off";

const DEFAULT_LAUNCH_EFFECT: LaunchEffect = "full";
const DEFAULT_LAUNCH_SOUND = true;

export async function getLaunchEffect(): Promise<LaunchEffect> {
  const store = await settingsStore();
  const value = await store.get<string>("launchEffect");
  return value === "low" || value === "reduced" || value === "off" ? value : DEFAULT_LAUNCH_EFFECT;
}

export async function setLaunchEffect(value: LaunchEffect): Promise<void> {
  const store = await settingsStore();
  await store.set("launchEffect", value);
  await store.save();
}

export async function getLaunchSound(): Promise<boolean> {
  const store = await settingsStore();
  const value = await store.get<boolean>("launchSound");
  return typeof value === "boolean" ? value : DEFAULT_LAUNCH_SOUND;
}

export async function setLaunchSound(value: boolean): Promise<void> {
  const store = await settingsStore();
  await store.set("launchSound", value);
  await store.save();
}

export type GpuDefaultMode = "high_performance" | "power_saving" | "windows_default";

export interface GpuDefaults {
  mode: GpuDefaultMode;
  autoApply: boolean;
}

const DEFAULT_GPU_MODE: GpuDefaultMode = "high_performance";

export async function getGpuDefaults(): Promise<GpuDefaults> {
  const store = await settingsStore();
  const mode = await store.get<string>("defaultGpuMode");
  const autoApply = await store.get<boolean>("autoApplyDefaultGpu");
  return {
    mode:
      mode === "power_saving" || mode === "windows_default" ? mode : DEFAULT_GPU_MODE,
    autoApply: typeof autoApply === "boolean" ? autoApply : true,
  };
}

export async function setGpuDefaults(value: GpuDefaults): Promise<void> {
  const store = await settingsStore();
  await store.set("defaultGpuMode", value.mode);
  await store.set("autoApplyDefaultGpu", value.autoApply);
  await store.save();
}
