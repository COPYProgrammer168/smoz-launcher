import type { Game } from "./db";
import type { LaunchEffect } from "./settings";
import { artUrl, isVideoPath } from "./format";

export const FX = {
  circle: 280,
  canvas: 360,
  cover: 176,
  backdropOpacity: 0.65,
  introMs: 250,
  introScaleFrom: 0.9,
  outerSpinMs: 8000,
  midSpinMs: 5000,
  arcLoopMs: 1600,
  fillMs: 450,
  pulseMs: 600,
  playingMs: 450,
  fadeMs: 350,
  failFlashMs: 180,
  safetyMs: 8000,
  boltMinMs: 80,
  boltMaxMs: 140,
  boltHoldMs: 90,
  boltFadeMs: 70,
  boltDrawMs: 50,
  boltBurstCount: 10,
  boltBurstLifeMs: 280,
  maxDpr: 1.5,
  downgradeAfterRuns: 3,
  downgradeFrameMs: 24,
  gold: "#FFD479",
  amber: "#F2A93B",
  crimson: "#E5384F",
  hot: "#FFF8E6",
} as const;

export type LaunchStatus = "launching" | "playing" | "failed" | "timeout";

export interface LaunchEffectInput {
  game: Pick<Game, "id" | "name" | "coverPath" | "bannerPath">;
  onStatus?: (status: LaunchStatus) => void;
}

export interface LaunchHandle {
  started(): void;
  failed(reason?: string): void;
  timeout(): void;
  cancel(): void;
}

export interface FxElements {
  root: HTMLElement | null;
  backdrop: HTMLElement | null;
  stage: HTMLElement | null;
  circle: HTMLElement | null;
  glow: HTMLElement | null;
  copy: HTMLElement | null;
  canvas: HTMLCanvasElement | null;
  cover: HTMLImageElement | null;
  coverFallback: HTMLElement | null;
  labelText: HTMLElement | null;
  title: HTMLElement | null;
  progressFill: SVGCircleElement | null;
  pulse: HTMLElement | null;
  toast: HTMLElement | null;
}

export interface LaunchFxStats {
  runs: number;
  frames: number[];
  profile: LaunchEffect;
  effective: string;
  downgraded: boolean;
}

export interface FxController {
  play(input: LaunchEffectInput): LaunchHandle;
  dispose(): void;
}

interface Point {
  x: number;
  y: number;
}

interface Bolt {
  points: Point[];
  branch: Point[] | null;
  born: number;
  life: number;
  seed: number;
  ring: boolean;
}

const noopHandle: LaunchHandle = {
  started() {},
  failed() {},
  timeout() {},
  cancel() {},
};

let activeController: FxController | null = null;
let profileSetting: LaunchEffect = "full";
let soundEnabled = false;
let downgraded = false;
let measuredRuns = 0;
let frameTotal = 0;
let frameSamples = 0;
let audioContext: AudioContext | null = null;
let noiseBuffer: AudioBuffer | null = null;
let rumbleBuffer: AudioBuffer | null = null;

export const stats: LaunchFxStats = {
  runs: 0,
  frames: [],
  profile: "full",
  effective: "idle",
  downgraded: false,
};

if (typeof window !== "undefined") {
  (window as unknown as { __launchFxStats: LaunchFxStats }).__launchFxStats = stats;
}

export function configureLaunchFx(effect: LaunchEffect, sound: boolean): void {
  profileSetting = effect;
  soundEnabled = sound;
  stats.profile = effect;
  if (sound) prewarmLaunchSound();
}

function prewarmLaunchSound(): void {
  if (!soundEnabled || typeof AudioContext === "undefined") return;
  try {
    audioContext ??= new AudioContext();
    if (audioContext.state === "suspended") void audioContext.resume();
    noise(audioContext);
    rumbleNoise(audioContext);
  } catch {
    soundEnabled = false;
  }
}

export function registerFxController(controller: FxController): void {
  activeController = controller;
}

export function unregisterFxController(controller: FxController): void {
  if (activeController === controller) activeController = null;
}

export function playLaunchEffect(input: LaunchEffectInput): LaunchHandle {
  if (!activeController || document.visibilityState === "hidden") return noopHandle;
  return activeController.play(input);
}

