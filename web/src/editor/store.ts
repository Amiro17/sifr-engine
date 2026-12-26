// Editor state: the wasm engine, the parsed document, the current frame and
// selection, playback, gestures (one undo step each) and autosave.
//
// Every change goes through the engine as a transaction, so validation and
// undo live in the Rust core; this file only sequences them. In edit mode
// each change is saved to the scene file. A save carries the text it was
// based on, so an external change in between is detected (409) instead of
// overwritten.

import { Engine } from '../wasm/sifr.js';
import type { DocJson, EditTarget, Info, Problem, PropJson, SceneState, Selection, TypeInfo, Value } from '../types';
import { transport } from '../transport';
import { toast } from './ui';

export type Topic = 'doc' | 'frame' | 'selection' | 'status' | 'problem' | 'play' | 'assets';

/** What follows the frame in the panels: param values and hidden nodes. */
export interface Shown {
  params: Record<string, Value>;
  hidden: Set<string>;
}

/** Errors thrown by the engine are Problem JSON strings. */
export function asProblem(err: unknown): Problem {
  if (typeof err === 'string') {
    try {
      return JSON.parse(err) as Problem;
    } catch {
      return { code: 'error', message: err };
    }
  }
  if (err && typeof err === 'object' && 'code' in err && 'message' in err) return err as Problem;
  return { code: 'error', message: err instanceof Error ? err.message : String(err) };
}

/** How long after a save its text, told back by the host, is known to be
 * our own (ms): hosts tell a change back within a fraction of a second. */
const OWN_ECHO = 5000;

function storedFrame(): number {
  try {
    return Number(sessionStorage.getItem('sifr:frame')) || 0;
  } catch {
    return 0;
  }
}

export class Editor {
  engine?: Engine;
  doc?: DocJson;
  info?: Info;
  readonly types: TypeInfo[];
  frame = storedFrame();
  playing = false;
  loop = true;
  selection: Selection = null;
  editable = false;
  path = '';
  problem?: { problem: Problem; note?: string };
  status: { state: 'live' | 'saving' | 'error' | 'idle' | 'view'; text: string } = { state: 'idle', text: 'starting…' };

  private listeners = new Map<Topic, Set<() => void>>();
  /** The file's text as last read from or written to disk. */
  private synced = '';
  private saving = false;
  private saveAgain = false;
  /** The texts this page saved a moment ago, with when (ms): the host
   * tells each back, and one that comes late must not be taken for a change
   * from outside. */
  private own: { text: string; at: number }[] = [];
  /** An edit the host has not got yet: the connection dropped (or the host
   * was restarting), so it is sent again until it lands. */
  private unsent = false;
  private retryTimer?: ReturnType<typeof setTimeout>;
  private retryDelay = 0;
  /** The file on disk does not load: editing here would overwrite it. */
  private diskInvalid = false;
  private gesture: { tx?: string; complained?: boolean } | null = null;
  /** The scene last asked for, with the still run of frames it holds for. */
  private sceneCache?: { first: number; last: number; version: number; scene: SceneState };
  private shownCache?: { first: number; last: number; version: number; shown: Shown };
  private stillCache?: { frame: number; version: number; run: [number, number] };
  private version = 0;
  /** Files asked of the dev server (by src), so each is fetched once. */
  private requested = new Set<string>();
  /** Loaded bitmaps by src, for the renderer. */
  images = new Map<string, HTMLImageElement>();
  private playFrom = 0;
  private playStart = 0;

  constructor(types: TypeInfo[]) {
    this.types = types;
  }

  // ------------------------------------------------------------- events

  on(topic: Topic, fn: () => void): void {
    if (!this.listeners.has(topic)) this.listeners.set(topic, new Set());
    this.listeners.get(topic)!.add(fn);
  }

  emit(topic: Topic): void {
    this.listeners.get(topic)?.forEach((fn) => fn());
  }

