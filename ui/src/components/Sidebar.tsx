import { Clapperboard, Compass, Download, Film, Home, Library, PanelLeftClose, PanelLeftOpen, Puzzle, Search, Settings, Tv, Bookmark } from "lucide-react";
import { NavLink } from "react-router-dom";
import { useDownloads, useSettings, useUpdateSettings } from "../api/hooks";

const items = [
  { to: "/", label: "Home", icon: Home, end: true },
  { to: "/discover", label: "Discover", icon: Compass },
  { to: "/movies", label: "Movies", icon: Film },
  { to: "/series", label: "Series", icon: Tv },
  { to: "/search", label: "Search", icon: Search },
  { sep: true },
  { to: "/watchlist", label: "Watchlist", icon: Bookmark },
  { to: "/library", label: "Library", icon: Library },
  { to: "/downloads", label: "Downloads", icon: Download, badge: true },
  { sep: true },
  { to: "/plugins", label: "Plugins", icon: Puzzle },
  { to: "/settings", label: "Settings", icon: Settings },
] as const;

export function Sidebar() {
  const settings = useSettings().data;
  const update = useUpdateSettings();
  const collapsed = settings?.general.sidebarCollapsed ?? false;
  const active = useDownloads().data?.filter((d) => d.state === "downloading" || d.state === "queued").length ?? 0;
  return (
    <nav className="sidebar" aria-label="Main">
      <div className="brand">
        <img src="/icon.svg" alt="" />
        <span>Cinedrop</span>
      </div>
      {items.map((it, i) =>
        "sep" in it ? (
          <div key={i} className="nav-sep" />
        ) : (
          <NavLink key={it.to} to={it.to} end={"end" in it} className={({ isActive }) => `nav-item ${isActive ? "active" : ""}`} title={it.label} data-focusable>
            <it.icon size={20} strokeWidth={1.9} />
            <span className="nav-label">{it.label}</span>
            {"badge" in it && active > 0 && <span className="nav-badge">{active}</span>}
          </NavLink>
        ),
      )}
      <div className="sidebar-foot">
        <button
          className="nav-item"
          style={{ width: "100%" }}
          onClick={() => update.mutate({ general: { sidebarCollapsed: !collapsed } })}
          title={collapsed ? "Expand sidebar" : "Collapse sidebar"}
        >
          {collapsed ? <PanelLeftOpen size={20} /> : <PanelLeftClose size={20} />}
          <span className="nav-label">Collapse</span>
        </button>
      </div>
    </nav>
  );
}

export const BrandIcon = Clapperboard;
