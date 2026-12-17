import { invoke } from "@tauri-apps/api/core";

export type FilterPreset =
  | "default"
  | "vivid"
  | "fps"
  | "night"
  | "warm"
  | "cinematic"
  | "custom";

export type FilterEngine = "off" | "magnifier" | "display_lut";

export interface FilterSettings {
  enabled: boolean;
  preset: FilterPreset;
  brightness: number;
  contrast: number;
  saturation: number;
  gamma: number;
  temperature: number;
  tint: number;
}

export interface FilterState {
  settings: FilterSettings;
  active: boolean;
  engine: FilterEngine;
  message: string | null;
}

export type FilterSliderKey =
  | "brightness"
  | "contrast"
  | "saturation"
  | "gamma"
  | "temperature"
  | "tint";

export const FILTER_PRESETS: Record<
  Exclude<FilterPreset, "custom">,
  { label: string; values: Omit<FilterSettings, "enabled" | "preset"> }
> = {
  default: {
    label: "Default",
    values: { brightness: 0, contrast: 100, saturation: 100, gamma: 100, temperature: 0, tint: 0 },
  },
  vivid: {
    label: "Vivid",
    values: { brightness: 0, contrast: 108, saturation: 135, gamma: 102, temperature: 6, tint: 0 },
  },
  fps: {
    label: "FPS",
    values: { brightness: 6, contrast: 112, saturation: 115, gamma: 110, temperature: 0, tint: 0 },
  },
  night: {
    label: "Night",
    values: { brightness: 10, contrast: 96, saturation: 90, gamma: 118, temperature: -18, tint: 0 },
  },
  warm: {
    label: "Warm",
    values: { brightness: 0, contrast: 104, saturation: 108, gamma: 102, temperature: 22, tint: 4 },
  },
  cinematic: {
    label: "Cinematic",
    values: { brightness: 0, contrast: 112, saturation: 104, gamma: 96, temperature: 8, tint: -4 },
  },
};

export const FILTER_NEUTRAL: FilterSettings = {
  enabled: true,
  preset: "default",
  ...FILTER_PRESETS.default.values,
};

export function isFilterNeutral(settings: FilterSettings): boolean {
  return (
    settings.brightness === 0 &&
    settings.contrast === 100 &&
    settings.saturation === 100 &&
    settings.gamma === 100 &&
    settings.temperature === 0 &&
    settings.tint === 0
  );
}

export function filterSettingsEqual(a: FilterSettings, b: FilterSettings): boolean {
  return (
    a.preset === b.preset &&
    a.brightness === b.brightness &&
    a.contrast === b.contrast &&
    a.saturation === b.saturation &&
    a.gamma === b.gamma &&
    a.temperature === b.temperature &&
    a.tint === b.tint
  );
}

export function presetSettings(preset: Exclude<FilterPreset, "custom">): FilterSettings {
  return {
    enabled: true,
    preset,
    ...FILTER_PRESETS[preset].values,
  };
}

export async function getFilterState(): Promise<FilterState> {
  return invoke<FilterState>("get_filter_state");
}

export async function setFilterSettings(settings: FilterSettings): Promise<FilterState> {
  return invoke<FilterState>("set_filter_settings", { settings });
}

export async function resetFilterSettings(): Promise<FilterState> {
  return invoke<FilterState>("reset_filter_settings");
}

export async function setFilterPanelOpen(open: boolean): Promise<void> {
  return invoke("set_filter_panel_open", { open });
}