  setStatus(state: Editor['status']['state'], text: string): void {
    this.status = { state, text };
    this.emit('status');
  }

  setProblem(problem?: Problem, note?: string): void {
    this.problem = problem ? { problem, note } : undefined;
    this.emit('problem');
  }

  /** Show a problem briefly without blocking (e.g. a refused edit). */
  complain(err: unknown): Problem {
    const p = asProblem(err);
    toast(`${p.message}${p.hint ? `\n${p.hint}` : ''}`, 'error');
    return p;
  }

  // ------------------------------------------------------------ loading

  /** Load document text (initial load or an external change on disk). */
  load(text: string, opts: { path?: string; editable?: boolean } = {}): boolean {
    if (opts.path !== undefined) this.path = opts.path;
    if (opts.editable !== undefined) this.editable = opts.editable;
    try {
      if (this.engine) this.engine.load(text);
      else this.engine = new Engine(text);
    } catch (err) {
      this.synced = text;
      this.diskInvalid = true;
      const note = this.engine
        ? 'Showing the last valid version. Editing is paused until the file is fixed, so nothing here overwrites it.'
        : undefined;
      this.setProblem(asProblem(err), note);
      this.setStatus('error', 'scene file has an error');
      return false;
    }
    this.synced = text;
    this.diskInvalid = false;
    this.gesture = null;
    this.setProblem(undefined);
    this.refresh();
    this.setStatus(this.editable ? 'live' : 'view', this.editable ? 'saved' : 'view only');
    return true;
  }

  /** A scene file update pushed by the dev server. */
  incoming(text: string): void {
    const current = this.engine?.toJson();
    if (text === this.synced || (current !== undefined && text.trimEnd() === current)) {
      // Our own save coming back, or no real change, or a broken file put
      // back to what is loaded here.
      this.synced = text;
      if (this.unsent && current !== undefined && text.trimEnd() === current) {
        // A save that landed though its answer was lost on the way back.
        this.stopRetrying();
        this.setStatus('live', 'saved');
      }
      if (this.diskInvalid && text.trimEnd() === current) {
        this.diskInvalid = false;
        this.setProblem(undefined);
        this.setStatus('live', 'saved');
      }
      return;
    }
    // One of our own saves, told back late: after its answer and a newer
    // edit (or before its answer, both having waited while the page was
    // busy). The document here has moved on, so it is not what to show:
    // loading it would undo the newer edit and clear the undo history.
    const now = performance.now();
    if (this.own.some((o) => o.text === text && now - o.at < OWN_ECHO)) return;
    const hadHistory = this.engine?.canUndo ?? false;
    const lost = this.unsent;
    if (!this.load(text)) return;
    // A change from outside: what the host tells us after it is newer than
    // anything we saved before, even a text we once saved ourselves (going
    // back to it).
    this.own = [];
    if (lost) {
      this.stopRetrying();
      toast('The scene changed while the connection was down, so your last edit could not be saved. The new version is shown.', 'error', 9000);
    } else if (hadHistory) toast('The file changed on disk and was reloaded. Undo history was cleared.', 'info');
  }

  /** An edit is waiting to reach the host (so leaving the page would lose it). */
  get hasUnsaved(): boolean {
    return this.unsent || this.saving || this.saveAgain;
  }

  /** The connection is back: send a waiting edit now. */
  resave(): void {
    if (this.unsent) this.save();
  }

  private stopRetrying(): void {
    this.unsent = false;
    this.retryDelay = 0;
    clearTimeout(this.retryTimer);
  }

  private refresh(): void {
    if (!this.engine) return;
    this.version++;
    this.doc = JSON.parse(this.engine.toJson()) as DocJson;
    this.info = JSON.parse(this.engine.info()) as Info;
    this.frame = Math.max(0, Math.min(this.frame, this.info.totalFrames - 1));
    if (this.selection && !this.selectionExists(this.selection)) this.selection = null;
    this.selectedNodes = this.selectedNodes.filter((id) => this.doc?.nodes.some((n) => n.id === id));
    this.emit('doc');
    this.emit('frame');
    this.syncAssets();
  }

