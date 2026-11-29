// Serves the built UI (dist/) with a fake backend, for design review in a plain browser.
//   npm run build && node tests/preview.mjs [port]
// Screens:  /index.html?state=welcome | ?state=locked | ?state=main  ·  /quick.html?state=quick&window=quick
// Data:     &data=long (worst case) | &data=empty    Status: &status=offline | &status=error    &backup=0
import { createServer } from "node:http";
import { readFileSync, existsSync, statSync } from "node:fs";
import { join, extname } from "node:path";

const dist = new URL("../dist/", import.meta.url).pathname;
const mockFile = new URL("./mock-tauri.js", import.meta.url);
const types = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".css": "text/css", ".png": "image/png", ".svg": "image/svg+xml" };
const port = Number(process.argv[2] || 4173);

createServer((req, res) => {
  const path = decodeURIComponent(new URL(req.url, "http://x").pathname);
  if (path === "/__mock-tauri.js") {
    res.writeHead(200, { "content-type": types[".js"] });
    return res.end(readFileSync(mockFile, "utf8")); // read per request: edits show up without a restart
  }
  const file = join(dist, path === "/" ? "index.html" : path);
  if (!file.startsWith(dist) || !existsSync(file) || statSync(file).isDirectory()) {
    res.writeHead(404);
    return res.end();
  }
  let body = readFileSync(file);
  if (extname(file) === ".html") {
    body = body.toString().replace("<head>", '<head><script src="/__mock-tauri.js"></script>');
  }
  res.writeHead(200, { "content-type": types[extname(file)] || "application/octet-stream" });
  res.end(body);
}).listen(port, "127.0.0.1", () => console.log(`preview: http://127.0.0.1:${port}/index.html?state=main`));
