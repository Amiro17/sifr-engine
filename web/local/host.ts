// The editor's file host in a checkout (live.ts). A downloaded `sifr` answers
// the same requests itself (studio/host.rs in sifr-cli). Change both.
// Every route operates on one file selected by the CLI and its companion assets.
import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { existsSync } from 'node:fs';
import { lstat, mkdir, readFile, realpath, rename, rm, writeFile } from 'node:fs/promises';
import type { IncomingMessage, ServerResponse } from 'node:http';
import { dirname, relative, resolve, sep } from 'node:path';

type Handler = (req: IncomingMessage, res: ServerResponse) => void;

interface Options {
  scenePath: string;
  editable: boolean;
  root: string;
  cli: string;
  onExport: (message: unknown) => void;
  // Only the development server builds a binary before exporting.
  build?: () => ChildProcessWithoutNullStreams;
  warn?: (message: string) => void;
}

export function localRequest(req: IncomingMessage): boolean {
  const host = '127.0.0.1:' + req.socket.localPort;
  return req.headers.host === host && (!req.headers.origin || req.headers.origin === 'http://' + host)
    && (!req.headers['sec-fetch-site'] || ['same-origin', 'none'].includes(req.headers['sec-fetch-site']));
}

function readBody(req: IncomingMessage, limit = 8 * 1024 * 1024): Promise<string> {
  return new Promise((ok, fail) => {
    let body = '';
    req.setEncoding('utf8');
    req.on('data', (chunk: string) => {
      body += chunk;
      if (body.length > limit) {
        fail(new Error('request body too large'));
        req.destroy();
      }
    });
    req.on('end', () => ok(body));
    req.on('error', fail);
  });
}

const assetTypes: Record<string, string> = {
  svg: 'image/svg+xml',
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  ttf: 'font/ttf',
  otf: 'font/otf',
  ttc: 'font/collection',
  // Audio tracks, which the editor plays.
  wav: 'audio/wav',
  mp3: 'audio/mpeg',
};

function readBytes(req: IncomingMessage, limit: number): Promise<Buffer | null> {
  return new Promise((ok, fail) => {
    const chunks: Buffer[] = [];
    let size = 0;
    req.on('data', (chunk: Buffer) => {
      size += chunk.length;
      if (size > limit) {
        ok(null);
        req.destroy();
      } else chunks.push(chunk);
    });
    req.on('end', () => ok(Buffer.concat(chunks)));
    req.on('error', fail);
  });
}

/** Pictures a person can bring in (`POST /__sifr/asset`). */
const UPLOAD_LIMIT = 20 * 1024 * 1024;

/** Whether `body` is the kind of file its extension says (fonts are not taken). */
function isPicture(ext: string, body: Buffer): boolean {
  if (ext === 'png') return body.subarray(0, 8).equals(Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]));
  if (ext === 'jpg' || ext === 'jpeg') return body[0] === 0xff && body[1] === 0xd8 && body[2] === 0xff;
  if (ext === 'svg') {
    const text = new TextDecoder('utf-8', { fatal: false }).decode(body);
    return !text.includes('\uFFFD') && /^\uFEFF?\s*</.test(text) && text.includes('<svg');
  }
  return false;
}

type Upload = { src: string } | { status: number; code: string; message: string; hint?: string };