  /**
   * Fetch the files the scene draws (SVG files, images) that the engine
   * does not have yet, from the dev server (relative to the scene file),
   * and hand them over; then draw again.
   */
  private syncAssets(again?: string): void {
    if (!this.engine) return;
    const assets = JSON.parse(this.engine.assets()) as { src: string; kind: 'image' | 'vector' | 'font'; status: string }[];
    for (const asset of assets) {
      if ((asset.status !== 'missing' && asset.src !== again) || this.requested.has(asset.src)) continue;
      this.requested.add(asset.src);
      const url = transport.assetUrl(asset.src);
      const done = () => {
        this.version++;
        this.sceneCache = undefined;
        this.info = JSON.parse(this.engine!.info()) as Info;
        this.emit('frame');
        this.emit('assets');
      };
      const failed = (message: string) => {
        this.engine?.setAssetProblem(asset.src, message);
        toast(`\`${asset.src}\`: ${message}`, 'error');
        done();
      };
      if (asset.kind === 'font') {
        void fetch(url, { cache: 'no-store' })
          .then(async (res) => {
            if (!res.ok) return failed(await res.text());
            const bytes = new Uint8Array(await res.arrayBuffer());
            try {
              this.engine?.setFont(asset.src, bytes);
            } catch (err) {
              this.complain(err);
            }
            done();
          })
          .catch((err: unknown) => failed(String(err)));
      } else if (asset.kind === 'vector') {
        void fetch(url, { cache: 'no-store' })
          .then(async (res) => {
            const text = await res.text();
            if (!res.ok) return failed(text);
            try {
              this.engine?.setSvg(asset.src, text);
            } catch (err) {
              this.complain(err);
            }
            done();
          })
          .catch((err: unknown) => failed(String(err)));
      } else {
        const img = new Image();
        img.onload = () => {
          this.images.set(asset.src, img);
          this.engine?.setImageSize(asset.src, img.naturalWidth, img.naturalHeight);
          done();
        };
        img.onerror = () => {
          void fetch(url).then((res) => res.text()).then((text) => failed(text || 'cannot be loaded'), () => failed('cannot be loaded'));
        };
        img.src = url;
      }
    }
  }

  /**
   * Fetch `src` again, even if it was missing or failed before: a file just
   * brought in under a name the scene already used. A name the scene does
   * not use yet is fetched when it does.
   */
  refetchAsset(src: string): void {
    this.requested.delete(src);
    this.syncAssets(src);
  }

  private selectionExists(sel: NonNullable<Selection>): boolean {
    const doc = this.doc!;
    switch (sel.kind) {
      case 'node':
        return doc.nodes.some((n) => n.id === sel.id);
      case 'param':
        return doc.params.some((p) => p.id === sel.id);
      case 'beat':
        return doc.beats.some((b) => b.id === sel.id);
      case 'clip':
        return doc.beats.some((b) => b.clips.some((c) => c.id === sel.id));
    }
  }

  // ------------------------------------------------------------ queries

  /**
   * Counts up whenever what is drawn can have changed: the document, or a
   * file it draws. With the still run of a frame, it says whether a picture
   * already drawn is still right.
   */
  get revision(): number {
    return this.version;
  }

  /**
   * The run of frames around the current one in which nothing moves, as
   * [first, last]: all of them draw the same picture (see the core's
   * `still`). [frame, frame] while something moves.
   */
  still(): [number, number] {
    const c = this.stillCache;
    if (c && c.frame === this.frame && c.version === this.version) return c.run;
    let run: [number, number] = [this.frame, this.frame];
    try {
      const [first, last] = this.engine!.still(this.frame);
      // Only trust a run that holds this frame.
      if (first <= this.frame && this.frame <= last) run = [first, last];
    } catch {
      // no engine yet: this frame alone
    }
    this.stillCache = { frame: this.frame, version: this.version, run };
    return run;
  }

