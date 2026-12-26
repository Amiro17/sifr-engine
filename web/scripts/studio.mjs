// Checkout launcher for `sifr studio`. The CLI has already opened or created
// the scene. Keep this process in the foreground for saves and exports.
import { spawnSync } from 'node:child_process';
import { readdirSync, statSync } from 'node:fs';
import { dirname, isAbsolute, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

const web = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const repo = resolve(web, '..');

// Avoid invoking the Rust tools when the generated module is current.
function needsBuild() {
  const generated = ['sifr.js', 'sifr_bg.wasm'];
  const oldest = Math.min(...generated.map((name) =>
    statSync(resolve(web, 'src/wasm', name), { throwIfNoEntry: false })?.mtimeMs ?? 0));
  if (!oldest) return true;
  const newer = (path) => statSync(resolve(repo, path)).mtimeMs > oldest;
  if (['Cargo.toml', 'Cargo.lock', 'web/scripts/build-wasm.mjs'].some(newer)) return true;
  return ['sifr-core', 'sifr-wasm'].some((name) => {
    const dir = resolve(repo, 'crates', name);
    if (newer(resolve(dir, 'Cargo.toml'))) return true;
    return (name === 'sifr-core' ? ['src', 'fonts'] : ['src']).some((part) => {
      const source = resolve(dir, part);
      return newer(source) || readdirSync(source, { recursive: true }).some((file) => newer(resolve(source, file)));
    });
  });
}

async function start() {
  const { values } = parseArgs({
    options: {
      scene: { type: 'string' },
      sifr: { type: 'string' },
      port: { type: 'string' },
      'no-open': { type: 'boolean' },
      view: { type: 'boolean' },
      json: { type: 'boolean' },
    },
  });
  if (!values.scene || !values.sifr || !isAbsolute(values.scene) || !isAbsolute(values.sifr)) {
    throw new Error('Start local Studio with sifr studio [scene.json].');
  }
  const { createServer } = await import('vite').catch((err) => {
    if (err.code === 'ERR_MODULE_NOT_FOUND') throw new Error(`Install the editor's dependencies once with: npm --prefix "${web}" ci`);
    throw err;
  });
  if (needsBuild()) {
    const build = spawnSync(process.execPath, [resolve(web, 'scripts/build-wasm.mjs')], { stdio: ['ignore', 2, 2] });
    if (build.error) throw build.error;
    if (build.status !== 0) throw new Error('Could not build the editor engine. See the build log above.');
  }
  process.env.SIFR_SCENE = values.scene;
  process.env.SIFR_EDIT = values.view ? '0' : '1';
  process.env.SIFR_STUDIO_CLI = values.sifr;
  const server = await createServer({
    root: web,
    configFile: resolve(web, 'local/vite.config.ts'),
    logLevel: 'silent',
    server: {
      host: '127.0.0.1',
      cors: false,
      port: Number(values.port ?? 5199),
      strictPort: values.port !== undefined,
    },
  });
  try {
    await server.listen();
    const url = server.resolvedUrls.local[0];
    if (values.json) console.log(JSON.stringify({ ok: true, url, scene: values.scene, editable: !values.view }));
    else console.error(`Sifr Studio · ${values.view ? 'Viewing' : 'Editing'} ${values.scene}\n${url}\nPress Ctrl+C to stop.`);
    if (!values['no-open']) server.openBrowser();
  } catch (err) {
    await server.close();
    throw err;
  }
}

start().catch((err) => {
  const problem = { code: 'studio', message: err.message ?? String(err) };
  if (process.argv.includes('--json')) console.log(JSON.stringify({ ok: false, problem }));
  else console.error(`error[studio] ${problem.message}`);
  process.exitCode = 2;
});
