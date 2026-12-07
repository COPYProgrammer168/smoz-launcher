import { useEffect, useState } from "react";

export default function SpaceBackground() {
  const [gridColor, setGridColor] = useState("rgb(253 199 83 / 0.055)");

  useEffect(() => {
    // Grid color tracking
  }, []);

  return (
    <div className="absolute inset-0 overflow-hidden">
      <div className="space-backdrop">
        <div className="space-grid" style={{ backgroundImage: `linear-gradient(rgb(${gridColor}) 1px, transparent 1px), linear-gradient(90deg, rgb(${gridColor}) 1px, transparent 1px)` }} />
        <div className="space-vignette" />
      </div>
    </div>
  );
}