  /** The resolved scene at the current frame (cached). */
  scene(): SceneState | undefined {
    if (!this.engine) return undefined;
    const c = this.sceneCache;
    if (c && c.version === this.version && c.first <= this.frame && this.frame <= c.last) {
      // Another frame of the same still run: the same scene but for its
      // frame number and beat.
      if (c.scene.frame !== this.frame) {
        const beat = this.info?.beats.findIndex((b) => this.frame >= b.start && this.frame < b.end) ?? -1;
        c.scene = { ...c.scene, frame: this.frame, beat: beat < 0 ? null : beat };
      }
      return c.scene;
    }
    try {
      const scene = JSON.parse(this.engine.scene(this.frame)) as SceneState;
      const [first, last] = this.still();
      this.sceneCache = { first, last, version: this.version, scene };
      return scene;
    } catch {
      return undefined;
    }
  }

  /**
   * What panels follow from frame to frame: each param's value now and the
   * nodes that are not shown. Much less to fetch than the whole scene.
   */
  shown(): Shown | undefined {
    if (!this.engine) return undefined;
    const c = this.shownCache;
    if (c && c.version === this.version && c.first <= this.frame && this.frame <= c.last) return c.shown;
    try {
      const raw = JSON.parse(this.engine.shown(this.frame)) as { params: Record<string, Value>; hidden: string[] };
      const shown = { params: raw.params, hidden: new Set(raw.hidden) };
      const [first, last] = this.still();
      this.shownCache = { first, last, version: this.version, shown };
      return shown;
    } catch {
      return undefined;
    }
  }

  editTarget(path: string): EditTarget | undefined {
    try {
      return JSON.parse(this.engine!.editTarget(path, this.frame)) as EditTarget;
    } catch {
      return undefined;
    }
  }

  typeOf(nodeType: string): TypeInfo | undefined {
    return this.types.find((t) => t.name === nodeType);
  }

  /** An id not used anywhere in the document, like `b4` or `clip2`. */
  freshId(prefix: string): string {
    const doc = this.doc!;
    const taken = new Set<string>([
      ...doc.params.map((p) => p.id),
      ...doc.nodes.map((n) => n.id),
      ...doc.beats.map((b) => b.id),
      ...doc.beats.flatMap((b) => b.clips.map((c) => c.id)),
    ]);
    for (let n = 1; ; n++) if (!taken.has(`${prefix}${n}`)) return `${prefix}${n}`;
  }

  currentBeat() {
    return this.info?.beats.find((b) => this.frame >= b.start && this.frame < b.end);
  }

  // ------------------------------------------------------------ editing

  private requireEditable(): void {
    if (!this.editable) {
      throw JSON.stringify({
        code: 'view-only',
        message: 'This scene is open read-only.',
        hint: 'Start the editor with `npm --prefix web run dev -- <scene.json>` to edit a file.',
      } satisfies Problem);
    }
    if (this.diskInvalid) {
      throw JSON.stringify({
        code: 'file-invalid',
        message: 'The scene file on disk has an error, so editing here is paused.',
        hint: 'Fix the file (see the message on the canvas); the editor picks it up as soon as it is valid.',
      } satisfies Problem);
    }
  }

  /** Resolves once no save is in flight or queued (so the file on disk
   * holds the current document). */
  async whenSaved(): Promise<void> {
    // Not waiting on an open gesture: a drag held during an export would
    // stall it. The export then uses the last saved state.
    while (this.saving || this.saveAgain) {
      await new Promise((r) => setTimeout(r, 30));
    }
  }

  /** True while a drag or similar gesture is in progress. */
  get inGesture(): boolean {
    return this.gesture !== null;
  }

  /** Apply a transaction (object or JSON) as one undo step and save. Throws a Problem. */
  /** The frame's shape as [width, height] (16:9 without an `aspect`). */
  get aspect(): [number, number] {
    return this.doc?.aspect ?? [16, 9];
  }

