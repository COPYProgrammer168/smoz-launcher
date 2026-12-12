import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { convertFileSrc } from "@tauri-apps/api/core";
import { useSearchParams } from "react-router-dom";
import {
  Clock,
  Copy,
  Download,
  Film,
  Flag,
  FolderOpen,
  HardDrive,
  Loader2,
  Pause,
  Play,
  Scissors,
  Search,
  Star,
  Trash2,
  Volume2,
  VolumeX,
  X,
} from "lucide-react";
import Button from "../components/ui/Button";
import GlassCard from "../components/GlassCard";
import HudFrame from "../components/HudFrame";
import Select from "../components/ui/Select";
import TextInput from "../components/ui/TextInput";
import { cn } from "../lib/cn";
import {
  db,
  type Clip,
  type ClipBufferStatus,
  type ClipEditDecision,
  type ClipEditSegment,
  type ClipSettings,
  type Game,
} from "../lib/db";
import { formatClock, formatDate } from "../lib/format";

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 MB";
  const gb = bytes / (1024 * 1024 * 1024);
  if (gb >= 1) return `${gb.toFixed(2)} GB`;
  return `${(bytes / (1024 * 1024)).toFixed(0)} MB`;
}

function errorText(value: unknown): string {
  return value instanceof Error ? value.message : String(value);
}

type SortKey = "newest" | "oldest" | "largest" | "longest";
type LibraryTab = "recording" | "clip";

