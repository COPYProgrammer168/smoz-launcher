import type { HTMLAttributes } from "react";
import { cn } from "../lib/cn";

export default function GlassCard({ className, children, ...props }: HTMLAttributes<HTMLDivElement>) {
  return (
    <div className={cn("glass-panel p-6", className)} {...props}>
      {children}
    </div>
  );
}
