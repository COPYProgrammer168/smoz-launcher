import { useState, useEffect } from "react";
import { Routes, Route, Navigate } from "react-router-dom";
import AppShell from "./components/AppShell";
const LibraryPage = () => <div>Library</div>;

export default function App() {
  const [preloading, setPreloading] = useState(true);

  useEffect(() => {
    const timer = setTimeout(() => {
      setPreloading(false);
    }, 2000);
    return () => clearTimeout(timer);
  }, []);

  return (
    <Routes>
      <Route element={<AppShell />}>
        <Route index element={preloading ? <div>Loading...</div> : <Navigate to="/library" replace />} />
        <Route path="/library" element={<LibraryPage />} />
      </Routes>
    </Routes>
  );
}