function noise(ctx: AudioContext): AudioBuffer {
  if (noiseBuffer) return noiseBuffer;
  const buffer = ctx.createBuffer(1, Math.floor(ctx.sampleRate * 0.3), ctx.sampleRate);
  const data = buffer.getChannelData(0);
  for (let i = 0; i < data.length; i += 1) data[i] = Math.random() * 2 - 1;
  noiseBuffer = buffer;
  return buffer;
}

function rumbleNoise(ctx: AudioContext): AudioBuffer {
  if (rumbleBuffer) return rumbleBuffer;
  const buffer = ctx.createBuffer(1, Math.floor(ctx.sampleRate * 1.5), ctx.sampleRate);
  const data = buffer.getChannelData(0);
  let last = 0;
  for (let i = 0; i < data.length; i += 1) {
    last = last * 0.92 + (Math.random() * 2 - 1) * 0.08;
    data[i] = last * 4;
  }
  rumbleBuffer = buffer;
  return buffer;
}

function playThunder(): void {
  if (!soundEnabled) return;
  try {
    audioContext ??= new AudioContext();
    const ctx = audioContext;
    if (ctx.state === "suspended") void ctx.resume();
    const now = ctx.currentTime;

    const rumble = ctx.createBufferSource();
    rumble.buffer = rumbleNoise(ctx);
    const low = ctx.createBiquadFilter();
    low.type = "lowpass";
    low.frequency.setValueAtTime(260, now);
    low.frequency.exponentialRampToValueAtTime(80, now + 1.1);
    low.Q.value = 0.7;
    const rumbleGain = ctx.createGain();
    rumbleGain.gain.setValueAtTime(0.0001, now);
    rumbleGain.gain.exponentialRampToValueAtTime(0.11, now + 0.035);
    rumbleGain.gain.exponentialRampToValueAtTime(0.0001, now + 1.25);
    rumble.connect(low).connect(rumbleGain).connect(ctx.destination);
    rumble.start(now);
    rumble.stop(now + 1.3);

    const crack = ctx.createBufferSource();
    crack.buffer = noise(ctx);
    const high = ctx.createBiquadFilter();
    high.type = "highpass";
    high.frequency.value = 1100;
    const crackGain = ctx.createGain();
    crackGain.gain.setValueAtTime(0.0001, now);
    crackGain.gain.exponentialRampToValueAtTime(0.07, now + 0.008);
    crackGain.gain.exponentialRampToValueAtTime(0.0001, now + 0.16);
    crack.connect(high).connect(crackGain).connect(ctx.destination);
    crack.start(now);
    crack.stop(now + 0.18);
  } catch {
    soundEnabled = false;
  }
}

function playSound(): void {
  if (!soundEnabled) return;
  try {
    audioContext ??= new AudioContext();
    const ctx = audioContext;
    if (ctx.state === "suspended") void ctx.resume();
    const now = ctx.currentTime;

    const source = ctx.createBufferSource();
    source.buffer = noise(ctx);
    const band = ctx.createBiquadFilter();
    band.type = "bandpass";
    band.frequency.setValueAtTime(1800, now);
    band.frequency.exponentialRampToValueAtTime(420, now + 0.18);
    band.Q.value = 0.9;
    const whooshGain = ctx.createGain();
    whooshGain.gain.setValueAtTime(0.0001, now);
    whooshGain.gain.exponentialRampToValueAtTime(0.03, now + 0.025);
    whooshGain.gain.exponentialRampToValueAtTime(0.0001, now + 0.2);
    source.connect(band).connect(whooshGain).connect(ctx.destination);
    source.start(now);
    source.stop(now + 0.22);

    const zap = ctx.createOscillator();
    zap.type = "triangle";
    zap.frequency.setValueAtTime(920, now + 0.03);
    zap.frequency.exponentialRampToValueAtTime(210, now + 0.14);
    const zapGain = ctx.createGain();
    zapGain.gain.setValueAtTime(0.0001, now + 0.03);
    zapGain.gain.exponentialRampToValueAtTime(0.04, now + 0.045);
    zapGain.gain.exponentialRampToValueAtTime(0.0001, now + 0.16);
    zap.connect(zapGain).connect(ctx.destination);
    zap.start(now + 0.03);
    zap.stop(now + 0.18);
  } catch {
    soundEnabled = false;
  }
}

