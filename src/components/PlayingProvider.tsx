import { useState, useEffect } from "react";
import { Play } from "lucide-react";

export const usePlaying = create<PlayingState>((set) => ({
  isPlaying: false,
  elapsedSeconds: 0,
  gameId: null,
  gameName: null,
  setPlaying: (isPlaying, gameId, gameName) => set({ isPlaying, elapsedSeconds: isPlaying ? elapsedSeconds + 1 : 0, gameId, gameName }),
}));

useEffect(() => {
  const interval = setInterval(() => {
    // Playing state tracking
  }, 1000);
  return () => clearInterval(interval);
}, []);