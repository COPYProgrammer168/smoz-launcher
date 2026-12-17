import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useState,
  type ReactNode,
} from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { db, type SessionEvent } from "../lib/db";

export interface PlayingState {
  isPlaying: boolean;
  gameId: string | null;
  gameName: string | null;
  elapsedSeconds: number;
}

interface PlayingContextValue extends PlayingState {
  refresh: () => Promise<void>;
}

const PlayingContext = createContext<PlayingContextValue>({
  isPlaying: false,
  gameId: null,
  gameName: null,
  elapsedSeconds: 0,
  refresh: async () => {},
});

export function PlayingProvider({ children }: { children: ReactNode }) {
  const [state, setState] = useState<PlayingState>({
    isPlaying: false,
    gameId: null,
    gameName: null,
    elapsedSeconds: 0,
  });

  const refresh = useCallback(async () => {
    try {
      const [ids, games] = await Promise.all([db.activeSessions(), db.listGames()]);
      const names = new Map(games.map((game) => [game.id, game.name]));
      const gameId = ids[0] ?? null;
      setState((previous) => ({
        isPlaying: gameId !== null,
        gameId,
        gameName: gameId ? names.get(gameId) ?? previous.gameName : null,
        elapsedSeconds: gameId && previous.gameId === gameId ? previous.elapsedSeconds : 0,
      }));
    } catch {
      // Running in a browser without the Tauri backend.
    }
  }, []);

  useEffect(() => {
    void refresh();

    let disposed = false;
    const unlisteners: Array<() => void> = [];

    const start = async () => {
      try {
        const offStarted = await listen<SessionEvent>("session-started", (event) => {
          const { gameId } = event.payload;
          setState({ isPlaying: true, gameId, gameName: null, elapsedSeconds: 0 });
          void db
            .getGame(gameId)
            .then((game) => {
              if (!game) return;
              setState((previous) =>
                previous.gameId === gameId ? { ...previous, gameName: game.name } : previous,
              );
            })
            .catch(() => {});
        });
        if (disposed) {
          offStarted();
          return;
        }
        unlisteners.push(offStarted);

        const offTick = await listen<SessionEvent>("session-tick", (event) => {
          setState((previous) => ({
            ...previous,
            isPlaying: true,
            gameId: event.payload.gameId,
            elapsedSeconds: Math.max(previous.elapsedSeconds, event.payload.elapsedSeconds),
          }));
        });
        if (disposed) {
          offTick();
          return;
        }
        unlisteners.push(offTick);

        const offEnded = await listen<SessionEvent>("session-ended", () => {
          setState({ isPlaying: false, gameId: null, gameName: null, elapsedSeconds: 0 });
          void invoke("discord_set_idle").catch((error) => {
            console.error("[discord-rpc] failed to set idle presence", error);
          });
        });
        if (disposed) {
          offEnded();
          return;
        }
        unlisteners.push(offEnded);
      } catch {
        // Event API unavailable outside Tauri.
      }
    };

    void start();

    return () => {
      disposed = true;
      unlisteners.forEach((off) => off());
    };
  }, [refresh]);

  useEffect(() => {
    if (!state.isPlaying) return;
    // The elapsed clock is cosmetic; do not wake the CPU for it while the
    // launcher is hidden or minimized during play.
    const tick = () => {
      if (document.documentElement.classList.contains("is-suspended")) return;
      setState((previous) =>
        previous.isPlaying
          ? { ...previous, elapsedSeconds: previous.elapsedSeconds + 1 }
          : previous,
      );
    };
    const timer = setInterval(tick, 1000);
    return () => clearInterval(timer);
  }, [state.isPlaying]);

  return (
    <PlayingContext.Provider value={{ ...state, refresh }}>{children}</PlayingContext.Provider>
  );
}

export function usePlaying(): PlayingContextValue {
  return useContext(PlayingContext);
}
