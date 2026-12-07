import { useCallback, useEffect, useMemo, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { Dices, FolderSearch, Plus, Search, Star } from "lucide-react";
import GameCard from "../components/GameCard";
import GameModal from "../components/GameModal";
import ScanFolderModal from "../components/ScanFolderModal";
import GlowButton from "../components/GlowButton";
import GlassCard from "../components/GlassCard";
import HudFrame from "../components/HudFrame";
import { usePlaying } from "../components/PlayingProvider";
import { cn } from "../lib/cn";
import { db, type Game, type SessionEvent } from "../lib/db";
import { artUrl, formatClock, formatDuration, formatRelative } from "../lib/format";

const field =
  "h-9 rounded-sm border border-white/10 bg-white/[0.03] px-3 font-hud text-[12px] text-white outline-none transition placeholder:text-[color:var(--accent-soft)]/60 focus:border-[color:var(--accent-soft)]/50";

type Sort = "recent" | "played" | "name" | "added";

export default function LibraryPage() {
  const [games, setGames] = useState<Game[]>([]);
  const [totals, setTotals] = useState<Record<string, number>>({});
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [search, setSearch] = useState("");
  const [sort, setSort] = useState<Sort>("recent");
  const [favoritesOnly, setFavoritesOnly] = useState(false);
  const [modal, setModal] = useState<{ game: Game | null; name?: string; path?: string } | null>(null);
  const [scanning, setScanning] = useState(false);
  const [message, setMessage] = useState<{ text: string; ok: boolean } | null>(null);
  const playing = usePlaying();

  const refresh = useCallback(async () => {
    try {
      const list = await db.listGames();
      setGames(list);
      const entries = await Promise.all(list.map(async (game) => [game.id, await db.totalPlaytime(game.id)] as const));
      setTotals(Object.fromEntries(entries));
    } catch (error) {
      setMessage({
        text: error instanceof Error ? error.message : String(error),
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

  const play = async (game: Game) => {
    setMessage(null);
    try {
      await db.launchGame(game.id);
      setSelectedId(game.id);
      await refresh();
    } catch (error) {
      setMessage({ text: error instanceof Error ? error.message : String(error), ok: false });
    }
  };

  const stop = async () => {
    if (!playing) return;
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
    if (!window.confirm(`Remove ${game.name} from the library?`)) return;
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
    setSelectedId(filtered[Math.floor(Math.random() * filtered.length)].id);
  };

  const banner = artUrl(selected?.bannerPath ?? selected?.coverPath);

  return (
    <section className="flex min-h-full flex-col gap-6">
      <HudFrame label="library // active" className="min-h-[280px]">
        <GlassCard className="relative flex min-h-[280px] items-end overflow-hidden p-7">
          {banner && (
            <img src={banner} alt="" className="absolute inset-0 h-full w-full object-cover opacity-40" />
          )}
          <div className="absolute inset-0 bg-gradient-to-r from-[#03060e] via-[#03060e]/80 to-transparent" />
          <div className="scanlines pointer-events-none absolute inset-0 opacity-20" />
          <div className="relative z-10 max-w-xl">
            <p className="font-hud text-[10px] uppercase tracking-[0.36em] text-[color:var(--accent-soft)]">
              {selected ? "Selected title" : "Welcome"}
            </p>
            <h1 className="mt-2 truncate font-display text-3xl tracking-[0.1em] text-white">
              {selected?.name ?? "Your library awaits"}
            </h1>
            {selected ? (
              <>
                <div className="mt-3 flex flex-wrap gap-x-6 gap-y-1 font-hud text-[11px] uppercase tracking-[0.16em] text-hud-muted">
                  <span>Total playtime · {formatDuration(totals[selected.id] ?? 0)}</span>
                  <span>Last played · {formatRelative(selected.lastPlayed)}</span>
                </div>
                <div className="mt-6 flex items-center gap-3">
                  {selectedPlaying ? (
                    <GlowButton variant="violet" onClick={() => void stop()}>
                      Stop · {formatClock(selectedPlaying.elapsedSeconds)}
                    </GlowButton>
                  ) : (
                    <GlowButton onClick={() => void play(selected)}>Play</GlowButton>
                  )}
                  <GlowButton
                    variant="ghost"
                    onClick={() => setModal({ game: selected })}
                  >
                    Edit
                  </GlowButton>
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
        <GlowButton icon={<Plus size={14} />} onClick={() => setModal({ game: null })}>
          Add game
        </GlowButton>
        <GlowButton variant="ghost" icon={<FolderSearch size={14} />} onClick={() => setScanning(true)}>
          Scan folder
        </GlowButton>
        <div className="mx-2 h-6 w-px bg-white/10" />
        <div className="relative min-w-[180px] flex-1">
          <Search size={14} className="absolute left-3 top-1/2 -translate-y-1/2 text-hud-muted" />
          <input
            className={`${field} w-full pl-9`}
            value={search}
            onChange={(event) => setSearch(event.target.value)}
            placeholder="Search games"
          />
        </div>
        <select
          className={field}
          value={sort}
          onChange={(event) => setSort(event.target.value as Sort)}
        >
          <option value="recent">Recently played</option>
          <option value="played">Most played</option>
          <option value="name">Name</option>
          <option value="added">Recently added</option>
        </select>
        <GlowButton
          variant="ghost"
          icon={<Star size={14} fill={favoritesOnly ? "currentColor" : "none"} />}
          onClick={() => setFavoritesOnly((value) => !value)}
          className={favoritesOnly ? "!text-[color:var(--accent-soft)]" : ""}
        >
          Favorites
        </GlowButton>
        <GlowButton variant="ghost" icon={<Dices size={14} />} onClick={randomGame}>
          Random
        </GlowButton>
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
        <div className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-4 pb-8">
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
