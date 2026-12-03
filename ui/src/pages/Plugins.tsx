import { useQueryClient } from "@tanstack/react-query";
import { ArrowDown, ArrowUp, Check, Plug, Puzzle, RefreshCw, Settings2, ShieldCheck, Trash2 } from "lucide-react";
import { useState } from "react";
import { api, errorMessage, img } from "../api/client";
import { usePlugins } from "../api/hooks";
import type { PluginState } from "../api/types";
import { Modal } from "../components/Modal";
import { ErrorState, Spinner } from "../components/States";
import { Switch } from "../components/Switch";
import { toast } from "../store/toast";

function ConfigModal({ p, onClose }: { p: PluginState; onClose: () => void }) {
  const [values, setValues] = useState<Record<string, unknown>>({ ...p.config });
  const [testing, setTesting] = useState(false);
  const qc = useQueryClient();
  const save = async (andTest: boolean) => {
    try {
      await api.patch(`/api/plugins/${encodeURIComponent(p.id)}`, { config: values, enabled: andTest ? true : undefined });
      qc.invalidateQueries({ queryKey: ["plugins"] });
      if (andTest) {
        setTesting(true);
        const r = await api.post<{ message: string }>(`/api/plugins/${encodeURIComponent(p.id)}/test`);
        toast.success(r.message);
      }
      onClose();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setTesting(false);
      qc.invalidateQueries({ queryKey: ["plugins"] });
    }
  };
  return (
    <Modal title={`${p.name} settings`} onClose={onClose}>
      <div className="stack">
        {p.configFields.map((f) =>
          f.type === "bool" ? (
            <div key={f.key} className="setting-row">
              <div className="label">
                <strong>{f.label}</strong>
                {f.help && <span>{f.help}</span>}
              </div>
              <Switch on={!!values[f.key]} onChange={(v) => setValues({ ...values, [f.key]: v })} label={f.label} />
            </div>
          ) : (
            <label key={f.key} className="stack" style={{ gap: 6 }}>
              <span style={{ fontWeight: 580 }}>
                {f.label}
                {f.required && " *"}
              </span>
              <input
                className="input"
                type={f.type === "password" ? "password" : "text"}
                value={String(values[f.key] ?? "")}
                placeholder={f.help}
                onChange={(e) => setValues({ ...values, [f.key]: e.target.value })}
              />
            </label>
          ),
        )}
        <div className="flex" style={{ justifyContent: "flex-end", marginTop: 8 }}>
          <button className="btn quiet" onClick={onClose}>
            Cancel
          </button>
          <button className="btn" onClick={() => save(false)}>
            Save
          </button>
          {p.kind === "builtin" && p.configFields.some((f) => f.required) && (
            <button className="btn accent" onClick={() => save(true)} disabled={testing}>
              {testing ? <Spinner /> : <Plug size={15} />} Save & connect
            </button>
          )}
        </div>
      </div>
    </Modal>
  );
}

