/** A web server on this computer, with the package and a page that a test can fill. */
import { once } from "node:events";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../..", import.meta.url));
const TYPES = { ".js": "text/javascript", ".wasm": "application/wasm" };
const IMPORTS = JSON.stringify({ imports: { "@halbrand/browser": "/package/dist/index.js" } });

/**
 * `receive` gets everything that is sent, where it was sent to and the path of the page that sent it.
 * It returns the status to answer with, or a promise of it. Without one it is 204.
 *
 * A page is made with `page(name, script, body, headers, doctype)`, and its script says that it is done
 * with `ready = true`.
 */
export async function startSite(receive = () => {}) {
  const pages = new Map([["/elsewhere", { html: "<!doctype html><title>elsewhere</title>" }]]);
  const server = http.createServer(async (request, response) => {
    const { pathname } = new URL(request.url, "http://localhost");
    if (request.method === "POST") {
      const parts = await Array.fromAsync(request);
      const sender = new URL(request.headers.referer).pathname;
      const status = await receive(JSON.parse(Buffer.concat(parts).toString()), pathname, sender);
      response.writeHead(status ?? 204).end();
    } else if (pages.has(pathname)) {
      const { html, headers } = pages.get(pathname);
      response.writeHead(200, { "content-type": "text/html; charset=utf-8", ...headers }).end(html);
    } else if (/^\/package\/(dist|pkg)\/[\w.]+$/.test(pathname)) {
      const type = TYPES[path.extname(pathname)];
      response.writeHead(200, { "content-type": type });
      response.end(fs.readFileSync(path.join(root, pathname.slice("/package/".length))));
    } else {
      response.writeHead(404).end();
    }
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const origin = `http://127.0.0.1:${server.address().port}`;

  function page(name, script, body = "", headers = {}, doctype = "<!doctype html>") {
    const html = `${doctype}<title>${name}</title>
      <script type="importmap">${IMPORTS}</script>
      <body style="margin: 0; height: 5000px">${body}
      <script type="module">${script}\nwindow.ready = true;</script>`;
    pages.set(`/${name}`, { html, headers });
    return `${origin}/${name}`;
  }
  function close() {
    server.closeAllConnections();
    server.close();
  }
  return { page, elsewhere: `${origin}/elsewhere`, close };
}
