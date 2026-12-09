import { useState } from "react";
import { DatabaseZap, Rocket } from "lucide-react";
import GlowButton from "../components/GlowButton";
import GlassCard from "../components/GlassCard";
import HudFrame from "../components/HudFrame";
import { cn } from "../lib/cn";
import { db } from "../lib/db";

interface Check {
  label: string;
  ok: boolean;
  detail: string;
}

export default function DebugPage() {
  const [checks, setChecks] = useState<Check[]>([]);
  const [running, setRunning] = useState(false);
  const [launching, setLaunching] = useState(false);
  const [fatal, setFatal] = useState<string | null>(null);

  const run = async () => {
    setRunning(true);
    setChecks([]);
    setFatal(null);

    const results: Check[] = [];
    const record = (label: string, ok: boolean, detail: string) => {
      results.push({ label, ok, detail });
      setChecks([...results]);
    };

    let gameId: string | undefined;
    let collectionId: string | undefined;

    try {
      const initialGames = await db.listGames();
      record("Read games", true, `${initialGames.length} row(s)`);

      const collection = await db.createCollection({
        name: `__diag__ ${Date.now()}`,
        description: "Temporary diagnostic",
      });
      collectionId = collection.id;
      record("Create collection", Boolean(collection.id), collection.id.slice(0, 8));

      const game = await db.createGame({
        name: "__diag__ game",
        exePath: "C:\\diag.exe",
      });
      gameId = game.id;
      record("Create game", Boolean(game.id), game.id.slice(0, 8));

      const fetched = await db.getGame(game.id);
      record("Read game", fetched?.name === game.name, fetched?.name ?? "missing");

      await db.addGameToCollection(game.id, collection.id);
      const linkedGames = await db.gamesInCollection(collection.id);
      record("Collection -> games", linkedGames.some((g) => g.id === game.id), `${linkedGames.length} linked`);

      const linkedCollections = await db.collectionsForGame(game.id);
      record("Game -> collections", linkedCollections.some((c) => c.id === collection.id), `${linkedCollections.length} linked`);

      const session = await db.startSession(game.id);
      const ended = await db.endSession(session.id);
      record(
        "Session lifecycle",
        ended.endedAt !== null && ended.durationSeconds >= 0,
        `${ended.durationSeconds}s`,
      );

      const sessions = await db.listSessions(game.id);
      const total = await db.totalPlaytime(game.id);
      record("Session read + total", sessions.length >= 1 && total >= 0, `${sessions.length} session(s), ${total}s`);

      await db.deleteGame(game.id);
      gameId = undefined;
      await db.deleteCollection(collection.id);
      collectionId = undefined;

      const finalGames = await db.listGames();
      record("Cleanup", finalGames.length === initialGames.length, `${finalGames.length} row(s) remaining`);
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      setFatal(message);
      record("Command failed", false, message);
    } finally {
      if (gameId) await db.deleteGame(gameId).catch(() => undefined);
      if (collectionId) await db.deleteCollection(collectionId).catch(() => undefined);
      setRunning(false);
    }
  };

  const runLaunch = async () => {
    setLaunching(true);
    setChecks([]);
    setFatal(null);

    const results: Check[] = [];
    const record = (label: string, ok: boolean, detail: string) => {
      results.push({ label, ok, detail });
      setChecks([...results]);
    };
    let gameId: string | undefined;

    try {
      const game = await db.createGame({
        name: "__diag__ launch",
        exePath: "C:\\Windows\\System32\\cmd.exe",
        args: "/c timeout /t 8",
      });
      gameId = game.id;
      record("Temp game created", true, game.id.slice(0, 8));

      const session = await db.launchGame(game.id);
      record("Launch game", Boolean(session.id), session.id.slice(0, 8));

      const active = await db.activeSessions();
      record("Active tracked", active.includes(game.id), `${active.length} running`);

      const duplicateBlocked = await db
        .launchGame(game.id)
        .then(() => false)
        .catch(() => true);
      record("Duplicate blocked", duplicateBlocked, duplicateBlocked ? "blocked" : "allowed");

      await new Promise((resolve) => setTimeout(resolve, 1500));
      await db.endActiveSession(game.id);
      record("Session ended", true, "closed");

      const sessions = await db.listSessions(game.id);
      record(
        "Session persisted",
        sessions.some((item) => item.id === session.id && item.endedAt !== null),
        `${sessions.length} saved`,
      );

      const stats = await db.getStats("7d");
      record("Stats aggregate", stats.sessionCount >= 1, `${stats.sessionCount} sessions`);
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      setFatal(message);
      record("Launch test failed", false, message);
    } finally {
      if (gameId) await db.deleteGame(gameId).catch(() => undefined);
      setLaunching(false);
    }
  };

  const failed = fatal !== null || checks.some((check) => !check.ok);

  return (
    <section className="mx-auto flex min-h-full max-w-4xl flex-col justify-center py-6">
      <header>
        <p className="font-hud text-[12px] uppercase tracking-[0.4em] text-[color:var(--accent-soft)]">
          Diagnostics
        </p>
        <h1 className="mt-2 font-display text-3xl tracking-[0.12em] text-white">
          Storage Check
        </h1>
        <p className="mt-2 font-hud text-sm tracking-[0.16em] text-hud-muted">
          Read/write verification for the local SQLite store
        </p>
      </header>

      <HudFrame label="db // test" className="mt-8 p-3">
        <GlassCard className="p-6">
          <div className="flex items-start justify-between gap-4">
            <div>
              <p className="font-hud text-[12px] uppercase tracking-[0.22em] text-white/80">
                Persistent database
              </p>
              <p className="mt-1 text-xs text-[color:var(--accent-soft)]">
                Stored in the app data directory. Test rows are removed after the run.
              </p>
            </div>
            <DatabaseZap size={24} strokeWidth={1.2} className="shrink-0 text-[color:var(--accent-soft)]" />
          </div>

          <div className="mt-5 flex flex-wrap gap-3">
            <GlowButton onClick={() => void run()} disabled={running} icon={<DatabaseZap size={14} />}>
              {running ? "Running..." : "Run storage check"}
            </GlowButton>
            <GlowButton
              variant="violet"
              onClick={() => void runLaunch()}
              disabled={launching}
              icon={<Rocket size={14} />}
            >
              {launching ? "Running..." : "Test launch"}
            </GlowButton>
          </div>

          <div className="mt-6 space-y-1.5">
            {checks.length === 0 && (
              <p className="text-xs text-hud-muted">No checks run yet.</p>
            )}
            {checks.map((check) => (
              <div
                key={check.label}
                className="flex items-center gap-3 border-b border-[color:var(--border-gold)] py-1.5 last:border-0"
              >
                <span
                  className={cn(
                    "w-10 shrink-0 font-hud text-[12px] uppercase tracking-[0.16em]",
                    check.ok ? "text-[color:var(--accent-soft)]" : "text-red-400",
                  )}
                >
                  {check.ok ? "PASS" : "FAIL"}
                </span>
                <span className="flex-1 font-hud text-[12px] uppercase tracking-[0.1em] text-white/80">
                  {check.label}
                </span>
                <span className="max-w-[45%] truncate font-mono text-[12px] text-hud-muted">
                  {check.detail}
                </span>
              </div>
            ))}
          </div>

          {checks.length > 0 && (
            <p
              className={cn(
                "mt-5 font-hud text-[12px] uppercase tracking-[0.24em]",
                failed ? "text-red-400" : "text-[color:var(--accent-soft)]",
              )}
            >
              {failed ? "Check failed" : "All checks passed"}
            </p>
          )}
        </GlassCard>
      </HudFrame>
    </section>
  );
}
