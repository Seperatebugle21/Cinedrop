// Minimal Stremio-protocol add-on and Range-capable file server used by the
// end-to-end tests. Serves one stream for "Night of the Living Dead".
import fs from "node:fs";
import http from "node:http";

const PORT = Number(process.env.ADDON_PORT ?? 47698);
const FILE = process.env.ADDON_FILE;
let throttle = false;

http
  .createServer((req, res) => {
    const u = new URL(req.url ?? "/", "http://x");
    res.setHeader("Access-Control-Allow-Origin", "*");
    if (u.pathname === "/manifest.json")
      return res.end(
        JSON.stringify({ id: "org.test.local", version: "1.0.0", name: "Local Test Add-on", description: "Test streams", resources: ["stream"], types: ["movie"], idPrefixes: ["tt"], catalogs: [] }),
      );
    if (u.pathname.startsWith("/stream/movie/tt0063350"))
      return res.end(JSON.stringify({ streams: [{ url: `http://127.0.0.1:${PORT}/files/notld.mp4`, name: "Local\n720p", title: "Night of the Living Dead 720p WEB" }] }));
    if (u.pathname.startsWith("/stream/")) return res.end(JSON.stringify({ streams: [] }));
    if (u.pathname === "/throttle") {
      throttle = u.searchParams.get("on") === "1";
      return res.end("ok");
    }
    if (u.pathname.startsWith("/files/") && FILE) {
      const size = fs.statSync(FILE).size;
      let start = 0;
      let end = size - 1;
      let code = 200;
      const m = /bytes=(\d*)-(\d*)/.exec(req.headers.range ?? "");
      if (m) {
        start = m[1] ? Number(m[1]) : size - Number(m[2]);
        end = m[1] && m[2] ? Math.min(Number(m[2]), size - 1) : size - 1;
        code = 206;
        res.setHeader("Content-Range", `bytes ${start}-${end}/${size}`);
      }
      res.writeHead(code, { "Content-Type": "video/mp4", "Content-Length": end - start + 1, "Accept-Ranges": "bytes" });
      const s = fs.createReadStream(FILE, { start, end, highWaterMark: 64 * 1024 });
      req.on("close", () => s.destroy());
      if (!throttle) return s.pipe(res);
      s.on("data", (c) => {
        s.pause();
        res.write(c);
        setTimeout(() => s.resume(), 40);
      });
      s.on("end", () => res.end());
      return;
    }
    res.statusCode = 404;
    res.end("{}");
  })
  .listen(PORT, "127.0.0.1", () => console.log(`test add-on on ${PORT}`));
