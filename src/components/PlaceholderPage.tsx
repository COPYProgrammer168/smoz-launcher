import type { LucideIcon } from "lucide-react";
import GlowButton from "./GlowButton";
import GlassCard from "./GlassCard";
import HudFrame from "./HudFrame";

interface PlaceholderPageProps {
  code: string;
  title: string;
  subtitle: string;
  icon: LucideIcon;
}

export default function PlaceholderPage({
  code,
  title,
  subtitle,
  icon: Icon,
}: PlaceholderPageProps) {
  return (
    <section className="mx-auto flex min-h-full max-w-5xl flex-col justify-center py-6">
      <header>
        <p className="font-hud text-[12px] uppercase tracking-[0.4em] text-[color:var(--accent-soft)]">
          Module {code}
        </p>
        <h1 className="mt-2 font-display text-3xl tracking-[0.12em] text-white">{title}</h1>
        <p className="mt-2 font-hud text-sm tracking-[0.16em] text-hud-muted">{subtitle}</p>
      </header>

      <HudFrame label={`${code} // standby`} scan className="mt-8 p-3">
        <GlassCard className="flex min-h-[320px] flex-col items-center justify-center gap-4 p-10 text-center">
          <Icon
            size={38}
            strokeWidth={1}
            className="text-[color:var(--accent-soft)] drop-shadow-[0_0_14px_rgba(255,212,121,0.35)]"
          />
          <p className="font-display text-sm tracking-[0.3em] text-white/80">AWAITING MODULE</p>
          <p className="max-w-sm text-xs leading-relaxed text-hud-muted">
            This section is reserved for upcoming systems. The interface is ready when you are.
          </p>
          <GlowButton size="sm" disabled>
            Initialize
          </GlowButton>
        </GlassCard>
      </HudFrame>
    </section>
  );
}