  /**
   * A frame size for the scene whose shorter side is `short` pixels: 16:9
   * without an `aspect` (1280x720 for 720). Both sides even, as in the core.
   */
  frameSize(short: number): [number, number] {
    const [w, h] = this.aspect.map((v) => Math.max(1, v));
    const even = (v: number) => Math.max(2, Math.round(v / 2) * 2);
    const s = Math.max(2, short);
    return w >= h ? [even((s * w) / h), even(s)] : [even(s), even((s * h) / w)];
  }

  apply(tx: unknown): unknown {
    this.requireEditable();
    const inverse = this.engine!.apply(typeof tx === 'string' ? tx : JSON.stringify(tx));
    this.changed();
    return JSON.parse(inverse) as unknown;
  }

  /** Like `apply`, but shows a refused edit as a toast instead of throwing. */
  tryApply(tx: unknown): boolean {
    try {
      this.apply(tx);
      return true;
    } catch (err) {
      this.complain(err);
      return false;
    }
  }

  /**
   * Add an object of `type` as one undo step, as the core's catalogue starts
   * it (with any helper it needs, such as axes for a graph), its main node
   * placed at `at` (scene units; by default the middle of the frame), with
   * `props` set on it over the starter's (a picture's file), and select it.
   * Returns its id. Throws a Problem.
   */
  addNode(type: string, at?: [number, number], props?: Record<string, PropJson>): string {
    this.requireEditable();
    const engine = this.engine!;
    const [w, h] = this.frameSize(720);
    const [x, y] = at ?? engine.scenePoint(this.frame, w, h, w / 2, h / 2);
    const tx = JSON.parse(engine.addNodeTx(type, x, y)) as { ops: { op: string; node?: { id: string; props: Record<string, PropJson> } }[] };
    // Helpers come first; the object itself is the last node added.
    const node = tx.ops.filter((o) => o.op === 'addNode').pop()!.node!;
    Object.assign(node.props, props);
    const id = node.id;
    this.apply(tx);
    this.select({ kind: 'node', id });
    return id;
  }

  /** Make `path` show `value` at the current frame (see the core's edit rules). */
  setValue(path: string, value: Value): boolean {
    try {
      this.requireEditable();
      return this.tryApply(this.engine!.setValueTx(path, this.frame, JSON.stringify(value)));
    } catch (err) {
      this.complain(err);
      return false;
    }
  }

  undo(): void {
    if (!this.editable || this.diskInvalid || !this.engine?.canUndo) return;
    try {
      this.engine.undo();
      this.changed();
    } catch (err) {
      this.complain(err);
    }
  }

  redo(): void {
    if (!this.editable || this.diskInvalid || !this.engine?.canRedo) return;
    try {
      this.engine.redo();
      this.changed();
    } catch (err) {
      this.complain(err);
    }
  }

  private changed(): void {
    this.refresh();
    this.save();
  }

  // A gesture (a drag, a colour picker) is many updates but one undo step and
  // one save: each update undoes the previous update's step and applies a
  // fresh transaction. The transaction is built *before* undoing, from the
  // in-flight state, so solvers continue from where the last move left off.

  begin(): void {
    try {
      this.requireEditable();
      this.gesture = {};
    } catch (err) {
      this.complain(err);
    }
  }

  /** Returns false if the update was refused (the reason is shown once per gesture). */
  update(makeTx: () => string): boolean {
    const gesture = this.gesture;
    if (!gesture || !this.engine) return false;
    const refuse = (err: unknown) => {
      if (!gesture.complained) this.complain(err);
      gesture.complained = true;
      return false;
    };
    let tx: string;
    try {
      tx = makeTx();
    } catch (err) {
      return refuse(err);
    }
    try {
      // The first update is the gesture's undo step; every later one
      // replaces it (as undo then apply would, validated once). A refused
      // one changes nothing, so the last good step stays.
      if (gesture.tx) this.engine.amend(tx);
      else this.engine.apply(tx);
      gesture.tx = tx;
    } catch (err) {
      return refuse(err);
    }
    this.refresh();
    return true;
  }

