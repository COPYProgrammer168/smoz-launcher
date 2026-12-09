import { invoke } from "@tauri-apps/api/core";

export type GpuMode = "not_set" | "windows_default" | "power_saving" | "high_performance";

export interface GpuAdapter {
  name: string;
  vendor: string;
  vendorId: number;
  dedicatedVramMb: number;
  highPerformance: boolean;
  powerSaving: boolean;
}

export interface GpuPreferenceEntry {
  path: string;
  mode?: GpuMode;
  applied?: boolean;
  error?: string;
}

export const gpu = {
  list: () => invoke<GpuAdapter[]>("list_gpus"),
  get: (exePath: string) => invoke<GpuMode>("get_gpu_preference", { exePath }),
  set: (exePath: string, mode: GpuMode) =>
    invoke<void>("set_gpu_preference", { exePath, mode }),
  clear: (exePath: string) => invoke<void>("clear_gpu_preference", { exePath }),
  getBulk: (paths: string[]) =>
    invoke<GpuPreferenceEntry[]>("get_gpu_preferences_bulk", { paths }),
  setBulk: (paths: string[], mode: GpuMode, onlyIfNotSet: boolean) =>
    invoke<GpuPreferenceEntry[]>("set_gpu_preferences_bulk", {
      paths,
      mode,
      onlyIfNotSet,
    }),
  openWindowsSettings: () => invoke<void>("open_windows_graphics_settings"),
};

export function shortGpuName(name: string | undefined): string {
  if (!name) return "";
  return name
    .replace(/\(R\)|\(TM\)/gi, "")
    .replace(/NVIDIA\s+GeForce\s+/i, "")
    .replace(/AMD\s+Radeon\s+/i, "")
    .replace(/\s+/g, " ")
    .trim();
}

export function formatVram(mb: number): string {
  if (mb >= 1024) return `${(mb / 1024).toFixed(1)} GB`;
  return `${mb} MB`;
}

export function middleTruncate(text: string, max = 58): string {
  if (text.length <= max) return text;
  const tail = Math.ceil(max * 0.6);
  const head = max - tail - 1;
  return `${text.slice(0, head)}…${text.slice(-tail)}`;
}

export function modeGpuName(
  mode: GpuMode | undefined,
  adapters: GpuAdapter[],
): string | null {
  const high = adapters.find((adapter) => adapter.highPerformance) ?? adapters[0];
  const low = adapters.find((adapter) => adapter.powerSaving) ?? adapters[adapters.length - 1];
  if (mode === "high_performance") return shortGpuName(high?.name) || "High performance";
  if (mode === "power_saving") return shortGpuName(low?.name) || "Power saving";
  return null;
}

export function modeLabel(mode: GpuMode | undefined, adapters: GpuAdapter[]): string {
  if (mode === "high_performance") return modeGpuName(mode, adapters) ?? "High performance";
  if (mode === "power_saving") return modeGpuName(mode, adapters) ?? "Power saving";
  if (mode === "windows_default") return "Windows default";
  return "Not set";
}
