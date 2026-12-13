import { Suspense, lazy, useCallback, useEffect, useState } from "react";
import { Navigate, Route, Routes } from "react-router-dom";
import AppShell from "./components/AppShell";
import LaunchOverlay from "./components/LaunchOverlay";
import SplashScreen from "./components/SplashScreen";
import LibraryPage from "./pages/LibraryPage";
import AppsPage from "./pages/AppsPage";
import CapturesPage from "./pages/CapturesPage";
import ClipsPage from "./pages/ClipsPage";
import GpuPage from "./pages/GpuPage";
import SettingsPage from "./pages/SettingsPage";
import DebugPage from "./pages/DebugPage";
import type { ChromePhase } from "./lib/chrome";

const StatsPage = lazy(() => import("./pages/StatsPage"));
const VoicePage = lazy(() => import("./pages/VoicePage"));

export default function App() {
  const [phase, setPhase] = useState<ChromePhase>("loading");

  useEffect(() => {
    if (phase !== "exiting") return;
    const timer = window.setTimeout(() => setPhase("done"), 440);
    return () => window.clearTimeout(timer);
  }, [phase]);

  const handleExitStart = useCallback(() => setPhase("exiting"), []);

  return (
    <>
      <Routes>
        <Route element={<AppShell chrome={phase} />}>
          <Route
            index
            element={phase === "loading" ? null : <Navigate to="/library" replace />}
          />
          <Route path="/library" element={<LibraryPage />} />
          <Route path="/apps" element={<AppsPage />} />
          <Route path="/captures" element={<CapturesPage />} />
          <Route path="/clips" element={<ClipsPage />} />
          <Route
            path="/stats"
            element={
              <Suspense fallback={<div className="font-hud text-[12px] uppercase tracking-[0.3em] text-hud-muted">Loading stats...</div>}>
                <StatsPage />
              </Suspense>
            }
          />
          <Route path="/gpu" element={<GpuPage />} />
          <Route
            path="/voice"
            element={
              <Suspense fallback={<div className="font-hud text-[12px] uppercase tracking-[0.3em] text-hud-muted">Loading voice...</div>}>
                <VoicePage />
              </Suspense>
            }
          />
          <Route path="/settings" element={<SettingsPage />} />
          <Route path="/debug" element={<DebugPage />} />
          <Route path="*" element={<Navigate to="/library" replace />} />
        </Route>
      </Routes>
      {phase !== "done" && (
        <SplashScreen exiting={phase === "exiting"} onExitStart={handleExitStart} />
      )}
      <LaunchOverlay />
    </>
  );
}