  end(): void {
    const applied = this.gesture?.tx !== undefined;
    this.gesture = null;
    if (applied) {
      this.emit('doc'); // panels deferred their rebuilds during the gesture
      this.save();
    }
  }

  // -------------------------------------------------------------- saving

  private save(): void {
    if (!this.editable || this.diskInvalid || !this.engine) return;
    if (this.saving) {
      this.saveAgain = true;
      return;
    }
    this.saving = true;
    clearTimeout(this.retryTimer);
    const text = this.engine.toJson();
    this.own = [...this.own.slice(-7), { text, at: performance.now() }];
    this.setStatus('saving', 'saving…');
    // The host is out of reach (no answer, or the proxy's while it restarts):
    // keep the edit here and send it again, sooner when the connection is back.
    const unreachable = () => {
      if (!this.unsent) {
        toast('Lost the connection to the studio. Your edit is kept here and saved as soon as it is back.', 'error', 7000);
      }
      this.unsent = true;
      this.setStatus('error', 'not saved yet: reconnecting…');
      this.retryDelay = Math.min(15000, this.retryDelay ? this.retryDelay * 2 : 2000);
      clearTimeout(this.retryTimer);
      this.retryTimer = setTimeout(() => this.resave(), this.retryDelay);
    };
    transport
      .saveScene(this.synced, text)
      .then(async (res) => {
        if (res.status === 502 || res.status === 503 || res.status === 504) return unreachable();
        const body = (await res.json().catch(() => ({}))) as { ok?: boolean; error?: string; text?: string };
        const recovered = this.unsent;
        if (res.ok) {
          this.synced = text;
          this.stopRetrying();
          this.setStatus('live', `saved ${new Date().toLocaleTimeString()}`);
          if (recovered) toast('Connected again: your edits are saved.', 'info');
        } else if (res.status === 409 && body.text !== undefined && body.text.trimEnd() === text.trimEnd()) {
          // An earlier send of this edit landed, but its answer was lost.
          this.synced = body.text;
          this.stopRetrying();
          this.setStatus('live', `saved ${new Date().toLocaleTimeString()}`);
        } else if (res.status === 409 && body.text !== undefined) {
          this.saveAgain = false;
          this.stopRetrying();
          this.own = [];
          this.load(body.text);
          toast('The file changed on disk before your last edit was saved. Reloaded the file; your edit was not kept.', 'error');
        } else {
          this.stopRetrying();
          this.setStatus('error', 'not saved');
          toast(`Could not save: ${body.error ?? res.statusText}`, 'error');
        }
      })
      .catch(unreachable)
      .finally(() => {
        this.saving = false;
        if (this.saveAgain) {
          this.saveAgain = false;
          this.save();
        }
      });
  }

  // ---------------------------------------------------- time and selection

  seek(target: number | string): number {
    if (!this.engine || !this.info) return this.frame;
    let f: number;
    if (typeof target === 'number') f = target;
    else {
      try {
        f = this.engine.resolveFrame(target);
      } catch (err) {
        this.complain(err);
        return this.frame;
      }
    }
    this.showFrame(f);
    // A seek during playback restarts the play clock from the new frame.
    if (this.playing) {
      this.playFrom = this.frame;
      this.playStart = performance.now();
    }
    return this.frame;
  }

  /** Move to a frame without touching the play clock (used by playback). */
  private showFrame(f: number): void {
    this.frame = Math.max(0, Math.min(Math.round(f), (this.info?.totalFrames ?? 1) - 1));
    // While playing the frame is remembered when playback stops, not sixty
    // times a second (storage is written synchronously).
    if (!this.playing) this.rememberFrame();
    this.emit('frame');
  }

