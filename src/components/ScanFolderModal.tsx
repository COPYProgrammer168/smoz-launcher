import { useState } from "react";
import { Check, FolderOpen, Loader2, X } from "lucide-react";
import GlassCard from "./GlassCard";
import GlowButton from "./GlowButton";
import HudFrame from "./HudFrame";
import { pickFolder } from "../lib/dialog";
import { db, type ScannedExe } from "../lib/db";
import { cn } from "../lib/cn";

interface ScanFolderModalProps {
  onClose: () => void;
  onImported: (count: number) => void;
}

export default function ScanFolderModal({ onClose, onImported }: ScanFolderModalProps) {
  const [folder, setFolder] = useState<string | null>(null);
  const [entries, setEntries] = useState<ScannedExe[]>([]);
  const [existing, setExisting] = useState<Set<string>>(new Set());
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [scanning, setScanning] = useState(false);
  const [importing, setImporting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const scan = async (target: string) => {
    setScanning(true);
    setError(null);
    try {
      const games = await db.listGames();
      const already = new Set(games.map((game) => game.exePath.toLowerCase()));
      setExisting(already);
      const found = await db.scanFolder(target);
      setEntries(found);
      setPicked(new Set(found.filter((entry) => !already.has(entry.path.toLowerCase())).map((entry) => entry.path)));
    } catch (value) {
      setError(value instanceof Error ? value.message : String(value));
      setEntries([]);
      setPicked(new Set());
    } finally {
      setScanning(false);
    }
  };

  const chooseFolder = async () => {
    try {
      const chosen = await pickFolder();
      if (!chosen) return;
      setFolder(chosen);
      await scan(chosen);
    } catch (value) {
      setError(value instanceof Error ? value.message : String(value));
    }
  };

  const toggle = (path: string) => {
    setPicked((current) => {
      const next = new Set(current);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  };

  const selectable = entries.filter((entry) => !existing.has(entry.path.toLowerCase()));
  const allSelected = selectable.length > 0 && selectable.every((entry) => picked.has(entry.path));

  const toggleAll = () => {
    setPicked(allSelected ? new Set() : new Set(selectable.map((entry) => entry.path)));
  };

  const importSelected = async () => {
    if (picked.size === 0) {
      setError("Select at least one executable to import.");
      return;
    }
    setImporting(true);
    setError(null);
    let imported = 0;
    const failures: string[] = [];
    for (const entry of entries) {
      if (!picked.has(entry.path)) continue;
      try {
        await db.createGame({ name: entry.name, exePath: entry.path });
        imported += 1;
      } catch (value) {
        failures.push(value instanceof Error ? value.message : String(value));
      }
    }
    setImporting(false);
    if (imported > 0) {
      onImported(imported);
      return;
    }
    setError(failures[0] ?? "Nothing was imported.");
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-6 backdrop-blur-sm">
      <HudFrame label="library // scan" className="w-full max-w-xl">
        <GlassCard className="max-h-[86vh] overflow-y-auto p-6">
          <div className="flex items-start justify-between gap-4">
            <div>
              <h2 className="font-display text-xl tracking-[0.1em] text-white">Scan Folder</h2>
              <p className="mt-1 font-hud text-[12px] uppercase tracking-[0.2em] text-hud-muted">
                Find executables and import them in one pass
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

          <div className="mt-6 rounded-[8px] border border-[color:var(--border-gold)] p-4">
            <p className="font-hud text-[12px] uppercase tracking-[0.24em] text-hud-muted">Folder</p>
            <div className="mt-2 flex items-center gap-3">
              <p className="min-w-0 flex-1 truncate font-mono text-[12px] text-white/80">
                {folder ?? "No folder selected yet"}
              </p>
              <GlowButton size="sm" icon={<FolderOpen size={13} />} onClick={() => void chooseFolder()} disabled={scanning}>
                {folder ? "Change" : "Choose folder"}
              </GlowButton>
            </div>
          </div>

          {scanning && (
            <p className="mt-4 flex items-center gap-2 font-hud text-[12px] uppercase tracking-[0.18em] text-hud-muted">
              <Loader2 size={14} className="animate-spin" /> Scanning executable files...
            </p>
          )}

          {!scanning && folder && entries.length === 0 && (
            <p className="mt-4 font-hud text-[12px] uppercase tracking-[0.18em] text-hud-muted">
              No .exe files were found in that folder.
            </p>
          )}

          {entries.length > 0 && (
            <div className="mt-4">
              <div className="flex items-center justify-between">
                <p className="font-hud text-[12px] uppercase tracking-[0.24em] text-hud-muted">
                  {entries.length} found / {picked.size} selected
                </p>
                <button
                  type="button"
                  onClick={toggleAll}
                  className="font-hud text-[12px] uppercase tracking-[0.18em] text-[color:var(--accent-soft)] hover:text-white"
                >
                  {allSelected ? "Clear all" : "Select all"}
                </button>
              </div>
              <div className="mt-2 max-h-64 space-y-1 overflow-y-auto pr-1">
                {entries.map((entry) => {
                  const already = existing.has(entry.path.toLowerCase());
                  const checked = picked.has(entry.path);
                  return (
                    <button
                      key={entry.path}
                      type="button"
                      disabled={already}
                      onClick={() => toggle(entry.path)}
                      className={cn(
                        "flex w-full items-center gap-3 rounded-[8px] border px-3 py-2 text-left transition",
                        already
                          ? "cursor-not-allowed border-[color:var(--border-gold)] opacity-40"
                          : checked
                            ? "border-[color:var(--accent-soft)]/50 bg-[color:var(--accent-soft)]/5"
                            : "border-[color:var(--border-gold)] hover:border-[color:var(--accent-soft)]/40",
                      )}
                    >
                      <span
                        className={cn(
                          "grid h-4 w-4 shrink-0 place-items-center rounded-[3px] border",
                          checked
                            ? "border-[color:var(--accent-soft)] bg-[color:var(--accent-soft)] text-black"
                            : "border-[color:var(--accent-soft)]/40 text-transparent",
                        )}
                      >
                        <Check size={11} strokeWidth={3} />
                      </span>
                      <span className="min-w-0 flex-1">
                        <span className="block truncate font-hud text-[12px] text-white/90">
                          {entry.name}
                        </span>
                        <span className="block truncate font-mono text-[12px] text-hud-muted">
                          {entry.path}
                        </span>
                      </span>
                      {already && (
                        <span className="shrink-0 font-hud text-[12px] uppercase tracking-[0.16em] text-hud-muted">
                          In library
                        </span>
                      )}
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {error && (
            <p className="mt-4 border-l-2 border-red-500/60 pl-3 font-hud text-[12px] text-red-300">
              {error}
            </p>
          )}

          <div className="mt-6 flex justify-end gap-3">
            <GlowButton variant="ghost" size="sm" onClick={onClose}>
              Cancel
            </GlowButton>
            <GlowButton
              size="sm"
              disabled={importing || picked.size === 0}
              onClick={() => void importSelected()}
            >
              {importing ? "Importing..." : `Import ${picked.size || ""}`.trim()}
            </GlowButton>
          </div>
        </GlassCard>
      </HudFrame>
    </div>
  );
}
