/**
 * Helpers for the in-game panel windows (Quick settings, Game Filter).
 *
 * The panel is the whole Tauri window; the glass card is inset from the edge
 * so the frame effects have room. These helpers keep every panel draggable,
 * inside the monitor work area, and remembered across sessions.
 */
import { useEffect, type RefObject } from "react";
import { currentMonitor, getCurrentWindow, PhysicalPosition } from "@tauri-apps/api/window";

const STORAGE_PREFIX = "smoz.panelPos.";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

interface SavedPosition {
  x: number;
  y: number;
}

function storageKey(label: string): string {
  return `${STORAGE_PREFIX}${label}`;
}

export function readSavedPosition(label: string): SavedPosition | null {
  try {
    const raw = window.localStorage.getItem(storageKey(label));
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<SavedPosition>;
    if (typeof parsed.x !== "number" || typeof parsed.y !== "number") return null;
    return { x: parsed.x, y: parsed.y };
  } catch {
    return null;
  }
}

function writeSavedPosition(label: string, position: SavedPosition): void {
  try {
    window.localStorage.setItem(storageKey(label), JSON.stringify(position));
  } catch {
    // Private mode / blocked storage: position memory is best-effort.
  }
}

async function clampToWorkArea(): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    const win = getCurrentWindow();
    const [monitor, size, position] = await Promise.all([
      currentMonitor(),
      win.outerSize(),
      win.outerPosition(),
    ]);
    if (!monitor) return;
    const area = monitor.workArea;
    const minX = area.position.x;
    const minY = area.position.y;
    const maxX = Math.max(minX, area.position.x + area.size.width - size.width);
    const maxY = Math.max(minY, area.position.y + area.size.height - size.height);
    const x = Math.min(Math.max(position.x, minX), maxX);
    const y = Math.min(Math.max(position.y, minY), maxY);
    if (x !== position.x || y !== position.y) {
      await win.setPosition(new PhysicalPosition(x, y));
    }
  } catch {
    // Window APIs can fail while the window is being shown; retried on the
    // next move/scale event.
  }
}

async function restoreSavedPosition(label: string): Promise<void> {
  if (!isTauriRuntime()) return;
  const saved = readSavedPosition(label);
  try {
    const win = getCurrentWindow();
    if (saved) {
      await win.setPosition(new PhysicalPosition(saved.x, saved.y));
    }
    await clampToWorkArea();
  } catch {
    // Ignore: Rust already placed the panel at its default position.
  }
}

/**
 * Wires a panel header to window dragging and remembers the window position.
 *
 * - Dragging uses the OS move loop, so it stays smooth at every DPI scale.
 * - After the drag settles the window is clamped into the monitor work area.
 * - DPI / monitor changes re-clamp without moving the panel off-screen.
 */
export function usePanelWindow(label: string, headerRef: RefObject<HTMLElement | null>): void {
  useEffect(() => {
    if (!isTauriRuntime()) return;
    const win = getCurrentWindow();
    let disposed = false;
    let saveTimer: number | undefined;
    let settleTimer: number | undefined;
    const cleanups: Array<() => void> = [];

    const header = headerRef.current;
    const onPointerDown = (event: PointerEvent) => {
      if (event.button !== 0) return;
      const target = event.target as HTMLElement | null;
      if (target?.closest("button, input, select, a, [role='radio']")) return;
      event.preventDefault();
      void win.startDragging();
    };
    header?.addEventListener("pointerdown", onPointerDown);
    if (header) cleanups.push(() => header.removeEventListener("pointerdown", onPointerDown));

    void win
      .onMoved(() => {
        if (disposed) return;
        window.clearTimeout(saveTimer);
        window.clearTimeout(settleTimer);
        saveTimer = window.setTimeout(() => {
          void win
            .outerPosition()
            .then((position) => writeSavedPosition(label, { x: position.x, y: position.y }))
            .catch(() => undefined);
        }, 250);
        settleTimer = window.setTimeout(() => {
          void clampToWorkArea();
        }, 500);
      })
      .then((unlisten) => {
        if (disposed) unlisten();
        else cleanups.push(unlisten);
      });

    void win
      .onScaleChanged(() => {
        void clampToWorkArea();
      })
      .then((unlisten) => {
        if (disposed) unlisten();
        else cleanups.push(unlisten);
      });

    void restoreSavedPosition(label);

    return () => {
      disposed = true;
      window.clearTimeout(saveTimer);
      window.clearTimeout(settleTimer);
      for (const cleanup of cleanups) cleanup();
    };
  }, [label, headerRef]);
}
