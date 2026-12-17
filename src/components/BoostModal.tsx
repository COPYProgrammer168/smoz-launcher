import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  CheckCircle2,
  Files,
  HardDrive,
  Loader2,
  Trash2,
  TriangleAlert,
  X,
  Zap,
  type LucideIcon,
} from "lucide-react";
import GlassCard from "./GlassCard";
import GlowButton from "./GlowButton";
import HudFrame from "./HudFrame";
import {
  clipOutsideFrame,
  createThunderBolt,
  drawThunderBolts,
  thunderSpawnInterval,
  type ThunderBolt,
} from "../overlay/thunder";

type StepStatus = "idle" | "running" | "ok" | "error" | "skipped";

type BoostStep = {
  step: string;
  status: Exclude<StepStatus, "idle">;
  freedBytes: number;
  detail: string;
};

type BoostReport = {
  freedBytes: number;
  recycleBytes: number;
  tempBytes: number;
  diskFreeBytes: number;
  diskTotalBytes: number;
  errors: string[];
};

type BoostState = {
  running: boolean;
  steps: BoostStep[];
  report: BoostReport | null;
};

const STEP_ORDER = ["recycle", "temp", "space"] as const;

const STEP_META: Record<(typeof STEP_ORDER)[number], { label: string; icon: LucideIcon }> = {
  recycle: { label: "Recycle Bin", icon: Trash2 },
  temp: { label: "Temp Files", icon: Files },
  space: { label: "Disk Space", icon: HardDrive },
};

const IDLE_STEP = (step: string): { step: string; status: StepStatus; freedBytes: number; detail: string } => ({
  step,
  status: "idle",
  freedBytes: 0,
  detail: "Waiting...",
});

function formatBytes(bytes: number): string {
  const kb = 1024;
  const mb = kb * 1024;
  const gb = mb * 1024;
  if (bytes >= gb) return `${(bytes / gb).toFixed(2)} GB`;
  if (bytes >= mb) return `${(bytes / mb).toFixed(1)} MB`;
  if (bytes >= kb) return `${Math.round(bytes / kb)} KB`;
  return `${bytes} B`;
}

function stepStatusIcon(status: StepStatus) {
  if (status === "running") {
    return <Loader2 size={14} className="animate-spin text-[color:var(--accent-soft)]" />;
  }
  if (status === "ok") return <CheckCircle2 size={14} className="text-emerald-400" />;
  if (status === "error") return <TriangleAlert size={14} className="text-amber-400" />;
  return <span className="block h-1.5 w-1.5 rounded-full bg-white/25" />;
}

