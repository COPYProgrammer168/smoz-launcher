import { getCurrentWindow, type Window } from "@tauri-apps/api/window";

const appWindow: Window | null =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window
    ? getCurrentWindow()
    : null;

export const isDesktop = appWindow !== null;

export const windowControls = {
  minimize: () => appWindow?.minimize(),
  toggleMaximize: () => appWindow?.toggleMaximize(),
  close: () => appWindow?.close(),
  isMaximized: async () => (await appWindow?.isMaximized()) ?? false,
  onResized: async (handler: () => void) => appWindow?.onResized(handler),
};
