import { expect, type Page } from "@playwright/test";
import { TOKEN } from "./env";

export async function api<T = unknown>(page: Page, method: string, path: string, body?: unknown): Promise<{ status: number; body: T }> {
  const r = await page.request.fetch(path, {
    method,
    headers: { "X-Cinedrop-Token": TOKEN, "Content-Type": "application/json" },
    data: body === undefined ? undefined : JSON.stringify(body),
  });
  return { status: r.status(), body: (await r.json().catch(() => null)) as T };
}

/// Fail the test on uncaught page errors (console 502s from blocked artwork are ignored).
export function watchErrors(page: Page) {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  return () => expect(errors, "page errors").toEqual([]);
}

export const videoTime = (page: Page) => page.$eval(".player video", (v: HTMLVideoElement) => v.currentTime);

export async function waitPlaying(page: Page, atLeast = 1) {
  await page.waitForFunction((n) => {
    const v = document.querySelector<HTMLVideoElement>(".player video");
    return !!v && v.currentTime > n && !v.paused;
  }, atLeast, { timeout: 45_000 });
}
