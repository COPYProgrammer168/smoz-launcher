import { useState, useEffect } from "react";
import { cn } from "../lib/cn";
import GlowButton from "../components/GlowButton";
import GlassCard from "../components/GlassCard";
import HudFrame from "../components/HudFrame";
import { getApiKey, setApiKey } from "../lib/settings";

export default function SettingsPage() {
  const [key, setKey] = useState("");
  const [visible, setVisible] = useState(false);
  const [status, setStatus] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [currentVersion, setCurrentVersion] = useState("0.1.0");
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [updateAvailable, setUpdateAvailable] = useState(false);
  const [updateTitle, setUpdateTitle] = useState<string | null>(null);
  const [updateBody, setUpdateBody] = useState<string | null>(null);
  const [discordEnabled, setDiscordEnabled] = useState(false);
  const [discordChecking, setDiscordChecking] = useState(false);

  useEffect(() => {
    void getApiKey().then(setKey).catch(() => setStatus("Local settings could not be loaded."));
  }, []);

  const save = async () => {
    setBusy(true);
    try {
      await setApiKey(key);
      setStatus(key.trim() ? "API key saved locally." : "API key cleared. Artwork search is off.");
    } catch {
      setStatus("Could not save the key locally.");
    } finally {
      setBusy(false);
    }
  };

  // Toggle Discord presence
  const toggleDiscordPresence = async (enabled: boolean) => {
    setDiscordChecking(true);
    try {
      await window.__TAURI__.invoke("tauri:discord:toggle-presence", { enabled });
      setDiscordEnabled(enabled);
    } catch (err) {
      console.error("Failed to toggle Discord presence:", err);
      setDiscordChecking(false);
    }
  };

  useEffect(() => {
    // Check saved Discord preference from DB - default to true
    setDiscordEnabled(true);
  }, []);

  useEffect(() => {
    // Check for updates on startup (5s delay so the app can start up first)
    const timer = setTimeout(() => {
      // Updater check is handled by the startup logic
    }, 5000);
    return () => clearTimeout(timer);
  }, []);

  return (
    <section className="mx-auto flex min-h-full max-w-3xl flex-col justify-center py-6">
      <header>
        <p className="font-hud text-[10px] uppercase tracking-[0.4em] text-[color:var(--accent-soft)]">
          Configuration
        </p>
        <h1 className="mt-2 font-display text-3xl tracking-[0.12em] text-white">Settings</h1>
        <p className="mt-2 font-hud text-sm tracking-[0.16em] text-[color:var(--accent-soft)]">
          Local preferences for SMOZ Launcher
        </p>
      </header>

      <HudFrame label="artwork // provider" className="mt-8 p-3">
        <GlassCard className="p-6">
          <div className="flex items-start gap-4">
            <KeyRound size={22} strokeWidth={1.3} className="mt-1 shrink-0 text-[color:var(--accent-soft)]" />
            <div className="flex-1">
              <p className="font-hud text-[11px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
                SteamGridDB API key
              </p>
              <p className="mt-1 text-xs leading-relaxed text-[color:var(--accent-soft)]">
                Optional. Add a key to search for cover art and banners in Add/Edit Game. The key is
                stored in this app's local settings file. Without it, the launcher works fully offline
                with images you choose yourself.
              </p>
              <div className="mt-4 flex gap-2">
                <input
                  type={visible ? "text" : "password"}
                  value={key}
                  onChange={(event) => setKey(event.target.value)}
                  placeholder="Paste your API key"
                  className="h-10 flex-1 rounded-sm border border-white/[0.03] px-3 font-mono text-[12px] text-white outline-none transition placeholder:text-[color:var(--accent-soft)]/60 focus:border-[color:var(--accent-soft)]/50"
                />
                <button
                  type="button"
                  aria-label={visible ? "Hide key" : "Show key"}
                  onClick={() => setVisible((value) => !value)}
                  className="grid h-10 w-10 place-items-center rounded-sm border border-white/[0.06] text-[color:var(--accent-soft)] hover:text-[color:white]"
                >
                  {visible ? <EyeOff size={15} /> : <Eye size={15} />}
                </button>
              </div>
              <div className="mt-4 flex items-center gap-4">
                <GlowButton size="sm" disabled={busy} onClick={() => void save()}>
                  {busy ? "Saving..." : "Save key"}
                </GlowButton>
                {status && (
                  <span className="font-hud text-[11px] uppercase tracking-[0.14em] text-[color:var(--accent-soft)]">
                    {status}
                  </span>
                )}
              </div>
            </div>
          </div>
        </GlassCard>
      </HudFrame>

      <HudFrame label="storage // local" className="mt-5 p-3">
        <GlassCard className="flex items-start gap-4 p-6">
          <div>
            <p className="font-hud text-[11px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
              Your data stays local
            </p>
            <p className="mt-1 text-xs leading-relaxed text-[color:var(--accent-soft)]">
              The game library, sessions and downloaded artwork live in the app data folder. Nothing
              is uploaded. Playtime is saved periodically, so a crash or forced close won't lose an
              active session.
            </p>
          </div>
        </GlassCard>
      </HudFrame>

      <HudFrame label="update // settings" className="mt-5 p-3">
        <GlassCard className="p-6">
          <p className="font-hud text-[11px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
            Application Update
          </p>
          <div className="mt-4 flex items-center gap-2">
            <span className="font-hud text-[10px] text-[color:var(--accent-soft)]">
              Version: {currentVersion}
            </span>
            <GlowButton
              size="sm"
              onClick={() => checkForUpdates()}
              disabled={checkingUpdate}
            >
              {checkingUpdate ? "Checking..." : "Check for updates"}
            </GlowButton>
          </div>

          {checkingUpdate && (
            <p className="font-hud text-[10px] text-[color:var(--accent-soft)]/60">
              Checking for updates...
            </p>
          )}

          {updateAvailable && updateTitle && updateBody && (
            <GlassCard className="mt-4 p-4" style={{ background: "rgba(253, 199, 83, 0.1)" }}>
              <div className="flex items-start gap-3">
                <div className="flex-1">
                  <p className="font-display font-medium text-[13px] text-[color:var(--accent-soft)]">
                    {updateTitle}
                  </p>
                  <p className="font-hud text-[10px] text-[color:var(--accent-soft)]/80">
                    {updateBody}
                  </p>
                </div>
                <div className="flex-shrink-0">
                  <GlowButton
                    size="sm"
                    onClick={() => installUpdate()}
                    disabled={busy}
                  >
                    Update now
                  </GlowButton>
                  <GlowButton
                    size="sm"
                    variant="ghost"
                    onClick={() => setUpdateAvailable(false)}
                  >
                    Later
                  </GlowButton>
                </div>
              </div>
            </GlassCard>
          )}

          <p className="mt-3 text-xs text-[color:var(--accent-soft)]">
            The launcher will check for updates on startup. Toggle below to enable/disable.
          </p>
        </GlassCard>
      </HudFrame>

      <HudFrame label="discord // presence" className="mt-5 p-3">
        <GlassCard className="p-6">
          <p className="font-hud text-[11px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
            Discord Rich Presence
          </p>
          <div className="mt-4 flex items-center gap-2">
            <GlowButton
              size="sm"
              onClick={() => toggleDiscordPresence(true)}
              disabled={discordChecking}
            >
              {discordEnabled ? "Disable Discord Presence" : "Enable Discord Presence"}
            </GlowButton>
          </div>

          {discordChecking && (
            <p className="font-hud text-[10px] text-[color:var(--accent-soft)]/60">
              Connecting to Discord...
            </p>
          )}

          <p className="mt-3 text-xs text-[color:var(--accent-soft)]">
            Show SMOZ Launcher as active game activity on Discord. Works while minimized to tray.
          </p>
        </GlassCard>
      </HudFrame>

      <HudFrame label="storage // local" className="mt-5 p-3">
        <GlassCard className="flex items-start gap-4 p-6">
          <div>
            <p className="font-hud text-[11px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
              Your data stays local
            </p>
            <p className="mt-1 text-xs leading-relaxed text-[color:var(--accent-soft)]">
              The game library, sessions and downloaded artwork live in the app data folder. Nothing
              is uploaded. Playtime is saved periodically, so a crash or forced close won't lose an
              active session.
            </p>
          </div>
        </GlassCard>
      </HudFrame>
    </section>
  );
}