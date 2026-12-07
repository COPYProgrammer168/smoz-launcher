import { Outlet } from "react-router-dom";
import Sidebar from "./Sidebar";
import SpaceBackground from "./SpaceBackground";
import Titlebar from "./Titlebar";

export default function AppShell() {
  return (
    <div className="relative flex h-full flex-col bg-[color-void] text-[color-hud-text]">
      <SpaceBackground />
      <Titlebar />
      <div className="relative flex min-h-0 flex-1 overflow-y-auto">
        <Sidebar />
        <div className="flex-1 p-6">
          <Outlet />
        </div>
      </div>
    </div>
  );
}