export default function BoostModal({ onClose }: { onClose: () => void }) {
  const [steps, setSteps] = useState<BoostStep[]>([]);
  const [report, setReport] = useState<BoostReport | null>(null);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const cardRef = useRef<HTMLDivElement | null>(null);
  const boltsRef = useRef<ThunderBolt[]>([]);
  const nextSpawnRef = useRef(0);

  const startBoost = useCallback(async () => {
    setError(null);
    setReport(null);
    setSteps([]);
    setRunning(true);
    try {
      await invoke("run_system_boost");
    } catch (value) {
      setRunning(false);
      setError(value instanceof Error ? value.message : String(value));
    }
  }, []);

  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<() => void> = [];

    const mergeStep = (step: BoostStep) => {
      setSteps((current) => {
        const index = current.findIndex((item) => item.step === step.step);
        if (index === -1) return [...current, step];
        const next = current.slice();
        next[index] = step;
        return next;
      });
    };

    void (async () => {
      unlisteners.push(
        await listen<BoostStep>("boost-progress", (event) => {
          if (!disposed) mergeStep(event.payload);
        }),
        await listen<BoostReport>("boost-finished", (event) => {
          if (disposed) return;
          setReport(event.payload);
          setRunning(false);
        }),
      );

      try {
        const state = await invoke<BoostState>("get_boost_state");
        if (disposed) return;
        setSteps(state.steps);
        if (state.running) {
          setRunning(true);
        } else {
          await startBoost();
        }
      } catch (value) {
        if (!disposed) setError(value instanceof Error ? value.message : String(value));
      }
    })();

    return () => {
      disposed = true;
      for (const unlisten of unlisteners) unlisten();
    };
  }, [startBoost]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const context = canvas.getContext("2d");

    if (!running) {
      boltsRef.current = [];
      if (context) context.clearRect(0, 0, canvas.width, canvas.height);
      return;
    }
    if (!context) return;

    let disposed = false;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const resize = () => {
      canvas.width = Math.round(window.innerWidth * dpr);
      canvas.height = Math.round(window.innerHeight * dpr);
      context.setTransform(dpr, 0, 0, dpr, 0, 0);
    };
    resize();
    window.addEventListener("resize", resize);
    nextSpawnRef.current = 0;

    const timer = window.setInterval(() => {
      if (disposed) return;
      const rect = cardRef.current?.getBoundingClientRect();
      if (!rect || rect.width <= 0 || rect.height <= 0) return;

      const now = performance.now();
      if (now >= nextSpawnRef.current) {
        const bolt = createThunderBolt({
          x: rect.left,
          y: rect.top,
          w: rect.width,
          h: rect.height,
        });
        if (bolt) boltsRef.current.push(bolt);
        nextSpawnRef.current = now + thunderSpawnInterval("fast");
      }
      for (const bolt of boltsRef.current) {
        if (bolt.skip > 0) {
          bolt.skip -= 1;
          continue;
        }
        bolt.fade -= 0.16;
      }
      boltsRef.current = boltsRef.current.filter((bolt) => bolt.fade > 0);

      context.clearRect(0, 0, window.innerWidth, window.innerHeight);
      context.save();
      clipOutsideFrame(
        context,
        { x: rect.left, y: rect.top, w: rect.width, h: rect.height },
        window.innerWidth,
        window.innerHeight,
        14,
      );
      drawThunderBolts(context, boltsRef.current);
      context.restore();
    }, 50);

    return () => {
      disposed = true;
      window.clearInterval(timer);
      window.removeEventListener("resize", resize);
    };
  }, [running]);

  const stepsById = new Map(steps.map((step) => [step.step, step]));

  return createPortal(
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-6 backdrop-blur-sm"
      role="dialog"
      aria-modal="true"
      aria-label="System Boost"
    >
      <canvas ref={canvasRef} className="pointer-events-none absolute inset-0 h-full w-full" />

      <div ref={cardRef} className="relative z-10 w-full max-w-lg">
        <HudFrame label="system // boost">
          <GlassCard className="p-6">
            <div className="flex items-start justify-between">
              <div>
                <h2 className="flex items-center gap-2 font-display text-xl tracking-[0.1em] text-white">
                  <Zap size={18} className="text-[color:var(--accent-soft)]" />
                  System Boost
                </h2>
                <p className="mt-1 font-hud text-[12px] uppercase tracking-[0.2em] text-hud-muted">
                  {running
                    ? "Cleaning your PC, thunder online"
                    : report
                      ? "Boost complete"
                      : "Preparing boost"}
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

            <div className="mt-5 space-y-2.5">
              {STEP_ORDER.map((id) => {
                const meta = STEP_META[id];
                const step = stepsById.get(id) ?? IDLE_STEP(id);
                const Icon = meta.icon;
                const showFreed =
                  (id === "recycle" || id === "temp") && step.status === "ok" && step.freedBytes > 0;
                return (
                  <div
                    key={id}
                    className="flex items-start gap-3 rounded-[8px] border border-[color:var(--border-gold)] bg-white/[0.03] px-3 py-2.5"
                  >
                    <span className="mt-0.5 grid h-6 w-6 shrink-0 place-items-center rounded border border-[color:var(--border-gold)] bg-white/[0.04] text-[color:var(--accent-soft)]">
                      <Icon size={14} strokeWidth={1.7} />
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center justify-between gap-2">
                        <p className="font-hud text-[12px] uppercase tracking-[0.18em] text-white">
                          {meta.label}
                        </p>
                        <div className="flex items-center gap-2">
                          {showFreed && (
                            <span className="font-hud text-[11px] tracking-[0.06em] text-emerald-300">
                              +{formatBytes(step.freedBytes)}
                            </span>
                          )}
                          {stepStatusIcon(step.status)}
                        </div>
                      </div>
                      <p className="mt-0.5 text-[11px] leading-relaxed text-hud-muted">
                        {step.detail}
                      </p>
                    </div>
                  </div>
                );
              })}
            </div>

            {report && (
              <div className="mt-4 rounded-[10px] border border-[color:var(--accent-soft)]/30 bg-[color:var(--accent-soft)]/10 p-4 text-center">
                <p className="font-display text-3xl tracking-[0.08em] text-white">
                  {formatBytes(report.freedBytes)}
                </p>
                <p className="mt-1 font-hud text-[11px] uppercase tracking-[0.24em] text-[color:var(--accent-soft)]">
                  Freed
                </p>
                <p className="mt-2 font-hud text-[11px] uppercase tracking-[0.1em] text-hud-muted">
                  {formatBytes(report.diskFreeBytes)} free of {formatBytes(report.diskTotalBytes)}
                </p>
              </div>
            )}

            {error && (
              <p className="mt-4 border-l-2 border-red-500/60 pl-3 font-hud text-[12px] text-red-300">
                {error}
              </p>
            )}

            {report && report.errors.length > 0 && (
              <div className="mt-3 space-y-1">
                {report.errors.slice(0, 3).map((item) => (
                  <p key={item} className="text-[11px] leading-relaxed text-amber-200/70">
                    {item}
                  </p>
                ))}
              </div>
            )}

            <div className="mt-5 flex items-center justify-between gap-3">
              <p className="font-hud text-[10px] uppercase tracking-[0.14em] text-hud-muted/70">
                {running ? "Boost runs in the background if closed" : "Thunder boost ready"}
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
                    <GlowButton size="sm" icon={<Zap size={13} />} onClick={() => void startBoost()}>
                      Boost again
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