export default function ClipsPage() {
  const [searchParams, setSearchParams] = useSearchParams();
  const [clips, setClips] = useState<Clip[]>([]);
  const [games, setGames] = useState<Game[]>([]);
  const [, setStatus] = useState<ClipBufferStatus | null>(null);
  const [storage, setStorage] = useState<[number, number]>([0, 0]);
  const [settings, setSettings] = useState<ClipSettings | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);

  const [search, setSearch] = useState("");
  const [gameFilter, setGameFilter] = useState("all");
  const [dateFilter, setDateFilter] = useState("all");
  const [favoritesOnly, setFavoritesOnly] = useState(false);
  const [sort, setSort] = useState<SortKey>("newest");

  const [selected, setSelected] = useState<Clip | null>(null);
  const [tab, setTab] = useState<LibraryTab>("recording");
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [joining, setJoining] = useState(false);

  const refresh = useCallback(async () => {
    try {
      const [nextClips, nextGames, nextStatus, nextSettings, nextStorage] = await Promise.all([
        db.listClips(),
        db.listGames(),
        db.clipBufferStatus(),
        db.getClipSettings(),
        db.clipStorageUsage(),
      ]);
      setClips(nextClips);
      setGames(nextGames);
      setStatus(nextStatus);
      setSettings(nextSettings);
      setStorage(nextStorage);
      setError(null);
    } catch (value) {
      setError(errorText(value));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  useEffect(() => {
    const clipId = searchParams.get("clipId");
    if (!clipId || clips.length === 0) return;
    const match = clips.find((clip) => clip.id === clipId);
    if (match) setSelected(match);
  }, [clips, searchParams]);

  useEffect(() => {
    const unlisteners: Array<() => void> = [];
    let disposed = false;
    const wire = async () => {
      for (const event of ["clip-saved", "clip-saved-ui", "clip-deleted"]) {
        const off = await listen(event, () => void refresh());
        if (disposed) {
          off();
          return;
        }
        unlisteners.push(off);
      }
    };
    void wire().catch(() => {});
    return () => {
      disposed = true;
      unlisteners.forEach((off) => off());
    };
  }, [refresh]);

  const filtered = useMemo(() => {
    const term = search.trim().toLowerCase();
    const now = Date.now();
    const cutoff =
      dateFilter === "today"
        ? now - 86_400_000
        : dateFilter === "week"
          ? now - 7 * 86_400_000
          : dateFilter === "month"
            ? now - 30 * 86_400_000
            : null;

    const rows = clips.filter((clip) => {
      if (clip.kind !== tab) return false;
      if (favoritesOnly && !clip.favorite) return false;
      if (gameFilter !== "all" && clip.gameId !== gameFilter) return false;
      if (cutoff !== null && new Date(clip.createdAt).getTime() < cutoff) return false;
      if (term) {
        const haystack = `${clip.gameName ?? ""} ${clip.path}`.toLowerCase();
        if (!haystack.includes(term)) return false;
      }
      return true;
    });

    return rows.sort((a, b) => {
      switch (sort) {
        case "oldest":
          return a.createdAt.localeCompare(b.createdAt);
        case "largest":
          return b.sizeBytes - a.sizeBytes;
        case "longest":
          return b.durationS - a.durationS;
        default:
          return b.createdAt.localeCompare(a.createdAt);
      }
    });
  }, [clips, search, gameFilter, dateFilter, favoritesOnly, sort, tab]);

  const runAction = async (id: string, action: () => Promise<unknown>) => {
    setBusyId(id);
    setError(null);
    try {
      await action();
      await refresh();
    } catch (value) {
      setError(errorText(value));
    } finally {
      setBusyId(null);
    }
  };

  const storageUsed = storage[0];
  const storageMax = storage[1];
  const storagePct = storageMax > 0 ? Math.min(100, (storageUsed / storageMax) * 100) : 0;
  const selectedClips = filtered.filter((clip) => selectedIds.has(clip.id));

  const createHighlightReel = async () => {
    if (selectedClips.length < 2) return;
    setJoining(true);
    setError(null);
    try {
      const parent = selectedClips[0];
      const edit: ClipEditDecision = {
        segments: selectedClips.map((clip) => ({
          clipId: clip.id,
          startSeconds: 0,
          endSeconds: clip.durationS,
        })),
        fadeInSeconds: 0,
        fadeOutSeconds: 0,
        muted: false,
      };
      await db.saveClipEdit(parent.id, edit);
      await db.exportClipEdit(parent.id, "lossless");
      setSelectedIds(new Set());
      await refresh();
    } catch (value) {
      setError(errorText(value));
    } finally {
      setJoining(false);
    }
  };

  return (
    <div className="mx-auto w-full max-w-6xl pb-10">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <p className="font-hud text-[12px] uppercase tracking-[0.3em] text-hud-muted">
            SMOZ // clips
          </p>
          <h1 className="mt-2 font-display text-2xl tracking-[0.12em] text-white">Clips</h1>
          <p className="mt-1 font-hud text-[12px] uppercase tracking-[0.18em] text-hud-muted">
            Instant replays saved from the rolling buffer
          </p>
        </div>
        <div className="flex items-center gap-2">
          <Button
            size="sm"
            variant="secondary"
            icon={<FolderOpen size={13} />}
            onClick={() =>
              settings &&
              void db
                .revealRecording(settings.clipsFolder || "")
                .catch((value) => setError(errorText(value)))
            }
          >
            Open folder
          </Button>
          <Button
            size="sm"
            icon={<Trash2 size={13} />}
            onClick={() =>
              void db
                .cleanupClipStorage()
                .then((count) => setError(count > 0 ? `Removed ${count} old clips.` : "Storage is within the limit."))
                .catch((value) => setError(errorText(value)))
            }
          >
            Clean up
          </Button>
        </div>
      </div>

      {error && (
        <p className="mt-4 rounded-[8px] border border-[color:var(--accent-warm)]/40 bg-[color:var(--accent-warm)]/10 px-3 py-2 font-hud text-[12px] text-[#FF8C9A]">
          {error}
        </p>
      )}

      <HudFrame label="storage // clips folder" className="mt-6">
        <div className="flex flex-wrap items-center gap-4">
          <HardDrive size={18} className="text-[color:var(--accent-soft)]" />
          <div className="min-w-0 flex-1">
            <div className="h-2 overflow-hidden rounded-full bg-white/[0.06]">
              <div
                className={cn(
                  "h-full rounded-full transition-all",
                  storagePct > 90 ? "bg-[#FF6B6B]" : "bg-[color:var(--accent-soft)]",
                )}
                style={{ width: `${storagePct}%` }}
              />
            </div>
          </div>
          <span className="font-hud text-[11px] uppercase tracking-[0.13em] text-hud-muted">
            {formatBytes(storageUsed)} / {formatBytes(storageMax)}
          </span>
        </div>
      </HudFrame>

      <div
        className="mt-5 flex w-fit gap-1 rounded-[8px] border border-[color:var(--border-gold)] bg-black/30 p-1"
        role="tablist"
        aria-label="Clip library"
      >
        {([
          ["recording", "Recordings"],
          ["clip", "Clips"],
        ] as const).map(([value, label]) => {
          const count = clips.filter((clip) => clip.kind === value).length;
          return (
            <button
              key={value}
              type="button"
              role="tab"
              aria-selected={tab === value}
              onClick={() => {
                setTab(value);
              }}
              className={cn(
                "rounded-[6px] px-4 py-2 font-hud text-[11px] uppercase tracking-[0.15em] transition",
                tab === value
                  ? "bg-[color:var(--accent-soft)]/15 text-[color:var(--accent-soft)]"
                  : "text-hud-muted hover:text-white",
              )}
            >
              {label} <span className="ml-1 opacity-70">{count}</span>
            </button>
          );
        })}
      </div>

      <div className="mt-6 flex flex-wrap items-center gap-3">
        <div className="relative min-w-[200px] flex-1">
          <Search size={14} className="absolute left-3 top-1/2 -translate-y-1/2 text-hud-muted" />
          <TextInput
            className="pl-9"
            placeholder={`Search ${tab === "recording" ? "recordings" : "clips"}...`}
            value={search}
            onChange={(event) => setSearch(event.target.value)}
          />
        </div>
        <Select
          value={gameFilter}
          onChange={setGameFilter}
          className="min-w-[160px]"
          options={[
            { value: "all", label: "All games" },
            ...games.map((game) => ({ value: game.id, label: game.name })),
          ]}
        />
        <Select
          value={dateFilter}
          onChange={setDateFilter}
          className="min-w-[140px]"
          options={[
            { value: "all", label: "Any date" },
            { value: "today", label: "Today" },
            { value: "week", label: "This week" },
            { value: "month", label: "This month" },
          ]}
        />
        <Select
          value={sort}
          onChange={(value) => setSort(value as SortKey)}
          className="min-w-[140px]"
          options={[
            { value: "newest", label: "Newest" },
            { value: "oldest", label: "Oldest" },
            { value: "largest", label: "Largest" },
            { value: "longest", label: "Longest" },
          ]}
        />
        <button
          type="button"
          onClick={() => setFavoritesOnly((value) => !value)}
          aria-pressed={favoritesOnly}
          className={cn(
            "flex items-center gap-1.5 rounded-[6px] border px-3 py-2 font-hud text-[11px] uppercase tracking-[0.13em] transition",
            favoritesOnly
              ? "border-[color:var(--accent-soft)]/60 text-[color:var(--accent-soft)]"
              : "border-[color:var(--border-gold)] text-hud-muted",
          )}
        >
          <Star size={12} />
          Favorites
        </button>
      </div>

      {selectedClips.length > 0 && (
        <div className="mt-3 flex flex-wrap items-center gap-3 rounded-[8px] border border-[color:var(--border-gold)] bg-black/25 px-3 py-2">
          <span className="font-hud text-[11px] uppercase tracking-[0.12em] text-hud-muted">
            {selectedClips.length} selected
          </span>
          <Button
            size="sm"
            disabled={joining || selectedClips.length < 2}
            onClick={() => void createHighlightReel()}
          >
            {joining ? "Creating reel..." : "Create highlight reel"}
          </Button>
          <Button size="sm" variant="ghost" onClick={() => setSelectedIds(new Set())}>
            Clear selection
          </Button>
        </div>
      )}

      <HudFrame
        className="mt-6"
        label={`${tab === "recording" ? "recordings" : "clips"} // ${filtered.length}`}
      >
        {loading ? (
          <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
            {Array.from({ length: 6 }).map((_, index) => (
              <div key={index} className="animate-pulse rounded-[10px] border border-[color:var(--border-gold)] p-2">
                <div className="aspect-video rounded-[6px] bg-white/[0.05]" />
                <div className="mt-2 h-3 w-2/3 rounded bg-white/[0.05]" />
                <div className="mt-2 h-2 w-1/3 rounded bg-white/[0.04]" />
              </div>
            ))}
          </div>
        ) : filtered.length === 0 ? (
          <div className="flex flex-col items-center gap-2 py-10 text-center">
            <Film size={26} className="text-hud-muted/50" />
            <p className="font-hud text-[12px] uppercase tracking-[0.18em] text-hud-muted">
              {clips.every((clip) => clip.kind !== tab)
                ? tab === "recording"
                  ? "No recordings yet"
                  : "No derived clips yet"
                : "No items match the filters"}
            </p>
            <p className="font-hud text-[12px] text-hud-muted/60">
              {tab === "recording"
                ? "Save a replay with F8 while a game is running."
                : "Select a recording and use the editor to create clips."}
            </p>
          </div>
        ) : (
          <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
            {filtered.map((clip) => (
              <GlassCard key={clip.id} className="overflow-hidden p-2">
                <div className="relative">
                  <button
                    type="button"
                    onClick={() => setSelected(clip)}
                    aria-label={`Open ${clip.gameName ?? "recording"} ${formatClock(clip.durationS)}`}
                    className="group relative block aspect-video w-full overflow-hidden rounded-[6px] border border-[color:var(--border-gold)] bg-black/60"
                  >
                    {clip.thumbPath ? (
                      <img
                        src={convertFileSrc(clip.thumbPath)}
                        alt=""
                        className="h-full w-full object-cover transition group-hover:scale-105"
                        loading="lazy"
                      />
                    ) : (
                      <div className="grid h-full w-full place-items-center">
                        <Film size={22} className="text-hud-muted/50" />
                      </div>
                    )}
                    <span className="absolute right-1.5 top-1.5 rounded bg-black/70 px-1.5 py-0.5 font-hud text-[10px] tracking-[0.08em] text-white">
                      {formatClock(clip.durationS)}
                    </span>
                    <span className="absolute inset-0 grid place-items-center bg-black/0 opacity-0 transition group-hover:bg-black/25 group-hover:opacity-100">
                      <Play size={26} className="text-white drop-shadow" />
                    </span>
                  </button>
                  <label className="absolute left-2 top-2 grid h-6 w-6 cursor-pointer place-items-center rounded bg-black/75">
                    <input
                      type="checkbox"
                      checked={selectedIds.has(clip.id)}
                      onChange={(event) =>
                        setSelectedIds((previous) => {
                          const next = new Set(previous);
                          if (event.target.checked) next.add(clip.id);
                          else next.delete(clip.id);
                          return next;
                        })
                      }
                      aria-label={`Select ${clip.gameName ?? "clip"} for a highlight reel`}
                      className="accent-[color:var(--accent-soft)]"
                    />
                  </label>
                </div>

                <div className="mt-2 flex items-start justify-between gap-2 px-1">
                  <div className="min-w-0">
                    <p className="truncate font-display text-[13px] tracking-[0.05em] text-white">
                      {clip.gameName ?? "Clip"}
                    </p>
                    <p className="mt-0.5 flex flex-wrap items-center gap-2 font-hud text-[10px] uppercase tracking-[0.1em] text-hud-muted">
                      <span className="flex items-center gap-1">
                        <Clock size={10} />
                        {formatDate(clip.createdAt)}
                      </span>
                      <span>{formatBytes(clip.sizeBytes)}</span>
                      <span title="Bookmarks" aria-label={`${clip.markers.length} bookmarks`}>
                        ⚑ {clip.markers.length}
                      </span>
                    </p>
                  </div>
                  <div className="flex shrink-0 items-center gap-1">
                    <button
                      type="button"
                      aria-label={clip.favorite ? "Unfavorite clip" : "Favorite clip"}
                      onClick={() =>
                        void runAction(clip.id, () => db.toggleClipFavorite(clip.id))
                      }
                      className={cn(
                        "grid h-7 w-7 place-items-center rounded-[5px] transition",
                        clip.favorite
                          ? "text-[color:var(--accent-soft)]"
                          : "text-hud-muted hover:text-white",
                      )}
                    >
                      <Star size={13} fill={clip.favorite ? "currentColor" : "none"} />
                    </button>
                    <button
                      type="button"
                      aria-label="Delete clip"
                      disabled={busyId === clip.id}
                      onClick={() => {
                        if (!window.confirm("Move this clip to the Recycle Bin?")) return;
                        void runAction(clip.id, () => db.recycleClip(clip.id));
                      }}
                      className="grid h-7 w-7 place-items-center rounded-[5px] text-hud-muted transition hover:text-[#FF8C9A]"
                    >
                      {busyId === clip.id ? (
                        <Loader2 size={13} className="animate-spin" />
                      ) : (
                        <Trash2 size={13} />
                      )}
                    </button>
                  </div>
                </div>
              </GlassCard>
            ))}
          </div>
        )}
      </HudFrame>

      {selected && (
        <ClipViewer
          key={selected.id}
          clip={selected}
          onClose={() => {
            setSelected(null);
            if (searchParams.has("clipId")) {
              const next = new URLSearchParams(searchParams);
              next.delete("clipId");
              setSearchParams(next, { replace: true });
            }
          }}
          onChanged={(updated) => {
            setSelected(updated);
            void refresh();
          }}
          onError={setError}
        />
      )}
    </div>
  );
}

// ---------------------------------------------------------------------------
// Viewer + trim editor
// ---------------------------------------------------------------------------

function ClipViewer({
  clip,
  onClose,
  onChanged,
  onError,
}: {
  clip: Clip;
  onClose: () => void;
  onChanged: (clip: Clip) => void;
  onError: (message: string) => void;
}) {
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const [playing, setPlaying] = useState(false);
  const [muted, setMuted] = useState(false);
  const [volume, setVolume] = useState(1);
  const [rate, setRate] = useState(1);
  const [current, setCurrent] = useState(0);
  const [duration, setDuration] = useState(clip.durationS || 0);
  const [segments, setSegments] = useState<ClipEditSegment[]>(
    clip.edit?.segments.length
      ? clip.edit.segments
      : [{ clipId: clip.id, startSeconds: 0, endSeconds: clip.durationS || 0 }],
  );
  const [activeSegment, setActiveSegment] = useState(0);
  const activeRange = segments[activeSegment] ?? {
    clipId: clip.id,
    startSeconds: 0,
    endSeconds: clip.durationS || 0,
  };
  const trimStart = activeRange.startSeconds;
  const trimEnd = activeRange.endSeconds;
  const [fadeIn, setFadeIn] = useState(clip.edit?.fadeInSeconds ?? 0);
  const [fadeOut, setFadeOut] = useState(clip.edit?.fadeOutSeconds ?? 0);
  const [exportMuted, setExportMuted] = useState(clip.edit?.muted ?? false);
  const [mode, setMode] = useState<"lossless" | "precise">("lossless");
  const [busy, setBusy] = useState<string | null>(null);
  const [renameValue, setRenameValue] = useState("");
  const [renaming, setRenaming] = useState(false);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        onClose();
        return;
      }
      if (
        event.target instanceof HTMLElement &&
        (event.target.isContentEditable ||
          ["INPUT", "TEXTAREA", "SELECT"].includes(event.target.tagName))
      ) {
        return;
      }
      const video = videoRef.current;
      if (!video) return;
      if (event.code === "Space") {
        event.preventDefault();
        void (video.paused ? video.play() : video.pause());
      }
      if (event.key.toLowerCase() === "k") {
        event.preventDefault();
        void (video.paused ? video.play() : video.pause());
      }
      if (event.key.toLowerCase() === "j") {
        video.currentTime = Math.max(0, video.currentTime - 10);
      }
      if (event.key.toLowerCase() === "l") {
        video.currentTime = Math.min(video.duration || 0, video.currentTime + 10);
      }
      if (event.code === "ArrowLeft") video.currentTime = Math.max(0, video.currentTime - 5);
      if (event.code === "ArrowRight") {
        video.currentTime = Math.min(video.duration || 0, video.currentTime + 5);
      }
      if (event.code === "KeyM") setMuted((value) => !value);
      if (event.key === ",") video.currentTime = Math.max(0, video.currentTime - 1 / 60);
      if (event.key === ".") video.currentTime = Math.min(video.duration || 0, video.currentTime + 1 / 60);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  useEffect(() => {
    if (videoRef.current) videoRef.current.muted = muted;
  }, [muted]);
  useEffect(() => {
    if (videoRef.current) videoRef.current.volume = volume;
  }, [volume]);
  useEffect(() => {
    if (videoRef.current) videoRef.current.playbackRate = rate;
  }, [rate]);

  const action = async (label: string, run: () => Promise<unknown>) => {
    setBusy(label);
    try {
      await run();
    } catch (value) {
      onError(errorText(value));
    } finally {
      setBusy(null);
    }
  };

  const currentEdit = (): ClipEditDecision => ({
    segments,
    fadeInSeconds: fadeIn,
    fadeOutSeconds: fadeOut,
    muted: exportMuted,
  });

  const saveEdit = async () => {
    const updated = await db.saveClipEdit(clip.id, currentEdit());
    onChanged(updated);
    return updated;
  };

  const exportEdit = () =>
    void action("export", async () => {
      await saveEdit();
      const created = await db.exportClipEdit(clip.id, mode);
      onChanged(created);
    });

  const setActiveRange = (startSeconds: number, endSeconds: number) => {
    setSegments((previous) =>
      previous.map((segment, index) =>
        index === activeSegment ? { ...segment, startSeconds, endSeconds } : segment,
      ),
    );
  };

  const splitAtPlayhead = () => {
    const point = current;
    if (point <= trimStart + 0.1 || point >= trimEnd - 0.1) return;
    setSegments((previous) => [
      ...previous.slice(0, activeSegment),
      { ...activeRange, endSeconds: point },
      { ...activeRange, startSeconds: point },
      ...previous.slice(activeSegment + 1),
    ]);
    setActiveSegment(activeSegment + 1);
  };

  const removeActiveSegment = () => {
    if (segments.length < 2) return;
    const next = segments.filter((_, index) => index !== activeSegment);
    setSegments(next);
    setActiveSegment(Math.min(activeSegment, next.length - 1));
  };

  const moveActiveSegment = (direction: -1 | 1) => {
    const target = activeSegment + direction;
    if (target < 0 || target >= segments.length) return;
    setSegments((previous) => {
      const next = [...previous];
      [next[activeSegment], next[target]] = [next[target], next[activeSegment]];
      return next;
    });
    setActiveSegment(target);
  };

  const pct = (value: number) => (duration > 0 ? (value / duration) * 100 : 0);

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center overflow-y-auto bg-black/85 p-4 backdrop-blur-sm"
      role="dialog"
      aria-modal="true"
      onClick={onClose}
    >
      <div className="my-auto w-full max-w-4xl" onClick={(event) => event.stopPropagation()}>
        <div className="mb-2 flex items-center justify-between gap-4">
          <p className="truncate font-display text-[15px] tracking-[0.08em] text-white">
            {clip.gameName ?? "Clip"} · {formatDate(clip.createdAt)}
          </p>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close"
            className="grid h-8 w-8 place-items-center rounded-[8px] border border-[color:var(--border-gold)] text-hud-muted transition hover:text-white"
          >
            <X size={15} />
          </button>
        </div>

        <div className="overflow-hidden rounded-[10px] border border-[color:var(--border-gold)] bg-black">
          <video
            ref={videoRef}
            src={convertFileSrc(clip.path)}
            className="max-h-[55vh] w-full bg-black"
            onPlay={() => setPlaying(true)}
            onPause={() => setPlaying(false)}
            onTimeUpdate={(event) => setCurrent(event.currentTarget.currentTime)}
            onLoadedMetadata={(event) => {
              const value = event.currentTarget.duration;
              if (Number.isFinite(value)) {
                setDuration(value);
                setSegments((previous) =>
                  previous.length === 1 && previous[0].clipId === clip.id
                    ? [{ ...previous[0], endSeconds: Math.min(previous[0].endSeconds || value, value) }]
                    : previous,
                );
              }
            }}
            onClick={() => {
              const video = videoRef.current;
              if (!video) return;
              void (video.paused ? video.play() : video.pause());
            }}
          />
          <div className="flex flex-wrap items-center gap-3 border-t border-[color:var(--border-gold)] bg-black/40 px-3 py-2">
            <button
              type="button"
              onClick={() => {
                const video = videoRef.current;
                if (!video) return;
                void (video.paused ? video.play() : video.pause());
              }}
              className="grid h-8 w-8 place-items-center rounded-[6px] border border-[color:var(--border-gold)] text-white"
              aria-label={playing ? "Pause" : "Play"}
            >
              {playing ? <Pause size={14} /> : <Play size={14} />}
            </button>
            <span className="font-hud text-[11px] tracking-[0.08em] text-hud-muted">
              {formatClock(current)} / {formatClock(duration)}
            </span>
            <input
              type="range"
              min={0}
              max={Math.max(duration, 0.1)}
              step={0.05}
              value={current}
              onChange={(event) => {
                const value = Number(event.target.value);
                setCurrent(value);
                if (videoRef.current) videoRef.current.currentTime = value;
              }}
              className="min-w-[120px] flex-1 accent-[color:var(--accent-soft)]"
              aria-label="Seek"
            />
            <button
              type="button"
              onClick={() => setMuted((value) => !value)}
              className="text-hud-muted transition hover:text-white"
              aria-label={muted ? "Unmute" : "Mute"}
            >
              {muted ? <VolumeX size={15} /> : <Volume2 size={15} />}
            </button>
            <input
              type="range"
              min={0}
              max={1}
              step={0.05}
              value={volume}
              onChange={(event) => setVolume(Number(event.target.value))}
              className="w-20 accent-[color:var(--accent-soft)]"
              aria-label="Volume"
            />
            <Select
              value={String(rate)}
              onChange={(value) => setRate(Number(value))}
              className="w-[84px]"
              options={[
                { value: "0.5", label: "0.5x" },
                { value: "1", label: "1x" },
                { value: "1.5", label: "1.5x" },
                { value: "2", label: "2x" },
              ]}
            />
            <button
              type="button"
              onClick={() => {
                if (videoRef.current) {
                  videoRef.current.currentTime = Math.max(0, current - 1 / 60);
                }
              }}
              className="font-hud text-[11px] text-hud-muted transition hover:text-white"
              aria-label="Previous frame"
              title="Previous frame (,)"
            >
              , frame
            </button>
            <button
              type="button"
              onClick={() => {
                if (videoRef.current) {
                  videoRef.current.currentTime = Math.min(duration, current + 1 / 60);
                }
              }}
              className="font-hud text-[11px] text-hud-muted transition hover:text-white"
              aria-label="Next frame"
              title="Next frame (.)"
            >
              . frame
            </button>
            <button
              type="button"
              onClick={() => void videoRef.current?.requestFullscreen?.()}
              className="font-hud text-[11px] uppercase tracking-[0.12em] text-hud-muted transition hover:text-white"
            >
              Fullscreen
            </button>
          </div>
        </div>

        <HudFrame label="trim // timeline" className="mt-3">
          <div className="relative h-8 rounded-[6px] bg-white/[0.05]">
            <div
              className="absolute inset-y-0 bg-[color:var(--accent-soft)]/25"
              style={{ left: `${pct(trimStart)}%`, right: `${100 - pct(trimEnd)}%` }}
            />
            {clip.markers.map((marker, index) => (
              <span
                key={`${marker}-${index}`}
                title={`Bookmark at ${formatClock(marker)}`}
                className="absolute top-0 z-10 h-full w-px bg-[color:var(--accent-warm)]"
                style={{ left: `${pct(marker)}%` }}
              >
                <Flag size={10} className="-translate-y-1 text-[color:var(--accent-warm)]" />
              </span>
            ))}
            <input
              type="range"
              min={0}
              max={Math.max(duration, 0.1)}
              step={0.05}
              value={trimStart}
              onChange={(event) => {
                const value = Math.min(Number(event.target.value), trimEnd - 0.1);
                setActiveRange(value, trimEnd);
                if (videoRef.current) videoRef.current.currentTime = value;
              }}
              className="absolute inset-x-0 top-0 w-full accent-[color:var(--accent-soft)]"
              aria-label="Trim start"
            />
            <input
              type="range"
              min={0}
              max={Math.max(duration, 0.1)}
              step={0.05}
              value={trimEnd}
              onChange={(event) => {
                const value = Math.max(Number(event.target.value), trimStart + 0.1);
                setActiveRange(trimStart, value);
                if (videoRef.current) videoRef.current.currentTime = value;
              }}
              className="absolute inset-x-0 bottom-0 w-full accent-[color:var(--accent-warm)]"
              aria-label="Trim end"
            />
          </div>
          <div className="mt-2 flex flex-wrap items-center gap-3">
            <span className="font-hud text-[11px] tracking-[0.1em] text-hud-muted">
              Segment {activeSegment + 1}/{segments.length}: {formatClock(trimStart)} → {formatClock(trimEnd)} ({(trimEnd - trimStart).toFixed(1)}s)
            </span>
            <Select
              value={mode}
              onChange={(value) => setMode(value as "lossless" | "precise")}
              className="w-[190px]"
              options={[
                { value: "lossless", label: "Lossless (keyframe)" },
                { value: "precise", label: "Precise (re-encode)" },
              ]}
            />
            <Button
              size="sm"
              variant="secondary"
              disabled={busy !== null || current <= trimStart + 0.1 || current >= trimEnd - 0.1}
              onClick={splitAtPlayhead}
            >
              Split at playhead
            </Button>
            <Button
              size="sm"
              variant="secondary"
              disabled={segments.length < 2}
              onClick={removeActiveSegment}
            >
              Delete segment
            </Button>
            <Button
              size="sm"
              variant="secondary"
              disabled={activeSegment === 0}
              onClick={() => moveActiveSegment(-1)}
            >
              Move earlier
            </Button>
            <Button
              size="sm"
              variant="secondary"
              disabled={activeSegment === segments.length - 1}
              onClick={() => moveActiveSegment(1)}
            >
              Move later
            </Button>
            <Button
              size="sm"
              icon={<Scissors size={13} />}
              disabled={busy !== null || trimEnd - trimStart < 0.2}
              onClick={() =>
                void action("save-edit", async () => {
                  const updated = await saveEdit();
                  onChanged(updated);
                })
              }
            >
              Save edit
            </Button>
            <Button
              size="sm"
              icon={<Download size={13} />}
              disabled={busy !== null || segments.length === 0}
              onClick={exportEdit}
            >
              {busy === "export" ? "Exporting..." : "Export as new clip"}
            </Button>
          </div>
          <div className="mt-3 flex flex-wrap items-center gap-3">
            <label className="flex items-center gap-2 font-hud text-[10px] uppercase tracking-[0.1em] text-hud-muted">
              Fade in
              <input
                type="number"
                min={0}
                max={10}
                step={0.1}
                value={fadeIn}
                onChange={(event) => setFadeIn(Math.max(0, Number(event.target.value) || 0))}
                className="w-16 rounded border border-[color:var(--border-gold)] bg-black/50 px-2 py-1 text-white"
              />
              sec
            </label>
            <label className="flex items-center gap-2 font-hud text-[10px] uppercase tracking-[0.1em] text-hud-muted">
              Fade out
              <input
                type="number"
                min={0}
                max={10}
                step={0.1}
                value={fadeOut}
                onChange={(event) => setFadeOut(Math.max(0, Number(event.target.value) || 0))}
                className="w-16 rounded border border-[color:var(--border-gold)] bg-black/50 px-2 py-1 text-white"
              />
              sec
            </label>
            <label className="flex items-center gap-2 font-hud text-[10px] uppercase tracking-[0.1em] text-hud-muted">
              <input
                type="checkbox"
                checked={exportMuted}
                onChange={(event) => setExportMuted(event.target.checked)}
                className="accent-[color:var(--accent-soft)]"
              />
              Mute exported audio
            </label>
          </div>
          <div className="mt-3 flex flex-wrap gap-2" aria-label="Edit segments">
            {segments.map((segment, index) => (
              <button
                key={`${segment.clipId}-${index}`}
                type="button"
                aria-pressed={activeSegment === index}
                onClick={() => {
                  setActiveSegment(index);
                  if (videoRef.current) videoRef.current.currentTime = segment.startSeconds;
                }}
                className={cn(
                  "rounded border px-2 py-1 font-hud text-[10px] uppercase tracking-[0.1em]",
                  activeSegment === index
                    ? "border-[color:var(--accent-soft)] text-[color:var(--accent-soft)]"
                    : "border-[color:var(--border-gold)] text-hud-muted",
                )}
              >
                {index + 1}. {formatClock(segment.startSeconds)}–{formatClock(segment.endSeconds)}
              </button>
            ))}
          </div>
          {mode === "lossless" && (
            <p className="mt-1 font-hud text-[10px] uppercase tracking-[0.1em] text-hud-muted/70">
              Cuts snap to the nearest keyframe (1 s). Use precise mode for frame-accurate cuts.
            </p>
          )}
        </HudFrame>

        <HudFrame label="actions" className="mt-3">
          <div className="flex flex-wrap items-center gap-2">
            <Button
              size="sm"
              variant="secondary"
              icon={<FolderOpen size={13} />}
              onClick={() => void action("reveal", () => db.revealRecording(clip.path))}
            >
              Show in folder
            </Button>
            <Button
              size="sm"
              variant="secondary"
              icon={<Copy size={13} />}
              onClick={() => void action("copy", () => db.copyClipFile(clip.path))}
            >
              Copy file
            </Button>
            <Button
              size="sm"
              variant="secondary"
              icon={<Star size={13} />}
              onClick={() =>
                void action("favorite", async () => {
                  const favorite = await db.toggleClipFavorite(clip.id);
                  onChanged({ ...clip, favorite });
                })
              }
            >
              {clip.favorite ? "Unfavorite" : "Favorite"}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => setRenaming((value) => !value)}
            >
              Rename
            </Button>
            <span className="mx-1 h-5 w-px bg-[color:var(--border-gold)]" />
            <Button
              size="sm"
              variant="secondary"
              icon={<Download size={13} />}
              disabled={busy !== null}
              onClick={() => void action("vertical", () => db.exportClip(clip.id, "vertical"))}
            >
              9:16 Shorts
            </Button>
            <Button
              size="sm"
              variant="secondary"
              disabled={busy !== null}
              onClick={() => void action("webm", () => db.exportClip(clip.id, "webm"))}
            >
              WebM
            </Button>
            <Button
              size="sm"
              variant="secondary"
              disabled={busy !== null}
              onClick={() => void action("gif", () => db.exportClip(clip.id, "gif"))}
            >
              GIF
            </Button>
            <Button
              size="sm"
              variant="danger"
              icon={<Trash2 size={13} />}
              disabled={busy !== null}
              onClick={() => {
                if (!window.confirm("Move this clip to the Recycle Bin?")) return;
                void action("delete", async () => {
                  await db.recycleClip(clip.id);
                  onClose();
                });
              }}
            >
              Delete
            </Button>
          </div>
          {renaming && (
            <div className="mt-3 flex items-center gap-2">
              <TextInput
                autoFocus
                placeholder={clip.path.split(/[\\/]/).pop()?.replace(/\.[^.]+$/, "")}
                value={renameValue}
                onChange={(event) => setRenameValue(event.target.value)}
              />
              <Button
                size="sm"
                disabled={busy !== null || !renameValue.trim()}
                onClick={() =>
                  void action("rename", async () => {
                    const updated = await db.renameClip(clip.id, renameValue);
                    setRenaming(false);
                    setRenameValue("");
                    onChanged(updated);
                  })
                }
              >
                Save name
              </Button>
            </div>
          )}
          {busy && (
            <p className="mt-2 flex items-center gap-2 font-hud text-[11px] uppercase tracking-[0.12em] text-hud-muted">
              <Loader2 size={12} className="animate-spin" /> Working...
            </p>
          )}
        </HudFrame>
      </div>
    </div>
  );
}
