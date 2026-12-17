import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Dices, Film, FolderSearch, Plus, Search, Star } from "lucide-react";
import GameCard from "../components/GameCard";
import GameModal from "../components/GameModal";
import ScanFolderModal from "../components/ScanFolderModal";
import Button from "../components/ui/Button";
import Select from "../components/ui/Select";
import TextInput from "../components/ui/TextInput";
import GlassCard from "../components/GlassCard";
import HudFrame from "../components/HudFrame";
import CoverMedia from "../components/CoverMedia";
import { usePlaying } from "../components/PlayingProvider";
import { cn } from "../lib/cn";
import { FX, playLaunchEffect } from "../lib/launchFx";
import { db, type Game, type SessionEvent } from "../lib/db";
import { gpu, modeLabel, type GpuAdapter, type GpuMode } from "../lib/gpu";
import { artUrl, formatClock, formatDuration, formatRelative } from "../lib/format";

type Sort = "recent" | "played" | "name" | "added";

export default function LibraryPage() {
  const [games, setGames] = useState<Game[]>([]);
  const [totals, setTotals] = useState<Record<string, number>>({});
  const [gpuAdapters, setGpuAdapters] = useState<GpuAdapter[]>([]);
  const [gpuModes, setGpuModes] = useState<Record<string, GpuMode | undefined>>({});
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [clipCounts, setClipCounts] = useState<
    Record<string, { recordings: number; clips: number }>
  >({});
  const [search, setSearch] = useState("");
  const [sort, setSort] = useState<Sort>("recent");
  const [favoritesOnly, setFavoritesOnly] = useState(false);
  const [modal, setModal] = useState<{ game: Game | null; name?: string; path?: string } | null>(null);
  const [scanning, setScanning] = useState(false);
  const [message, setMessage] = useState<{ text: string; ok: boolean } | null>(null);
  const playing = usePlaying();
  const launchingRef = useRef<Set<string>>(new Set());
  const unlistenRef = useRef<(() => void) | null>(null);
  const guardTimers = useRef<number[]>([]);

  const refresh = useCallback(async (attempt = 0): Promise<void> => {
    try {
      const list = await db.listGames();
      setGames(list);
      const entries = await Promise.all(list.map(async (game) => [game.id, await db.totalPlaytime(game.id)] as const));
      setTotals(Object.fromEntries(entries));
      const clips = await db.listClips().catch(() => []);
      const counts: Record<string, { recordings: number; clips: number }> = {};
      for (const clip of clips) {
        if (!clip.gameId) continue;
        const entry = (counts[clip.gameId] ??= { recordings: 0, clips: 0 });
        entry[clip.kind === "recording" ? "recordings" : "clips"] += 1;
      }
      setClipCounts(counts);
      const [preferences, adapters] = await Promise.all([
        gpu.getBulk(list.map((game) => game.exePath)).catch(() => []),
        gpu.list().catch(() => []),
      ]);
      setGpuAdapters(adapters);
      setGpuModes(
        Object.fromEntries(
          preferences.map((entry) => [entry.path.toLowerCase(), entry.mode]),
        ),
      );
    } catch (error) {
      const text = error instanceof Error ? error.message : String(error);
      if (attempt < 8 && text.includes("state not managed")) {
        await new Promise((resolve) => window.setTimeout(resolve, 250));
        return refresh(attempt + 1);
      }
      setMessage({
        text,
        ok: false,
      });
    }
  }, []);

  useEffect(() => {
    void refresh();
    let active = true;
    void listen<SessionEvent>("session-ended", () => {
      if (active) void refresh();
    }).then((unlisten) => {
      if (active) return unlisten;
      unlisten();
      return undefined;
    });
    return () => {
      active = false;
    };
  }, [refresh]);

  const filtered = useMemo(() => {
    const query = search.trim().toLowerCase();
    const result = games.filter(
      (game) =>
        (!favoritesOnly || game.isFavorite) &&
        (!query || game.name.toLowerCase().includes(query)),
    );
    return result.sort((a, b) => {
      if (sort === "name") return a.name.localeCompare(b.name);
      if (sort === "played") return (totals[b.id] ?? 0) - (totals[a.id] ?? 0);
      if (sort === "added") return b.addedAt.localeCompare(a.addedAt);
      return (b.lastPlayed ?? "").localeCompare(a.lastPlayed ?? "");
    });
  }, [games, totals, search, sort, favoritesOnly]);

  const selected = games.find((game) => game.id === selectedId) ?? filtered[0] ?? null;
  const selectedPlaying = playing?.gameId === selected?.id ? playing : null;
  const selectedGpuMode = selected ? gpuModes[selected.exePath.toLowerCase()] : undefined;

  useEffect(
    () => () => {
      unlistenRef.current?.();
      guardTimers.current.forEach((id) => window.clearTimeout(id));
    },
    [],
  );

  const play = async (game: Game) => {
    if (launchingRef.current.has(game.id) || playing?.gameId === game.id) return;
    launchingRef.current.add(game.id);
    setMessage(null);
    const handle = playLaunchEffect({ game });
    const playStartedAt = performance.now();
    const launchHoldMs = 4200;
    const fxSettleMs = FX.playingMs + FX.fadeMs + 100;

    let finished = false;
    let safety = 0;
    const cleanup = () => {
      unlistenRef.current?.();
      unlistenRef.current = null;
    };
    const hideLauncherWhenPlaying = async () => {
      try {
        const active = await db.activeSessions();
        if (active.includes(game.id)) await invoke("hide_launcher_window");
      } catch (error) {
        console.error("[launch] failed to hide launcher", error);
      }
    };
    const markStarted = () => {
      if (finished) return;
      finished = true;
      window.clearTimeout(safety);
      const hold = Math.max(0, launchHoldMs - (performance.now() - playStartedAt));
      const startTimer = window.setTimeout(() => {
        handle.started();
        const hideTimer = window.setTimeout(() => {
          void hideLauncherWhenPlaying();
        }, fxSettleMs);
        guardTimers.current.push(hideTimer);
      }, hold);
      guardTimers.current.push(startTimer);
      const timer = window.setTimeout(() => {
        launchingRef.current.delete(game.id);
        guardTimers.current = guardTimers.current.filter((id) => id !== timer);
      }, hold + fxSettleMs);
      guardTimers.current.push(timer);
    };

    cleanup();
    void listen<SessionEvent>("session-started", (event) => {
      if (event.payload.gameId === game.id) markStarted();
    }).then((off) => {
      if (finished) off();
      else unlistenRef.current = off;
    });

    safety = window.setTimeout(() => {
      if (finished) return;
      finished = true;
      launchingRef.current.delete(game.id);
      cleanup();
      handle.timeout();
    }, FX.safetyMs);
    guardTimers.current.push(safety);

    try {
      await db.launchGame(game.id);
      void invoke("discord_set_game", { name: game.name }).catch((error) => {
        console.error("[discord-rpc] failed to set game presence", error);
      });
      setSelectedId(game.id);
      const active = await db.activeSessions();
      if (active.includes(game.id)) markStarted();
      await refresh();
    } catch (error) {
      if (finished) return;
      finished = true;
      window.clearTimeout(safety);
      launchingRef.current.delete(game.id);
      cleanup();
      handle.failed(error instanceof Error ? error.message : String(error));
    }
  };

  const stop = async () => {
    if (!playing.gameId) return;
    try {
      await db.endActiveSession(playing.gameId);
      await refresh();
    } catch (error) {
      setMessage({ text: error instanceof Error ? error.message : String(error), ok: false });
    }
  };

  const toggleFavorite = async (game: Game) => {
    try {
      await db.setGameFavorite(game.id, !game.isFavorite);
      await refresh();
    } catch (error) {
      setMessage({ text: error instanceof Error ? error.message : String(error), ok: false });
    }
  };

  const remove = async (game: Game) => {
    try {
      await db.deleteGame(game.id);
      if (selectedId === game.id) setSelectedId(null);
      await refresh();
    } catch (error) {
      setMessage({ text: error instanceof Error ? error.message : String(error), ok: false });
    }
  };

  const randomGame = () => {
    if (filtered.length === 0) return;
    const game = filtered[Math.floor(Math.random() * filtered.length)];
    setSelectedId(game.id);
    void play(game);
  };

  const banner = artUrl(selected?.bannerPath ?? selected?.coverPath);

  return (
    <section className="flex min-h-full flex-col gap-6">
      <HudFrame label="library // active" className="min-h-[280px]">
        <GlassCard className="relative flex min-h-[280px] items-end overflow-hidden p-7">
          {banner && (
            <CoverMedia
              src={banner}
              className="absolute inset-0 h-full w-full object-cover opacity-40"
            />
          )}
          <div className="absolute inset-0 bg-gradient-to-r from-[#03060e] via-[#03060e]/80 to-transparent" />
          <div className="scanlines pointer-events-none absolute inset-0 opacity-20" />
          <div className="relative z-10 max-w-xl">
            <p className="font-hud text-[12px] uppercase tracking-[0.36em] text-[color:var(--accent-soft)]">
              {selected ? "Selected title" : "Welcome"}
            </p>
            <h1 className="mt-2 truncate font-display text-3xl tracking-[0.1em] text-white">
              {selected?.name ?? "Your library awaits"}
            </h1>
            {selected ? (
              <>
                <div className="mt-3 flex flex-wrap gap-x-6 gap-y-1 font-hud text-[12px] uppercase tracking-[0.16em] text-hud-muted">
                  <span>Total playtime · {formatDuration(totals[selected.id] ?? 0)}</span>
                  <span>Last played · {formatRelative(selected.lastPlayed)}</span>
                  {clipCounts[selected.id] ? (
                    <span className="inline-flex items-center gap-1 text-[color:var(--accent-soft)]">
                      <Film size={11} />
                      {clipCounts[selected.id].recordings} recording
                      {clipCounts[selected.id].recordings === 1 ? "" : "s"} /{" "}
                      {clipCounts[selected.id].clips} clip
                      {clipCounts[selected.id].clips === 1 ? "" : "s"}
                    </span>
                  ) : (
                    <span className="inline-flex items-center gap-1 text-[color:var(--accent-soft)]">
                      <Film size={11} />
                      0 recordings / 0 clips
                    </span>
                  )}
                </div>
                {selectedGpuMode && (
                  <div className="mt-3">
                    <span
                      className={cn(
                        "inline-flex items-center rounded-full border px-2.5 py-1 font-hud text-[11px] uppercase tracking-[0.12em]",
                        selectedGpuMode === "high_performance" &&
                          "border-[color:var(--accent-soft)]/55 bg-[color:var(--accent-soft)]/10 text-[color:var(--accent-soft)]",
                        selectedGpuMode === "power_saving" &&
                          "border-white/15 bg-white/[0.05] text-hud-muted",
                        selectedGpuMode === "windows_default" &&
                          "border-white/10 bg-white/[0.03] text-hud-muted/80",
                        selectedGpuMode === "not_set" &&
                          "border-[color:var(--accent-warm)]/50 text-[#FF8C9A]",
                      )}
                    >
                      GPU · {modeLabel(selectedGpuMode, gpuAdapters)}
                    </span>
                  </div>
                )}
                <div className="mt-6 flex items-center gap-3">
                  {selectedPlaying ? (
                    <Button variant="danger" onClick={() => void stop()}>
                      Stop · {formatClock(selectedPlaying.elapsedSeconds)}
                    </Button>
                  ) : (
                    <Button
                      onClick={() => void play(selected)}
                    >
                      Play
                    </Button>
                  )}
                  <Button
                    variant="secondary"
                    onClick={() => setModal({ game: selected })}
                  >
                    Edit
                  </Button>
                </div>
              </>
            ) : (
              <p className="mt-3 text-sm text-hud-muted">
                Add a game or scan a folder to begin building your library.
              </p>
            )}
          </div>
        </GlassCard>
      </HudFrame>

      <div className="flex flex-wrap items-center gap-2">
        <Button icon={<Plus size={14} />} onClick={() => setModal({ game: null })}>
          Add game
        </Button>
        <Button variant="secondary" icon={<FolderSearch size={14} />} onClick={() => setScanning(true)}>
          Scan folder
        </Button>
        <div className="mx-2 h-6 w-px bg-[color:var(--border-gold)]" />
        <TextInput
          icon={<Search size={14} />}
          wrapClassName="min-w-[200px] flex-1"
          value={search}
          onChange={(event) => setSearch(event.target.value)}
          placeholder="Search games"
        />
        <Select
          value={sort}
          onChange={(value) => setSort(value as Sort)}
          options={[
            { value: "recent", label: "Recently played" },
            { value: "played", label: "Most played" },
            { value: "name", label: "Name" },
            { value: "added", label: "Recently added" },
          ]}
        />
        <Button
          variant="secondary"
          icon={<Star size={14} fill={favoritesOnly ? "currentColor" : "none"} />}
          onClick={() => setFavoritesOnly((value) => !value)}
          className={favoritesOnly ? "!text-[color:var(--accent-soft)]" : ""}
        >
          Favorites
        </Button>
        <Button variant="secondary" icon={<Dices size={14} />} onClick={() => randomGame()}>
          Random
        </Button>
      </div>

      {message && (
        <p
          className={cn(
            "border-l-2 pl-3 font-hud text-[12px]",
            message.ok ? "border-[color:var(--accent-soft)]/60 text-[color:var(--accent-soft)]" : "border-red-500/60 text-red-300",
          )}
        >
          {message.text}
        </p>
      )}

      {filtered.length === 0 ? (
        <GlassCard className="flex min-h-[260px] flex-col items-center justify-center gap-3 text-center">
          <p className="font-display text-sm tracking-[0.24em] text-white/80">
            {games.length === 0 ? "LIBRARY EMPTY" : "NO MATCHES"}
          </p>
          <p className="max-w-sm text-xs text-hud-muted">
            {games.length === 0
              ? "Add your first executable or scan a folder to fill the archive."
              : "Try a different search or clear the favorites filter."}
          </p>
        </GlassCard>
      ) : (
        <div className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-4">
          {filtered.map((game) => (
            <GameCard
              key={game.id}
              game={game}
              selected={selected?.id === game.id}
              playTime={totals[game.id] ?? 0}
              playing={playing?.gameId === game.id}
              elapsed={playing?.gameId === game.id ? playing.elapsedSeconds : 0}
              onSelect={() => setSelectedId(game.id)}
              onPlay={() => void play(game)}
              onEdit={() => setModal({ game })}
              onFavorite={() => void toggleFavorite(game)}
              onRemove={() => void remove(game)}
            />
          ))}
        </div>
      )}

      {modal && (
        <GameModal
          game={modal.game}
          initialName={modal.name}
          initialPath={modal.path}
          onClose={() => setModal(null)}
          onSaved={() => {
            setModal(null);
            void refresh();
            setMessage({ text: "Game saved.", ok: true });
          }}
        />
      )}
      {scanning && (
        <ScanFolderModal
          onClose={() => setScanning(false)}
          onImported={(count) => {
            setScanning(false);
            void refresh();
            setMessage({ text: `${count} game${count === 1 ? "" : "s"} imported.`, ok: true });
          }}
        />
      )}
    </section>
  );
}