  /** Keep the frame for a reload of this tab. */
  private rememberFrame(): void {
    try {
      sessionStorage.setItem('sifr:frame', String(this.frame));
    } catch {
      // storage unavailable: the frame just won't survive a reload
    }
  }

  /** Where playback stops by itself (a slide's last frame), if anywhere. */
  private stopAt: number | undefined;

  /** Play from the current frame and stop on frame `last`. */
  playUntil(last: number): void {
    this.setPlaying(true);
    this.stopAt = last;
  }

  /** Where playback is at this instant, in frames (a fraction while playing),
   * for the sound to compare with its own clock (audio.ts). */
  position(): number {
    if (!this.playing || !this.info) return this.frame;
    return this.playFrom + ((performance.now() - this.playStart) / 1000) * this.info.fps;
  }

  setPlaying(on: boolean): void {
    if (!this.info) return;
    this.stopAt = undefined;
    if (on && this.frame >= this.info.totalFrames - 1) this.seek(0);
    this.playing = on;
    this.playFrom = this.frame;
    this.playStart = performance.now();
    if (!on) this.rememberFrame();
    this.emit('play');
    if (on) requestAnimationFrame(this.tick);
  }

  private tick = (now: number) => {
    if (!this.playing || !this.info) return;
    const total = this.info.totalFrames;
    let f = this.playFrom + Math.floor(((now - this.playStart) / 1000) * this.info.fps);
    if (this.stopAt !== undefined && f >= this.stopAt) {
      f = this.stopAt;
      this.stopAt = undefined;
      this.playing = false;
      if (f !== this.frame) this.showFrame(f);
      this.rememberFrame();
      this.emit('play');
      return;
    }
    if (f >= total) {
      if (this.loop) {
        this.playFrom = 0;
        this.playStart = now;
        f = 0;
      } else {
        f = total - 1;
        this.playing = false;
        this.emit('play');
      }
    }
    // Not seek(): that would restart the clock and drop the fraction of a
    // frame on every advance, so playback would run slow.
    if (f !== this.frame) this.showFrame(f);
    if (this.playing) requestAnimationFrame(this.tick);
    else this.rememberFrame();
  };

  /**
   * Select one thing. With `additive` (shift-click), a node is added to or
   * removed from the selected nodes instead; `selection` stays the last one
   * clicked, the one the inspector shows.
   */
  select(selection: Selection, additive = false): void {
    if (additive && selection?.kind === 'node') {
      const nodes = this.selection?.kind === 'node' ? [...new Set([...this.selectedNodes, this.selection.id])] : [];
      const i = nodes.indexOf(selection.id);
      if (i >= 0) nodes.splice(i, 1);
      else nodes.push(selection.id);
      this.selectedNodes = nodes;
      this.selection = nodes.length ? { kind: 'node', id: nodes[nodes.length - 1] } : null;
      this.emit('selection');
      return;
    }
    const same =
      selection === this.selection ||
      (selection && this.selection && selection.kind === this.selection.kind && selection.id === this.selection.id);
    const nodes = selection?.kind === 'node' ? [selection.id] : [];
    if (same && nodes.length === this.selectedNodes.length) return;
    this.selection = selection;
    this.selectedNodes = nodes;
    this.emit('selection');
  }

  /** Select exactly these nodes (a selection box, Select all); the last is
   * the one the inspector shows. Ids not in the document are left out. */
  selectNodes(ids: string[]): void {
    const nodes = [...new Set(ids)].filter((id) => this.doc?.nodes.some((n) => n.id === id));
    if (nodes.join(',') === this.selectedNodes.join(',') && (nodes.length > 0) === (this.selection?.kind === 'node')) return;
    this.selectedNodes = nodes;
    this.selection = nodes.length ? { kind: 'node', id: nodes[nodes.length - 1] } : null;
    this.emit('selection');
  }

  /** The selected nodes (several after shift-clicks), in click order. */
  selectedNodes: string[] = [];
}
