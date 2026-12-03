import { expect, test } from "@playwright/test";
import crypto from "node:crypto";
import fs from "node:fs";
import { ADDON_PORT, MEDIA_DIR, MOVIE } from "./env";
import { api, videoTime, waitPlaying, watchErrors } from "./helpers";

test.describe.configure({ mode: "serial" });

const NOTLD = { type: "movie", id: "tt0063350", title: "Night of the Living Dead", year: 1968 };

test("every section opens without errors", async ({ page }) => {
  const check = watchErrors(page);
  await page.goto("/");
  await expect(page.locator(".sidebar")).toBeVisible();
  for (const path of ["/discover", "/movies", "/series", "/search", "/watchlist", "/library", "/downloads", "/plugins", "/settings", "/settings?tab=playback", "/settings?tab=about"]) {
    await page.goto(path);
    await expect(page.locator(".page-title").first()).toBeVisible();
    await page.waitForTimeout(400);
    await expect(page.locator(".state-error"), `error state on ${path}`).toHaveCount(0);
  }
  check();
});

test("API rejects requests without the launch token", async ({ request }) => {
  expect((await request.get("/api/settings")).status()).toBe(401);
  expect((await request.get("/api/settings", { headers: { "X-Cinedrop-Token": "wrong" } })).status()).toBe(401);
});

test("settings persist", async ({ page }) => {
  await page.goto("/settings?tab=general");
  await page.getByRole("button", { name: "purple" }).click();
  await expect.poll(() => page.evaluate(() => document.documentElement.dataset.accent)).toBe("purple");
  await page.reload();
  await expect.poll(() => page.evaluate(() => document.documentElement.dataset.accent)).toBe("purple");
  await page.getByRole("button", { name: "red" }).click();
});

test("installs a Stremio-protocol add-on and plays its stream", async ({ page }) => {
  const check = watchErrors(page);
  await api(page, "POST", "/api/privacy/clear", { history: true });
  await page.goto("/plugins");
  await page.getByPlaceholder("https://example.org/manifest.json").fill(`http://127.0.0.1:${ADDON_PORT}/manifest.json`);
  await page.getByRole("button", { name: "Install" }).click();
  await expect(page.getByText("Local Test Add-on").first()).toBeVisible();

  const res = await api<{ sources: { providerId: string; canDownload: boolean }[] }>(page, "POST", "/api/streams", NOTLD);
  const src = res.body.sources.find((s) => s.providerId === "org.test.local");
  expect(src, "add-on stream resolved").toBeTruthy();
  expect(src!.canDownload, "add-on downloads are off until allowed").toBe(false);

  await page.goto("/title/movie/tt0063350");
  await page.getByRole("button", { name: "Sources" }).click();
  const row = page.locator(".source", { hasText: "Local Test Add-on" }).first();
  await row.getByRole("button", { name: /Play/ }).click();
  await waitPlaying(page, 2);

  // Speed menu
  await page.mouse.move(700, 450);
  await page.getByRole("button", { name: "Speed" }).click();
  await page.locator(".menu-item", { hasText: "1.5×" }).click();
  expect(await page.$eval(".player video", (v: HTMLVideoElement) => v.playbackRate)).toBe(1.5);

  // Minimise, navigate, keep playing
  await page.getByRole("button", { name: "Minimise player" }).click();
  await expect(page.locator(".player.mini")).toBeVisible();
  const t1 = await videoTime(page);
  await page.locator('a.nav-item[href="/downloads"]').click();
  await page.waitForTimeout(2000);
  expect(await videoTime(page)).toBeGreaterThan(t1);
  await page.locator(".player.mini").hover();
  await page.locator(".player.mini").getByRole("button", { name: "Close player" }).click();

  const progress = await api<{ position: number }[]>(page, "GET", "/api/progress/tt0063350");
  expect(progress.body[0]?.position ?? 0).toBeGreaterThan(2);
  check();
});

