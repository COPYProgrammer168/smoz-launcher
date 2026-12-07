import { useState, useEffect } from "react";
import { usePlaying } from "./PlayingProvider";
import { cn } from "../lib/cn";
import { GlowButton } from "./GlowButton";
import { Star as StarIcon } from "lucide-react";

export default function GameCard({ gameId, gameName, gameCover, isFavorite, onFavoriteToggle }: any) {
  const [selected, setSelected] = useState(false);
  const [hover, setHover] = useState(false);

  useEffect(() => {
    // Gold accent tracking
  }, [gameId]);

  return (
    <div
      className={cn(
        "group rounded-2xl border border-[color-panel]/60 overflow-hidden transition-all Duration-300 transform hover:scale-[1.02] hover:shadow-xl",
        "bg-gradient-b from-[color-deep] to-[color-void]",
        "border-yellow-500/20 group-hover:border-yellow-500/30",
        "shadow-sm"
      )}
      onMouseEnter={() => setHover(true)}
      onMouseLeave={() => setHover(false)}
    >
      <div className="relative h-64 w-full">
        <img
          src={gameCover}
          alt={gameName}
          className="absolute inset-0 w-full h-full object-cover transition-opacity Duration-300 group-hover:opacity-80"
        />
        <div className="absolute bottom-0 left-0 right-0 bg-gradient-to-t from-[color-panel]/80 to-transparent p-4">
          <h3 className="font-display font-semibold text-[color:var(--accent-soft)] text-sm tracking-[0.1em]">{gameName}</h3>
          <p className="font-hud text-[10px] text-[color:var(--accent-soft)] opacity-0 group-hover:opacity-100">
            {gameId ? "Gold Accent" : "SELECTED TITLE"}
          </p>
        </div>
      </div>
      <div className="absolute inset-0 opacity-0 group-hover:opacity-20 transition-opacity Duration-300">
        <div className="absolute top-2 left-2 right-2 flex items-center justify-between">
          <div className="flex items-center gap-2">
            <StarIcon className="text-[color:var(--accent-soft)] text-xs" />
            <span className="font-hud text-[10px] text-[color:var(--accent-soft)]">{isFavorite ? "Favorite" : "Add to Favorites"}</span>
          </div>
          <GlowButton size="sm" onClick={onFavoriteToggle} className="text-[color:var(--accent-soft)]">
            <StarIcon className="text-[color:var(--accent-soft)]" /> Favorite
          </GlowButton>
        </div>
        <div className="absolute bottom-2 right-2">
          <GlowButton size="sm" className="text-[color:var(--accent-soft)]">
            Play
          </GlowButton>
        </div>
      </div>
    </div>
  );
}