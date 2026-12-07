import { cn } from "../lib/cn";

export default function GlassCard({ className, children, ...props }: any) {
  return (
    <div
      className={cn(
        "relative rounded-md border bg-[color-panel] border-[color-panel]/60 p-6 shadow-sm",
        "border-[color-panel]/80 hover:border-[color-void]/50 hover:shadow-md transition-colors",
        "bg-gradient-b from-[color-panel] to-[color-deep]"
      )}
      {...props}
    >
      {children}
    </div>
  );
}