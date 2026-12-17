import { useEffect } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/**
 * Adds `is-suspended` to `<html>` while the launcher window is hidden or
 * minimized, and while the OS reports it unfocused for more than a moment.
 *
 * All main-window CSS animations and background polling check this flag, so a
 * minimized launcher stops repainting and stops waking the CPU while a game is
 * running.
 */
export function useSuspendedChrome(): void {
  useEffect(() => {
    const root = document.documentElement;

    const apply = (suspended: boolean) => {
      root.classList.toggle("is-suspended", suspended);
    };

    const onVisibility = () => apply(document.visibilityState !== "visible");
    document.addEventListener("visibilitychange", onVisibility);
    onVisibility();

    if (!isTauriRuntime()) {
      return () => document.removeEventListener("visibilitychange", onVisibility);
    }

    const win = getCurrentWindow();
    let disposed = false;
    let unlistenVisibility: (() => void) | undefined;
    let unlistenFocus: (() => void) | undefined;
    let minimizeTimer: number | undefined;

    void win
      .onFocusChanged(({ payload: focused }) => {
        if (disposed) return;
        window.clearTimeout(minimizeTimer);
        if (focused) {
          apply(false);
        } else {
          // Blur is not "suspended" by itself (the user may be alt-tabbing), but
          // a long unfocused stretch means no one is looking at the launcher.
          minimizeTimer = window.setTimeout(() => apply(true), 15_000);
        }
      })
      .then((unlisten) => {
        if (disposed) unlisten();
        else unlistenFocus = unlisten;
      });

    void win
      .onResized(() => {
        if (disposed) return;
        void win
          .isMinimized()
          .then((minimized) => {
            if (disposed) return;
            if (minimized) apply(true);
            else if (document.visibilityState === "visible") apply(false);
          })
          .catch(() => undefined);
      })
      .then((unlisten) => {
        if (disposed) unlisten();
        else unlistenVisibility = unlisten;
      });

    return () => {
      disposed = true;
      window.clearTimeout(minimizeTimer);
      document.removeEventListener("visibilitychange", onVisibility);
      unlistenVisibility?.();
      unlistenFocus?.();
    };
  }, []);
}
