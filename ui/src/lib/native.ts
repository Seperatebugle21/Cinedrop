// Bridges to the desktop shell (Tauri). In a normal browser these are no-ops
// and the browser's own behaviour applies.

interface TauriInternals {
  invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
}

const internals = (window as unknown as { __TAURI_INTERNALS__?: TauriInternals }).__TAURI_INTERNALS__;

export const isDesktop = !!internals;

export function installNativeBridges(): () => void {
  if (!internals) return () => {};
  // Element fullscreen only fills the webview; make the window follow it.
  const onFs = () => {
    internals.invoke("set_fullscreen", { on: !!document.fullscreenElement }).catch(() => {});
  };
  // Links meant for a new tab open in the user's browser.
  const onClick = (e: MouseEvent) => {
    const a = (e.target as HTMLElement | null)?.closest?.("a[href]") as HTMLAnchorElement | null;
    if (!a) return;
    const external = a.target === "_blank" || (a.origin !== location.origin && /^https?:/.test(a.href));
    if (!external) return;
    e.preventDefault();
    internals.invoke("open_external", { url: a.href }).catch(() => {});
  };
  document.addEventListener("fullscreenchange", onFs);
  document.addEventListener("click", onClick, true);
  return () => {
    document.removeEventListener("fullscreenchange", onFs);
    document.removeEventListener("click", onClick, true);
  };
}
