import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Check,
  Cpu,
  ExternalLink,
  Loader2,
  Monitor,
  Search,
  X,
} from "lucide-react";
import Button from "../components/ui/Button";
import Select from "../components/ui/Select";
import TextInput from "../components/ui/TextInput";
import GlassCard from "../components/GlassCard";
import HudFrame from "../components/HudFrame";
import CoverMedia from "../components/CoverMedia";
import { usePlaying } from "../components/PlayingProvider";
import { cn } from "../lib/cn";
import { db, type Game } from "../lib/db";
import {
  formatVram,
  gpu,
  middleTruncate,
  modeGpuName,
  modeLabel,
  shortGpuName,
  type GpuAdapter,
  type GpuMode,
  type GpuPreferenceEntry,
} from "../lib/gpu";
import { getGpuDefaults, setGpuDefaults, type GpuDefaults } from "../lib/settings";
import { artUrl, initials } from "../lib/format";

type Filter = "all" | "not_set" | "high_performance" | "power_saving";

const FILTERS: Array<{ value: Filter; label: string }> = [
  { value: "all", label: "All" },
  { value: "not_set", label: "Not set" },
  { value: "high_performance", label: "High performance" },
  { value: "power_saving", label: "Power saving" },
];

const keyOf = (path: string) => path.toLowerCase();

function statusChip(
  mode: GpuMode | undefined,
  error: string | undefined,
  adapters: GpuAdapter[],
) {
  if (error) {
    return (
      <span
        title={error}
        className="inline-flex items-center gap-1.5 rounded-full border border-[color:var(--accent-warm)]/55 px-2.5 py-1 font-hud text-[11px] uppercase tracking-[0.1em] text-[#FF8C9A]"
      >
        <AlertTriangle size={11} />
        Unavailable
      </span>
    );
  }
  if (mode === "high_performance") {
    return (
      <span className="inline-flex max-w-[150px] items-center gap-1.5 truncate rounded-full border border-[color:var(--accent-soft)]/60 bg-[color:var(--accent-soft)]/10 px-2.5 py-1 font-hud text-[11px] uppercase tracking-[0.1em] text-[color:var(--accent-soft)]">
        <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-[color:var(--accent-soft)]" />
        <span className="truncate">{modeGpuName(mode, adapters) ?? "High performance"}</span>
      </span>
    );
  }
  if (mode === "power_saving") {
    return (
      <span className="inline-flex max-w-[150px] items-center gap-1.5 truncate rounded-full border border-white/15 bg-white/[0.05] px-2.5 py-1 font-hud text-[11px] uppercase tracking-[0.1em] text-hud-muted">
        <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-white/40" />
        <span className="truncate">{modeGpuName(mode, adapters) ?? "Power saving"}</span>
      </span>
    );
  }
  if (mode === "windows_default") {
    return (
      <span className="inline-flex items-center gap-1.5 rounded-full border border-white/10 bg-white/[0.03] px-2.5 py-1 font-hud text-[11px] uppercase tracking-[0.1em] text-hud-muted/80">
        Windows default
      </span>
    );
  }
  return (
    <span className="inline-flex items-center gap-1.5 rounded-full border border-[color:var(--accent-warm)]/55 px-2.5 py-1 font-hud text-[11px] uppercase tracking-[0.1em] text-[#FF8C9A]">
      Not set
    </span>
  );
}

function Vram({ mb }: { mb: number }) {
  return <>{formatVram(mb)} dedicated</>;
}

