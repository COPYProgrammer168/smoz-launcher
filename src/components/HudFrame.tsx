import { cn } from "../lib/cn";

export default function HudFrame({ className, children, label, ...props }: any) {
  return (
    <div
      className={cn(
        "rounded-md border bg-[color-panel]/80 p-4 border-[color-panel]/60 shadow-sm",
        "bg-gradient-b from-[color-panel] to-[color-deep]",
        className
      )}
      {...props}
    >
      {label && (
        <p className="font-hud text-[10px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)] mb-3">
          {label}
        </p>
      )}
      {children}
    </div>
  );
}