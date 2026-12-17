import { useEffect, useRef } from "react";
import { Outlet, useLocation } from "react-router-dom";
import Sidebar from "./Sidebar";
import SpaceBackground from "./SpaceBackground";
import Titlebar from "./Titlebar";
import UpdateBanner from "./UpdateBanner";
import OverlayCompatibilityHint from "./OverlayCompatibilityHint";
import { useSuspendedChrome } from "../lib/useSuspendedChrome";
import type { ChromePhase } from "../lib/chrome";

export default function AppShell({ chrome }: { chrome: ChromePhase }) {
  const { pathname } = useLocation();
  const mainRef = useRef<HTMLElement>(null);
  // Stops the background animations and polling while the launcher is hidden,
  // minimized, or left unfocused during a game session.
  useSuspendedChrome();

  useEffect(() => {
    if (mainRef.current) mainRef.current.scrollTop = 0;
  }, [pathname]);

  return (
    <div className="relative flex h-full min-h-0 flex-col overflow-hidden bg-void text-hud-text">
      <SpaceBackground />
      <Titlebar phase={chrome} />
      <UpdateBanner />
      <OverlayCompatibilityHint />
      <div className="relative flex min-h-0 flex-1 overflow-hidden">
        {chrome !== "loading" && <Sidebar entering={chrome === "exiting"} />}
        <main
          ref={mainRef}
          className="relative min-h-0 min-w-0 flex-1 overflow-y-auto overflow-x-hidden p-6 pb-14 [scrollbar-gutter:stable]"
        >
          <Outlet />
        </main>
      </div>
    </div>
  );
}
