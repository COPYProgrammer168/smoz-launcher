import { useCallback, useEffect, useRef, useState } from "react";
import LogoMark from "./LogoMark";
import SpaceBackground from "./SpaceBackground";
import { cn } from "../lib/cn";
import { db } from "../lib/db";
import { getSplashEffects } from "../lib/splashPrefs";

type Point = { x: number; y: number };

interface Bolt {
  id: number;
  final: boolean;
  paths: Point[][];
}

interface Slash {
  id: number;
  path: Point[];
}

interface SplashScreenProps {
  exiting: boolean;
  onExitStart: () => void;
}

const STATUS_STEPS = [
  "Starting up...",
  "Opening database...",
  "Loading your game library...",
  "Energizing interface...",
];

const MIN_VISIBLE_MS = 3000;
const EXIT_HANDOFF_MS = 340;
const BOLT_LIFETIME_MS = 420;
const SLASH_LIFETIME_MS = 460;
const PROGRESS_WIDTH = 280;

function displace(a: Point, b: Point, depth: number, amplitude: number): Point[] {
  let points: Point[] = [a, b];
  let jitter = amplitude;
  for (let level = 0; level < depth; level += 1) {
    const next: Point[] = [points[0]];
    for (let index = 1; index < points.length; index += 1) {
      const p = points[index - 1];
      const q = points[index];
      const mid: Point = { x: (p.x + q.x) / 2, y: (p.y + q.y) / 2 };
      const dx = q.x - p.x;
      const dy = q.y - p.y;
      const length = Math.hypot(dx, dy) || 1;
      const offset = (Math.random() - 0.5) * 2 * jitter;
      next.push({ x: mid.x + (-dy / length) * offset, y: mid.y + (dx / length) * offset });
      next.push(q);
    }
    points = next;
    jitter *= 0.56;
  }
  return points;
}

function makeBolt(id: number, width: number, height: number, target: Point, final: boolean): Bolt {
  const fromLeft = final ? id % 2 === 0 : Math.random() < 0.5;
  const start: Point = {
    x: fromLeft ? width * (0.02 + Math.random() * 0.14) : width * (0.84 + Math.random() * 0.14),
    y: -height * 0.03,
  };
  const end: Point = {
    x: target.x + (Math.random() - 0.5) * width * 0.1,
    y: target.y + (Math.random() - 0.5) * height * 0.06,
  };
  const points = displace(start, end, final ? 4 : 3, width * (final ? 0.06 : 0.045));
  const paths: Point[][] = [points];
  const branchCount = final ? 4 : 2 + Math.floor(Math.random() * 2);
  for (let branch = 0; branch < branchCount; branch += 1) {
    const origin = points[2 + Math.floor(Math.random() * Math.max(1, points.length - 4))];
    if (!origin) continue;
    const angle = Math.random() * Math.PI * 2;
    const length = (final ? 80 : 36) + Math.random() * (final ? 90 : 44);
    const tip: Point = {
      x: origin.x + Math.cos(angle) * length,
      y: origin.y + Math.sin(angle) * length * 0.75,
    };
    paths.push(displace(origin, tip, 2, final ? 16 : 9 + Math.random() * 8));
  }
  return { id, final, paths };
}

function toPoints(points: Point[]): string {
  return points.map((point) => `${point.x.toFixed(1)},${point.y.toFixed(1)}`).join(" ");
}