export function createLocalHost({ scenePath, editable, root, cli, onExport, build, warn }: Options) {
  const displayPath = relative(root, scenePath).split(sep).join('/');
  const routes = new Map<string, Handler>();
  const editHint = 'sifr studio <scene.json>';
  const currentText = async () => {
    if (!(await lstat(scenePath)).isFile()) throw new Error('expected a regular scene file');
    return readFile(scenePath, 'utf8');
  };
  async function readScene() {
    return { path: displayPath, editable, text: await currentText() };
  }

  // Each save checks its own base once all earlier saves have settled.
  let saving = Promise.resolve();
  async function writeScene(base: string, text: string) {
    const current = await currentText();
    if (current !== base) return current;
    const tmp = scenePath + '.' + randomUUID() + '.tmp~';
    await writeFile(tmp, text, { flag: 'wx' });
    try {
      await rename(tmp, scenePath);
    } finally {
      await rm(tmp, { force: true });
    }
  }

  /**
   * A file the scene draws or plays, by its `src`: relative to the scene file
   * and inside its folder. Absolute paths, `..` and links leading out are
   * refused.
   */
  async function readAsset(src: string): Promise<{ type: string; body: Buffer } | { error: string; status: number }> {
    const ext = src.split('.').pop()?.toLowerCase() ?? '';
    const type = assetTypes[ext];
    if (!Object.hasOwn(assetTypes, ext)) return { status: 415, error: `\`${src}\`: only .svg, .png and .jpg files can be drawn, .ttf, .otf and .ttc fonts used, and .wav and .mp3 played` };
    if (src.startsWith('/') || src.startsWith('\\') || /^[a-zA-Z]:/.test(src) || src.split(/[\\/]/).includes('..')) {
      return { status: 403, error: `\`${src}\` must be a path inside the scene's folder (no absolute paths or ..)` };
    }
    const base = await realpath(dirname(scenePath));
    let found: string;
    try {
      found = await realpath(resolve(base, src));
    } catch {
      return { status: 404, error: `not found at ${resolve(base, src)}` };
    }
    if (found !== base && !found.startsWith(base + sep)) {
      return { status: 403, error: `\`${src}\` leads outside the scene's folder` };
    }
    return { type, body: await readFile(found) };
  }

  /**
   * A picture brought in from the editor: written into `files/` beside the
   * scene under a clean form of its name, never over another file (a file
   * already there with the same bytes is used again).
   */
  async function saveUpload(name: string, body: Buffer | null): Promise<Upload> {
    const PICTURES = 'a PNG, JPEG or SVG file';
    if (!editable) return { status: 403, code: 'view-only', message: 'this editor is view-only', hint: 'start it with ' + editHint + ' to edit a file' };
    if (body === null) return { status: 413, code: 'too-large', message: `the file is over ${UPLOAD_LIMIT / 1024 / 1024} MB` };
    const base = name.split(/[\\/]/).pop() ?? '';
    const dot = base.lastIndexOf('.');
    const ext = dot > 0 ? base.slice(dot + 1).toLowerCase() : '';
    if (!['png', 'jpg', 'jpeg', 'svg'].includes(ext)) {
      return { status: 415, code: 'asset', message: `\`${base}\`: only pictures can be brought in`, hint: `choose ${PICTURES}` };
    }
    if (!isPicture(ext, body)) return { status: 415, code: 'asset', message: `\`${base}\` is not ${ext === 'svg' ? 'an SVG' : `a ${ext.toUpperCase()}`} file`, hint: `choose ${PICTURES}` };
    const stem = base.slice(0, dot).replace(/[^A-Za-z0-9_-]+/g, '-').replace(/^[-_]+|[-_]+$/g, '').slice(0, 60) || 'picture';
    const folder = await realpath(dirname(scenePath));
    const dir = resolve(folder, 'files');
    await mkdir(dir, { recursive: true });
    if ((await realpath(dir)) !== dir) return { status: 403, code: 'asset', message: "`files` leads outside the scene's folder" };
    for (let n = 1; n < 1000; n++) {
      const file = `${stem}${n === 1 ? '' : `-${n}`}.${ext}`;
      const path = resolve(dir, file);
      if (existsSync(path)) {
        if ((await lstat(path)).isFile() && (await readFile(path)).equals(body)) return { src: `files/${file}` };
        continue;
      }
      await writeFile(path, body, { flag: 'wx' });
      return { src: `files/${file}` };
    }
    return { status: 409, code: 'asset', message: `too many files named \`${stem}\`` };
  }

  routes.set('/__sifr/asset', (req, res) => {
    if (req.method === 'POST') {
      const name = new URL(req.url ?? '', 'http://localhost').searchParams.get('name') ?? '';
      const reply = (status: number, body: unknown) => {
        res.statusCode = status;
        res.setHeader('Content-Type', 'application/json');
        res.setHeader('Cache-Control', 'no-store');
        res.end(JSON.stringify(body));
      };
      void readBytes(req, UPLOAD_LIMIT)
        .then((body) => saveUpload(name, body))
        .then(
          (up) => {
            if ('src' in up) reply(200, { ok: true, src: up.src });
            else reply(up.status, { ok: false, problem: { code: up.code, message: up.message, ...(up.hint ? { hint: up.hint } : {}) }, error: up.message });
          },
          (err: unknown) => reply(500, { ok: false, problem: { code: 'io', message: String(err) }, error: String(err) }),
        );
      return;
    }
    const src = new URL(req.url ?? '', 'http://localhost').searchParams.get('src') ?? '';
    void readAsset(src).then(
      (found) => {
        res.setHeader('Cache-Control', 'no-store');
        if ('error' in found) {
          res.statusCode = found.status;
          res.setHeader('Content-Type', 'text/plain; charset=utf-8');
          res.end(found.error);
        } else {
          res.setHeader('Content-Type', found.type);
          // An SVG opened on its own runs nothing.
          res.setHeader('Content-Security-Policy', "sandbox; default-src 'none'; style-src 'unsafe-inline'");
          res.setHeader('X-Content-Type-Options', 'nosniff');
          res.end(found.body);
        }
      },
      (err: unknown) => {
        res.statusCode = 500;
        res.end(String(err));
      },
    );
  });
  routes.set('/__sifr/scene', (req, res) => {
    const send = (status: number, body: unknown) => {
      res.statusCode = status;
      res.setHeader('Content-Type', 'application/json');
      res.setHeader('Cache-Control', 'no-store');
      res.end(JSON.stringify(body));
    };
    if (req.method === 'PUT') {
      if (!editable) {
        send(403, { error: 'view-only: start the editor with ' + editHint + ' to edit a file' });
        return;
      }
      readBody(req)
        .then(async (raw) => {
          const { base, text } = JSON.parse(raw) as { base: string; text: string };
          if (typeof text !== 'string' || typeof base !== 'string') throw new Error('expected {base, text}');
          const result = saving.then(() => writeScene(base, text));
          saving = result.then(() => {}, () => {});
          const changed = await result;
          if (changed !== undefined) return send(409, { error: 'the file changed on disk', text: changed });
          send(200, { ok: true });
        })
        .catch((err: Error) => send(400, { error: err.message }));
      return;
    }
    readScene().then(
      (scene) => {
        res.setHeader('Content-Type', 'application/json');
        res.setHeader('Cache-Control', 'no-store');
        res.end(JSON.stringify(scene));
      },
      (err: Error) => {
        res.statusCode = 404;
        res.setHeader('Content-Type', 'application/json');
        res.end(JSON.stringify({ path: scenePath, error: err.message }));
      },
    );
  });

  // Export: POST /__sifr/export {format, size}. Runs the release `sifr`
  // binary directly (built first if needed; never through cargo, so it
  // can be stopped cleanly), one export at a time, writing next to the
  // scene file. Progress is pushed as `sifr:export` events.
  let exporting: ReturnType<typeof spawn> | undefined;
  // Set by DELETE /__sifr/export: the export going on was stopped on purpose.
  let stopped = false;
  const cancelled = { state: 'failed', problem: { code: 'cancelled', message: 'The export was stopped.' } };
  const send = onExport;
  routes.set('/__sifr/export', (req, res) => {
    const reply = (status: number, body: unknown) => {
      res.statusCode = status;
      res.setHeader('Content-Type', 'application/json');
      res.end(JSON.stringify(body));
    };
    if (req.method === 'DELETE') {
      if (!exporting || stopped) return reply(409, { error: 'no export is running' });
      stopped = true;
      exporting.kill();
      return reply(200, { ok: true });
    }
    if (req.method !== 'POST') return reply(405, { error: 'POST or DELETE only' });
    if (exporting) return reply(409, { error: 'an export is already running' });
    readBody(req, 4096)
      .then((raw) => {
        if (exporting) return reply(409, { error: 'an export is already running' });
        const { format = 'mp4', size = '1920x1080' } = (raw ? JSON.parse(raw) : {}) as { format?: string; size?: string };
        if (!['mp4', 'webm', 'mov', 'gif'].includes(format)) throw new Error(`unknown format ${format}`);
        const m = /^(\d{2,5})x(\d{2,5})$/.exec(size);
        if (!m || Number(m[1]) > 7680 || Number(m[2]) > 4320) throw new Error(`bad size ${size}`);
        const out = scenePath.replace(/\.[^./\\]+$/, '') + '.' + format;
        reply(202, { started: true, out: relative(root, out).split(sep).join('/') });

        const run = () => {
          send({ state: 'rendering', done: 0, total: 0 });
          const child = spawn(cli, ['--json', 'export', scenePath, '-o', out, '-s', size, '--progress', 'json'], {
            cwd: dirname(cli),
          });
          exporting = child;
          let stdout = '';
          let lastErr = '';
          child.on('error', (err) => (lastErr = err.message));
          child.stdout.on('data', (d) => (stdout += d));
          child.stderr.setEncoding('utf8');
          child.stderr.on('data', (chunk: string) => {
            for (const line of chunk.split('\n')) {
              try {
                const p = (JSON.parse(line) as { progress?: { done: number; total: number } }).progress;
                if (p) send({ state: 'rendering', ...p });
              } catch {
                if (line.trim()) lastErr = line;
              }
            }
          });
          child.on('close', (code) => {
            exporting = undefined;
            if (stopped) {
              stopped = false;
              // `sifr` was killed, so the part it wrote is ours to remove
              // (ffmpeg ends by itself and may hold the file a moment).
              void rm(`${out}.tmp~`, { force: true, maxRetries: 20, retryDelay: 100 }).catch(() => undefined);
              return send(cancelled);
            }
            try {
              const result = JSON.parse(stdout) as { ok: boolean; export?: unknown; problem?: unknown };
              if (result.ok) send({ state: 'done', report: result.export });
              else send({ state: 'failed', problem: result.problem });
            } catch {
              send({ state: 'failed', problem: { code: 'export', message: lastErr || `sifr exited with ${code}` } });
            }
          });
        };

        if (!build) return run();
        // Build the release CLI (a quick no-op when it is up to date).
        send({ state: 'building' });
        const builder = build();
        exporting = builder;
        let buildLog = '';
        builder.on('error', (err) => (buildLog += err.message));
        builder.stderr.on('data', (d) => (buildLog += d));
        builder.on('close', (code) => {
          exporting = undefined;
          if (stopped) {
            stopped = false;
            return send(cancelled);
          }
          if (code === 0) run();
          else if (existsSync(cli)) {
            // On Windows a running copy (say `sifr mcp` started from
            // target/release) locks the exe; export with the build we have.
            warn?.('sifr: could not rebuild the exporter; using the existing build');
            run();
          } else send({ state: 'failed', problem: { code: 'build', message: buildLog.trim().slice(-2000) } });
        });
      })
      .catch((err: Error) => reply(400, { error: err.message }));
  });

  return { routes, readScene, dispose: () => exporting?.kill() };
}
