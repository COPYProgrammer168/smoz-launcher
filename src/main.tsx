import { createRoot } from "react-dom/client";
import { HashRouter } from "react-router-dom";
import App from "./App";
import { PlayingProvider } from "./components/PlayingProvider";
import "./styles/index.css";

createRoot(document.getElementById("root")!).render(
  <HashRouter>
    <PlayingProvider>
      <App />
    </PlayingProvider>
  </HashRouter>
);