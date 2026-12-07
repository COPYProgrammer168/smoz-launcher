import { cn } from "../lib/cn";

export default function GlowButton({
  type,
  size,
  className,
  onClick,
  ...props
}: any) {
  return (
    <button
      type={type}
      size={size}
      onClick={onClick}
      className={cn(
        "grid h-full w-11 place-items-center border-l border-white/[0.06] text-hud-muted transition-colors disabled:opacity-30",
        "hover:bg-white/[0.06] hover:text-[color:var(--accent-strong)]",
        "disabled:opacity-30"
      )}
      {...props}
    >
      {children}
    </button>
  );
}