/**
 * Animated thunder loop around the in-game panel card.
 *
 * The canvas covers the whole panel window; bolts are clipped to the area
 * outside the glass card, so they arc around the border exactly like the HUD
 * frame effect. Mirrors the original vanilla panel effect (20 fps, 1-2 bolts
 * per spawn, hard fade) to keep the GPU cost negligible.
 */
import { useEffect, useRef } from "react";
import {
  clipOutsideFrame,
  createThunderBolt,
  drawThunderBolts,
  thunderSpawnInterval,
  type ThunderBolt,
} from "../thunder";

const FRAME_MS = 50;
const FADE_STEP = 0.16;
const DEFAULT_INSET = 18;
const DEFAULT_RADIUS = 16;

function readCssPx(style: CSSStyleDeclaration, property: string, fallback: number): number {
  const value = Number.parseFloat(style.getPropertyValue(property));
  return Number.isFinite(value) ? value : fallback;
}

export default function PanelBorderFx() {
  const canvasRef = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const context = canvas.getContext("2d");
    if (!context) return;

    let bolts: ThunderBolt[] = [];
    let nextSpawnAt = performance.now() + thunderSpawnInterval("normal");
    let disposed = false;

    const resize = (): boolean => {
      const width = canvas.clientWidth;
      const height = canvas.clientHeight;
      if (width <= 0 || height <= 0) return false;
      const dpr = Math.min(window.devicePixelRatio || 1, 1.5);
      const pixelWidth = Math.round(width * dpr);
      const pixelHeight = Math.round(height * dpr);
      if (canvas.width !== pixelWidth || canvas.height !== pixelHeight) {
        canvas.width = pixelWidth;
        canvas.height = pixelHeight;
      }
      context.setTransform(dpr, 0, 0, dpr, 0, 0);
      return true;
    };

    const clear = () => {
      context.save();
      context.setTransform(1, 0, 0, 1, 0, 0);
      context.clearRect(0, 0, canvas.width, canvas.height);
      context.restore();
    };

    const frameRect = () => {
      const style = getComputedStyle(canvas);
      const inset = readCssPx(style, "--panel-fx", DEFAULT_INSET);
      const radius = readCssPx(style, "--overlay-panel-radius", DEFAULT_RADIUS);
      return {
        rect: {
          x: inset,
          y: inset,
          w: canvas.clientWidth - inset * 2,
          h: canvas.clientHeight - inset * 2,
        },
        radius,
      };
    };

    const tick = () => {
      if (disposed || !resize()) return;
      const { rect, radius } = frameRect();
      if (rect.w <= 0 || rect.h <= 0) return;

      const now = performance.now();
      if (now >= nextSpawnAt) {
        const count = Math.random() < 0.5 ? 2 : 1;
        for (let i = 0; i < count; i += 1) {
          const bolt = createThunderBolt(rect);
          if (bolt) bolts.push(bolt);
        }
        nextSpawnAt = now + thunderSpawnInterval("normal");
      }

      for (const bolt of bolts) {
        if (bolt.skip > 0) {
          bolt.skip -= 1;
          continue;
        }
        bolt.fade -= FADE_STEP;
      }
      bolts = bolts.filter((bolt) => bolt.fade > 0);

      clear();
      context.save();
      clipOutsideFrame(context, rect, canvas.clientWidth, canvas.clientHeight, radius);
      drawThunderBolts(context, bolts);
      context.restore();
    };

    const timer = window.setInterval(tick, FRAME_MS);
    tick();

    return () => {
      disposed = true;
      window.clearInterval(timer);
      clear();
    };
  }, []);

  return <canvas ref={canvasRef} className="overlay-panel-fx" aria-hidden="true" />;
}