export default function GpuPage() {
  const [adapters, setAdapters] = useState<GpuAdapter[] | null>(null);
  const [gpuError, setGpuError] = useState<string | null>(null);
  const [games, setGames] = useState<Game[]>([]);
  const [entries, setEntries] = useState<Record<string, GpuPreferenceEntry>>({});
  const [loadingGames, setLoadingGames] = useState(true);
  const [defaults, setDefaults] = useState<GpuDefaults | null>(null);
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const [busyPaths, setBusyPaths] = useState<Set<string>>(new Set());
  const [bulkBusy, setBulkBusy] = useState(false);
  const [toast, setToast] = useState<{ text: string; ok: boolean } | null>(null);
  const toastTimer = useRef<number | undefined>(undefined);
  const playing = usePlaying();

  const notify = useCallback((text: string, ok = true) => {
    setToast({ text, ok });
    if (toastTimer.current) window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(null), 4600);
  }, []);

  useEffect(
    () => () => {
      if (toastTimer.current) window.clearTimeout(toastTimer.current);
    },
    [],
  );

  const loadEntries = useCallback(async (list: Game[]) => {
    if (list.length === 0) {
      setEntries({});
      setLoadingGames(false);
      return;
    }
    try {
      const rows = await gpu.getBulk(list.map((game) => game.exePath));
      const next: Record<string, GpuPreferenceEntry> = {};
      for (const row of rows) next[keyOf(row.path)] = row;
      setEntries(next);
    } catch (error) {
      notify(error instanceof Error ? error.message : String(error), false);
    } finally {
      setLoadingGames(false);
    }
  }, [notify]);

  const load = useCallback(async () => {
    setGpuError(null);
    setLoadingGames(true);
    const [gpuResult, gameResult, defaultsResult] = await Promise.allSettled([
      gpu.list(),
      db.listGames(),
      getGpuDefaults(),
    ]);
    if (gpuResult.status === "fulfilled") setAdapters(gpuResult.value);
    else setGpuError(gpuResult.reason instanceof Error ? gpuResult.reason.message : String(gpuResult.reason));
    if (defaultsResult.status === "fulfilled") setDefaults(defaultsResult.value);
    else setDefaults({ mode: "high_performance", autoApply: true });
    if (gameResult.status === "fulfilled") {
      setGames(gameResult.value);
      await loadEntries(gameResult.value);
    } else {
      notify("Could not load your game library.", false);
      setLoadingGames(false);
    }
  }, [loadEntries, notify]);

  useEffect(() => {
    void load();
  }, [load]);

  const singleGpu = adapters !== null && adapters.length === 1;
  const controlsDisabled = adapters === null || adapters.length <= 1;
  const highAdapter = adapters?.find((adapter) => adapter.highPerformance) ?? adapters?.[0];
  const lowAdapter =
    adapters?.find((adapter) => adapter.powerSaving) ?? adapters?.[adapters.length - 1];
  const empty = adapters?.length === 0;

  const defaultOptions = useMemo(
    () => [
      {
        value: "high_performance",
        label: highAdapter
          ? `High performance (${shortGpuName(highAdapter.name)})`
          : "High performance",
      },
      {
        value: "power_saving",
        label: lowAdapter ? `Power saving (${shortGpuName(lowAdapter.name)})` : "Power saving",
      },
      { value: "windows_default", label: "Windows default" },
    ],
    [highAdapter, lowAdapter],
  );

  const rowOptions = useMemo(
    () => [{ value: "not_set", label: "Not set" }, ...defaultOptions],
    [defaultOptions],
  );

  const updateDefaults = async (next: GpuDefaults) => {
    setDefaults(next);
    try {
      await setGpuDefaults(next);
    } catch {
      notify("Could not save the GPU defaults.", false);
    }
  };

  const applyDefaultToUnset = async () => {
    if (!defaults || !adapters) return;
    const unset = games.filter((game) => entries[keyOf(game.exePath)]?.mode === "not_set");
    if (unset.length === 0) {
      notify("Every game already has a GPU preference.");
      return;
    }
    const label = modeLabel(defaults.mode, adapters);
    if (
      !window.confirm(
        `Apply "${label}" to ${unset.length} game${unset.length === 1 ? "" : "s"} with no GPU preference?`,
      )
    ) {
      return;
    }
    setBulkBusy(true);
    try {
      const results = await gpu.setBulk(
        unset.map((game) => game.exePath),
        defaults.mode,
        true,
      );
      const applied = results.filter((row) => row.applied === true).length;
      const already = results.filter((row) => row.applied === false && !row.error).length;
      const failed = results.filter((row) => row.error).length;
      notify(
        `${applied} updated, ${already} already set${failed ? `, ${failed} failed` : ""}`,
        failed === 0,
      );
      const list = await db.listGames();
      setGames(list);
      await loadEntries(list);
    } catch (error) {
      notify(error instanceof Error ? error.message : String(error), false);
    } finally {
      setBulkBusy(false);
    }
  };

  const setAllHigh = async () => {
    if (games.length === 0) return;
    if (!window.confirm(`Set all ${games.length} games to high performance?`)) return;
    setBulkBusy(true);
    try {
      const results = await gpu.setBulk(
        games.map((game) => game.exePath),
        "high_performance",
        false,
      );
      const applied = results.filter((row) => row.applied === true).length;
      const failed = results.filter((row) => row.error).length;
      notify(
        `${applied} game${applied === 1 ? "" : "s"} set to high performance${failed ? `, ${failed} failed` : ""}`,
        failed === 0,
      );
      await loadEntries(games);
    } catch (error) {
      notify(error instanceof Error ? error.message : String(error), false);
    } finally {
      setBulkBusy(false);
    }
  };

  const changeMode = async (game: Game, next: GpuMode) => {
    const key = keyOf(game.exePath);
    const previous = entries[key];
    if (busyPaths.has(key)) return;
    setBusyPaths((current) => new Set(current).add(key));
    setEntries((current) => ({
      ...current,
      [key]: { path: game.exePath, mode: next },
    }));
    try {
      if (next === "not_set") await gpu.clear(game.exePath);
      else await gpu.set(game.exePath, next);
      setEntries((current) => ({
        ...current,
        [key]: { path: game.exePath, mode: next },
      }));
      notify(
        next === "not_set"
          ? `${game.name} now uses the Windows default.`
          : `${game.name} will use ${modeLabel(next, adapters ?? [])} next launch.`,
      );
    } catch (error) {
      setEntries((current) => {
        const restored = { ...current };
        if (previous) restored[key] = previous;
        else delete restored[key];
        return restored;
      });
      notify(error instanceof Error ? error.message : String(error), false);
    } finally {
      setBusyPaths((current) => {
        const copy = new Set(current);
        copy.delete(key);
        return copy;
      });
    }
  };

  const openWindows = async () => {
    try {
      await gpu.openWindowsSettings();
    } catch (error) {
      notify(error instanceof Error ? error.message : String(error), false);
    }
  };

  const filtered = useMemo(() => {
    const query = search.trim().toLowerCase();
    return games
      .filter((game) => {
        if (query && !game.name.toLowerCase().includes(query)) return false;
        if (filter === "all") return true;
        return entries[keyOf(game.exePath)]?.mode === filter;
      })
      .sort((a, b) => a.name.localeCompare(b.name));
  }, [games, entries, search, filter]);

  const playingGame = playing.isPlaying
    ? games.find((game) => game.id === playing.gameId)
    : null;

  return (
    <section className="flex min-h-full flex-col gap-5">
      <header>
        <p className="font-hud text-[12px] uppercase tracking-[0.4em] text-[color:var(--accent-soft)]">
          Hardware
        </p>
        <h1 className="mt-2 font-display text-3xl tracking-[0.12em] text-white">GPU</h1>
        <p className="mt-2 max-w-2xl text-sm leading-relaxed text-hud-muted">
          Choose which graphics processor Windows uses for each game. Preferences live in Windows
          Graphics settings, so they apply to the game even when you launch it from elsewhere.
        </p>
      </header>

      {gpuError ? (
        <GlassCard className="flex flex-wrap items-center justify-between gap-4 border-[color:var(--accent-warm)]/40">
          <div className="flex items-start gap-3">
            <AlertTriangle size={20} className="mt-0.5 shrink-0 text-[#FF8C9A]" />
            <div>
              <p className="font-hud text-[12px] uppercase tracking-[0.22em] text-[#FF8C9A]">
                GPU detection failed
              </p>
              <p className="mt-1 text-sm text-hud-muted">{gpuError}</p>
            </div>
          </div>
          <Button variant="secondary" size="sm" onClick={() => void load()}>
            Retry
          </Button>
        </GlassCard>
      ) : adapters === null ? (
        <div className="grid gap-4 md:grid-cols-2">
          {[0, 1].map((index) => (
            <div
              key={index}
              className="glass-panel h-[132px] animate-pulse rounded-[12px] bg-white/[0.03]"
            />
          ))}
        </div>
      ) : empty ? (
        <GlassCard>
          <p className="font-hud text-[12px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
            No hardware GPUs detected
          </p>
          <p className="mt-1 text-sm text-hud-muted">
            Windows did not report a discrete or integrated GPU. GPU preferences are unavailable.
          </p>
        </GlassCard>
      ) : (
        <div className="grid gap-4 md:grid-cols-2">
          {adapters.map((adapter) => {
            const highlighted = adapter.highPerformance;
            return (
              <GlassCard
                key={`${adapter.name}-${adapter.vendorId}`}
                className={cn(
                  "relative overflow-hidden !p-5 transition-colors",
                  highlighted &&
                    "border-[color:var(--accent-soft)]/55 shadow-[0_0_30px_rgba(255,212,121,0.12)]",
                )}
              >
                {highlighted && (
                  <div className="absolute inset-x-6 top-0 h-px bg-gradient-to-r from-transparent via-[color:var(--accent-soft)]/80 to-transparent" />
                )}
                <div className="flex items-start gap-3">
                  <span
                    className={cn(
                      "grid h-10 w-10 shrink-0 place-items-center rounded-[10px] border",
                      highlighted
                        ? "border-[color:var(--accent-soft)]/50 bg-[color:var(--accent-soft)]/10 text-[color:var(--accent-soft)]"
                        : "border-white/10 bg-white/[0.03] text-hud-muted",
                    )}
                  >
                    <Cpu size={19} strokeWidth={1.5} />
                  </span>
                  <div className="min-w-0">
                    <h2
                      className={cn(
                        "truncate font-display text-[15px] tracking-[0.04em]",
                        highlighted ? "text-white" : "text-white/80",
                      )}
                      title={adapter.name}
                    >
                      {adapter.name}
                    </h2>
                    <p className="mt-0.5 font-hud text-[12px] uppercase tracking-[0.14em] text-hud-muted">
                      {adapter.vendor} · <Vram mb={adapter.dedicatedVramMb} />
                    </p>
                  </div>
                </div>
                <div className="mt-4 flex flex-wrap gap-2">
                  {adapter.highPerformance && (
                    <span className="rounded-full border border-[color:var(--accent-soft)]/55 bg-[color:var(--accent-soft)]/10 px-2.5 py-1 font-hud text-[11px] uppercase tracking-[0.14em] text-[color:var(--accent-soft)]">
                      High performance
                    </span>
                  )}
                  {adapter.powerSaving && (
                    <span className="rounded-full border border-white/15 bg-white/[0.04] px-2.5 py-1 font-hud text-[11px] uppercase tracking-[0.14em] text-hud-muted">
                      Power saving
                    </span>
                  )}
                  {!adapter.highPerformance && !adapter.powerSaving && (
                    <span className="rounded-full border border-white/10 px-2.5 py-1 font-hud text-[11px] uppercase tracking-[0.14em] text-hud-muted/70">
                      Additional adapter
                    </span>
                  )}
                </div>
              </GlassCard>
            );
          })}
        </div>
      )}

      <HudFrame label="gpu // default policy">
        <GlassCard>
          {singleGpu && (
            <div className="mb-5 flex items-start gap-3 rounded-[8px] border border-white/10 bg-white/[0.03] p-3">
              <Monitor size={18} className="mt-0.5 shrink-0 text-hud-muted" />
              <p className="text-xs leading-relaxed text-hud-muted">
                Only one GPU detected. Windows will always use{" "}
                <span className="text-white/80">{adapters?.[0]?.name}</span>, so per-game GPU
                controls are disabled.
              </p>
            </div>
          )}

          <div className="flex flex-wrap items-center justify-between gap-4">
            <div>
              <p className="font-hud text-[12px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
                Default GPU for games without a setting
              </p>
              <p className="mt-1 max-w-md text-xs leading-relaxed text-hud-muted">
                Used by the auto-apply policy below and pre-filled when you add a game.
              </p>
            </div>
            <Select
              label="Default GPU for games without a setting"
              value={defaults?.mode ?? "high_performance"}
              options={defaultOptions}
              disabled={controlsDisabled || defaults === null}
              className="min-w-[260px]"
              onChange={(value) =>
                defaults &&
                void updateDefaults({
                  ...defaults,
                  mode: value as GpuDefaults["mode"],
                })
              }
            />
          </div>

          <div className="mt-5 flex flex-wrap items-center justify-between gap-4 border-t border-[color:var(--border-gold)] pt-4">
            <div>
              <p className="font-hud text-[12px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
                Auto-apply the default to games with no setting
              </p>
              <p className="mt-1 max-w-xl text-xs leading-relaxed text-hud-muted">
                Applied when a game is added and again right before it starts. Games that already
                have a Windows preference are never overwritten.
              </p>
            </div>
            <button
              type="button"
              role="switch"
              aria-label="Auto-apply the default to games with no setting"
              aria-checked={defaults?.autoApply ?? true}
              disabled={controlsDisabled || defaults === null}
              onClick={() =>
                defaults &&
                void updateDefaults({ ...defaults, autoApply: !defaults.autoApply })
              }
              className={cn(
                "relative h-7 w-14 shrink-0 rounded-full border transition-colors disabled:opacity-50",
                defaults?.autoApply
                  ? "border-[color:var(--accent-soft)]/60 bg-[color:var(--accent-soft)]/25"
                  : "border-[color:var(--border-gold)] bg-white/[0.04]",
              )}
            >
              <span
                className={cn(
                  "absolute top-1/2 h-4 w-4 -translate-y-1/2 rounded-full transition-all",
                  defaults?.autoApply
                    ? "left-8 bg-[color:var(--accent-soft)]"
                    : "left-1.5 bg-white/50",
                )}
              />
            </button>
          </div>

          <div className="mt-5 flex flex-wrap items-center gap-3 border-t border-[color:var(--border-gold)] pt-4">
            <Button
              variant="secondary"
              size="sm"
              disabled={controlsDisabled || bulkBusy || loadingGames || defaults === null}
              icon={bulkBusy ? <Loader2 size={13} className="animate-spin" /> : <Check size={13} />}
              onClick={() => void applyDefaultToUnset()}
            >
              Apply default to all unset games
            </Button>
            <p className="font-hud text-[11px] leading-relaxed tracking-[0.04em] text-hud-muted/80">
              GPU preference applies the next time the game starts. Some games or NVIDIA Control
              Panel profiles can override it.
            </p>
          </div>
        </GlassCard>
      </HudFrame>

      <HudFrame label="gpu // per-game preference">
        <div className="rounded-[10px] border border-[color:var(--border-gold)] bg-black/10">
          <div className="flex flex-wrap items-center gap-2 border-b border-[color:var(--border-gold)] p-3">
            <TextInput
              icon={<Search size={14} />}
              wrapClassName="min-w-[180px] flex-1"
              value={search}
              onChange={(event) => setSearch(event.target.value)}
              placeholder="Search games"
              aria-label="Search games"
            />
            <div className="flex flex-wrap items-center gap-1.5" role="group" aria-label="Filter games by GPU preference">
              {FILTERS.map((option) => (
                <button
                  key={option.value}
                  type="button"
                  aria-pressed={filter === option.value}
                  onClick={() => setFilter(option.value)}
                  className={cn(
                    "rounded-full border px-3 py-1.5 font-hud text-[11px] uppercase tracking-[0.12em] transition-colors",
                    filter === option.value
                      ? "border-[color:var(--accent-soft)]/55 bg-[color:var(--accent-soft)]/10 text-[color:var(--accent-soft)]"
                      : "border-[color:var(--border-gold)] text-hud-muted hover:border-[color:var(--accent-soft)]/35 hover:text-white",
                  )}
                >
                  {option.label}
                </button>
              ))}
            </div>
            <Button
              variant="secondary"
              size="sm"
              disabled={controlsDisabled || bulkBusy || games.length === 0}
              onClick={() => void setAllHigh()}
            >
              Set all to High performance
            </Button>
            <Button
              variant="ghost"
              size="icon"
              aria-label="Open Windows Graphics settings"
              title="Open Windows Graphics settings"
              onClick={() => void openWindows()}
              icon={<ExternalLink size={15} />}
            />
          </div>

          {playingGame && (
            <div className="flex items-center gap-2 border-b border-[color:var(--border-gold)] bg-[color:var(--accent-soft)]/[0.06] px-4 py-2.5">
              <Loader2 size={13} className="animate-spin text-[color:var(--accent-soft)]" />
              <p className="font-hud text-[12px] uppercase tracking-[0.12em] text-[color:var(--accent-soft)]">
                {playingGame.name} is running. Restart the game to apply GPU changes.
              </p>
            </div>
          )}

          {loadingGames ? (
            <div className="space-y-2 p-3">
              {[0, 1, 2].map((index) => (
                <div
                  key={index}
                  className="h-[70px] animate-pulse rounded-[10px] border border-white/[0.04] bg-white/[0.03]"
                />
              ))}
            </div>
          ) : games.length === 0 ? (
            <div className="flex min-h-[180px] flex-col items-center justify-center gap-2 p-6 text-center">
              <p className="font-display text-sm tracking-[0.24em] text-white/80">NO GAMES YET</p>
              <p className="max-w-sm text-xs text-hud-muted">
                Add a game in your Library to choose its GPU preference here.
              </p>
            </div>
          ) : filtered.length === 0 ? (
            <div className="flex min-h-[150px] flex-col items-center justify-center gap-2 p-6 text-center">
              <p className="font-display text-sm tracking-[0.24em] text-white/80">NO MATCHES</p>
              <p className="max-w-sm text-xs text-hud-muted">
                Try a different search or clear the GPU filter.
              </p>
            </div>
          ) : (
            <ul className="divide-y divide-[color:var(--border-gold)]/60">
              {filtered.map((game) => {
                const entry = entries[keyOf(game.exePath)];
                const mode = entry?.mode;
                const error = entry?.error;
                const cover = artUrl(game.coverPath ?? game.bannerPath);
                const busy = busyPaths.has(keyOf(game.exePath));
                return (
                  <li
                    key={game.id}
                    className="flex flex-wrap items-center gap-3 px-3 py-3 sm:flex-nowrap"
                  >
                    <div className="grid h-12 w-9 shrink-0 place-items-center overflow-hidden rounded-[6px] border border-[color:var(--border-gold)] bg-white/[0.04]">
                      {cover ? (
                        <CoverMedia src={cover} className="h-full w-full object-cover" />
                      ) : (
                        <span className="font-display text-[11px] tracking-[0.12em] text-[color:var(--accent-soft)]/60">
                          {initials(game.name)}
                        </span>
                      )}
                    </div>

                    <div className="min-w-0 flex-1 basis-[180px]">
                      <p className="truncate font-hud text-[13px] font-semibold tracking-[0.03em] text-white">
                        {game.name}
                      </p>
                      <p
                        className="truncate font-mono text-[11px] text-hud-muted/80"
                        title={game.exePath}
                      >
                        {error && (
                          <AlertTriangle
                            size={11}
                            className="mr-1 inline text-[#FF8C9A]"
                            aria-label={error}
                          />
                        )}
                        {middleTruncate(game.exePath)}
                      </p>
                    </div>

                    <div className="flex w-[150px] shrink-0 justify-start">
                      {loadingGames ? (
                        <span className="h-6 w-24 animate-pulse rounded-full bg-white/[0.06]" />
                      ) : (
                        statusChip(mode, error, adapters ?? [])
                      )}
                    </div>

                    <div className="w-[210px] shrink-0">
                      <Select
                        label={`GPU preference for ${game.name}`}
                        value={mode ?? "not_set"}
                        options={rowOptions}
                        disabled={controlsDisabled || busy || Boolean(error)}
                        onChange={(value) => void changeMode(game, value as GpuMode)}
                      />
                    </div>

                    <div className="flex shrink-0 items-center gap-1">
                      <button
                        type="button"
                        disabled={controlsDisabled || busy || Boolean(error) || mode === "not_set"}
                        onClick={() => void changeMode(game, "not_set")}
                        className="rounded-[6px] px-2 py-1.5 font-hud text-[11px] uppercase tracking-[0.1em] text-hud-muted transition-colors hover:bg-white/[0.05] hover:text-white disabled:opacity-35"
                      >
                        Clear
                      </button>
                      <button
                        type="button"
                        aria-label={`Open Windows Graphics settings for ${game.name}`}
                        title="Open in Windows Graphics settings"
                        onClick={() => void openWindows()}
                        className="grid h-8 w-8 place-items-center rounded-[6px] text-hud-muted transition-colors hover:bg-[color:var(--accent-soft)]/10 hover:text-[color:var(--accent-soft)]"
                      >
                        <ExternalLink size={14} />
                      </button>
                    </div>
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      </HudFrame>

      {toast && (
        <div
          role="status"
          aria-live="polite"
          className={cn(
            "fixed bottom-5 right-5 z-[100] flex max-w-sm items-start gap-3 rounded-[10px] border bg-deep/95 px-4 py-3 shadow-[0_18px_45px_rgba(0,0,0,0.55)] backdrop-blur-md",
            toast.ok
              ? "border-[color:var(--accent-soft)]/45"
              : "border-[color:var(--accent-warm)]/55",
          )}
        >
          <span
            className={cn(
              "mt-0.5 h-2 w-2 shrink-0 rounded-full",
              toast.ok ? "bg-[color:var(--accent-soft)]" : "bg-[color:var(--accent-warm)]",
            )}
          />
          <p className="font-hud text-[12px] leading-relaxed tracking-[0.04em] text-hud-text">
            {toast.text}
          </p>
          <button
            type="button"
            aria-label="Dismiss"
            onClick={() => setToast(null)}
            className="ml-1 grid h-5 w-5 shrink-0 place-items-center rounded text-hud-muted hover:text-white"
          >
            <X size={13} />
          </button>
        </div>
      )}
    </section>
  );
}