function makeBolt(now: number): Bolt {
  const cx = FX.canvas / 2;
  const cy = FX.canvas / 2;
  const radius = FX.circle / 2;
  const span = ((30 + Math.random() * 40) * Math.PI) / 180;
  const start = Math.random() * Math.PI * 2;
  const steps = 9 + Math.floor(Math.random() * 5);
  const points: Point[] = [];
  for (let i = 0; i <= steps; i += 1) {
    const t = i / steps;
    const angle = start + span * t;
    const bow = Math.sin(t * Math.PI) * (Math.random() * 7 + 1);
    const r = radius + 3 + bow;
    points.push({ x: cx + Math.cos(angle) * r, y: cy + Math.sin(angle) * r });
  }

  let branch: Point[] | null = null;
  if (Math.random() < 0.4) {
    const anchor = points[Math.floor(points.length / 2)];
    const angle = Math.atan2(anchor.y - cy, anchor.x - cx) + (Math.random() - 0.5) * 0.9;
    branch = [{ x: anchor.x, y: anchor.y }];
    let px = anchor.x;
    let py = anchor.y;
    const segments = 2 + Math.floor(Math.random() * 2);
    for (let i = 0; i < segments; i += 1) {
      const len = 6 + Math.random() * 10;
      px += Math.cos(angle + (Math.random() - 0.5) * 0.8) * len;
      py += Math.sin(angle + (Math.random() - 0.5) * 0.8) * len;
      branch.push({ x: px, y: py });
    }
  }

  return {
    points,
    branch,
    born: now,
    life: FX.boltHoldMs + FX.boltFadeMs + Math.random() * 40,
    seed: Math.random() * 10,
    ring: false,
  };
}

function makeRingBolt(now: number): Bolt {
  const cx = FX.canvas / 2;
  const cy = FX.canvas / 2;
  const radius = FX.circle / 2;
  const span = ((55 + Math.random() * 75) * Math.PI) / 180;
  const start = Math.random() * Math.PI * 2;
  const steps = 16 + Math.floor(Math.random() * 8);
  const points: Point[] = [];
  for (let i = 0; i <= steps; i += 1) {
    const t = i / steps;
    const angle = start + span * t;
    const r = radius + 7 + Math.random() * 7;
    points.push({ x: cx + Math.cos(angle) * r, y: cy + Math.sin(angle) * r });
  }

  let branch: Point[] | null = null;
  if (Math.random() < 0.5) {
    const anchor = points[Math.floor(points.length / 2)];
    const angle = Math.atan2(anchor.y - cy, anchor.x - cx) + (Math.random() - 0.5) * 0.6;
    branch = [{ x: anchor.x, y: anchor.y }];
    let px = anchor.x;
    let py = anchor.y;
    const segments = 2 + Math.floor(Math.random() * 3);
    for (let i = 0; i < segments; i += 1) {
      const len = 7 + Math.random() * 12;
      px += Math.cos(angle + (Math.random() - 0.5) * 0.7) * len;
      py += Math.sin(angle + (Math.random() - 0.5) * 0.7) * len;
      branch.push({ x: px, y: py });
    }
  }

  return {
    points,
    branch,
    born: now,
    life: 220 + Math.random() * 140,
    seed: Math.random() * 10,
    ring: true,
  };
}

function strokePath(
  ctx: CanvasRenderingContext2D,
  points: Point[],
  width: number,
  color: string,
): void {
  if (points.length < 2) return;
  ctx.beginPath();
  ctx.moveTo(points[0].x, points[0].y);
  for (let i = 1; i < points.length; i += 1) ctx.lineTo(points[i].x, points[i].y);
  ctx.lineWidth = width;
  ctx.strokeStyle = color;
  ctx.stroke();
}

function boltAlpha(bolt: Bolt, now: number): number {
  const age = now - bolt.born;
  if (age > bolt.life) return 0;
  if (age < FX.boltHoldMs) {
    return Math.sin(age * 0.09 + bolt.seed) > -0.3 ? 1 : 0.35;
  }
  return Math.max(0, 1 - (age - FX.boltHoldMs) / FX.boltFadeMs);
}