export function PluginsPage() {
  const plugins = usePlugins();
  const qc = useQueryClient();
  const [url, setUrl] = useState("");
  const [installing, setInstalling] = useState(false);
  const [config, setConfig] = useState<PluginState | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const refresh = () => qc.invalidateQueries({ queryKey: ["plugins"] });
  const install = async () => {
    setInstalling(true);
    try {
      const p = await api.post<PluginState>("/api/plugins", { url });
      toast.success(`Installed ${p.name}`);
      setUrl("");
      refresh();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setInstalling(false);
    }
  };
  const run = async (id: string, f: () => Promise<unknown>, ok?: string) => {
    setBusy(id);
    try {
      await f();
      if (ok) toast.success(ok);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
      refresh();
    }
  };
  const list = plugins.data ?? [];
  const move = (i: number, d: number) => {
    const ids = list.map((p) => p.id);
    const j = i + d;
    if (j < 0 || j >= ids.length) return;
    [ids[i], ids[j]] = [ids[j], ids[i]];
    run("order", () => api.put("/api/plugins/order", { ids }));
  };
  return (
    <div className="page">
      <div className="page-header">
        <div>
          <h1 className="page-title">Plugins</h1>
          <p className="page-sub">Where Cinedrop looks for something to play. Higher in the list wins ties.</p>
        </div>
      </div>
      <div className="panel" style={{ marginBottom: 24 }}>
        <div className="panel-title">Install an add-on</div>
        <p className="small faint" style={{ marginBottom: 12 }}>
          Paste the manifest link of a Stremio-compatible add-on. Add-ons are remote services: Cinedrop only reads the lists of links they return and never runs their
          code. Only install add-ons whose content you have the right to watch.
        </p>
        <div className="flex">
          <input className="input" style={{ flex: 1 }} placeholder="https://example.org/manifest.json" value={url} onChange={(e) => setUrl(e.target.value)} onKeyDown={(e) => e.key === "Enter" && url && install()} />
          <button className="btn accent" onClick={install} disabled={!url.trim() || installing}>
            {installing ? <Spinner /> : <Puzzle size={16} />} Install
          </button>
        </div>
      </div>
      {plugins.error && <ErrorState error={plugins.error} onRetry={() => plugins.refetch()} />}
      <div className="stack">
        {list.map((p, i) => (
          <div key={p.id} className="panel" style={{ margin: 0, opacity: p.enabled ? 1 : 0.65 }}>
            <div className="flex" style={{ alignItems: "flex-start", gap: 16 }}>
              <div className="state-icon" style={{ margin: 0, width: 48, height: 48, flex: "none", borderRadius: 12, overflow: "hidden" }}>
                {p.logo ? <img src={img(p.logo)} alt="" style={{ width: "100%", height: "100%", objectFit: "cover" }} /> : <Puzzle size={22} />}
              </div>
              <div style={{ flex: 1, minWidth: 0 }}>
                <div className="flex wrap">
                  <strong style={{ fontSize: 15 }}>{p.name}</strong>
                  <span className="badge">v{p.version}</span>
                  <span className="badge">{p.kind === "builtin" ? "Built-in" : "Add-on"}</span>
                  {p.capabilities.map((c) => (
                    <span key={c} className="badge">
                      {c}
                    </span>
                  ))}
                </div>
                <p className="muted small" style={{ marginTop: 4 }}>
                  {p.description}
                </p>
                <div className="small faint" style={{ marginTop: 6 }}>
                  <ShieldCheck size={12} style={{ verticalAlign: -2 }} /> Talks to: {p.permissions.join(", ") || "nothing"} · Types: {p.types.join(", ")} · By {p.author}
                  {p.successes + p.failures > 0 && ` · ${Math.round((p.successes / (p.successes + p.failures)) * 100)}% of plays worked`}
                </div>
                {p.lastError && (
                  <div className="small" style={{ color: "var(--bad)", marginTop: 6 }}>
                    {p.lastError}
                  </div>
                )}
              </div>
              <div className="flex">
                <button className="icon-btn sm" onClick={() => move(i, -1)} disabled={i === 0} aria-label="Move up" title="Move up">
                  <ArrowUp size={14} />
                </button>
                <button className="icon-btn sm" onClick={() => move(i, 1)} disabled={i === list.length - 1} aria-label="Move down" title="Move down">
                  <ArrowDown size={14} />
                </button>
                {p.configFields.length > 0 && (
                  <button className="icon-btn sm" onClick={() => setConfig(p)} aria-label="Configure" title="Configure">
                    <Settings2 size={14} />
                  </button>
                )}
                {p.kind === "stremio" && (
                  <button className="icon-btn sm" onClick={() => run(p.id, () => api.post(`/api/plugins/${encodeURIComponent(p.id)}/update`), `${p.name} is up to date`)} aria-label="Update" title="Check for updates">
                    {busy === p.id ? <Spinner /> : <RefreshCw size={14} />}
                  </button>
                )}
                {p.removable && (
                  <button className="icon-btn sm" onClick={() => run(p.id, () => api.del(`/api/plugins/${encodeURIComponent(p.id)}`), `Removed ${p.name}`)} aria-label="Remove" title="Remove">
                    <Trash2 size={14} />
                  </button>
                )}
                <Switch
                  on={p.enabled}
                  label={`Enable ${p.name}`}
                  onChange={(v) => {
                    if (v && p.configFields.some((f) => f.required && !p.config[f.key])) return setConfig(p);
                    run(p.id, () => api.patch(`/api/plugins/${encodeURIComponent(p.id)}`, { enabled: v }));
                  }}
                />
              </div>
            </div>
          </div>
        ))}
      </div>
      {list.length > 0 && (
        <p className="small faint" style={{ marginTop: 16 }}>
          <Check size={12} style={{ verticalAlign: -2 }} /> Torrent links offered by add-ons are ignored; only direct web streams are used.
        </p>
      )}
      {config && <ConfigModal p={config} onClose={() => setConfig(null)} />}
    </div>
  );
}
