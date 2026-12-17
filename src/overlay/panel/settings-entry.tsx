import { createRoot } from "react-dom/client";
import "../../shared/theme";
import "../../styles/overlay-panel.css";
import QuickSettingsPanel from "./QuickSettingsPanel";

createRoot(document.getElementById("root")!).render(<QuickSettingsPanel />);
