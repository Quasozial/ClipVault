import { api, isMock } from "./api";
import { canDecodeHevc } from "./lib/player";
import { useEffect } from "react";
import { HealthStatus, Toasts } from "./components/ui";
import { UpdateDialog } from "./components/UpdateDialog";
import { ErrorBoundary, pageKey } from "./components/ErrorBoundary";
import { startUpdateChecks } from "./lib/updater";
import { ClipView } from "./pages/ClipView";
import { Library } from "./pages/Library";
import { Settings } from "./pages/Settings";
import { useHealth, useRoute } from "./lib/stores";
import "./styles.css";

function Logo() {
  // The app icon (app-icon.svg) reduced for 18 px: a safe dial whose amber arc
  // is the stretch of the replay buffer you just saved.
  return (
    <svg width="18" height="18" viewBox="0 0 20 20" aria-hidden>
      <circle cx="10" cy="10" r="8" fill="none" stroke="var(--faint)" strokeWidth="1.5" />
      <path d="M3.07 6 A8 8 0 0 1 10 2" fill="none" stroke="var(--accent)" strokeWidth="2.2" strokeLinecap="round" />
      <circle cx="10" cy="10" r="5" fill="currentColor" />
      <path d="M8.9 7.8 L12.6 10 L8.9 12.2 Z" fill="var(--bg)" />
    </svg>
  );
}

export default function App() {
  const route = useRoute();
  const health = useHealth();
  const section = route.page === "clip" ? "library" : route.page;
  useEffect(startUpdateChecks, []);
  // Auto keeps recording off HEVC when this player could not show it.
  useEffect(() => {
    const ms = typeof MediaSource === "undefined" ? undefined : MediaSource;
    const probe = document.createElement("video");
    const hevc = canDecodeHevc(ms && ((t) => ms.isTypeSupported(t)), (t) => probe.canPlayType(t));
    api.reportPlayback(hevc).catch(() => {});
  }, []);

  return (
    <div className="app">
      <header className="topbar">
        <a className="brand" href="#/">
          <Logo />
          ClipVault
        </a>
        <nav className="tabs" aria-label="Main">
          <a href="#/" aria-current={section === "library" ? "page" : undefined}>
            Library
          </a>
          <a href="#/settings" aria-current={section === "settings" ? "page" : undefined}>
            Settings
          </a>
        </nav>
        {isMock && <span className="mock-flag">Mock data</span>}
        <HealthStatus health={health} />
      </header>
      <main className="page">
        <ErrorBoundary key={pageKey(route)}>
          {route.page === "library" && <Library />}
          {route.page === "clip" && <ClipView key={route.id} id={route.id} />}
          {route.page === "settings" && <Settings section={route.section} />}
        </ErrorBoundary>
      </main>
      <Toasts />
      <UpdateDialog />
    </div>
  );
}
