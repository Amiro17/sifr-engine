// Entry point of the optional local Studio package. All dependencies at
// runtime are Node built-ins. The CLI owns scene creation and validation.
import { spawn } from 'node:child_process';
import { unwatchFile, watchFile } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { createServer, type ServerResponse } from 'node:http';
import { basename, dirname, extname, isAbsolute, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { createLocalHost, localRequest } from './host';

// The build inserts the exact list of browser files. The server never
// serves its own module, arbitrary files in the package, or the scene folder.
declare const STUDIO_ASSETS: string[];
const mime: Record<string, string> = {
  '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8', '.wasm': 'application/wasm',
};

async function start() {
  const { values } = parseArgs({
    options: {
      scene: { type: 'string' }, sifr: { type: 'string' }, port: { type: 'string' },
      'no-open': { type: 'boolean' }, view: { type: 'boolean' }, json: { type: 'boolean' },
    },
  });
  const scenePath = values.scene;
  const cli = values.sifr;
  if (!scenePath || !cli || !isAbsolute(scenePath) || !isAbsolute(cli) || extname(scenePath).toLowerCase() !== '.json') {
    throw new Error('Run sifr studio [scene.json] to start the editor.');
  }

  const assets = new Map<string, Buffer>();
  for (const name of STUDIO_ASSETS) {
    assets.set('/' + name, await readFile(resolve(dirname(fileURLToPath(import.meta.url)), 'public', name)));
  }

  // The host and the browser exchange the same events as in development.
  // Keep the most recent export result for a page reconnecting after a drop.
  const listeners = new Set<ServerResponse>();
  function broadcast(event: string, value: unknown) {
    const data = 'event: ' + event + '\ndata: ' + JSON.stringify(value) + '\n\n';
    for (const client of listeners) client.write(data);
  }
  let exporting = false;
  let exported: unknown = null;
  const host = createLocalHost({
    scenePath, cli, root: dirname(scenePath), editable: !values.view,
    onExport(message) {
      const state = (message as { state: string }).state;
      exporting = state !== 'done' && state !== 'failed';
      exported = exporting ? null : message;
      broadcast('export', message);
    },
  });
  await host.readScene();

  const server = createServer((req, res) => {
    res.setHeader('X-Content-Type-Options', 'nosniff');
    res.setHeader('Cache-Control', 'no-store');
    res.setHeader('Cross-Origin-Resource-Policy', 'same-origin');
    res.setHeader('Content-Security-Policy', "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; media-src 'self' blob:; object-src 'none'; frame-ancestors 'none'; base-uri 'none'");
    if (!localRequest(req)) return res.writeHead(403).end();
    const path = req.url?.split('?')[0] ?? '';
    const handler = host.routes.get(path);
    if (handler) return handler(req, res);
    if (req.method !== 'GET') return res.writeHead(405).end();
    if (path === '/__sifr/events') {
      res.writeHead(200, { 'Content-Type': 'text/event-stream' });
      res.write('event: hello\ndata: ' + JSON.stringify({ version: '', export: exporting ? 'rendering' : '', exported }) + '\n\n');
      listeners.add(res);
      res.on('close', () => listeners.delete(res));
      return;
    }
    const asset = path === '/' ? '/index.html' : path;
    const bytes = assets.get(asset);
    if (!bytes) return res.writeHead(404).end();
    res.writeHead(200, { 'Content-Type': mime[extname(asset)] }).end(bytes);
  });

  // Poll the selected filename so that replacement by rename is observed
  // on Windows too. No watchers on other files in the user's directory.
  await new Promise<void>((ok, fail) => {
    server.once('error', fail);
    server.listen(Number(values.port ?? 0), '127.0.0.1', () => ok());
  });
  watchFile(scenePath, { interval: 180 }, () => {
    host.readScene().then(
      (scene) => broadcast('scene', scene),
      (error: Error) => broadcast('scene', { path: basename(scenePath), error: error.message }),
    );
  });
  const close = () => {
    unwatchFile(scenePath);
    host.dispose();
    server.close();
    server.closeAllConnections();
  };
  process.once('SIGINT', close);
  process.once('SIGTERM', close);
  const port = (server.address() as { port: number }).port;
  const url = 'http://127.0.0.1:' + port + '/';
  if (values.json) console.log(JSON.stringify({ ok: true, url, scene: scenePath, editable: !values.view }));
  else console.error('Sifr Studio · ' + scenePath + '\n' + url + '\nPress Ctrl+C to stop.');
  if (!values['no-open']) {
    const opener = process.platform === 'win32' ? 'explorer.exe' : process.platform === 'darwin' ? 'open' : 'xdg-open';
    const browser = spawn(opener, [url], { windowsHide: true, stdio: 'ignore' });
    browser.on('error', () => console.error('Open ' + url + ' in your browser.'));
    browser.unref();
  }
}

start().catch((err) => {
  const problem = { code: 'studio', message: err.message ?? String(err) };
  if (process.argv.includes('--json')) console.log(JSON.stringify({ ok: false, problem }));
  else console.error('error[studio] ' + problem.message);
  process.exitCode = 2;
});