export default function SplashScreen({ exiting, onExitStart }: SplashScreenProps) {
  const [step, setStep] = useState(0);
  const [progress, setProgress] = useState(0.06);
  const [bolts, setBolts] = useState<Bolt[]>([]);
  const [slashes, setSlashes] = useState<Slash[]>([]);
  const [slashed, setSlashed] = useState(false);
  const [hit, setHit] = useState(false);
  const [impactId, setImpactId] = useState(0);
  const [glitching, setGlitching] = useState(false);
  const [size, setSize] = useState(() => ({
    w: typeof window === "undefined" ? 0 : window.innerWidth,
    h: typeof window === "undefined" ? 0 : window.innerHeight,
  }));
  const [effectsEnabled] = useState(getSplashEffects);

  const rootRef = useRef<HTMLDivElement>(null);
  const logoRef = useRef<HTMLDivElement>(null);
  const sizeRef = useRef(size);
  const pausedRef = useRef(false);
  const exitingRef = useRef(false);
  const boltIdRef = useRef(0);
  const slashIdRef = useRef(0);
  const timersRef = useRef<Set<number>>(new Set());
  const onExitStartRef = useRef(onExitStart);

  useEffect(() => {
    onExitStartRef.current = onExitStart;
  }, [onExitStart]);

  useEffect(() => {
    exitingRef.current = exiting;
  }, [exiting]);

  const schedule = useCallback((callback: () => void, delay: number) => {
    const id = window.setTimeout(() => {
      timersRef.current.delete(id);
      callback();
    }, delay);
    timersRef.current.add(id);
    return id;
  }, []);

  useEffect(() => {
    const timers = timersRef.current;
    return () => {
      timers.forEach((id) => window.clearTimeout(id));
      timers.clear();
    };
  }, []);

  useEffect(() => {
    const onResize = () => {
      const next = { w: window.innerWidth, h: window.innerHeight };
      sizeRef.current = next;
      setSize(next);
    };
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  const triggerBolt = useCallback(
    (final: boolean) => {
      if (!effectsEnabled || pausedRef.current) return;
      const { w, h } = sizeRef.current;
      const logo = logoRef.current;
      if (!logo || w === 0 || h === 0) return;
      const rect = logo.getBoundingClientRect();
      const target = { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
      const baseId = boltIdRef.current + 1;
      boltIdRef.current = baseId + (final ? 1 : 0);
      const count = final ? 2 : 1;
      const fresh: Bolt[] = [];
      for (let index = 0; index < count; index += 1) {
        fresh.push(makeBolt(baseId * 10 + index, w, h, target, final));
      }
      setBolts((previous) => [...previous, ...fresh].slice(-2));
      const impactDelay = final ? 140 : 110;
      schedule(() => {
        setImpactId((value) => value + 1);
        setHit(true);
      }, impactDelay);
      schedule(() => setHit(false), impactDelay + 380);
      schedule(
        () => {
          setBolts((previous) =>
            previous.filter((bolt) => !fresh.some((item) => item.id === bolt.id)),
          );
        },
        BOLT_LIFETIME_MS + (final ? 120 : 0),
      );

      if (final) {
        const slashId = slashIdRef.current + 1;
        slashIdRef.current = slashId;
        const reachX = rect.width * 1.08;
        const reachY = rect.height * 1.5;
        const path = displace(
          { x: target.x - reachX, y: target.y - reachY },
          { x: target.x + reachX, y: target.y + reachY },
          5,
          rect.width * 0.16,
        );
        const slash: Slash = { id: slashId, path };
        setSlashes([slash]);
        setSlashed(true);
        schedule(
          () => setSlashes((previous) => previous.filter((item) => item.id !== slashId)),
          SLASH_LIFETIME_MS,
        );
        schedule(() => setSlashed(false), SLASH_LIFETIME_MS);
      }
    },
    [effectsEnabled, schedule],
  );

  useEffect(() => {
    let cancelled = false;
    let workDone = false;
    let minElapsed = false;
    let finishing = false;

    const maybeFinish = () => {
      if (cancelled || finishing || !workDone || !minElapsed) return;
      finishing = true;
      setStep(3);
      setProgress(1);
      triggerBolt(true);
      schedule(() => {
        if (!cancelled) onExitStartRef.current();
      }, EXIT_HANDOFF_MS);
    };

    setStep(1);
    setProgress(0.18);

    const run = async () => {
      try {
        await db.activeSessions();
      } catch {
        // Backend unavailable outside Tauri; continue with the startup flow.
      }
      if (cancelled) return;
      setStep(2);
      setProgress(0.55);
      try {
        await db.listGames();
      } catch {
        // Backend unavailable outside Tauri; continue with the startup flow.
      }
      if (cancelled) return;
      workDone = true;
      setProgress(0.9);
      maybeFinish();
    };

    void run();

    schedule(() => {
      minElapsed = true;
      maybeFinish();
    }, MIN_VISIBLE_MS);

    return () => {
      cancelled = true;
    };
  }, [schedule, triggerBolt]);

  useEffect(() => {
    if (!effectsEnabled) return;
    let stopped = false;
    let timer = 0;

    const arm = () => {
      timer = window.setTimeout(() => {
        if (stopped) return;
        if (document.visibilityState === "visible" && !exitingRef.current) {
          triggerBolt(false);
        }
        arm();
      }, 1800 + Math.random() * 1600);
    };
    arm();

    const onVisibility = () => {
      pausedRef.current = document.visibilityState === "hidden";
      rootRef.current?.classList.toggle("is-paused", pausedRef.current);
      window.clearTimeout(timer);
      if (!stopped && !pausedRef.current) arm();
    };
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      stopped = true;
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [effectsEnabled, triggerBolt]);

  useEffect(() => {
    if (!effectsEnabled) return;
    let timeout = 0;

    const glitch = () => {
      if (document.visibilityState !== "visible" || exitingRef.current) return;
      setGlitching(true);
      window.clearTimeout(timeout);
      timeout = window.setTimeout(() => setGlitching(false), 210);
    };

    const firstGlitch = window.setTimeout(glitch, 1150);
    const interval = window.setInterval(glitch, 4000);
    return () => {
      window.clearTimeout(firstGlitch);
      window.clearInterval(interval);
      window.clearTimeout(timeout);
    };
  }, [effectsEnabled]);

  return (
    <div
      ref={rootRef}
      className={cn("splash-screen", !effectsEnabled && "no-effects", exiting && "is-exiting")}
      aria-busy="true"
      aria-label="SMOZ Launcher is starting"
    >
      <SpaceBackground />
      <div aria-hidden className="splash-glow" />

      <svg
        aria-hidden
        className="splash-bolts"
        width={size.w}
        height={size.h}
        viewBox={`0 0 ${Math.max(1, size.w)} ${Math.max(1, size.h)}`}
      >
        {bolts.map((bolt) => (
          <g key={bolt.id} className={cn("splash-bolt", bolt.final && "is-final")}>
            {bolt.paths.map((path, index) => (
              <g key={index}>
                <polyline points={toPoints(path)} pathLength={1} className="splash-bolt-glow" />
                <polyline points={toPoints(path)} pathLength={1} className="splash-bolt-mid" />
                <polyline points={toPoints(path)} pathLength={1} className="splash-bolt-core" />
              </g>
            ))}
          </g>
        ))}
        {slashes.map((slash) => (
          <g key={`slash-${slash.id}`} className="splash-slash">
            <polyline points={toPoints(slash.path)} pathLength={1} className="splash-slash-glow" />
            <polyline points={toPoints(slash.path)} pathLength={1} className="splash-slash-mid" />
            <polyline points={toPoints(slash.path)} pathLength={1} className="splash-slash-core" />
          </g>
        ))}
      </svg>

      <div className="splash-content">
        <div className={cn("splash-logo-wrap", hit && "is-hit")}>
          <div aria-hidden className="splash-logo-glow" />
          <div ref={logoRef} className={cn("splash-logo", slashed && "is-slashed")}>
            <LogoMark className="h-full w-full" />
            <svg viewBox="0 0 40 40" className="splash-arcs" aria-hidden>
              <path
                className="splash-arc splash-arc-a"
                d="M20 2.5 36.5 11.5v17L20 37.5 3.5 28.5v-17Z"
              />
              <path
                className="splash-arc splash-arc-b"
                d="M20 2.5 36.5 11.5v17L20 37.5 3.5 28.5v-17Z"
              />
              <path
                className="splash-arc splash-arc-c"
                d="M26.5 14.5h-10.2a3.2 3.2 0 0 0 0 6.4h7.4a3.2 3.2 0 0 1 0 6.4H13.5"
              />
            </svg>
          </div>
          {impactId > 0 && (
            <div key={impactId} aria-hidden className="splash-logo-bloom" />
          )}
        </div>

        <h1 className={cn("splash-title", glitching && "is-glitching")} aria-label="SMOZ">
          {"SMOZ".split("").map((letter, index) => (
            <span
              key={index}
              aria-hidden="true"
              style={{ animationDelay: `${120 + index * 80}ms` }}
            >
              {letter}
            </span>
          ))}
        </h1>
        <p className="splash-subtitle">Launcher</p>

        <div className="splash-progress" aria-hidden="true">
          <div className="splash-progress-track" />
          <div
            className="splash-progress-fill"
            style={{ transform: `scaleX(${progress})` }}
          />
          <div
            className="splash-progress-head"
            style={{ transform: `translateX(${progress * PROGRESS_WIDTH}px)` }}
          >
            <svg viewBox="0 0 24 24" className="splash-progress-bolt">
              <path d="M13.2 1.5 4.8 13h5.6l-1.6 9.5L18.4 10h-5.8l.6-8.5Z" />
            </svg>
          </div>
        </div>

        <p className="splash-status" role="status" aria-live="polite">
          {STATUS_STEPS[step]}
        </p>
      </div>
    </div>
  );
}
