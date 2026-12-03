import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";

// In development the core runs separately (cargo run -p cinedrop-server with
// CINEDROP_TOKEN set); Vite proxies API calls and injects the same token.
const core = process.env.CINEDROP_CORE ?? "http://127.0.0.1:47630";
const devToken = process.env.CINEDROP_TOKEN ?? "devtoken";

const injectDevToken = (): Plugin => ({
  name: "cinedrop-dev-token",
  apply: "serve",
  transformIndexHtml: (html) => html.replace("<head>", `<head><meta name="cinedrop-token" content="${devToken}">`),
});

export default defineConfig({
  plugins: [react(), injectDevToken()],
  server: {
    port: 5173,
    proxy: {
      "/api": { target: core, changeOrigin: true },
      "/media": { target: core, changeOrigin: true },
      "/img": { target: core, changeOrigin: true },
    },
  },
  build: { target: "es2022", sourcemap: false, chunkSizeWarningLimit: 900 },
  test: { environment: "jsdom", include: ["src/**/*.test.ts", "src/**/*.test.tsx"] },
} as never);
