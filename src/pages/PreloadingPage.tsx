import { useEffect } from "react";
import { Sparkles, Star } from "lucide-react";

export default function PreloadingPage() {
  useEffect(() => {
    // Complete pre-loading after 2 seconds, then router navigates to /library
    const timer = setTimeout(() => {
      // Router will handle navigation when component unmounts
    }, 2000);
    return () => clearTimeout(timer);
  }, []);

  return (
    <div className="min-h-full flex flex-col items-center justify-center bg-gradient-to-b from-[#050a15] to-[#0a0f1a] text-white">
      <div className="relative w-full max-w-md">
        <Sparkles className="absolute -inset-0 opacity-20 mix-blend-multiply" />
        <div className="relative z-10 flex flex-col items-center gap-3">
          <Star size={60} className="text-[color:var(--accent-soft)]" />
          <div className="text-4xl font-display uppercase tracking-[0.3em] text-[color:var(--accent-soft)]">
            SMOZ
          </div>
          <p className="font-hud text-[12px] uppercase tracking-[0.3em] text-white/60">
            Launcher
          </p>
          <p className="font-hud text-[10px] text-white/40">
            Loading your game library...
          </p>
        </div>
      </div>
    </div>
  );
}