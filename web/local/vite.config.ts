// Vite config for `sifr studio` in a source checkout (scripts/studio.mjs,
// which sets the scene and the CLI): the editor alone, on this computer only.
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vite';
import { sifrLive } from './live.ts';

const webDir = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const { SIFR_SCENE: scene, SIFR_EDIT: edit, SIFR_STUDIO_CLI: cli } = process.env;
if (!scene || !cli) throw new Error('Start the editor with sifr studio [scene.json].');

export default defineConfig({
  root: webDir,
  // No folder of files served as they are.
  publicDir: false,
  appType: 'mpa',
  plugins: [
    sifrLive({ scenePath: scene, editable: edit === '1', repoRoot: resolve(webDir, '..'), cli, studio: true }),
    {
      name: 'sifr-page',
      configureServer(server) {
        server.middlewares.use((req, _res, next) => {
          if (req.url === '/' || req.url?.startsWith('/?')) req.url = '/local/index.html';
          next();
        });
      },
    },
  ],
});
