// Build the editor's page, to go into a `sifr` built with SIFR_EDITOR set to
// this folder (crates/sifr-cli/build.rs).
// Only the editor's own files go in: no public folder, .env files or plugins.
import { execFileSync } from 'node:child_process';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { build, normalizePath } from 'vite';

const web = dirname(dirname(fileURLToPath(import.meta.url)));
const repo = dirname(web);
const { values, positionals } = parseArgs({ options: { wasm: { type: 'string' } }, allowPositionals: true });
if (positionals.length !== 1) throw new Error('Provide a fresh folder for the editor.');
const output = resolve(positionals[0]);
const platform = 'wasm32-unknown-unknown';
const metadata = JSON.parse(execFileSync('cargo', ['metadata', '--locked', '--offline', '--format-version', '1',
  '--filter-platform', platform], { cwd: repo, maxBuffer: 8 * 1024 * 1024 }));

async function makeWasm(folder) {
  const paths = [repo, process.env.CARGO_HOME, homedir()].filter(Boolean);
  const flags = paths.map((path, i) => '--remap-path-prefix=' + path + '=/build/' + i);
  execFileSync('cargo', ['build', '--locked', '--offline', '-j', '2', '--release', '--target', platform, '-p', 'sifr-wasm'], {
    cwd: repo, stdio: 'inherit', env: { ...process.env, CARGO_ENCODED_RUSTFLAGS: flags.join('\x1f') },
  });
  const wasm = join(metadata.target_directory, platform, 'release', 'sifr_wasm.wasm');
  execFileSync('wasm-bindgen', ['--target', 'web', '--out-dir', folder, '--out-name', 'sifr', wasm], { stdio: 'inherit' });
}

const common = {
  root: web, mode: 'local-editor', configFile: false, publicDir: false, envDir: false, logLevel: 'warn',
  build: { target: 'es2022', write: false, sourcemap: false, modulePreload: false, minify: true },
};
async function browserAssets(wasm) {
  const own = [...['editor/', 'main.ts', 'host.ts', 'transport.ts', 'renderer.ts', 'types.ts', 'style.css'].map((name) => join(web, 'src', name)),
    join(web, 'local/index.html'), wasm].map((path) => normalizePath(path));
  const result = await build({
    ...common,
    resolve: { alias: [{ find: /^\.\.?\/wasm\/sifr\.js$/, replacement: normalizePath(join(wasm, 'sifr.js')) }] },
    build: { ...common.build, rolldownOptions: { input: join(web, 'local/index.html') } },
  });
  const files = new Map();
  for (const item of result.output) {
    // The page is named by its place in the source; the built editor has it at the top.
    const name = item.fileName === 'local/index.html' ? 'index.html' : item.fileName;
    if (!/^(index\.html|assets\/[\w-]+\.(css|js|wasm))$/.test(name))
      throw new Error('Unexpected artifact ' + name);
    if (item.type === 'chunk') {
      for (const id of item.moduleIds) {
        // The editor's own files and nothing else (`\0`: Vite's helpers).
        const file = normalizePath(id).split('?')[0];
        if (!id.startsWith('\0') && !own.some((at) => file.startsWith(at)))
          throw new Error('Unexpected dependency ' + id);
      }
    }
    const bytes = Buffer.from(item.type === 'asset' ? item.source : item.code);
    if (/\/api\/|\/oauth\/|sourceMappingURL|[A-Za-z]:[\\/]Users[\\/]|\/(Users|home)\//.test(bytes.toString('latin1')))
      throw new Error('Unexpected route, source map or local path in ' + name);
    files.set(name, bytes);
  }
  for (const ext of ['.wasm', '.js', '.css', '.html']) {
    if (![...files.keys()].some((n) => n.endsWith(ext))) throw new Error('Missing editor ' + ext);
  }
  return files;
}

const temporary = !values.wasm;
// Vite treats a # in the system temp path as a URL fragment when resolving
// sifr_bg.wasm next to the generated JS. Keep both in Cargo's build tree.
if (temporary) await mkdir(metadata.target_directory, { recursive: true });
const wasm = temporary
  ? await mkdtemp(join(metadata.target_directory, 'sifr-editor-wasm-'))
  : resolve(values.wasm);
try {
  if (temporary) await makeWasm(wasm);
  const files = await browserAssets(wasm);
  await mkdir(dirname(output), { recursive: true });
  await mkdir(output);
  await mkdir(join(output, 'assets'));
  for (const [file, contents] of files) await writeFile(join(output, file), contents);
  // For the notices of a download: a few lines of Vite's own are in the page.
  await mkdir(join(output, 'licenses'));
  const vite = await readFile(join(web, 'node_modules/vite/LICENSE.md'), 'utf8');
  await writeFile(join(output, 'licenses/vite.md'), vite.split('\n# Licenses of bundled dependencies')[0]);
  console.log('Built the editor in ' + output);
} finally {
  if (temporary) await rm(wasm, { recursive: true });
}
