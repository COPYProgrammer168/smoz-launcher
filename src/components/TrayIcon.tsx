import { useEffect } from "react";
import { load } from "@tauri-apps/plugin-store";

export default function TrayIcon() {
  useEffect(() => {
    loadStore();
  }, []);

  const loadStore = async () => {
    return await load("settings.json", { autoSave: true });
  };

  return null;
}