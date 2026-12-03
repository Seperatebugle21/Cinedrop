import { useEffect, useRef } from "react";
import { Navigate, Route, Routes, useLocation, useNavigate } from "react-router-dom";
import { useBootstrap, useSettings } from "./api/hooks";
import { Sidebar } from "./components/Sidebar";
import { SourcePicker } from "./components/SourcePicker";
import { ErrorState, Spinner } from "./components/States";
import { Toasts } from "./components/Toasts";
import { useCoreEvents } from "./lib/events";
import { installNativeBridges } from "./lib/native";
import { installSpatialNav } from "./lib/spatial";
import { BrowsePage } from "./pages/Browse";
import { DiscoverPage } from "./pages/Discover";
import { DownloadsPage } from "./pages/Downloads";
import { HomePage } from "./pages/Home";
import { LibraryPage } from "./pages/Library";
import { PersonPage } from "./pages/Person";
import { PluginsPage } from "./pages/Plugins";
import { SearchPage } from "./pages/Search";
import { SettingsPage } from "./pages/Settings";
import { TitlePage } from "./pages/Title";
import { WatchlistPage } from "./pages/Watchlist";
import { Player } from "./player/Player";
import { usePicker } from "./lib/play";
import { usePlayer } from "./store/player";

function useTheme() {
  const s = useSettings().data;
  useEffect(() => {
    if (!s) return;
    const root = document.documentElement;
    root.dataset.accent = s.general.accent;
    root.dataset.theme = s.general.theme;
    root.dataset.animations = s.general.animations ? "on" : "off";
  }, [s]);
}

/// Scroll the main area to the top on navigation (pages share one scroller).
function ScrollReset({ target }: { target: React.RefObject<HTMLElement | null> }) {
  const { pathname } = useLocation();
  useEffect(() => {
    target.current?.scrollTo({ top: 0, behavior: "instant" as ScrollBehavior });
  }, [pathname, target]);
  return null;
}

export function App() {
  const boot = useBootstrap();
  const settings = useSettings();
  const nav = useNavigate();
  const main = useRef<HTMLElement>(null);
  useTheme();
  useCoreEvents();

  useEffect(() => installNativeBridges(), []);
  useEffect(
    () =>
      installSpatialNav(
        () => {
          const p = usePlayer.getState();
          return !((p.intent || p.open) && !p.mini);
        },
        () => {
          if (usePicker.getState().ctx) usePicker.getState().close();
          else nav(-1);
        },
      ),
    [nav],
  );

  if (boot.error)
    return (
      <div style={{ height: "100%", display: "grid", placeItems: "center" }}>
        <ErrorState error={boot.error} title="Cinedrop couldn't start" onRetry={() => boot.refetch()} />
      </div>
    );
  if (!boot.data || !settings.data)
    return (
      <div style={{ height: "100%", display: "grid", placeItems: "center" }}>
        <Spinner large />
      </div>
    );

  const start = settings.data.general.startPage || "/";
  return (
    <div className={`app ${settings.data.general.sidebarCollapsed ? "collapsed" : ""}`}>
      <Sidebar />
      <main className="main" ref={main} id="main">
        <ScrollReset target={main} />
        <Routes>
          <Route path="/" element={start !== "/" && !sessionStorage.getItem("cinedrop.started") ? <StartRedirect to={start} /> : <HomePage />} />
          <Route path="/home" element={<HomePage />} />
          <Route path="/discover" element={<DiscoverPage />} />
          <Route path="/movies" element={<BrowsePage key="movie" type="movie" />} />
          <Route path="/series" element={<BrowsePage key="series" type="series" />} />
          <Route path="/search" element={<SearchPage />} />
          <Route path="/title/:type/:id" element={<TitlePage />} />
          <Route path="/person/:id" element={<PersonPage />} />
          <Route path="/watchlist" element={<WatchlistPage />} />
          <Route path="/library" element={<LibraryPage />} />
          <Route path="/downloads" element={<DownloadsPage />} />
          <Route path="/plugins" element={<PluginsPage />} />
          <Route path="/settings" element={<SettingsPage />} />
          <Route path="*" element={<Navigate to="/" replace />} />
        </Routes>
      </main>
      <SourcePicker />
      <Player />
      <Toasts />
    </div>
  );
}

function StartRedirect({ to }: { to: string }) {
  sessionStorage.setItem("cinedrop.started", "1");
  return <Navigate to={to} replace />;
}
