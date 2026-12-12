import { useEffect, useState } from "react";
import { Image as ImageIcon, Search, X } from "lucide-react";
import GlowButton from "./GlowButton";
import Select from "./ui/Select";
import GlassCard from "./GlassCard";
import HudFrame from "./HudFrame";
import CoverMedia from "./CoverMedia";
import { pickCoverMedia, pickExe, pickImage } from "../lib/dialog";
import { artUrl } from "../lib/format";
import { db, type ArtworkGame, type ArtworkImage, type ArtworkOptions, type Game } from "../lib/db";
import { getApiKey, getGpuDefaults } from "../lib/settings";
import { gpu, type GpuMode } from "../lib/gpu";

const field = "ui-input h-9 w-full";
const label = "font-hud text-[12px] uppercase tracking-[0.24em] text-hud-muted";

interface GameModalProps {
  game: Game | null;
  initialName?: string;
  initialPath?: string;
  onClose: () => void;
  onSaved: (game: Game) => void;
}

function nameFromPath(path: string): string {
  return path
    .split(/[\\/]/)
    .pop()!
    .replace(/\.exe$/i, "")
    .replace(/[_-]+/g, " ")
    .trim();
}

export default function GameModal({
  game,
  initialName = "",
  initialPath = "",
  onClose,
  onSaved,
}: GameModalProps) {
  const [name, setName] = useState(game?.name ?? initialName);
  const [exePath, setExePath] = useState(game?.exePath ?? initialPath);
  const [args, setArgs] = useState(game?.args ?? "");
  const [coverPath, setCoverPath] = useState<string | null>(game?.coverPath ?? null);
  const [bannerPath, setBannerPath] = useState<string | null>(game?.bannerPath ?? null);
  const [isFavorite, setIsFavorite] = useState(game?.isFavorite ?? false);
  const [runAsAdmin, setRunAsAdmin] = useState(game?.runAsAdmin ?? false);
  const [watchProcess, setWatchProcess] = useState(game?.watchProcess ?? "");
  const [installFolder, setInstallFolder] = useState(game?.installFolder ?? "");
  const [autoRecord, setAutoRecord] = useState(game?.autoRecord ?? false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [gpuMode, setGpuMode] = useState<GpuMode | "">("");
  const [initialGpuMode, setInitialGpuMode] = useState<GpuMode | "">("");

  useEffect(() => {
    let active = true;
    void (async () => {
      let mode: GpuMode = "not_set";
      try {
        if (game) {
          mode = await gpu.get(game.exePath);
        } else {
          const defaults = await getGpuDefaults();
          mode = defaults.mode;
        }
      } catch {
        mode = game ? "not_set" : "high_performance";
      }
      if (active) {
        setGpuMode(mode);
        setInitialGpuMode(mode);
      }
    })();
    return () => {
      active = false;
    };
  }, [game]);

  const [apiKey, setApiKey] = useState("");
  const [artGames, setArtGames] = useState<ArtworkGame[]>([]);
  const [artOptions, setArtOptions] = useState<ArtworkOptions | null>(null);
  const [searching, setSearching] = useState(false);

  const fail = (value: unknown) =>
    setError(value instanceof Error ? value.message : String(value));

  const chooseExe = async () => {
    try {
      const path = await pickExe();
      if (!path) return;
      setExePath(path);
      if (!name.trim()) setName(nameFromPath(path));
      setError(null);
    } catch (value) {
      fail(value);
    }
  };

  const chooseImage = async (kind: "cover" | "banner") => {
    try {
      const source = kind === "cover" ? await pickCoverMedia() : await pickImage();
      if (!source) return;
      const saved = await db.importImage(source, kind);
      if (kind === "cover") setCoverPath(saved);
      else setBannerPath(saved);
      setError(null);
    } catch (value) {
      fail(value);
    }
  };

  const findArtwork = async () => {
    if (!name.trim()) {
      setError("Enter a game name before searching for artwork.");
      return;
    }
    setSearching(true);
    setError(null);
    try {
      const key = await getApiKey();
      setApiKey(key);
      if (!key) {
        setError("Add a SteamGridDB API key in Settings to search artwork. Manual covers still work.");
        return;
      }
      const results = await db.searchArtwork(name.trim(), key);
      setArtGames(results);
      setArtOptions(null);
      if (results.length === 0) setError("No artwork matches found for that name.");
    } catch (value) {
      fail(value);
    } finally {
      setSearching(false);
    }
  };

  const selectArtGame = async (id: number) => {
    try {
      const options = await db.artworkForGame(id, apiKey);
      setArtOptions(options);
      setError(null);
    } catch (value) {
      fail(value);
    }
  };

  const downloadArt = async (image: ArtworkImage, kind: "cover" | "banner") => {
    try {
      const path = await db.downloadArtwork(image.url, kind, apiKey);
      if (kind === "cover") setCoverPath(path);
      else setBannerPath(path);
      setError(null);
    } catch (value) {
      fail(value);
    }
  };

  const save = async () => {
    if (!name.trim() || !exePath.trim()) {
      setError("A name and executable are required.");
      return;
    }
    if (gpuMode === "") {
      setError("Wait for the GPU preference to load, then try again.");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const exe = exePath.trim();
      const gpuChanged = game
        ? gpuMode !== initialGpuMode || exe !== game.exePath
        : true;
      if (gpuChanged) {
        if (gpuMode === "not_set") await gpu.clear(exe);
        else await gpu.set(exe, gpuMode);
      }
      const input = {
        name: name.trim(),
        exePath: exePath.trim(),
        args,
        coverPath,
        bannerPath,
        isFavorite,
        runAsAdmin,
        watchProcess: watchProcess.trim() || null,
        installFolder: installFolder.trim() || null,
        autoRecord,
      };
      const saved = game ? await db.updateGame(game.id, input) : await db.createGame(input);
      onSaved(saved);
    } catch (value) {
      fail(value);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-6 backdrop-blur-sm">
      <HudFrame label={game ? "game // edit" : "game // new"} accent="violet" className="w-full max-w-2xl">
        <GlassCard className="max-h-[86vh] overflow-y-auto p-6">
          <div className="flex items-start justify-between">
            <div>
              <h2 className="font-display text-xl tracking-[0.1em] text-white">
                {game ? "Edit Game" : "Add Game"}
              </h2>
              <p className="mt-1 font-hud text-[12px] uppercase tracking-[0.2em] text-hud-muted">
                Configure the executable and artwork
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
                <input className={field} readOnly value={exePath} placeholder="No executable selected" />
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
                  placeholder="Game name"
                />
              </div>
              <div>
                <p className={label}>Arguments</p>
                <input
                  className={`${field} mt-2`}
                  value={args}
                  onChange={(event) => setArgs(event.target.value)}
                  placeholder="-windowed -noupdate"
                />
              </div>
            </div>

            <div className="grid grid-cols-2 gap-4">
              <div>
                <p className={label}>Watch process (optional)</p>
                <input
                  className={`${field} mt-2`}
                  value={watchProcess}
                  onChange={(event) => setWatchProcess(event.target.value)}
                  placeholder="e.g. game.exe"
                />
                <p className="mt-1 font-hud text-[12px] text-hud-muted/70">
                  Tracks the real game process so the session ends when the game closes, even if its launcher stays open.
                </p>
              </div>
              <div>
                <p className={label}>Install folder (optional)</p>
                <input
                  className={`${field} mt-2`}
                  value={installFolder}
                  onChange={(event) => setInstallFolder(event.target.value)}
                  placeholder="Auto: folder of the executable"
                />
                <p className="mt-1 font-hud text-[12px] text-hud-muted/70">
                  Detects the running game from its install directory.
                </p>
              </div>
            </div>

            <div className="flex flex-wrap gap-6">
              <label className="flex items-center gap-2 font-hud text-[12px] uppercase tracking-[0.14em] text-hud-muted">
                <input
                  type="checkbox"
                  className="h-4 w-4 accent-[color:var(--accent-soft)]"
                  checked={isFavorite}
                  onChange={(event) => setIsFavorite(event.target.checked)}
                />
                Favorite
              </label>
              <label className="flex items-center gap-2 font-hud text-[12px] uppercase tracking-[0.14em] text-hud-muted">
                <input
                  type="checkbox"
                  className="h-4 w-4 accent-[color:var(--accent-soft)]"
                  checked={runAsAdmin}
                  onChange={(event) => setRunAsAdmin(event.target.checked)}
                />
                Run as administrator
              </label>
              <label className="flex items-center gap-2 font-hud text-[12px] uppercase tracking-[0.14em] text-hud-muted">
                <input
                  type="checkbox"
                  className="h-4 w-4 accent-[color:var(--accent-soft)]"
                  checked={autoRecord}
                  onChange={(event) => setAutoRecord(event.target.checked)}
                />
                Auto-record this game
              </label>
            </div>

            <div>
              <p className={label}>GPU preference</p>
              {gpuMode === "" ? (
                <div className="ui-select mt-2 max-w-[280px] opacity-50">
                  <div className="ui-select__trigger">Loading...</div>
                </div>
              ) : (
                <Select
                  label="GPU preference"
                  value={gpuMode}
                  className="mt-2 max-w-[280px]"
                  onChange={(value) => setGpuMode(value as GpuMode)}
                  options={[
                    ...(game ? [{ value: "not_set", label: "Not set" }] : []),
                    { value: "high_performance", label: "High performance" },
                    { value: "power_saving", label: "Power saving" },
                    { value: "windows_default", label: "Windows default" },
                  ]}
                />
              )}
              <p className="mt-1 font-hud text-[12px] text-hud-muted/70">
                Which GPU Windows should use. Applied the next time this game starts.
              </p>
            </div>

            <div className="grid grid-cols-2 gap-4">
              {(["cover", "banner"] as const).map((kind) => {
                const path = kind === "cover" ? coverPath : bannerPath;
                const url = artUrl(path);
                return (
                  <div key={kind} className="rounded-[8px] border border-[color:var(--border-gold)] p-3">
                    <p className={label}>
                      {kind === "cover" ? "Cover · image or video" : "Banner"}
                    </p>
                    <div className="mt-2 flex h-20 items-center gap-3">
                      <div className="grid h-20 w-14 shrink-0 place-items-center overflow-hidden rounded-[8px] border border-[color:var(--border-gold)] bg-white/[0.04]">
                        {url ? (
                          <CoverMedia src={url} className="h-full w-full object-cover" />
                        ) : (
                          <ImageIcon size={18} className="text-hud-muted/60" />
                        )}
                      </div>
                      <div className="flex flex-col gap-2">
                        <GlowButton
                          variant="ghost"
                          size="sm"
                          onClick={() => void chooseImage(kind)}
                        >
                          Choose file
                        </GlowButton>
                        {path && (
                          <button
                            type="button"
                            onClick={() =>
                              kind === "cover" ? setCoverPath(null) : setBannerPath(null)
                            }
                            className="text-left font-hud text-[12px] uppercase tracking-[0.16em] text-hud-muted hover:text-red-400"
                          >
                            Clear
                          </button>
                        )}
                      </div>
                    </div>
                  </div>
                );
              })}
            </div>

            <div className="rounded-[8px] border border-[color:var(--border-gold)] p-3">
              <div className="flex items-center justify-between gap-3">
                <p className={label}>SteamGridDB artwork</p>
                <GlowButton
                  variant="violet"
                  size="sm"
                  icon={<Search size={13} />}
                  disabled={searching}
                  onClick={() => void findArtwork()}
                >
                  {searching ? "Searching..." : "Find artwork"}
                </GlowButton>
              </div>
              {artGames.length > 0 && !artOptions && (
                <div className="mt-3 flex max-h-32 flex-wrap gap-2 overflow-y-auto">
                  {artGames.slice(0, 12).map((entry) => (
                    <button
                      key={entry.id}
                      type="button"
                      onClick={() => void selectArtGame(entry.id)}
                      className="rounded-[8px] border border-[color:var(--border-gold)] px-3 py-1.5 font-hud text-[12px] text-white/80 transition hover:border-[color:var(--accent-soft)]/50 hover:text-white"
                    >
                      {entry.name}
                    </button>
                  ))}
                </div>
              )}
              {artOptions && (
                <div className="mt-3 space-y-3">
                  {(["cover", "banner"] as const).map((kind) => (
                    <div key={kind}>
                      <p className="mb-2 font-hud text-[12px] uppercase tracking-[0.18em] text-hud-muted">
                        {kind}
                      </p>
                      <div className="flex max-h-32 gap-2 overflow-x-auto pb-1">
                        {artOptions[kind].slice(0, 12).map((image) => (
                          <button
                            key={image.id}
                            type="button"
                            title="Use this image"
                            onClick={() => void downloadArt(image, kind)}
                            className="h-20 w-14 shrink-0 overflow-hidden rounded-[8px] border border-[color:var(--border-gold)] transition hover:border-[color:var(--accent-soft)]/60 hover:shadow-[0_0_12px_rgba(255,212,121,0.25)]"
                          >
                            <img
                              src={image.thumb}
                              alt=""
                              className="h-full w-full object-cover"
                              referrerPolicy="no-referrer"
                            />
                          </button>
                        ))}
                        {artOptions[kind].length === 0 && (
                          <p className="font-hud text-[12px] text-hud-muted">No images returned.</p>
                        )}
                      </div>
                    </div>
                  ))}
                </div>
              )}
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
            <GlowButton size="sm" disabled={busy} onClick={() => void save()}>
              {busy ? "Saving..." : game ? "Save changes" : "Add game"}
            </GlowButton>
          </div>
        </GlassCard>
      </HudFrame>
    </div>
  );
}

