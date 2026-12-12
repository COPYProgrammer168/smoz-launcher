export type ThunderPoint = { x: number; y: number };
export type ThunderRect = { x: number; y: number; w: number; h: number };
export type ThunderSpeed = "slow" | "normal" | "fast";

export type ThunderBolt = {
  points: ThunderPoint[];
  branches: ThunderPoint[][];
  fade: number;
  skip: number;
};

export function roundedRectPath(
  context: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  radius: number,
) {
  const r = Math.max(0, Math.min(radius, w / 2, h / 2));
  context.moveTo(x + r, y);
  context.lineTo(x + w - r, y);
  context.arcTo(x + w, y, x + w, y + r, r);
  context.lineTo(x + w, y + h - r);
  context.arcTo(x + w, y + h, x + w - r, y + h, r);
  context.lineTo(x + r, y + h);
  context.arcTo(x, y + h, x, y + h - r, r);
  context.lineTo(x, y + r);
  context.arcTo(x, y, x + r, y, r);
  context.closePath();
}

export function clipOutsideFrame(
  context: CanvasRenderingContext2D,
  rect: ThunderRect,
  width: number,
  height: number,
  radius: number,
) {
  context.beginPath();
  context.rect(0, 0, width, height);
  roundedRectPath(context, rect.x, rect.y, rect.w, rect.h, radius);
  context.clip("evenodd");
}

export function thunderSpawnInterval(speed: ThunderSpeed) {
  const [minimum, maximum] =
    speed === "slow" ? [1600, 2600] : speed === "fast" ? [400, 700] : [800, 1400];
  return minimum + Math.random() * (maximum - minimum);
}

function jaggedLine(
  a: ThunderPoint,
  b: ThunderPoint,
  amplitude: number,
  depth: number,
): ThunderPoint[] {
  let points: ThunderPoint[] = [a, b];
  let amp = amplitude;
  for (let d = 0; d < depth; d += 1) {
    const next: ThunderPoint[] = [points[0]];
    for (let i = 0; i < points.length - 1; i += 1) {
      const p = points[i];
      const q = points[i + 1];
      const dx = q.x - p.x;
      const dy = q.y - p.y;
      const len = Math.hypot(dx, dy) || 1;
      const nx = -dy / len;
      const ny = dx / len;
      const offset = (Math.random() * 2 - 1) * amp;
      next.push({ x: (p.x + q.x) / 2 + nx * offset, y: (p.y + q.y) / 2 + ny * offset });
      next.push(q);
    }
    points = next;
    amp *= 0.5;
  }
  return points;
}

export function createThunderBolt(rect: ThunderRect): ThunderBolt | null {
  if (rect.w <= 0 || rect.h <= 0) return null;

  const edge = Math.floor(Math.random() * 4);
  const fraction = 0.35 + Math.random() * 0.4;
  const start = Math.random() * (1 - fraction);
  const end = start + fraction;

  let a: ThunderPoint;
  let b: ThunderPoint;
  let normal: ThunderPoint;
  if (edge === 0) {
    const y = rect.y - 3;
    a = { x: rect.x + rect.w * start, y };
    b = { x: rect.x + rect.w * end, y };
    normal = { x: 0, y: -1 };
  } else if (edge === 1) {
    const x = rect.x + rect.w + 3;
    a = { x, y: rect.y + rect.h * start };
    b = { x, y: rect.y + rect.h * end };
    normal = { x: 1, y: 0 };
  } else if (edge === 2) {
    const y = rect.y + rect.h + 3;
    a = { x: rect.x + rect.w * start, y };
    b = { x: rect.x + rect.w * end, y };
    normal = { x: 0, y: 1 };
  } else {
    const x = rect.x - 3;
    a = { x, y: rect.y + rect.h * start };
    b = { x, y: rect.y + rect.h * end };
    normal = { x: -1, y: 0 };
  }

  const points = jaggedLine(a, b, 15, 5);
  const branches: ThunderPoint[][] = [];
  const branchCount = Math.random() < 0.5 ? 1 : 2;
  for (let i = 0; i < branchCount; i += 1) {
    const anchor = points[2 + Math.floor(Math.random() * Math.max(1, points.length - 4))];
    const distance = 16 + Math.random() * 28;
    const jitter = (Math.random() * 2 - 1) * 10;
    const parallel = { x: -normal.y, y: normal.x };
    const tip: ThunderPoint = {
      x: anchor.x + normal.x * distance + parallel.x * jitter,
      y: anchor.y + normal.y * distance + parallel.y * jitter,
    };
    branches.push(jaggedLine(anchor, tip, 6, 3));
  }

  return { points, branches, fade: 1, skip: Math.random() < 0.5 ? 1 : 0 };
}

function strokePolyline(context: CanvasRenderingContext2D, points: ThunderPoint[]) {
  if (points.length < 2) return;
  context.beginPath();
  context.moveTo(points[0].x, points[0].y);
  for (let i = 1; i < points.length; i += 1) {
    context.lineTo(points[i].x, points[i].y);
  }
  context.stroke();
}

export function drawThunderBolts(context: CanvasRenderingContext2D, bolts: ThunderBolt[]) {
  context.lineCap = "round";
  context.lineJoin = "round";
  const strokes: Array<[number, string]> = [
    [12, "rgba(255,170,40,0.2)"],
    [5, "rgba(255,212,121,0.55)"],
    [2, "rgba(255,255,255,1)"],
  ];
  for (const bolt of bolts) {
    if (bolt.skip > 0 || bolt.fade <= 0) continue;
    context.globalAlpha = Math.max(0, Math.min(1, bolt.fade));
    for (const [width, color] of strokes) {
      context.lineWidth = width;
      context.strokeStyle = color;
      strokePolyline(context, bolt.points);
      for (const branch of bolt.branches) {
        strokePolyline(context, branch);
      }
    }
  }
  context.globalAlpha = 1;
}
