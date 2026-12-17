import { useCallback, useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  CalendarClock,
  Cpu,
  History,
  Loader2,
  RefreshCw,
  Shield,
  ShieldAlert,
  ShieldCheck,
  ShieldOff,
  Timer,
  TriangleAlert,
  X,
  type LucideIcon,
} from "lucide-react";
import GlassCard from "./GlassCard";
import GlowButton from "./GlowButton";
import HudFrame from "./HudFrame";

type ScanThreat = {
  name: string;
  path: string;
};

type ScanReport = {
  status: string;
  message: string;
  durationSeconds: number;
  threats: ScanThreat[];
  signatureVersion: string | null;
  engineVersion: string | null;
  lastQuickScan: string | null;
  startedAt: string;
  finishedAt: string;
};

type ScanState = {
  running: boolean;
  startedAt: string | null;
  report: ScanReport | null;
};

function formatDuration(seconds: number): string {
  if (seconds >= 3600) {
    return `${Math.floor(seconds / 3600)}h ${Math.floor((seconds % 3600) / 60)}m`;
  }
  if (seconds >= 60) {
    return `${Math.floor(seconds / 60)}m ${seconds % 60}s`;
  }
  return `${seconds}s`;
}

function formatDate(iso: string | null | undefined): string {
  if (!iso) return "Unknown";
  const value = new Date(iso);
  if (Number.isNaN(value.getTime())) return "Unknown";
  return value.toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
}

function statusMeta(status: string): { label: string; tone: string; icon: LucideIcon } {
  switch (status) {
    case "clean":
      return { label: "Clean", tone: "text-emerald-300", icon: ShieldCheck };
    case "threats":
      return { label: "Threats found", tone: "text-red-300", icon: ShieldAlert };
    case "timeout":
      return { label: "Timed out", tone: "text-amber-300", icon: CalendarClock };
    case "unavailable":
      return { label: "Unavailable", tone: "text-amber-300", icon: ShieldOff };
    default:
      return { label: "Scan failed", tone: "text-amber-300", icon: TriangleAlert };
  }
}

function DetailRow({
  icon: Icon,
  label,
  value,
}: {
  icon: LucideIcon;
  label: string;
  value: string;
}) {
  return (
    <div className="flex items-center justify-between gap-3 border-b border-[color:var(--border-gold)]/40 py-1.5 last:border-0">
      <span className="flex shrink-0 items-center gap-2 font-hud text-[10px] uppercase tracking-[0.16em] text-hud-muted/80">
        <Icon size={12} strokeWidth={1.6} />
        {label}
      </span>
      <span className="truncate font-hud text-[11px] tracking-[0.04em] text-white/90">{value}</span>
    </div>
  );
}

