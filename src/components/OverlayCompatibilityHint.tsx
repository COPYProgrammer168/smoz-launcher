import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { AlertTriangle, X } from "lucide-react";
import { getOverlayStatus, type OverlayStatus } from "../lib/overlay";

export default function OverlayCompatibilityHint() {
  const [exclusive, setExclusive] = useState(false);
  const [dismissed, setDismissed] = useState(false);

  useEffect(() => {
    let cancelled = false;
    void getOverlayStatus()
      .then((status) => {
        if (!cancelled) setExclusive(status.exclusiveFullscreen);
      })
      .catch(() => {});
    let unlisten: (() => void) | undefined;
    void listen<OverlayStatus>("overlay-status", (event) => {
      if (!cancelled) setExclusive(event.payload.exclusiveFullscreen);
    })
      .then((cleanup) => {
        unlisten = cleanup;
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  if (!exclusive || dismissed) return null;

  return (
    <aside className="relative z-20 flex items-center gap-3 border-y border-amber-300/25 bg-amber-300/[0.07] px-5 py-2.5">
      <AlertTriangle size={15} className="shrink-0 text-amber-300" />
      <p className="flex-1 font-hud text-[11px] uppercase tracking-[0.13em] text-amber-100/85">
        Exclusive fullscreen detected. Use Borderless or Windowed mode to see the SMOZ overlay.
      </p>
      <button
        type="button"
        aria-label="Dismiss fullscreen hint"
        onClick={() => setDismissed(true)}
        className="text-amber-200/70 transition-colors hover:text-white"
      >
        <X size={14} />
      </button>
    </aside>
  );
}
