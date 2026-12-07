import { useEffect, useState } from "react";
import { usePlaying } from "../components/PlayingProvider";

const CLIENT_ID = "1579429653716926567";

export function useDiscordPresence() {
  const playing = usePlaying();
  const [isPlaying, setIsPlaying] = useState(false);
  const [gameId, setGameId] = useState<string | undefined>(undefined);
  const [elapsedSeconds, setElapsedSeconds] = useState<number>(0);

  // Sync state from PlayingProvider
  useEffect(() => {
    if (playing) {
      setIsPlaying(playing.elapsedSeconds > 0);
      setGameId(playing.gameId ?? undefined);
      setElapsedSeconds(playing.elapsedSeconds ?? 0);
    }
  }, [playing]);

  useEffect(() => {
    // Load the Discord SDK
    const script = document.createElement("script");
    script.src = "https://discord.com/api/rpc";
    script.async = true;
    script.onload = () => {
      // Initialize Discord RPC
      (window as any).initializeDiscord(
        CLIENT_ID,
        (ready: boolean) => {
          if (!ready) return;
        }
      );

      // Set up presence update interval
      const interval = setInterval(async () => {
        if (isPlaying && elapsedSeconds > 0) {
          const seconds = Math.floor(elapsedSeconds);
          const details = `Playing ${gameId || "Game"}`;
          const state = elapsedSeconds > 3600
            ? `${Math.floor(seconds / 3600)}h ${Math.floor((seconds % 3600) / 60)}m`
            : `${Math.floor(seconds / 60)}m ${seconds % 60}s`;

          // Update Discord presence
          (window as any).updateDiscordPresence({
            state,
            details,
            startTimestamp: Date.now() / 1000 - seconds,
            largeImageKey: "smoz_launcher_icon",
            smallImageKey: "smoz_small",
          });
        } else {
          // Clear presence when not playing
          (window as any).clearDiscordPresence();
        }
      }, 15000);

      return () => clearInterval(interval);
    };
    document.head.appendChild(script);

    return () => {
      document.head.removeChild(script);
    };
  }, [isPlaying, gameId, elapsedSeconds]);
}