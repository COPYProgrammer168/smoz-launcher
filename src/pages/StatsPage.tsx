import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { listen } from "@tauri-apps/api/event";
import { useNavigate } from "react-router-dom";
import {
  Activity,
  CalendarDays,
  Clock,
  Flame,
  Gamepad2,
  Film,
  Loader2,
  Sparkles,
  Trophy,
} from "lucide-react";
import {
  Bar,
  BarChart,
  CartesianGrid,
  Cell,
  Line,
  LineChart,
  Pie,
  PieChart,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import GlassCard from "../components/GlassCard";
import HudFrame from "../components/HudFrame";
import { cn } from "../lib/cn";
import { db, type Clip, type StatsSnapshot } from "../lib/db";
import { formatDate, formatDuration, formatHours } from "../lib/format";

type Range = "7d" | "30d" | "all";

const RANGES: Array<{ value: Range; label: string }> = [
  { value: "7d", label: "7 days" },
  { value: "30d", label: "30 days" },
  { value: "all", label: "All time" },
];

const COLORS = ["#FDC753", "#F5A623", "#FFE08A", "#F0605A", "#8D7CF6", "#4FD1C5", "#A0A0A0"];

function ChartTooltip({ active, payload, label }: any) {
  if (!active || !payload?.length) return null;
  const point = payload[0]?.payload ?? {};
  return (
      <div className="rounded-[8px] border border-[color:var(--border-gold)] bg-deep/95 px-3 py-2 font-hud text-[12px] shadow-lg">
      <p className="uppercase tracking-[0.16em] text-hud-muted">{point.name ?? label}</p>
      <p className="mt-1 text-[color:var(--accent-soft)]">
        {formatHours(Number(point.seconds ?? 0))}
      </p>
    </div>
  );
}

function SummaryCard({
  icon,
  label,
  value,
  hint,
}: {
  icon: ReactNode;
  label: string;
  value: string;
  hint?: string;
}) {
  return (
    <GlassCard className="p-4">
      <div className="flex items-center gap-2 text-[color:var(--accent-soft)]">
        {icon}
        <p className="font-hud text-[12px] uppercase tracking-[0.22em] text-hud-muted">{label}</p>
      </div>
      <p className="mt-2 font-display text-xl tracking-[0.08em] text-white">{value}</p>
      {hint && <p className="mt-1 font-hud text-[12px] uppercase tracking-[0.16em] text-hud-muted/70">{hint}</p>}
    </GlassCard>
  );
}

export default function StatsPage() {
  const navigate = useNavigate();
  const [range, setRange] = useState<Range>("7d");
  const [stats, setStats] = useState<StatsSnapshot | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [clips, setClips] = useState<Clip[]>([]);

  useEffect(() => {
    void db
      .listClips()
      .then(setClips)
      .catch(() => setClips([]));
  }, []);

  const clipsBySession = useMemo(() => {
    const grouped = new Map<string, Clip[]>();
    for (const clip of clips) {
      if (!clip.sessionId) continue;
      const list = grouped.get(clip.sessionId) ?? [];
      list.push(clip);
      grouped.set(clip.sessionId, list);
    }
    for (const list of grouped.values()) {
      list.sort((a, b) => a.offsetInSessionS - b.offsetInSessionS);
    }
    return grouped;
  }, [clips]);

  const load = useCallback(async (value: Range) => {
    setLoading(true);
    setError(null);
    try {
      const snapshot = await db.getStats(value);
      setStats(snapshot);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load(range);
  }, [load, range]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;
    void listen("session-ended", () => {
      void load(range);
    })
      .then((off) => {
        if (disposed) off();
        else unlisten = off;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [load, range]);

  const gameData = useMemo(
    () =>
      (stats?.perGame ?? []).slice(0, 8).map((game) => ({
        name: game.name.length > 18 ? `${game.name.slice(0, 17)}...` : game.name,
        hours: Number((game.seconds / 3600).toFixed(2)),
        seconds: game.seconds,
      })),
    [stats],
  );

  const dayData = useMemo(
    () =>
      (stats?.perDay ?? []).map((day) => ({
        name: day.date.slice(5),
        hours: Number((day.seconds / 3600).toFixed(2)),
        seconds: day.seconds,
      })),
    [stats],
  );

  const pieData = useMemo(() => {
    const top = (stats?.perGame ?? []).slice(0, 5).map((game) => ({
      name: game.name,
      seconds: game.seconds,
    }));
    const rest = (stats?.perGame ?? []).slice(5).reduce((sum, game) => sum + game.seconds, 0);
    if (rest > 0) top.push({ name: "Other", seconds: rest });
    return top;
  }, [stats]);

  const maxHourSeconds = useMemo(
    () => Math.max(1, ...(stats?.hours ?? []).map((hour) => hour.seconds)),
    [stats],
  );

  const peakHour = useMemo(() => {
    const best = (stats?.hours ?? []).reduce(
      (current, hour) => (hour.seconds > current.seconds ? hour : current),
      { hour: 0, seconds: 0 },
    );
    return best.seconds > 0 ? best : null;
  }, [stats]);

  const longestGame = useMemo(() => {
    if (!stats?.longestSession) return "Unknown";
    return (
      stats.perGame.find((game) => game.gameId === stats.longestSession?.gameId)?.name ?? "Unknown"
    );
  }, [stats]);

  return (
    <section className="flex min-h-full flex-col gap-5">
      <header className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <p className="font-hud text-[12px] uppercase tracking-[0.4em] text-[color:var(--accent-soft)]">
            Telemetry
          </p>
          <h1 className="mt-2 font-display text-3xl tracking-[0.12em] text-white">Stats</h1>
          <p className="mt-2 font-hud text-sm tracking-[0.16em] text-hud-muted">
            Playtime archived from your local sessions
          </p>
        </div>
        <div className="flex gap-1 rounded-[8px] border border-[color:var(--border-gold)] bg-black/30 p-1">
          {RANGES.map((option) => (
            <button
              key={option.value}
              type="button"
              onClick={() => setRange(option.value)}
              className={cn(
                "rounded-[8px] px-3 py-1.5 font-hud text-[12px] uppercase tracking-[0.16em] transition-colors",
                range === option.value
                  ? "bg-[color:var(--accent-soft)]/15 text-[color:var(--accent-soft)]"
                  : "text-hud-muted hover:text-white",
              )}
            >
              {option.label}
            </button>
          ))}
        </div>
      </header>

      {loading && !stats && (
        <GlassCard className="flex min-h-[240px] items-center justify-center gap-3">
          <Loader2 size={18} className="animate-spin text-[color:var(--accent-soft)]" />
          <p className="font-hud text-[12px] uppercase tracking-[0.22em] text-hud-muted">
            Loading session data...
          </p>
        </GlassCard>
      )}

      {error && (
        <p className="border-l-2 border-red-500/60 pl-3 font-hud text-[12px] text-red-300">{error}</p>
      )}

      {stats && stats.sessionCount === 0 && !loading && (
        <GlassCard className="flex min-h-[280px] flex-col items-center justify-center gap-3 text-center">
          <Sparkles size={26} className="text-[color:var(--accent-soft)]/70" />
          <p className="font-display text-sm tracking-[0.24em] text-white/80">NO SESSIONS YET</p>
          <p className="max-w-sm text-xs text-hud-muted">
            Launch a game from the library and let it run for a moment. Playtime, streaks and charts
            will build up here automatically.
          </p>
        </GlassCard>
      )}

      {stats && stats.sessionCount > 0 && (
        <>
          <div className="grid grid-cols-2 gap-3 xl:grid-cols-4">
            <SummaryCard
              icon={<Clock size={14} />}
              label="Total playtime"
              value={formatHours(stats.totalSeconds)}
              hint={`${stats.activeDays} active day${stats.activeDays === 1 ? "" : "s"}`}
            />
            <SummaryCard
              icon={<Activity size={14} />}
              label="Sessions"
              value={String(stats.sessionCount)}
              hint={`${formatDuration(Math.round(stats.totalSeconds / Math.max(1, stats.sessionCount)))} avg`}
            />
            <SummaryCard
              icon={<Gamepad2 size={14} />}
              label="Games played"
              value={String(stats.gamesPlayed)}
            />
            <SummaryCard
              icon={<Flame size={14} />}
              label="Play streak"
              value={`${stats.streakDays} day${stats.streakDays === 1 ? "" : "s"}`}
              hint={stats.streakDays > 0 ? "Keep it alive" : "Start one today"}
            />
          </div>

          <div className="grid gap-4 xl:grid-cols-[1.4fr_1fr]">
            <HudFrame label="playtime // per game">
              <div className="rounded-[8px] border border-[color:var(--border-gold)] bg-black/20 p-3">
                <ResponsiveContainer width="100%" height={260}>
                  <BarChart data={gameData} layout="vertical" margin={{ top: 4, right: 16, bottom: 4, left: 4 }}>
                    <CartesianGrid stroke="rgba(255,255,255,0.06)" horizontal={false} />
                    <XAxis
                      type="number"
                      tick={{ fill: "#a0a0a0", fontSize: 10 }}
                      tickLine={false}
                      axisLine={false}
                    />
                    <YAxis
                      type="category"
                      dataKey="name"
                      width={128}
                      tick={{ fill: "#f0f0f0", fontSize: 10 }}
                      tickLine={false}
                      axisLine={false}
                    />
                    <Tooltip content={<ChartTooltip />} cursor={{ fill: "rgba(255,212,121,0.06)" }} />
                    <Bar dataKey="hours" radius={[0, 2, 2, 0]}>
                      {gameData.map((entry, index) => (
                        <Cell key={entry.name} fill={COLORS[index % COLORS.length]} />
                      ))}
                    </Bar>
                  </BarChart>
                </ResponsiveContainer>
              </div>
            </HudFrame>

            <HudFrame label="share // distribution">
              <div className="flex items-center gap-4">
                <div className="h-[220px] w-1/2 min-w-[150px]">
                  <ResponsiveContainer width="100%" height={220}>
                    <PieChart>
                      <Pie
                        data={pieData}
                        dataKey="seconds"
                        nameKey="name"
                        innerRadius={52}
                        outerRadius={78}
                        paddingAngle={2}
                        stroke="none"
                      >
                        {pieData.map((entry, index) => (
                          <Cell key={entry.name} fill={COLORS[index % COLORS.length]} />
                        ))}
                      </Pie>
                      <Tooltip content={<ChartTooltip />} />
                    </PieChart>
                  </ResponsiveContainer>
                </div>
                <ul className="min-w-0 flex-1 space-y-2">
                  {pieData.map((entry, index) => (
                    <li key={entry.name} className="flex items-center gap-2">
                      <span
                        className="h-2 w-2 shrink-0 rounded-full"
                        style={{ backgroundColor: COLORS[index % COLORS.length] }}
                      />
                      <span className="min-w-0 flex-1 truncate font-hud text-[12px] text-white/80">
                        {entry.name}
                      </span>
                      <span className="font-mono text-[12px] text-hud-muted">
                        {formatHours(entry.seconds)}
                      </span>
                    </li>
                  ))}
                </ul>
              </div>
            </HudFrame>
          </div>

          <HudFrame label="activity // per day">
            <div className="rounded-[8px] border border-[color:var(--border-gold)] bg-black/20 p-3">
              <ResponsiveContainer width="100%" height={200}>
                <LineChart data={dayData} margin={{ top: 4, right: 12, bottom: 4, left: 0 }}>
                  <CartesianGrid stroke="rgba(255,255,255,0.06)" vertical={false} />
                  <XAxis
                    dataKey="name"
                    tick={{ fill: "#a0a0a0", fontSize: 10 }}
                    tickLine={false}
                    axisLine={false}
                    minTickGap={16}
                  />
                  <YAxis
                    tick={{ fill: "#a0a0a0", fontSize: 10 }}
                    tickLine={false}
                    axisLine={false}
                    width={34}
                  />
                  <Tooltip content={<ChartTooltip />} />
                  <Line
                    type="monotone"
                    dataKey="hours"
                    stroke="#FDC753"
                    strokeWidth={2}
                    dot={false}
                    activeDot={{ r: 3, fill: "#FDC753" }}
                  />
                </LineChart>
              </ResponsiveContainer>
            </div>
          </HudFrame>

          <div className="grid gap-4 xl:grid-cols-[1.4fr_1fr]">
            <HudFrame label="sessions // time of day">
              <div className="grid grid-cols-12 gap-1">
                {(stats.hours ?? []).map((hour) => {
                  const intensity = hour.seconds / maxHourSeconds;
                  return (
                    <div key={hour.hour} className="flex flex-col items-center gap-1">
                      <div
                        title={`${String(hour.hour).padStart(2, "0")}:00 - ${formatHours(hour.seconds)}`}
                        className="h-8 w-full rounded-[2px] border border-[color:var(--border-gold)]"
                        style={{
                          backgroundColor:
                            hour.seconds > 0
                              ? `rgba(255, 212, 121, ${0.08 + intensity * 0.65})`
                              : "rgba(255,255,255,0.025)",
                        }}
                      />
                      {hour.hour % 3 === 0 && (
                        <span className="font-mono text-[12px] text-hud-muted/70">
                          {String(hour.hour).padStart(2, "0")}
                        </span>
                      )}
                    </div>
                  );
                })}
              </div>
              <div className="mt-4 flex flex-wrap gap-x-6 gap-y-2">
                <p className="flex items-center gap-2 font-hud text-[12px] uppercase tracking-[0.14em] text-hud-muted">
                  <Clock size={13} className="text-[color:var(--accent-soft)]" />
                  Peak hour:{" "}
                  <span className="text-white">
                    {peakHour ? `${String(peakHour.hour).padStart(2, "0")}:00` : "--"}
                  </span>
                </p>
                <p className="flex items-center gap-2 font-hud text-[12px] uppercase tracking-[0.14em] text-hud-muted">
                  <CalendarDays size={13} className="text-[color:var(--accent-soft)]" />
                  Most active:{" "}
                  <span className="text-white">
                    {peakHour ? formatHours(peakHour.seconds) : "--"}
                  </span>
                </p>
              </div>
            </HudFrame>

            <div className="flex flex-col gap-3">
              <HudFrame label="top // sessions">
                <ul className="space-y-2">
                  {(stats.perGame ?? []).slice(0, 5).map((game, index) => (
                    <li key={game.gameId} className="flex items-center gap-3">
                      <span className="grid h-5 w-5 shrink-0 place-items-center rounded-[8px] border border-[color:var(--accent-soft)]/30 font-mono text-[12px] text-[color:var(--accent-soft)]">
                        {index + 1}
                      </span>
                      <span className="min-w-0 flex-1 truncate font-hud text-[12px] text-white/85">
                        {game.name}
                      </span>
                      <span className="font-mono text-[12px] text-hud-muted">
                        {formatHours(game.seconds)}
                      </span>
                    </li>
                  ))}
                </ul>
              </HudFrame>

              <HudFrame label="clips // session markers">
                {clips.length === 0 ? (
                  <p className="font-hud text-[11px] uppercase tracking-[0.13em] text-hud-muted/70">
                    No clips saved yet.
                  </p>
                ) : (
                  <ul className="space-y-2">
                    {clips.slice(0, 6).map((clip) => (
                      <li key={clip.id} className="flex items-center gap-2">
                        <Film size={12} className="shrink-0 text-[color:var(--accent-soft)]" />
                        <button
                          type="button"
                          onClick={() => navigate(`/clips?clipId=${encodeURIComponent(clip.id)}`)}
                          className="min-w-0 flex-1 truncate text-left font-hud text-[12px] text-white/85 transition hover:text-[color:var(--accent-soft)]"
                          title={clip.path}
                        >
                          {clip.gameName ?? "Clip"} · {formatDate(clip.createdAt)}
                        </button>
                        <span className="shrink-0 font-mono text-[11px] text-hud-muted">
                          {clipsBySession.get(clip.sessionId ?? "")?.length
                            ? `${clip.offsetInSessionS}s`
                            : `${clip.durationS.toFixed(0)}s`}
                        </span>
                      </li>
                    ))}
                  </ul>
                )}
              </HudFrame>

              <HudFrame label="records // archive">
                <div className="space-y-3">
                  <div className="flex items-start gap-3">
                    <Trophy size={15} className="mt-0.5 shrink-0 text-[color:var(--accent-soft)]" />
                    <div>
                      <p className="font-hud text-[12px] uppercase tracking-[0.18em] text-hud-muted">
                        Longest session
                      </p>
                      <p className="font-display text-[12px] text-white">
                        {stats.longestSession
                          ? `${formatDuration(stats.longestSession.durationSeconds)} / ${longestGame}`
                          : "--"}
                      </p>
                      {stats.longestSession && (
                        <p className="font-hud text-[12px] text-hud-muted/70">
                          {formatDate(stats.longestSession.startedAt)}
                        </p>
                      )}
                    </div>
                  </div>
                  <div className="flex items-start gap-3">
                    <Flame size={15} className="mt-0.5 shrink-0 text-[color:var(--accent-soft)]" />
                    <div>
                      <p className="font-hud text-[12px] uppercase tracking-[0.18em] text-hud-muted">
                        Current streak
                      </p>
                      <p className="font-display text-[12px] text-white">
                        {stats.streakDays} day{stats.streakDays === 1 ? "" : "s"}
                      </p>
                    </div>
                  </div>
                </div>
              </HudFrame>
            </div>
          </div>
        </>
      )}
    </section>
  );
}
