import { createRoot } from "react-dom/client";
import { HashRouter } from "react-router-dom";
import App from "./App";
import { PlayingProvider } from "./components/PlayingProvider";
import "@fontsource/inter/latin-400.css";
import "@fontsource/inter/latin-500.css";
import "@fontsource/inter/latin-600.css";
import "@fontsource/rajdhani/latin-500.css";
import "@fontsource/rajdhani/latin-600.css";
import "@fontsource/orbitron/latin-500.css";
import "@fontsource/orbitron/latin-600.css";
import "./styles/index.css";
import "./styles/effects.css";
import "./styles/splash.css";
import "./styles/launch-fx.css";

createRoot(document.getElementById("root")!).render(
  <HashRouter>
    <PlayingProvider>
      <App />
    </PlayingProvider>
  </HashRouter>
);