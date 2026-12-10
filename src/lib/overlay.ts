import { invoke } from "@tauri-apps/api/core";

export type OverlayAnchor =
  | "top_left"
  | "top_center"
  | "top_right"
  | "center_left"
  | "center"
  | "center_right"
  | "bottom_left"
  | "bottom_center"
  | "bottom_right";

export interface OverlaySettings {
  enabled: boolean;
  autoShow: boolean;
  hotkey: string;
  layoutHotkey: string;
  anchor: OverlayAnchor;
  offsetX: number;
  offsetY: number;
}

export interface OverlayStatus {
  settings: OverlaySettings;
  visible: boolean;
  gameRunning: boolean;
  gameWindowFound: boolean;
  exclusiveFullscreen: boolean;
  hotkeyError: string | null;
  layoutHotkeyError: string | null;
  contentWidth: number;
  contentHeight: number;
}

export async function getOverlayStatus(): Promise<OverlayStatus> {
  return invoke<OverlayStatus>("get_overlay_status");
}

export async function setOverlaySettings(settings: OverlaySettings): Promise<OverlayStatus> {
  return invoke<OverlayStatus>("set_overlay_settings", { settings });
}
