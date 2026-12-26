// How the editor talks to the program that serves it (local/host.ts): one
// scene file at /__sifr/scene, the files beside it, and exports. Changes to
// the file are pushed to the page:
//
// - in a source checkout, over Vite's HMR socket (local/live.ts);
// - in a downloaded `sifr`, as server-sent events (studio/host.rs).
//
// A save carries the text it was based on and is refused with 409 (and the
// current text) if the scene changed meanwhile. A page served some other way
// brings its own `Transport` with the same contract (`useTransport`).

export interface SceneMessage {
  path: string;
  editable?: boolean;
  text?: string;
  error?: string;
}

/** `reconnect`: the live connection came back after a drop; what it missed
 * is not replayed, so listeners read the current state again. `hello`: the
 * host's first word on each connection (its version, and the export going on
 * or last finished). */
export type HostEvent = 'scene' | 'build' | 'export' | 'reconnect' | 'hello';

/** The host's `hello`. */
export interface Hello {
  version: string;
  export: '' | 'queued' | 'rendering';
  exported: { type: 'export'; state: 'done' | 'failed' } | null;
}

export interface Transport {
  loadScene(): Promise<SceneMessage>;
  saveScene(base: string, text: string): Promise<Response>;
  assetUrl(src: string): string;
  /** The extensions of the files this host takes in (`upload`): pictures. */
  readonly uploadable: readonly string[];
  /** Bring a file in beside the scene, under a clean form of `name` (never
   * over another file); resolves with its `src`, or throws a Problem. */
  upload(name: string, body: Blob): Promise<string>;
  startExport(format: string, size: string): Promise<Response>;
  /** Stop the video the host is making (waiting its turn or rendering). */
  cancelExport(): Promise<Response>;
  on<T>(event: HostEvent, handler: (msg: T) => void): void;
}

export const json = { 'Content-Type': 'application/json' };

/** Pictures: what a host takes in (local/host.ts). */
export const PICTURES = ['png', 'jpg', 'jpeg', 'svg'] as const;

/** Send a picture to the host at `url`; resolves with its `src`, or throws a Problem. */
export async function upload(url: string, name: string, body: Blob): Promise<string> {
  let res: Response;
  try {
    res = await fetch(`${url}?name=${encodeURIComponent(name)}`, { method: 'POST', headers: { 'Content-Type': 'application/octet-stream' }, body });
  } catch {
    throw { code: 'io', message: `\`${name}\` could not be sent`, hint: 'check the connection and try again' };
  }
  const answer = (await res.json().catch(() => ({}))) as { src?: string; error?: string; problem?: { code: string; message: string; hint?: string } };
  if (!res.ok || typeof answer.src !== 'string') throw answer.problem ?? { code: 'io', message: answer.error ?? `\`${name}\` was not taken (${res.status})` };
  return answer.src;
}

function fileTransport(): Transport {
  const events = import.meta.env.MODE === 'local-editor' ? new EventSource('/__sifr/events') : null;
  return {
    loadScene: async () => (await fetch('/__sifr/scene', { cache: 'no-store' })).json() as Promise<SceneMessage>,
    saveScene: (base, text) => fetch('/__sifr/scene', { method: 'PUT', headers: json, body: JSON.stringify({ base, text }) }),
    assetUrl: (src) => `/__sifr/asset?src=${encodeURIComponent(src)}`,
    uploadable: PICTURES,
    upload: (name, body) => upload('/__sifr/asset', name, body),
    startExport: (format, size) => fetch('/__sifr/export', { method: 'POST', headers: json, body: JSON.stringify({ format, size }) }),
    cancelExport: () => fetch('/__sifr/export', { method: 'DELETE' }),
    on(event, handler) {
      if (events) {
        if (event === 'reconnect') events.addEventListener('open', () => handler(undefined as never));
        else events.addEventListener(event, (e) => handler(JSON.parse((e as MessageEvent<string>).data)));
        return;
      }
      // Vite reloads the page itself when its socket comes back.
      if (import.meta.hot && event !== 'reconnect') import.meta.hot.on(`sifr:${event}`, handler);
    },
  };
}

/** The host this page talks to. */
export let transport: Transport = fileTransport();

/** Talk to another host instead: called before the editor (main.ts) loads. */
export function useTransport(other: Transport): void {
  transport = other;
}
