// The editor's live host as a Vite plugin, for work in a source checkout.
//
// It serves the scene file at /__sifr/scene and pushes every saved change to
// the page over Vite's HMR socket (event `sifr:scene`), so edits made by
// hand, by `sifr apply --write` or by an AI agent show up instantly without
// losing the current frame. The editor saves with PUT /__sifr/scene: a save
// carries the text it was based on, and is refused (409, with the current
// text) if the file changed meanwhile. Only that file is ever written, and
// pictures brought in from the editor (POST /__sifr/asset?name=), into
// `files/` beside it, never over another file.
import { spawn } from 'node:child_process';
import { relative, resolve, sep } from 'node:path';
import type { Plugin, ViteDevServer } from 'vite';
import { createLocalHost, localRequest } from './host.ts';

function debounce(ms: number, fn: () => void) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  return () => {
    clearTimeout(timer);
    timer = setTimeout(fn, ms);
  };
}

interface Options {
  /** The one scene file this server reads and writes. */
  scenePath: string;
  editable: boolean;
  repoRoot: string;
  /** The `sifr` that exports videos. */
  cli: string;
  /** The editor as `sifr studio` starts it: only its own page may ask, and
   * the CLI and the engine stay as they were built (the CLI is running). */
  studio?: boolean;
}

/** Serves the scene file to the editor and pushes what changes. */
export function sifrLive({ scenePath, editable, repoRoot, cli, studio = false }: Options): Plugin {
  const webDir = resolve(repoRoot, 'web');
  const cratesDir = resolve(repoRoot, 'crates');
  const displayPath = relative(repoRoot, scenePath).split(sep).join('/');
  return {
    name: 'sifr-live',
    configureServer(server: ViteDevServer) {
      if (studio) {
        server.middlewares.use('/__sifr', (req, res, next) => {
          if (!localRequest(req)) {
            res.statusCode = 403;
            res.end('Local Studio requests only');
            return;
          }
          next();
        });
      }
      const { routes, readScene, dispose } = createLocalHost({
        scenePath, editable, root: repoRoot,
        cli,
        onExport: (message) => server.ws.send('sifr:export', message),
        build: studio ? undefined : () => spawn('cargo', ['build', '--release', '-q', '-p', 'sifr-cli'], { cwd: repoRoot }),
        warn: (message) => server.config.logger.warn(message),
      });
      for (const [path, handler] of routes) server.middlewares.use(path, handler);
      server.httpServer?.on('close', dispose);

      // Scene edits: debounce so a save that writes in several chunks is
      // read once, after it settles.
      const pushScene = debounce(60, () => {
        readScene().then(
          (scene) => server.ws.send('sifr:scene', scene),
          (err: Error) => server.ws.send('sifr:scene', { path: scenePath, error: err.message }),
        );
      });

      // Rust edits: rebuild the wasm module (one build at a time), then reload.
      let building = false;
      let again = false;
      const rebuild = debounce(250, () => {
        if (building) {
          again = true;
          return;
        }
        building = true;
        server.ws.send('sifr:build', { state: 'building' });
        const child = spawn(process.execPath, [resolve(webDir, 'scripts/build-wasm.mjs')], { cwd: webDir });
        let output = '';
        child.stdout.on('data', (d) => (output += d));
        child.stderr.on('data', (d) => (output += d));
        child.on('close', (code) => {
          building = false;
          if (code === 0) {
            server.config.logger.info('sifr: wasm rebuilt, reloading', { timestamp: true });
            server.ws.send({ type: 'full-reload' });
          } else {
            server.config.logger.error(output);
            server.ws.send('sifr:build', { state: 'failed', output });
          }
          if (again) {
            again = false;
            rebuild();
          }
        });
      });

      server.watcher.add(studio ? [scenePath] : [scenePath, cratesDir]);
      server.watcher.on('change', (file) => {
        const path = resolve(file);
        if (path === scenePath) pushScene();
        else if (!studio && path.startsWith(cratesDir) && (path.endsWith('.rs') || path.endsWith('Cargo.toml'))) rebuild();
      });
      server.watcher.on('add', (file) => {
        if (resolve(file) === scenePath) pushScene();
      });

      server.config.logger.info(`sifr: ${editable ? 'editing' : 'viewing (read-only)'} ${displayPath}`);
    },
  };
}
