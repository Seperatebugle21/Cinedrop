import { defineConfig } from "@playwright/test";
import { ADDON_PORT, CORE_PORT, DATA_DIR, MOVIE, TOKEN } from "./e2e/env";
import { prepare } from "./e2e/prepare";

// Workers re-evaluate this file; only the main process prepares fixtures.
if (!process.env.TEST_WORKER_INDEX) prepare();

const executablePath = process.env.CHROMIUM_PATH || undefined;

export default defineConfig({
  testDir: "e2e",
  timeout: 120_000,
  expect: { timeout: 20_000 },
  workers: 1,
  fullyParallel: false,
  reporter: [["list"]],
  use: {
    baseURL: `http://127.0.0.1:${CORE_PORT}`,
    viewport: { width: 1440, height: 900 },
    trace: "off",
    launchOptions: { executablePath },
  },
  webServer: [
    {
      command: "node e2e/fixtures/addon.mjs",
      url: `http://127.0.0.1:${ADDON_PORT}/manifest.json`,
      env: { ADDON_PORT: String(ADDON_PORT), ADDON_FILE: MOVIE },
      reuseExistingServer: false,
    },
    {
      command: "cargo run -q -p cinedrop-server",
      cwd: "..",
      url: `http://127.0.0.1:${CORE_PORT}/api/health`,
      timeout: 600_000,
      reuseExistingServer: false,
      env: {
        CINEDROP_DATA_DIR: DATA_DIR,
        CINEDROP_PORT: String(CORE_PORT),
        CINEDROP_TOKEN: TOKEN,
        CINEDROP_UI_DIR: "ui/dist",
        ...(process.env.SSL_CERT_FILE ? { SSL_CERT_FILE: process.env.SSL_CERT_FILE } : {}),
      },
    },
  ],
});
