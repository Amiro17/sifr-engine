// Build the optional Studio directory next to a separate Engine executable.
// Only the editor's own files go in: no public folder, .env files or plugins.
import { execFileSync } from 'node:child_process';
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { build, normalizePath } from 'vite';

const web = dirname(dirname(fileURLToPath(import.meta.url)));
const repo = dirname(web);
const { values, positionals } = parseArgs({ options: { wasm: { type: 'string' } }, allowPositionals: true });
if (positionals.length !== 1) throw new Error('Provide a fresh destination directory for Studio.');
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

// Include the notices for the entire WASM dependency graph, including
// proc-macros. Fail on any new dependency with no packaged license text.
async function notices() {
  const docs = ['Sifr Studio third-party notices\n'];
  const deps = new Map(metadata.resolve.nodes.map((node) => [node.id, node.dependencies]));
  const seen = new Set();
  function include(id) {
    if (seen.has(id)) return;
    seen.add(id);
    for (const dep of deps.get(id)) include(dep);
  }
  include(metadata.packages.find((p) => p.name === 'sifr-wasm').id);
  for (const pkg of metadata.packages.filter((p) => p.source && seen.has(p.id))) {
    const dir = dirname(pkg.manifest_path);
    const files = (await readdir(dir)).filter((name) => /^(licen[sc]e|copying|copyright|notice|unlicense)/i.test(name)).sort();
    if (!files.length) throw new Error('Missing license files for ' + pkg.name);
    docs.push(pkg.name + ' ' + pkg.version + ' · ' + pkg.license);
    for (const name of files) docs.push(name + '\n' + await readFile(join(dir, name), 'utf8'));
  }
  docs.push((await readFile(join(web, 'node_modules/vite/LICENSE.md'), 'utf8')).split('\n# Licenses of bundled dependencies')[0]);
  const fonts = join(repo, 'crates/sifr-core/fonts');
  for (const name of (await readdir(fonts)).filter((n) => n.endsWith('.txt')).sort()) {
    docs.push(name + '\n' + await readFile(join(fonts, name), 'utf8'));
  }
  return docs.join('\n\n');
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
    // The page is named by its place in the source; the package has it at the top.
    const name = item.fileName === 'local/index.html' ? 'index.html' : item.fileName;
    if (!/^(index\.html|assets\/[\w-]+\.(css|js|wasm))$/.test(name))
      throw new Error('Unexpected artifact ' + name);
    if (item.type === 'chunk') {
      for (const id of item.moduleIds) {
        // The editor's own files and nothing else (`\0`: Vite's helpers).
        const file = normalizePath(id).split('?')[0];
        if (!id.startsWith('\0') && !own.some((at) => file.startsWith(at)))
          throw new Error('Unexpected Studio dependency ' + id);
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
  ? await mkdtemp(join(metadata.target_directory, 'sifr-studio-wasm-'))
  : resolve(values.wasm);
try {
  if (temporary) await makeWasm(wasm);
  const files = await browserAssets(wasm);
  const host = await build({
    ...common,
    define: { STUDIO_ASSETS: JSON.stringify([...files.keys()].sort()) },
    build: { ...common.build, target: 'node24', ssr: join(web, 'local/serve.ts') },
  });
  if (host.output.length !== 1 || host.output[0].type !== 'chunk') throw new Error('Expected one server module');
  const licenses = await notices();
  const sysroot = execFileSync('rustc', ['--print', 'sysroot'], { cwd: repo, encoding: 'utf8' }).trim();
  const rustNotices = await readFile(join(sysroot, 'share/doc/rust/COPYRIGHT-library.html'));
  await mkdir(dirname(output), { recursive: true });
  await mkdir(output);
  await mkdir(join(output, 'public/assets'), { recursive: true });
  for (const [file, contents] of files) await writeFile(join(output, 'public', file), contents);
  await writeFile(join(output, 'serve.mjs'), host.output[0].code);
  await writeFile(join(output, 'THIRD-PARTY-NOTICES.txt'), licenses);
  await writeFile(join(output, 'COPYRIGHT-library.html'), rustNotices);
  console.log('Built local Studio in ' + output);
} finally {
  if (temporary) await rm(wasm, { recursive: true });
}