export default function VirusScanModal({ onClose }: { onClose: () => void }) {
  const [state, setState] = useState<ScanState | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [now, setNow] = useState(() => Date.now());

  const running = state?.running ?? false;
  const report = state?.report ?? null;

  const startScan = useCallback(async () => {
    setError(null);
    setState((current) => ({
      running: true,
      startedAt: new Date().toISOString(),
      report: current?.report ?? null,
    }));
    try {
      await invoke("run_virus_scan");
    } catch (value) {
      setError(value instanceof Error ? value.message : String(value));
      try {
        const next = await invoke<ScanState>("get_scan_state");
        setState(next);
      } catch {
        setState((current) => ({
          running: false,
          startedAt: null,
          report: current?.report ?? null,
        }));
      }
    }
  }, []);

  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<() => void> = [];

    void (async () => {
      try {
        unlisteners.push(
          await listen<ScanState>("scan-progress", (event) => {
            if (!disposed) setState(event.payload);
          }),
          await listen<ScanReport>("scan-finished", (event) => {
            if (disposed) return;
            setState({ running: false, startedAt: null, report: event.payload });
          }),
        );

        const current = await invoke<ScanState>("get_scan_state");
        if (disposed) return;
        setState(current);
        if (!current.running && !current.report) {
          await startScan();
        }
      } catch (value) {
        if (!disposed) setError(value instanceof Error ? value.message : String(value));
      }
    })();

    return () => {
      disposed = true;
      for (const unlisten of unlisteners) unlisten();
    };
  }, [startScan]);

  useEffect(() => {
    if (!running) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [running]);

  const elapsedSeconds = running && state?.startedAt
    ? Math.max(0, Math.floor((now - Date.parse(state.startedAt)) / 1000))
    : report?.durationSeconds ?? 0;

  const meta = report ? statusMeta(report.status) : null;
  const StatusIcon = meta?.icon ?? ShieldCheck;

  return createPortal(
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-6 backdrop-blur-sm"
      role="dialog"
      aria-modal="true"
      aria-label="Virus Scan"
    >
      <div className="relative z-10 w-full max-w-lg">
        <HudFrame label="security // virus scan" scan>
          <GlassCard className="p-6">
            <div className="flex items-start justify-between">
              <div>
                <h2 className="flex items-center gap-2 font-display text-xl tracking-[0.1em] text-white">
                  <ShieldCheck size={18} className="text-[color:var(--accent-soft)]" />
                  Virus Scan
                </h2>
                <p className="mt-1 font-hud text-[12px] uppercase tracking-[0.2em] text-hud-muted">
                  {running
                    ? "Windows Defender quick scan"
                    : report
                      ? meta?.label ?? "Scan complete"
                      : "Preparing scan"}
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

            {running && (
              <div className="mt-5 rounded-[10px] border border-[color:var(--accent-soft)]/30 bg-[color:var(--accent-soft)]/10 p-4">
                <div className="flex items-center gap-2 font-hud text-[12px] tracking-[0.06em] text-white">
                  <Loader2 size={14} className="animate-spin text-[color:var(--accent-soft)]" />
                  Scanning files for threats
                </div>
                <p className="mt-1 font-hud text-[11px] uppercase tracking-[0.14em] text-hud-muted">
                  Elapsed {formatDuration(elapsedSeconds)} · usually takes 1-3 minutes
                </p>
                <div className="mt-3 h-1 overflow-hidden rounded-full bg-white/10">
                  <div className="h-full w-full animate-pulse rounded-full bg-[color:var(--accent-soft)]/70" />
                </div>
              </div>
            )}

            {report && !running && meta && (
              <>
                <div
                  className={`mt-5 rounded-[10px] border p-4 ${
                    report.status === "clean"
                      ? "border-emerald-400/30 bg-emerald-400/[0.07]"
                      : report.status === "threats"
                        ? "border-red-500/30 bg-red-500/[0.07]"
                        : "border-amber-400/30 bg-amber-400/[0.07]"
                  }`}
                >
                  <div className={`flex items-center gap-2 font-hud text-[12px] tracking-[0.06em] ${meta.tone}`}>
                    <StatusIcon size={15} />
                    {meta.label}
                  </div>
                  <p className="mt-1 text-[12px] leading-relaxed text-hud-muted">{report.message}</p>
                </div>

                {report.threats.length > 0 && (
                  <div className="mt-4 space-y-1.5">
                    <p className="font-hud text-[10px] uppercase tracking-[0.2em] text-red-300/80">
                      Detections
                    </p>
                    {report.threats.map((threat, index) => (
                      <div
                        key={`${threat.name}-${index}`}
                        className="rounded-[8px] border border-red-500/30 bg-red-500/[0.06] px-3 py-2"
                      >
                        <p className="font-hud text-[11px] tracking-[0.04em] text-red-200">
                          {threat.name}
                        </p>
                        {threat.path && (
                          <p className="mt-0.5 truncate text-[10px] text-hud-muted">{threat.path}</p>
                        )}
                      </div>
                    ))}
                  </div>
                )}

                <div className="mt-4 rounded-[10px] border border-[color:var(--border-gold)] bg-white/[0.02] px-3 py-1">
                  <DetailRow icon={Timer} label="Duration" value={formatDuration(report.durationSeconds)} />
                  <DetailRow icon={Shield} label="Signature" value={report.signatureVersion ?? "Unknown"} />
                  <DetailRow icon={Cpu} label="Engine" value={report.engineVersion ?? "Unknown"} />
                  <DetailRow
                    icon={History}
                    label="Last quick scan"
                    value={formatDate(report.lastQuickScan)}
                  />
                  <DetailRow icon={CalendarClock} label="Finished" value={formatDate(report.finishedAt)} />
                </div>
              </>
            )}

            {!running && !report && !error && (
              <p className="mt-5 flex items-center gap-2 font-hud text-[12px] text-hud-muted">
                <Loader2 size={13} className="animate-spin" />
                Preparing scan
              </p>
            )}

            {error && (
              <p className="mt-4 border-l-2 border-red-500/60 pl-3 font-hud text-[12px] text-red-300">
                {error}
              </p>
            )}

            <div className="mt-5 flex items-center justify-between gap-3">
              <p className="font-hud text-[10px] uppercase tracking-[0.14em] text-hud-muted/70">
                {running ? "Scan continues in the background if closed" : "Powered by Windows Defender"}
              </p>
              <div className="flex gap-2">
                {running ? (
                  <GlowButton variant="ghost" size="sm" onClick={onClose}>
                    Hide
                  </GlowButton>
                ) : (
                  <>
                    <GlowButton variant="ghost" size="sm" onClick={onClose}>
                      Close
                    </GlowButton>
                    <GlowButton
                      size="sm"
                      icon={<RefreshCw size={13} />}
                      onClick={() => void startScan()}
                    >
                      Scan again
                    </GlowButton>
                  </>
                )}
              </div>
            </div>
          </GlassCard>
        </HudFrame>
      </div>
    </div>,
    document.body,
  );
}
