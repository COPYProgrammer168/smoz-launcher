import { createRoot } from "react-dom/client";
import { HashRouter } from "react-router-dom";
import App from "./App";
import { PlayingProvider } from "./components/PlayingProvider";
import "./shared/theme";
import "./styles/splash.css";
import "./styles/launch-fx.css";

createRoot(document.getElementById("root")!).render(
  <HashRouter>
    <PlayingProvider>
      <App />
    </PlayingProvider>
  </HashRouter>
);
