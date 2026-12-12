import { useState } from "react";
import { Image as ImageIcon, RefreshCw, X } from "lucide-react";
import GlowButton from "./GlowButton";
import GlassCard from "./GlassCard";
import HudFrame from "./HudFrame";
import { pickApplication } from "../lib/dialog";
import { artUrl, initials } from "../lib/format";
import { db, type WorkApp } from "../lib/db";

const field = "ui-input h-9 w-full";
const label = "font-hud text-[12px] uppercase tracking-[0.24em] text-hud-muted";

interface AppModalProps {
  app: WorkApp | null;
  onClose: () => void;
  onSaved: (app: WorkApp) => void;
}

function nameFromPath(path: string): string {
  return path
    .split(/[\\/]/)
    .pop()!
    .replace(/\.exe$/i, "")
    .replace(/[_-]+/g, " ")
    .trim();
}

export default function AppModal({ app, onClose, onSaved }: AppModalProps) {
  const [name, setName] = useState(app?.name ?? "");
  const [exePath, setExePath] = useState(app?.exePath ?? "");
  const [args, setArgs] = useState(app?.args ?? "");
  const [iconPath, setIconPath] = useState<string | null>(app?.iconPath ?? null);
  const [iconBusy, setIconBusy] = useState(false);
  const [iconMessage, setIconMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const fail = (value: unknown) =>
    setError(value instanceof Error ? value.message : String(value));

  const loadIcon = async (path: string) => {
    setIconBusy(true);
    setIconMessage(null);
    try {
      setIconPath(await db.extractAppIcon(path));
    } catch {
      setIconPath(null);
      setIconMessage("No icon could be read from this app. A letter tile will be used.");
    } finally {
      setIconBusy(false);
    }
  };

  const chooseExe = async () => {
    try {
      const path = await pickApplication();
      if (!path) return;
      setExePath(path);
      if (!name.trim()) setName(nameFromPath(path));
      setError(null);
      await loadIcon(path);
    } catch (value) {
      fail(value);
    }
  };

  const save = async () => {
    if (!name.trim() || !exePath.trim()) {
      setError("An app name and executable are required.");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const input = {
        name: name.trim(),
        exePath: exePath.trim(),
        args,
        iconPath,
      };
      const saved = app ? await db.updateApp(app.id, input) : await db.createApp(input);
      onSaved(saved);
    } catch (value) {
      fail(value);
    } finally {
      setBusy(false);
    }
  };

  const icon = artUrl(iconPath);

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-6 backdrop-blur-sm">
      <HudFrame label={app ? "app // edit" : "app // new"} accent="violet" className="w-full max-w-xl">
        <GlassCard className="max-h-[86vh] overflow-y-auto p-6">
          <div className="flex items-start justify-between">
            <div>
              <h2 className="font-display text-xl tracking-[0.1em] text-white">
                {app ? "Edit App" : "Add App"}
              </h2>
              <p className="mt-1 font-hud text-[12px] uppercase tracking-[0.2em] text-hud-muted">
                A launch shortcut outside the game library
              </p>
            </div>
            <button
              type="button"
              onClick={onClose}
              aria-label="Close"
              className="grid h-8 w-8 place-items-center rounded-[8px] border border-[color:var(--border-gold)] text-hud-muted transition hover:border-[color:var(--accent-soft)]/50 hover:text-white"
            >
              <X size={15} />
            </button>
          </div>

          <div className="mt-6 space-y-4">
            <div>
              <p className={label}>Executable</p>
              <div className="mt-2 flex gap-2">
                <input className={field} readOnly value={exePath} placeholder="No application selected" />
                <GlowButton size="sm" onClick={() => void chooseExe()}>
                  Browse
                </GlowButton>
              </div>
            </div>

            <div className="grid grid-cols-2 gap-4">
              <div>
                <p className={label}>Name</p>
                <input
                  className={`${field} mt-2`}
                  value={name}
                  onChange={(event) => setName(event.target.value)}
                  placeholder="App name"
                />
              </div>
              <div>
                <p className={label}>Arguments (optional)</p>
                <input
                  className={`${field} mt-2`}
                  value={args}
                  onChange={(event) => setArgs(event.target.value)}
                  placeholder="--new-window"
                />
              </div>
            </div>

            <div className="flex items-center gap-4 rounded-[8px] border border-[color:var(--border-gold)] p-3">
              <div className="grid h-16 w-16 shrink-0 place-items-center overflow-hidden rounded-[10px] border border-[color:var(--border-gold)] bg-white/[0.04]">
                {icon ? (
                  <img src={icon} alt="" className="h-full w-full object-contain p-1.5" />
                ) : (
                  <span className="font-display text-lg tracking-[0.1em] text-[color:var(--accent-soft)]/60">
                    {initials(name || "App") || <ImageIcon size={20} />}
                  </span>
                )}
              </div>
              <div className="min-w-0 flex-1">
                <p className={label}>Icon</p>
                <p className="mt-1 text-xs leading-relaxed text-hud-muted">
                  Read automatically from the executable. Apps without an icon use a letter tile.
                </p>
                {iconMessage && (
                  <p className="mt-1 font-hud text-[11px] tracking-[0.04em] text-amber-200/80">
                    {iconMessage}
                  </p>
                )}
              </div>
              <GlowButton
                variant="ghost"
                size="sm"
                icon={<RefreshCw size={13} />}
                disabled={!exePath.trim() || iconBusy}
                onClick={() => void loadIcon(exePath.trim())}
              >
                {iconBusy ? "Reading..." : "Refresh"}
              </GlowButton>
            </div>
          </div>

          {error && (
            <p className="mt-4 border-l-2 border-red-500/60 pl-3 font-hud text-[12px] text-red-300">
              {error}
            </p>
          )}

          <div className="mt-6 flex justify-end gap-3">
            <GlowButton variant="ghost" size="sm" onClick={onClose}>
              Cancel
            </GlowButton>
            <GlowButton size="sm" disabled={busy || iconBusy} onClick={() => void save()}>
              {busy ? "Saving..." : app ? "Save changes" : "Add app"}
            </GlowButton>
          </div>
        </GlassCard>
      </HudFrame>
    </div>
  );
}
