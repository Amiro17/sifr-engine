// Build the wasm crates and generate their ES-module glue into src/wasm/.
// Usage: node scripts/build-wasm.mjs [--dev]
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const web = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const root = resolve(web, '..');
const dev = process.argv.includes('--dev');
const profile = dev ? 'debug' : 'release';

function run(cmd, args, hint) {
  const result = spawnSync(cmd, args, { cwd: root, stdio: 'inherit', shell: false });
  if (result.error || result.status !== 0) {
    if (result.error) console.error(`\n${cmd}: ${result.error.message}`);
    if (hint) console.error(hint);
    process.exit(result.status ?? 1);
  }
}

// The editor's engine and, in a checkout that has it, the module that
// exports in the browser (the engine with the rasteriser).
const modules = [
  { crate: 'sifr-wasm', file: 'sifr_wasm', name: 'sifr' },
  { crate: 'sifr-wasm-export', file: 'sifr_wasm_export', name: 'sifr_export' },
].filter((m) => existsSync(resolve(root, 'crates', m.crate)));

run(
  'cargo',
  ['build', ...modules.flatMap((m) => ['-p', m.crate]), '--target', 'wasm32-unknown-unknown', ...(dev ? [] : ['--release'])],
  'Install the target with: rustup target add wasm32-unknown-unknown',
);
for (const m of modules) {
  run(
    'wasm-bindgen',
    [
      '--target', 'web',
      '--out-dir', resolve(web, 'src/wasm'),
      '--out-name', m.name,
      resolve(root, `target/wasm32-unknown-unknown/${profile}/${m.file}.wasm`),
    ],
    'Install the matching CLI with: cargo install wasm-bindgen-cli --version 0.2.130 --locked',
  );
}
console.log(`sifr wasm (${profile}) -> web/src/wasm/`);
