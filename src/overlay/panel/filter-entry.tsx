import { createRoot } from "react-dom/client";
import "../../shared/theme";
import "../../styles/overlay-panel.css";
import GameFilterPanel from "./GameFilterPanel";

createRoot(document.getElementById("root")!).render(<GameFilterPanel />);
