import { useEffect, useState } from "react";
import { Download, X } from "lucide-react";
import { db, type UpdateInfo } from "../lib/db";
import GlowButton from "./GlowButton";

export default function UpdateBanner() {
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const [dismissed, setDismissed] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    const timer = setTimeout(() => {
      db.checkForUpdates()
        .then((result) => {
          if (!cancelled) setUpdate(result);
        })
        .catch(() => {});
    }, 4000);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, []);

  if (!update || dismissed) {
    return null;
  }

  const install = async () => {
    if (!window.confirm("Download and install the update? SMOZ Launcher will restart.")) {
      return;
    }
    setInstalling(true);
    setMessage("Downloading update...");
    try {
      setMessage(await db.installUpdate());
    } catch (error) {
      setMessage(String(error));
      setInstalling(false);
    }
  };

  return (
    <aside className="glass-panel fixed bottom-6 right-6 z-50 w-80 rounded-[12px] p-4">
      <div className="flex items-start justify-between gap-3">
        <div>
          <p className="font-hud text-[12px] uppercase tracking-[0.3em] text-[color:var(--accent-soft)]">
            Update ready
          </p>
          <p className="mt-1 font-display text-lg tracking-[0.08em] text-white">
            v{update.version}
          </p>
        </div>
        <button
          type="button"
          aria-label="Dismiss update"
          onClick={() => setDismissed(true)}
          className="text-hud-muted transition-colors hover:text-white"
        >
          <X size={15} />
        </button>
      </div>
      {update.body && (
        <p className="mt-2 line-clamp-3 text-xs leading-relaxed text-hud-muted">{update.body}</p>
      )}
      {message && (
        <p className="mt-2 break-words font-hud text-[12px] uppercase tracking-[0.12em] text-hud-muted">
          {message}
        </p>
      )}
      <div className="mt-3 flex gap-2">
        <GlowButton size="sm" icon={<Download size={13} />} disabled={installing} onClick={() => void install()}>
          {installing ? "Installing..." : "Install update"}
        </GlowButton>
        <GlowButton size="sm" variant="ghost" onClick={() => setDismissed(true)}>
          Later
        </GlowButton>
      </div>
    </aside>
  );
}
