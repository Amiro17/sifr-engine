// End-to-end test of the editor inside a built `sifr`: no Vite, no hosted
// services, and no Node.js but for this script.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, readFile, readdir, rm, stat, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { Readable } from 'node:stream';

const [binary] = process.argv.slice(2);
if (!binary) throw new Error('Provide the path of a sifr built with SIFR_EDITOR.');
const dir = await mkdtemp(join(tmpdir(), 'sifr local '));
const scene = join(dir, 'example scene.json');
const example = await readFile(new URL('../../examples/parabola.json', import.meta.url), 'utf8');

async function test(view) {
  const child = spawn(resolve(binary), [
    '--json', 'studio', scene, '--no-open', '--port', '0',
    ...(view ? ['--view'] : []),
  ], { cwd: dir, stdio: ['ignore', 'pipe', 'inherit'], windowsHide: true });
  const done = once(child, 'close');
  let eventStream;
  try {
    const lines = createInterface({ input: child.stdout });
    const [line] = await Promise.race([once(lines, 'line', { signal: AbortSignal.timeout(30000) }),
      done.then(([code]) => { throw new Error('Studio failed to start, exit ' + code); })]);
    const { url, editable } = JSON.parse(line);
    assert.equal(editable, !view);
    assert.match(url, /^http:\/\/127\.0\.0\.1:\d+\/$/);
    const api = (path, method, data, headers) => fetch(url + '__sifr/' + path, {
      method, body: typeof data === 'string' ? data : JSON.stringify(data), headers,
    });
    const initial = await (await api('scene')).json();
    assert.equal(initial.editable, !view);
    const text = initial.text + '\n';
    const save = () => api('scene', 'PUT', { base: initial.text, text });
    const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4"/></svg>';
    const upload = () => api('asset?name=Test%20drawing.svg', 'POST', svg);
    if (view) {
      assert.equal((await save()).status, 403);
      assert.equal((await upload()).status, 403);
      assert.equal(await readFile(scene, 'utf8'), initial.text);
      return;
    }
    assert.equal(initial.text, example);
    const html = await (await fetch(url)).text();
    assert.match(html, /id="view"/);
    assert.doesNotMatch(html, /\/src\/|\/api\/|id="chat"/);
    for (const [, path] of html.matchAll(/(?:src|href)="\/(assets\/[^"]+)"/g)) {
      assert.equal((await fetch(url + path)).status, 200);
    }
    for (const path of ['api/me', 'src/main.ts', 'licenses/vite.md', 'projects', 'p/test', 'assets/secret.js']) {
      assert.equal((await fetch(url + path)).status, 404);
    }
    assert.equal((await api('scene', 'GET', undefined, { Origin: 'https://example.com' })).status, 403);
    assert.equal((await api('scene', 'PUT', { base: initial.text, text }, { Origin: 'null' })).status, 403);
    assert.equal((await api('asset?src=..%2Fprivate.jpg')).status, 403);
    assert.equal((await api('asset?name=bad.png', 'POST', 'invalid')).status, 415);
    for (let i = 0; i < 2; ++i) assert.equal((await (await upload()).json()).src, 'files/Test-drawing.svg');
    const picture = await api('asset?src=files/Test-drawing.svg');
    assert.match(picture.headers.get('content-security-policy'), /sandbox/);
    assert.equal(await picture.text(), svg);
    const stream = await fetch(url + '__sifr/events', { signal: AbortSignal.timeout(90000) });
    eventStream = Readable.fromWeb(stream.body);
    const events = createInterface({ input: eventStream });
    const listener = events[Symbol.asyncIterator]();
    async function next(test) {
      for (;;) {
        const { value, done } = await listener.next();
        assert.equal(done, false, 'event stream ended');
        if (value.startsWith('data: ')) {
          const message = JSON.parse(value.slice(6));
          if (test(message)) return message;
        }
      }
    }
    await next((event) => 'version' in event);
    assert.equal((await save()).status, 200);
    assert.equal(await readFile(scene, 'utf8'), text);
    assert.equal((await save()).status, 409);
    await next((event) => event.text === text);
    await writeFile(scene, example);
    await next((event) => event.text === example);
    assert.equal((await api('export', 'POST', { format: 'bad' })).status, 400);
    assert.equal((await api('export', 'DELETE')).status, 409);
    assert.equal((await api('export', 'POST', { format: 'gif', size: '1920x1080' })).status, 202);
    assert.equal((await api('export', 'POST', { format: 'gif' })).status, 409);
    assert.equal((await api('export', 'DELETE')).status, 200);
    assert.equal((await next((event) => event.state === 'failed')).problem.code, 'cancelled');
    assert.deepEqual((await readdir(dir)).sort(), ['example scene.json', 'files']);
    assert.equal((await api('export', 'POST', { format: 'mp4', size: '160x90' })).status, 202);
    const result = await next((event) => ['done', 'failed'].includes(event.state));
    assert.equal(result.state, 'done', JSON.stringify(result.problem));
    assert.ok((await stat(join(dir, 'example scene.mp4'))).size > 0);
    events.close();
  } finally {
    eventStream?.destroy();
    child.kill();
    await done;
  }
}

try {
  await writeFile(scene, example);
  await test(false);
  await test(true);
  console.log('Passed local Studio startup, isolation, assets, saves, conflicts, live reload, export and view mode.');
} finally {
  await rm(dir, { recursive: true, force: true });
}
