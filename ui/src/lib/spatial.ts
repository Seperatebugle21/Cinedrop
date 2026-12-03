// Arrow-key and game-controller navigation for TV-style use. Moves focus to
// the nearest focusable element in the pressed direction.

export type Dir = "up" | "down" | "left" | "right";

const SELECTOR = 'a[href], button:not(:disabled), [data-focusable], input:not([type="hidden"]), select, [tabindex]:not([tabindex="-1"])';

interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

/// Pick the best candidate in a direction. Pure, so it can be unit-tested.
export function pickNext(from: Box, candidates: Box[], dir: Dir): number {
  const cx = from.x + from.w / 2;
  const cy = from.y + from.h / 2;
  let best = -1;
  let bestScore = Infinity;
  candidates.forEach((c, i) => {
    const ox = c.x + c.w / 2;
    const oy = c.y + c.h / 2;
    const dx = ox - cx;
    const dy = oy - cy;
    let main: number;
    let cross: number;
    switch (dir) {
      case "right":
        if (c.x < from.x + from.w - 4 || dx <= 0) return;
        main = dx;
        cross = Math.abs(dy);
        break;
      case "left":
        if (c.x + c.w > from.x + 4 || dx >= 0) return;
        main = -dx;
        cross = Math.abs(dy);
        break;
      case "down":
        if (c.y < from.y + from.h - 4 || dy <= 0) return;
        main = dy;
        cross = Math.abs(dx);
        break;
      case "up":
        if (c.y + c.h > from.y + 4 || dy >= 0) return;
        main = -dy;
        cross = Math.abs(dx);
        break;
    }
    const score = main + cross * 2.5;
    if (score < bestScore) {
      bestScore = score;
      best = i;
    }
  });
  return best;
}

function visible(el: HTMLElement) {
  const r = el.getBoundingClientRect();
  if (r.width === 0 || r.height === 0) return false;
  const st = getComputedStyle(el);
  return st.visibility !== "hidden" && st.display !== "none";
}

function scope(): ParentNode {
  // Keep focus inside an open dialog.
  const dialogs = document.querySelectorAll<HTMLElement>('.modal, [role="dialog"]:not(.player.mini)');
  return dialogs.length ? dialogs[dialogs.length - 1] : document;
}

export function move(dir: Dir): boolean {
  const root = scope();
  const all = Array.from(root.querySelectorAll<HTMLElement>(SELECTOR)).filter(visible);
  if (!all.length) return false;
  const current = document.activeElement as HTMLElement | null;
  if (!current || current === document.body || !all.includes(current)) {
    all[0].focus();
    return true;
  }
  const others = all.filter((e) => e !== current);
  const boxes = others.map((e) => {
    const r = e.getBoundingClientRect();
    return { x: r.left, y: r.top, w: r.width, h: r.height };
  });
  const r = current.getBoundingClientRect();
  const i = pickNext({ x: r.left, y: r.top, w: r.width, h: r.height }, boxes, dir);
  if (i < 0) return false;
  const el = others[i];
  el.focus({ preventScroll: true });
  el.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "smooth" });
  return true;
}

const KEYS: Record<string, Dir> = { ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right" };

function typing(el: Element | null) {
  if (!el) return false;
  const tag = el.tagName;
  if (tag === "TEXTAREA" || tag === "SELECT") return true;
  if (tag === "INPUT") {
    const type = (el as HTMLInputElement).type;
    return type !== "checkbox" && type !== "button";
  }
  return (el as HTMLElement).isContentEditable;
}

/// Install keyboard + gamepad navigation. `active()` says whether the app (not
/// the full-screen player) owns the input right now. Returns a cleanup function.
export function installSpatialNav(active: () => boolean, back: () => void): () => void {
  const onKey = (e: KeyboardEvent) => {
    if (!active() || e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey) return;
    const dir = KEYS[e.key];
    if (!dir) return;
    const el = document.activeElement;
    if (typing(el)) {
      // Let text fields keep left/right; up/down leave the field.
      if (dir === "left" || dir === "right") return;
      if (el?.tagName === "INPUT" && (el as HTMLInputElement).type === "range") return;
    }
    if (move(dir)) e.preventDefault();
  };
  window.addEventListener("keydown", onKey);

  // Gamepad: D-pad / left stick move, A activates, B goes back.
  let raf = 0;
  const held = new Map<string, number>();
  const press = (name: string, down: boolean, act: () => void) => {
    const now = performance.now();
    if (!down) {
      held.delete(name);
      return;
    }
    const since = held.get(name);
    if (since === undefined) {
      held.set(name, now + 350);
      act();
    } else if (now >= since) {
      held.set(name, now + 110);
      act();
    }
  };
  const key = (k: string) => document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true }));
  const poll = () => {
    const pads = navigator.getGamepads?.() ?? [];
    for (const p of pads) {
      if (!p) continue;
      const b = (i: number) => !!p.buttons[i]?.pressed;
      const ax = p.axes[0] ?? 0;
      const ay = p.axes[1] ?? 0;
      const playerOwns = !active();
      const dir = (d: Dir, k: string) => () => (playerOwns ? key(k) : move(d));
      press("up", b(12) || ay < -0.6, dir("up", "ArrowUp"));
      press("down", b(13) || ay > 0.6, dir("down", "ArrowDown"));
      press("left", b(14) || ax < -0.6, dir("left", "ArrowLeft"));
      press("right", b(15) || ax > 0.6, dir("right", "ArrowRight"));
      press("a", b(0), () => (playerOwns ? key(" ") : (document.activeElement as HTMLElement | null)?.click()));
      press("b", b(1), () => (playerOwns ? key("Escape") : back()));
    }
    raf = requestAnimationFrame(poll);
  };
  const start = () => {
    cancelAnimationFrame(raf);
    raf = requestAnimationFrame(poll);
  };
  window.addEventListener("gamepadconnected", start);
  if ((navigator.getGamepads?.() ?? []).some(Boolean)) start();
  return () => {
    window.removeEventListener("keydown", onKey);
    window.removeEventListener("gamepadconnected", start);
    cancelAnimationFrame(raf);
  };
}
