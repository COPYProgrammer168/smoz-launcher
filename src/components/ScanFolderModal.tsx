import { useState } from "react";

export default function ScanFolderModal() {
  const [folderPath, setFolderPath] = useState<string | null>(null);

  return (
    <div className="bg-[color-panel] rounded-2xl p-6 border border-[color-panel]/60 shadow-lg">
      <div className="flex items-center justify-between mb-4">
        <h3 className="font-display font-medium text-[color:var(--accent-soft)] text-sm uppercase tracking-[0.3em]">
          Scan Folder
        </h3>
      </div>

      <div className="mb-4">
        <p className="font-hud text-[10px] text-[color:var(--accent-soft)] truncated-caption">
          Selected folder: {folderPath ? folderPath.substring(0, 40) + "..." : "No folder selected"}
        </p>
      </div>

      <div>
        <button className="w-full text-[color:var(--accent-strong)] mt-2">
          Scan C:/Games
        </button>
      </div>
    </div>
  );
}