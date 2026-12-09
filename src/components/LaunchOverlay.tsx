import { useEffect, useRef } from "react";
import { createPortal } from "react-dom";
import LogoMark from "./LogoMark";
import {
  configureLaunchFx,
  createFxController,
  registerFxController,
  unregisterFxController,
  type FxController,
} from "../lib/launchFx";
import { getLaunchEffect, getLaunchSound } from "../lib/settings";

const TICKS = Array.from({ length: 60 }, (_, index) => {
  const angle = (index / 60) * Math.PI * 2;
  const inner = 137;
  const outer = index % 5 === 0 ? 142.5 : 140;
  return {
    x1: 140 + Math.cos(angle) * inner,
    y1: 140 + Math.sin(angle) * inner,
    x2: 140 + Math.cos(angle) * outer,
    y2: 140 + Math.sin(angle) * outer,
    major: index % 5 === 0,
  };
});

export default function LaunchOverlay() {
  const root = useRef<HTMLDivElement>(null);
  const backdrop = useRef<HTMLDivElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const circle = useRef<HTMLDivElement>(null);
  const glow = useRef<HTMLDivElement>(null);
  const copy = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const cover = useRef<HTMLImageElement>(null);
  const coverFallback = useRef<HTMLDivElement>(null);
  const labelText = useRef<HTMLSpanElement>(null);
  const title = useRef<HTMLParagraphElement>(null);
  const progressFill = useRef<SVGCircleElement>(null);
  const pulse = useRef<HTMLDivElement>(null);
  const toast = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const controller: FxController = createFxController({
      root: root.current,
      backdrop: backdrop.current,
      stage: stage.current,
      circle: circle.current,
      glow: glow.current,
      copy: copy.current,
      canvas: canvas.current,
      cover: cover.current,
      coverFallback: coverFallback.current,
      labelText: labelText.current,
      title: title.current,
      progressFill: progressFill.current,
      pulse: pulse.current,
      toast: toast.current,
    });
    registerFxController(controller);
    let active = true;
    void Promise.all([getLaunchEffect(), getLaunchSound()]).then(([effect, sound]) => {
      if (active) configureLaunchFx(effect, sound);
    });
    return () => {
      active = false;
      unregisterFxController(controller);
      controller.dispose();
    };
  }, []);

  return createPortal(
    <div ref={root} className="launch-fx is-idle" aria-hidden="true">
      <div ref={backdrop} className="launch-fx-backdrop" />
      <div ref={stage} className="launch-fx-stage">
        <div ref={glow} className="launch-fx-glow" />
        <div ref={circle} className="launch-fx-circle">
          <canvas ref={canvas} className="launch-fx-bolts" />
          <svg className="launch-fx-rings" viewBox="0 0 280 280" aria-hidden="true">
            <defs>
              <linearGradient id="launch-fx-gold-grad" x1="0" y1="0" x2="1" y2="1">
                <stop offset="0%" stopColor="#FFD479" />
                <stop offset="100%" stopColor="#F2A93B" />
              </linearGradient>
            </defs>
            <g className="launch-fx-outer">
              <circle
                cx="140"
                cy="140"
                r="132"
                fill="none"
                stroke="url(#launch-fx-gold-grad)"
                strokeWidth="4"
                strokeDasharray="22 3"
                pathLength={100}
              />
              {TICKS.map((tick, index) => (
                <line
                  key={index}
                  x1={tick.x1}
                  y1={tick.y1}
                  x2={tick.x2}
                  y2={tick.y2}
                  stroke="#FFD479"
                  strokeWidth="1"
                  opacity={tick.major ? 0.5 : 0.28}
                />
              ))}
            </g>
            <g className="launch-fx-mid">
              <circle
                cx="140"
                cy="140"
                r="118"
                fill="none"
                stroke="#FFD479"
                strokeWidth="1"
                strokeDasharray="2 9"
                opacity="0.45"
              />
            </g>
            <g className="launch-fx-arc-loop">
              <circle
                cx="140"
                cy="140"
                r="104"
                fill="none"
                stroke="url(#launch-fx-gold-grad)"
                strokeWidth="3.5"
                strokeLinecap="round"
                strokeDasharray="22 78"
                pathLength={100}
              />
              <circle cx="140" cy="36" r="6" fill="#FFD479" opacity="0.22" />
              <circle cx="140" cy="36" r="2.6" fill="#FFF8E6" />
            </g>
            <circle
              ref={progressFill}
              cx="140"
              cy="140"
              r="104"
              fill="none"
              stroke="url(#launch-fx-gold-grad)"
              strokeWidth="3.5"
              strokeLinecap="round"
              strokeDasharray="100"
              pathLength={100}
              opacity="0"
            />
          </svg>
          <div className="launch-fx-cover">
            <img
              ref={cover}
              className="launch-fx-cover-img"
              alt=""
              onError={() => {
                if (cover.current) cover.current.style.display = "none";
                if (coverFallback.current) coverFallback.current.style.display = "grid";
              }}
            />
            <div ref={coverFallback} className="launch-fx-cover-fallback">
              <LogoMark className="h-20 w-20" />
            </div>
          </div>
          <div ref={pulse} className="launch-fx-pulse" />
        </div>
        <div className="launch-fx-copy-wrap">
          <div ref={copy} className="launch-fx-copy">
            <p className="launch-fx-label">
              <span className="launch-fx-dot" />
              <span ref={labelText}>LAUNCHING</span>
            </p>
            <div className="launch-fx-divider" aria-hidden="true">
              <span className="launch-fx-bracket is-left" />
              <span className="launch-fx-divider-line" />
              <span className="launch-fx-bracket is-right" />
            </div>
            <p ref={title} className="launch-fx-title" />
          </div>
        </div>
      </div>
      <div ref={toast} className="launch-fx-toast" role="status" aria-live="polite" />
    </div>,
    document.body,
  );
}