test("library: scan, match, subtitles and skip intro", async ({ page }) => {
  const check = watchErrors(page);
  await api(page, "POST", "/api/privacy/clear", { history: true });
  await page.goto("/library?tab=folders");
  await page.getByRole("button", { name: "Add folder" }).click();
  await page.getByLabel("Folder path").fill(MEDIA_DIR);
  await page.getByLabel("Folder path").press("Enter");
  await expect(page.locator(".modal .menu-item", { hasText: "Movies" })).toBeVisible();
  await page.getByRole("button", { name: "Use this folder" }).click();
  await expect.poll(async () => (await api<unknown[]>(page, "GET", "/api/library/items")).body.length, { timeout: 60_000 }).toBeGreaterThanOrEqual(2);
  const items = (await api<{ parsedTitle: string; titleId?: string }[]>(page, "GET", "/api/library/items")).body;
  expect(items.find((i) => i.parsedTitle.startsWith("Night of the Living Dead"))?.titleId).toBe("tt0063350");

  await page.reload();
  await page.locator(".dl", { hasText: "Night of the Living Dead" }).getByRole("button", { name: "Play" }).click();
  await waitPlaying(page, 0.5);
  await expect(page.locator(".player-title")).toContainText("Night of the Living Dead");
  await page.mouse.move(700, 450);
  await page.getByRole("button", { name: "Skip intro" }).click();
  await expect.poll(() => videoTime(page)).toBeGreaterThan(19);

  for (let i = 0; i < 3; i++) await page.keyboard.press("j");
  await page.mouse.move(650, 450);
  await page.getByRole("button", { name: "Subtitles" }).click();
  await page.locator(".menu-item", { hasText: "English" }).click();
  await page.keyboard.press("Escape");
  await expect(page.locator(".subs span")).toHaveText("Hello from the subtitle test", { timeout: 15_000 });
  await page.mouse.move(650, 450);
  await page.getByRole("button", { name: "Close player" }).click();
  check();
});

test("AC-3 in MKV plays through FFmpeg and seeks past the buffer", async ({ page }) => {
  await page.goto("/library?tab=folders");
  await page.locator(".dl", { hasText: "Test Clip" }).getByRole("button", { name: "Play" }).click();
  await waitPlaying(page, 1);
  await expect(page.locator(".player-top .badge")).toContainText("remuxing");
  await page.mouse.move(700, 450);
  const box = (await page.locator(".seek").boundingBox())!;
  await page.mouse.click(box.x + box.width * 0.8, box.y + box.height / 2);
  await expect.poll(async () => page.locator(".time").textContent(), { timeout: 20_000 }).toMatch(/^0:2\d/);
  await page.getByRole("button", { name: "Close player" }).click();
});

test("downloads: pause, resume, verify and play offline first", async ({ page }) => {
  await api(page, "PATCH", "/api/plugins/org.test.local", { config: { allowDownloads: true } });
  await page.evaluate((port) => fetch(`http://127.0.0.1:${port}/throttle?on=1`), ADDON_PORT);
  await page.goto("/title/movie/tt0063350");
  await page.getByRole("button", { name: "Sources" }).click();
  await page.locator(".source", { hasText: "Local Test Add-on" }).first().getByRole("button", { name: "Download" }).click();
  await page.keyboard.press("Escape");
  await page.goto("/downloads");
  await expect(page.locator(".dl .progress")).toBeVisible();
  await page.waitForTimeout(1500);
  await page.getByRole("button", { name: "Pause" }).click();
  await expect(page.getByText(/^Paused/)).toBeVisible();
  await page.evaluate((port) => fetch(`http://127.0.0.1:${port}/throttle?on=0`), ADDON_PORT);
  await page.getByRole("button", { name: "Resume" }).click();
  type D = { state: string; filePath: string; bytesDone: number };
  await expect.poll(async () => (await api<D[]>(page, "GET", "/api/downloads")).body.find((d) => d.state === "completed")?.state, { timeout: 90_000 }).toBe("completed");
  const done = (await api<D[]>(page, "GET", "/api/downloads")).body.find((d) => d.state === "completed")!;
  const md5 = (p: string) => crypto.createHash("md5").update(fs.readFileSync(p)).digest("hex");
  expect(md5(done.filePath), "downloaded file matches the source").toBe(md5(MOVIE));
  expect(done.filePath).toContain("Night of the Living Dead (1968)");

  const res = await api<{ sources: { offline: boolean }[] }>(page, "POST", "/api/streams", NOTLD);
  expect(res.body.sources[0].offline, "a local copy is preferred").toBe(true);
});

test("arrow keys move focus between cards", async ({ page }) => {
  await page.goto("/movies");
  await page.locator(".card").first().focus();
  const before = await page.evaluate(() => document.activeElement?.getAttribute("aria-label"));
  await page.keyboard.press("ArrowRight");
  const after = await page.evaluate(() => document.activeElement?.getAttribute("aria-label"));
  expect(after).toBeTruthy();
  expect(after).not.toBe(before);
});
