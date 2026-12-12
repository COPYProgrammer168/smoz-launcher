import { useCallback, useEffect, useMemo, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { Briefcase, Pencil, Play, Plus, Search, Trash2 } from "lucide-react";
import AppModal from "../components/AppModal";
import Button from "../components/ui/Button";
import TextInput from "../components/ui/TextInput";
import GlassCard from "../components/GlassCard";
import HudFrame from "../components/HudFrame";
import { cn } from "../lib/cn";
import { artUrl, formatDuration, formatRelative, initials } from "../lib/format";
import { db, type WorkApp } from "../lib/db";

export default function AppsPage() {
  const [apps, setApps] = useState<WorkApp[]>([]);
  const [search, setSearch] = useState("");
  const [modal, setModal] = useState<{ app: WorkApp | null } | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [message, setMessage] = useState<{ text: string; ok: boolean } | null>(null);

  const refresh = useCallback(async () => {
    try {
      setApps(await db.listApps());
    } catch (error) {
      setMessage({
        text: error instanceof Error ? error.message : String(error),
        ok: false,
      });
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen("work-app-time", () => {
      void refresh();
    }).then((off) => {
      if (disposed) {
        off();
      } else {
        unlisten = off;
      }
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [refresh]);

  const filtered = useMemo(() => {
    const query = search.trim().toLowerCase();
    if (!query) return apps;
    return apps.filter((app) => app.name.toLowerCase().includes(query));
  }, [apps, search]);

  const launch = async (app: WorkApp) => {
    if (busyId) return;
    setBusyId(app.id);
    setMessage(null);
    try {
      await db.launchApp(app.id);
      setMessage({ text: `${app.name} launched.`, ok: true });
      await refresh();
    } catch (error) {
      setMessage({
        text: error instanceof Error ? error.message : String(error),
        ok: false,
      });
    } finally {
      setBusyId(null);
    }
  };

  const remove = async (app: WorkApp) => {
    if (
      !window.confirm(
        `Remove ${app.name} from Apps? This only removes the shortcut; no files are deleted.`,
      )
    ) {
      return;
    }
    try {
      await db.deleteApp(app.id);
      await refresh();
      setMessage({ text: `${app.name} removed.`, ok: true });
    } catch (error) {
      setMessage({
        text: error instanceof Error ? error.message : String(error),
        ok: false,
      });
    }
  };

  return (
    <section className="flex min-h-full flex-col gap-6">
      <HudFrame label="apps // work">
        <GlassCard className="flex flex-wrap items-end justify-between gap-6 p-7">
          <div className="max-w-2xl">
            <p className="font-hud text-[12px] uppercase tracking-[0.36em] text-[color:var(--accent-soft)]">
              Work applications
            </p>
            <h1 className="mt-2 font-display text-3xl tracking-[0.1em] text-white">Apps</h1>
            <p className="mt-3 text-sm leading-relaxed text-hud-muted">
              Everyday tools like VS Code and Adobe apps live here, separate from your game
              library. SMOZ tracks how long each app stays open so you can see your work time.
            </p>
          </div>
          <Button icon={<Plus size={14} />} onClick={() => setModal({ app: null })}>
            Add app
          </Button>
        </GlassCard>
      </HudFrame>

      <div className="flex flex-wrap items-center gap-2">
        <TextInput
          icon={<Search size={14} />}
          wrapClassName="min-w-[220px] max-w-md flex-1"
          value={search}
          onChange={(event) => setSearch(event.target.value)}
          placeholder="Search apps"
        />
        <span className="font-hud text-[11px] uppercase tracking-[0.16em] text-hud-muted">
          {apps.length} app{apps.length === 1 ? "" : "s"}
        </span>
      </div>

      {message && (
        <p
          className={cn(
            "border-l-2 pl-3 font-hud text-[12px]",
            message.ok
              ? "border-[color:var(--accent-soft)]/60 text-[color:var(--accent-soft)]"
              : "border-red-500/60 text-red-300",
          )}
        >
          {message.text}
        </p>
      )}

      {filtered.length === 0 ? (
        <GlassCard className="flex min-h-[260px] flex-col items-center justify-center gap-3 text-center">
          <Briefcase size={28} strokeWidth={1.2} className="text-[color:var(--accent-soft)]/60" />
          <p className="font-display text-sm tracking-[0.24em] text-white/80">
            {apps.length === 0 ? "NO APPS YET" : "NO MATCHES"}
          </p>
          <p className="max-w-sm text-xs leading-relaxed text-hud-muted">
            {apps.length === 0
              ? "Add an application executable to keep your work tools one click away."
              : "Try a different search."}
          </p>
          {apps.length === 0 && (
            <Button size="sm" icon={<Plus size={13} />} onClick={() => setModal({ app: null })}>
              Add app
            </Button>
          )}
        </GlassCard>
      ) : (
        <div className="grid grid-cols-[repeat(auto-fill,minmax(210px,1fr))] gap-4">
          {filtered.map((app) => {
            const icon = artUrl(app.iconPath);
            return (
              <article
                key={app.id}
                className="group relative flex flex-col rounded-[12px] border border-[color:var(--border-gold)] bg-deep/60 p-4 transition-colors hover:border-[color:var(--accent-soft)]/45"
              >
                <div className="flex items-start gap-3">
                  <button
                    type="button"
                    aria-label={`Open ${app.name}`}
                    title={`Open ${app.name}`}
                    onClick={() => void launch(app)}
                    disabled={busyId === app.id}
                    className="grid h-14 w-14 shrink-0 place-items-center overflow-hidden rounded-[10px] border border-[color:var(--border-gold)] bg-white/[0.04] transition hover:border-[color:var(--accent-soft)]/60 disabled:cursor-wait disabled:opacity-60"
                  >
                    {icon ? (
                      <img src={icon} alt="" className="h-full w-full object-contain p-1.5" />
                    ) : (
                      <span className="font-display text-base tracking-[0.08em] text-[color:var(--accent-soft)]/70">
                        {initials(app.name)}
                      </span>
                    )}
                  </button>
                  <div className="min-w-0 flex-1 pt-0.5">
                    <h3 className="truncate font-hud text-[13px] font-semibold tracking-[0.03em] text-white">
                      {app.name}
                    </h3>
                    <p className="mt-0.5 truncate font-hud text-[11px] uppercase tracking-[0.08em] text-hud-muted">
                      {formatRelative(app.lastLaunched)}
                    </p>
                    <p className="mt-0.5 truncate font-hud text-[10px] uppercase tracking-[0.08em] text-hud-muted/70">
                      {app.totalSeconds > 0
                        ? `${formatDuration(app.totalSeconds)} worked`
                        : "No time tracked yet"}
                    </p>
                    {app.args.trim() && (
                      <p className="mt-1 truncate font-mono text-[10px] text-hud-muted/60">
                        {app.args}
                      </p>
                    )}
                  </div>
                  <div className="flex shrink-0 gap-1 opacity-70 transition-opacity group-hover:opacity-100">
                    <button
                      type="button"
                      aria-label={`Edit ${app.name}`}
                      title="Edit app"
                      onClick={() => setModal({ app })}
                      className="grid h-7 w-7 place-items-center rounded-[6px] border border-transparent text-hud-muted transition hover:border-[color:var(--border-gold)] hover:text-white"
                    >
                      <Pencil size={13} />
                    </button>
                    <button
                      type="button"
                      aria-label={`Remove ${app.name}`}
                      title="Remove app"
                      onClick={() => void remove(app)}
                      className="grid h-7 w-7 place-items-center rounded-[6px] border border-transparent text-hud-muted transition hover:border-red-500/40 hover:text-red-300"
                    >
                      <Trash2 size={13} />
                    </button>
                  </div>
                </div>

                <Button
                  variant="secondary"
                  size="sm"
                  icon={<Play size={12} fill="currentColor" />}
                  disabled={busyId === app.id}
                  onClick={() => void launch(app)}
                  className="mt-4 w-full"
                >
                  {busyId === app.id ? "Opening..." : "Open"}
                </Button>
              </article>
            );
          })}
        </div>
      )}

      {modal && (
        <AppModal
          app={modal.app}
          onClose={() => setModal(null)}
          onSaved={() => {
            setModal(null);
            void refresh();
            setMessage({ text: "App saved.", ok: true });
          }}
        />
      )}
    </section>
  );
}
