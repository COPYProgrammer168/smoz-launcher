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

export type VoicePreset = "natural" | "deep" | "bright" | "radio" | "robot";

export interface VoiceSettings {
  deviceId: string;
  noiseSuppression: boolean;
  echoCancellation: boolean;
  autoGain: boolean;
  monitor: boolean;
  preset: VoicePreset;
  noiseLevel: number;
  voiceLevel: number;
}

export const DEFAULT_VOICE_SETTINGS: VoiceSettings = {
  deviceId: "",
  noiseSuppression: true,
  echoCancellation: true,
  autoGain: true,
  monitor: false,
  preset: "natural",
  noiseLevel: 35,
  voiceLevel: 80,
};

export async function getVoiceSettings(): Promise<VoiceSettings> {
  const store = await settingsStore();
  const value = await store.get<Partial<VoiceSettings>>("voiceSettings");
  if (!value) return DEFAULT_VOICE_SETTINGS;
  const processingVersion = await store.get<number>("voiceProcessingVersion");
  const preset = value.preset;
  return {
    deviceId: typeof value.deviceId === "string" ? value.deviceId : "",
    noiseSuppression: typeof value.noiseSuppression === "boolean" ? value.noiseSuppression : true,
    echoCancellation: typeof value.echoCancellation === "boolean" ? value.echoCancellation : true,
    autoGain: typeof value.autoGain === "boolean" ? value.autoGain : true,
    monitor: typeof value.monitor === "boolean" ? value.monitor : false,
    preset: preset === "deep" || preset === "bright" || preset === "radio" || preset === "robot" ? preset : "natural",
    noiseLevel:
      processingVersion === 1 && typeof value.noiseLevel === "number"
        ? Math.max(0, Math.min(100, value.noiseLevel))
        : DEFAULT_VOICE_SETTINGS.noiseLevel,
    voiceLevel:
      typeof value.voiceLevel === "number" ? Math.max(50, Math.min(160, value.voiceLevel)) : 80,
  };
}

export async function setVoiceSettings(value: VoiceSettings): Promise<void> {
  const store = await settingsStore();
  await store.set("voiceSettings", value);
  await store.set("voiceProcessingVersion", 1);
  await store.save();
}