function drawBolt(ctx: CanvasRenderingContext2D, bolt: Bolt, now: number): void {
  const alpha = boltAlpha(bolt, now);
  if (alpha <= 0) return;
  const glow = bolt.ring ? 0.34 : 0.26;
  const glowWidth = bolt.ring ? 7 : 5.5;
  const core = bolt.ring ? 1.9 : 1.5;
  ctx.globalAlpha = alpha * glow;
  strokePath(ctx, bolt.points, glowWidth, FX.gold);
  ctx.globalAlpha = alpha;
  strokePath(ctx, bolt.points, core, FX.hot);
  if (bolt.branch) {
    ctx.globalAlpha = alpha * 0.18;
    strokePath(ctx, bolt.branch, 3.5, FX.gold);
    ctx.globalAlpha = alpha * 0.85;
    strokePath(ctx, bolt.branch, 1.1, FX.hot);
  }
  ctx.globalAlpha = 1;
}

export function createFxController(elements: FxElements): FxController {
  const timers: number[] = [];
  const animations: Animation[] = [];
  let raf = 0;
  let previousFrame = 0;
  let lastDrawAt = 0;
  let nextBoltAt = 0;
  let nextRingAt = 0;
  let bolts: Bolt[] = [];
  let spawning = false;
  let measuring = false;
  let paused = false;
  let ctx2d: CanvasRenderingContext2D | null = null;
  let current: LaunchHandle | null = null;
  let finished = false;
  let seq = 0;
  let overlayActive = false;
  let toastActive = false;
  let toastTimer = 0;
  let visHandler: (() => void) | null = null;

  const later = (callback: () => void, delay: number) => {
    const id = window.setTimeout(callback, delay);
    timers.push(id);
    return id;
  };

  const animate = (
    element: Element | null,
    keyframes: Keyframe[],
    options: KeyframeAnimationOptions,
  ) => {
    if (!element) return;
    element.getAnimations().forEach((animation) => animation.cancel());
    (element as HTMLElement).style.willChange = "transform, opacity";
    const animation = element.animate(keyframes, options);
    animations.push(animation);
    void animation.finished
      .then(() => {
        (element as HTMLElement).style.willChange = "";
      })
      .catch(() => {
        (element as HTMLElement).style.willChange = "";
      });
  };

  const updateRoot = () => {
    if (!elements.root) return;
    elements.root.style.visibility = overlayActive || toastActive ? "visible" : "hidden";
    elements.root.classList.toggle("is-idle", !overlayActive);
  };

  const clearCanvas = () => {
    if (ctx2d) ctx2d.clearRect(0, 0, FX.canvas, FX.canvas);
  };

  const stopLoop = () => {
    if (raf) window.cancelAnimationFrame(raf);
    raf = 0;
  };

  const hideToast = () => {
    if (!elements.toast) return;
    if (toastTimer) {
      window.clearTimeout(toastTimer);
      toastTimer = 0;
    }
    const el = elements.toast;
    el.getAnimations().forEach((animation) => animation.cancel());
    el.style.willChange = "transform, opacity";
    const animation = el.animate(
      [
        { opacity: 1, transform: "translate3d(-50%, 0, 0)" },
        { opacity: 0, transform: "translate3d(-50%, 4px, 0)" },
      ],
      { duration: 180, easing: "ease-in", fill: "forwards" },
    );
    void animation.finished
      .then(() => {
        el.style.willChange = "";
        el.style.visibility = "hidden";
        toastActive = false;
        updateRoot();
      })
      .catch(() => {});
  };

  const showToast = (text: string, kind: "gold" | "error", duration: number) => {
    if (!elements.toast) return;
    if (toastTimer) {
      window.clearTimeout(toastTimer);
      toastTimer = 0;
    }
    const el = elements.toast;
    el.textContent = text;
    el.classList.toggle("is-error", kind === "error");
    el.getAnimations().forEach((animation) => animation.cancel());
    toastActive = true;
    updateRoot();
    el.style.visibility = "visible";
    el.style.willChange = "transform, opacity";
    const animation = el.animate(
      [
        { opacity: 0, transform: "translate3d(-50%, 8px, 0)" },
        { opacity: 1, transform: "translate3d(-50%, 0, 0)" },
      ],
      { duration: 180, easing: "ease-out", fill: "forwards" },
    );
    void animation.finished
      .then(() => {
        el.style.willChange = "";
      })
      .catch(() => {});
    if (duration > 0) toastTimer = window.setTimeout(hideToast, duration);
  };

  const finalizeMeasurement = () => {
    if (!measuring) return;
    measuring = false;
    if (measuredRuns >= FX.downgradeAfterRuns) return;
    measuredRuns += 1;
    const average = frameSamples ? frameTotal / frameSamples : 0;
    if (average > FX.downgradeFrameMs) {
      downgraded = true;
      stats.downgraded = true;
    }
    frameTotal = 0;
    frameSamples = 0;
  };

  const drawBolts = (now: number) => {
    if (!ctx2d) return;
    if (now - lastDrawAt < FX.boltDrawMs) return;
    lastDrawAt = now;

    if (spawning && now >= nextBoltAt) {
      const count = 1 + Math.floor(Math.random() * 3);
      for (let i = 0; i < count; i += 1) bolts.push(makeBolt(now));
      nextBoltAt = now + FX.boltMinMs + Math.random() * (FX.boltMaxMs - FX.boltMinMs);
    }

    if (spawning && now >= nextRingAt) {
      bolts.push(makeRingBolt(now));
      if (Math.random() < 0.3) bolts.push(makeRingBolt(now));
      nextRingAt = now + 150 + Math.random() * 110;
    }

    ctx2d.clearRect(0, 0, FX.canvas, FX.canvas);
    bolts = bolts.filter((bolt) => now - bolt.born < bolt.life);
    for (const bolt of bolts) drawBolt(ctx2d, bolt, now);
  };

  const startLoop = () => {
    if (raf || !overlayActive) return;
    previousFrame = performance.now();
    const loop = (now: number) => {
      raf = 0;
      if (!overlayActive || paused) return;
      const delta = now - previousFrame;
      previousFrame = now;
      if (delta > 0 && delta < 250) {
        stats.frames.push(Math.round(delta * 10) / 10);
        if (stats.frames.length > 240) stats.frames.shift();
        if (measuring) {
          frameTotal += delta;
          frameSamples += 1;
        }
      }
      drawBolts(now);
      raf = window.requestAnimationFrame(loop);
    };
    raf = window.requestAnimationFrame(loop);
  };

  const reset = () => {
    animations.forEach((animation) => animation.cancel());
    animations.length = 0;
    timers.forEach((id) => window.clearTimeout(id));
    timers.length = 0;
    stopLoop();
    finalizeMeasurement();
    bolts = [];
    spawning = false;
    clearCanvas();
    paused = false;
    if (visHandler) {
      document.removeEventListener("visibilitychange", visHandler);
      visHandler = null;
    }
    const root = elements.root;
    root?.classList.remove(
      "is-full",
      "is-low",
      "is-reduced",
      "is-filled",
      "is-failed",
      "is-playing",
      "is-paused",
    );
    [elements.backdrop, elements.stage, elements.circle, elements.copy, elements.glow, elements.pulse, elements.progressFill, elements.toast].forEach((element) => {
      if (element) (element as HTMLElement).style.willChange = "";
    });
    overlayActive = false;
    updateRoot();
  };

  const play = (input: LaunchEffectInput): LaunchHandle => {
    reset();
    hideToast();
    const run = ++seq;
    finished = false;
    stats.runs += 1;

    const reduced = profileSetting === "reduced";
    const effective = reduced
      ? "reduced"
      : profileSetting === "off"
        ? "off"
        : downgraded
          ? "low"
          : profileSetting;
    stats.effective = effective;
    input.onStatus?.("launching");

    const { game } = input;
    const handle: LaunchHandle = {
      started() {
        if (finished || run !== seq) return;
        finished = true;
        input.onStatus?.("playing");

        if (effective === "off") {
          hideToast();
          return;
        }

        const root = elements.root;
        root?.classList.add("is-filled", "is-playing");
        if (elements.labelText) elements.labelText.textContent = "PLAYING";

        if (elements.progressFill) {
          elements.progressFill.style.opacity = "0";
          animate(
            elements.progressFill,
            [{ opacity: 0 }, { opacity: 1 }],
            { duration: FX.fillMs, easing: "ease-out", fill: "forwards" },
          );
        }

        if (!reduced && elements.pulse) {
          animate(
            elements.pulse,
            [
              { opacity: 0.85, transform: "scale(0.92)" },
              { opacity: 0, transform: "scale(1.5)" },
            ],
            { duration: FX.pulseMs, easing: "cubic-bezier(0.2,0.7,0.3,1)" },
          );
        }

        if (effective === "full") {
          const now = performance.now();
          for (let i = 0; i < FX.boltBurstCount; i += 1) {
            const bolt = makeBolt(now);
            bolt.life = FX.boltBurstLifeMs;
            bolts.push(bolt);
          }
          for (let i = 0; i < 3; i += 1) {
            const ringBolt = makeRingBolt(now);
            ringBolt.life = 380 + Math.random() * 120;
            bolts.push(ringBolt);
          }
          playThunder();
        }

        later(() => {
          overlayActive = false;
          animate(
            elements.stage,
            [{ opacity: 1 }, { opacity: 0 }],
            { duration: FX.fadeMs, easing: reduced ? "linear" : "ease-in", fill: "forwards" },
          );
          animate(
            elements.backdrop,
            [{ opacity: 1 }, { opacity: 0 }],
            { duration: FX.fadeMs, easing: reduced ? "linear" : "ease-in", fill: "forwards" },
          );
          later(reset, FX.fadeMs + 20);
        }, FX.playingMs);
      },
      failed(reason?: string) {
        if (finished || run !== seq) return;
        finished = true;
        input.onStatus?.("failed");
        showToast(reason?.trim() || "Launch failed.", "error", 6000);

        if (effective === "off" || !overlayActive) {
          reset();
          return;
        }

        spawning = false;
        elements.root?.classList.add("is-failed");
        if (!reduced) {
          animate(
            elements.circle,
            [
              { opacity: 1 },
              { opacity: 0.45, offset: 0.25 },
              { opacity: 1, offset: 0.5 },
              { opacity: 0.5, offset: 0.75 },
              { opacity: 1 },
            ],
            { duration: FX.failFlashMs, easing: "ease-out" },
          );
          animate(
            elements.stage,
            [{ opacity: 1 }, { opacity: 0 }],
            { duration: FX.fadeMs, delay: FX.failFlashMs, easing: "ease-in", fill: "forwards" },
          );
          animate(
            elements.backdrop,
            [{ opacity: 1 }, { opacity: 0 }],
            { duration: FX.fadeMs, delay: FX.failFlashMs, easing: "ease-in", fill: "forwards" },
          );
          later(() => {
            overlayActive = false;
            reset();
          }, FX.failFlashMs + FX.fadeMs + 20);
        } else {
          later(() => {
            animate(
              elements.stage,
              [{ opacity: 1 }, { opacity: 0 }],
              { duration: FX.fadeMs, easing: "linear", fill: "forwards" },
            );
            animate(
              elements.backdrop,
              [{ opacity: 1 }, { opacity: 0 }],
              { duration: FX.fadeMs, easing: "linear", fill: "forwards" },
            );
            later(() => {
              overlayActive = false;
              reset();
            }, FX.fadeMs + 20);
          }, FX.failFlashMs);
        }
      },
      timeout() {
        if (finished || run !== seq) return;
        finished = true;
        input.onStatus?.("timeout");
        showToast("Still starting... playtime will start when the game opens", "gold", 6000);

        if (effective === "off" || !overlayActive) {
          reset();
          return;
        }

        spawning = false;
        animate(
          elements.stage,
          [{ opacity: 1 }, { opacity: 0 }],
          { duration: FX.fadeMs, easing: "ease-in", fill: "forwards" },
        );
        animate(
          elements.backdrop,
          [{ opacity: 1 }, { opacity: 0 }],
          { duration: FX.fadeMs, easing: "ease-in", fill: "forwards" },
        );
        later(() => {
          overlayActive = false;
          reset();
        }, FX.fadeMs + 20);
      },
      cancel() {
        if (finished || run !== seq) return;
        finished = true;
        overlayActive = false;
        reset();
      },
    };
    current = handle;

    if (elements.title) elements.title.textContent = game.name;
    if (elements.labelText) elements.labelText.textContent = "LAUNCHING";

    const stillCover = isVideoPath(game.coverPath) ? game.bannerPath : game.coverPath;
    const coverSrc = artUrl(stillCover ?? game.bannerPath);
    if (elements.cover && elements.coverFallback) {
      if (coverSrc) {
        elements.cover.src = coverSrc;
        elements.cover.style.display = "block";
        elements.coverFallback.style.display = "none";
      } else {
        elements.cover.removeAttribute("src");
        elements.cover.style.display = "none";
        elements.coverFallback.style.display = "grid";
      }
    }

    playSound();

    if (effective === "off") {
      showToast(`Launching ${game.name}...`, "gold", 0);
      return handle;
    }

    overlayActive = true;
    updateRoot();
    const root = elements.root;
    root?.classList.remove("is-idle", "is-filled", "is-failed", "is-playing", "is-paused");
    root?.classList.add(`is-${effective}`);

    if (elements.progressFill) elements.progressFill.style.opacity = "0";
    if (elements.pulse) (elements.pulse as HTMLElement).style.opacity = "0";
    if (elements.stage) (elements.stage as HTMLElement).style.opacity = "1";
    if (elements.circle) {
      (elements.circle as HTMLElement).style.opacity = reduced ? "1" : "0";
      (elements.circle as HTMLElement).style.transform = reduced ? "none" : `scale(${FX.introScaleFrom})`;
    }
    if (elements.copy) {
      (elements.copy as HTMLElement).style.opacity = reduced ? "1" : "0";
      (elements.copy as HTMLElement).style.transform = reduced ? "none" : "translate3d(0, 8px, 0)";
    }
    if (elements.backdrop) {
      (elements.backdrop as HTMLElement).style.opacity = reduced ? "1" : "0";
    }

    if (!reduced) {
      animate(
        elements.backdrop,
        [{ opacity: 0 }, { opacity: 1 }],
        { duration: FX.introMs, easing: "ease-out", fill: "forwards" },
      );
      animate(
        elements.circle,
        [
          { opacity: 0, transform: `scale(${FX.introScaleFrom})` },
          { opacity: 1, transform: "scale(1)" },
        ],
        { duration: FX.introMs, easing: "cubic-bezier(0.2,0.7,0.3,1)", fill: "forwards" },
      );
      animate(
        elements.copy,
        [
          { opacity: 0, transform: "translate3d(0, 8px, 0)" },
          { opacity: 1, transform: "translate3d(0, 0, 0)" },
        ],
        { duration: FX.introMs, delay: 70, easing: "ease-out", fill: "forwards" },
      );
    }

    if (effective === "full") {
      const canvas = elements.canvas;
      if (canvas) {
        const dpr = Math.min(window.devicePixelRatio || 1, FX.maxDpr);
        canvas.width = Math.round(FX.canvas * dpr);
        canvas.height = Math.round(FX.canvas * dpr);
        ctx2d = canvas.getContext("2d");
        ctx2d?.setTransform(dpr, 0, 0, dpr, 0, 0);
      }
      spawning = true;
      bolts = [];
      lastDrawAt = 0;
      nextBoltAt = performance.now() + 60;
      nextRingAt = performance.now() + 120;
      measuring = measuredRuns < FX.downgradeAfterRuns;
      frameTotal = 0;
      frameSamples = 0;
      startLoop();
    }

    visHandler = () => {
      paused = document.visibilityState === "hidden";
      root?.classList.toggle("is-paused", paused);
      if (paused) {
        stopLoop();
        animations.forEach((animation) => animation.pause());
      } else {
        animations.forEach((animation) => animation.play());
        if (effective === "full") startLoop();
      }
    };
    document.addEventListener("visibilitychange", visHandler);

    return handle;
  };

  const dispose = () => {
    reset();
    if (toastTimer) {
      window.clearTimeout(toastTimer);
      toastTimer = 0;
    }
    elements.toast?.getAnimations().forEach((animation) => animation.cancel());
    current?.cancel();
    current = null;
  };

  return { play, dispose };
}
