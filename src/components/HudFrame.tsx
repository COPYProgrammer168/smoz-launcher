import type { HTMLAttributes, ReactNode } from "react";
import { cn } from "../lib/cn";

interface HudFrameProps extends HTMLAttributes<HTMLDivElement> {
  label?: ReactNode;
  accent?: "gold" | "violet";
  scan?: boolean;
}

export default function HudFrame({
  className,
  children,
  label,
  accent = "gold",
  scan = false,
  ...props
}: HudFrameProps) {
  return (
    <div
      className={cn(
        "glass-panel p-4",
        accent === "violet" && "glass-panel--violet",
        className,
      )}
      {...props}
    >
      {scan && (
        <div className="scanlines pointer-events-none absolute inset-0 rounded-[12px] opacity-[0.06]" />
      )}
      {label && (
        <p className="mb-3 font-hud text-[12px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
          {label}
        </p>
      )}
      {children}
    </div>
  );
}
