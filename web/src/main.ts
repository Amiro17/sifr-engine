// Sifr editor: wires the panels to the editor store, loads the scene file
// from its host, follows changes to it, and exposes `window.sifr` so people
// and AI agents driving a browser can inspect and edit the scene. A page that
// adds to the editor does it through `host` (host.ts).

import init, { check, types } from './wasm/sifr.js';
import type { Info, Problem, SceneState, TypeInfo } from './types';
import { type Mode3, type Viewpoint, Viewport } from './editor/canvas';
import { type CameraMove, WorldTools } from './editor/world';
import { Inspector } from './editor/inspector';
import { Outliner } from './editor/outliner';
import { openPicker, takeDrops } from './editor/picker';
import { mountSound } from './editor/audio';
import { carriesFiles, importFile } from './editor/files';
import { asProblem, Editor } from './editor/store';
import { Timeline } from './editor/timeline';
import { toast, typingInto } from './editor/ui';
import { type Hello, type SceneMessage, transport } from './transport';
import { type ExportEvent, type ExportReport, host, type Where } from './host';

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

await init();
const editor = new Editor(JSON.parse(types()) as TypeInfo[]);
const viewport = new Viewport(editor, $<HTMLCanvasElement>('view'));
// The world view's camera preview and axes, over the canvas.
const world = new WorldTools(editor, viewport, $('stage'));
// The audio tracks, heard while the editor plays.
const sound = mountSound(editor, transport);
new Outliner(editor, $('outliner'));
// A tile dragged out of the picker is added where it lands: not in the world
// view (the canvas does not show the frame then) or where a click only points.
const dropType = takeDrops(editor, $<HTMLCanvasElement>('view'), () => !!viewport.world || viewport.pointOnly);
new Inspector(editor, $('inspector'));
new Timeline(editor, $('timeline'));

// ------------------------------------------------------- header and overlay

const statusEl = $('status');
const modeEl = $('mode');
const pathEl = $('scene-path');
const problemBox = $('problem');

editor.on('status', () => {
  statusEl.dataset.state = editor.status.state;
  statusEl.textContent = editor.status.text;
});
editor.on('doc', () => {
  pathEl.textContent = editor.path;
  modeEl.hidden = editor.editable;
  modeEl.textContent = 'view only';
  modeEl.title = 'Start the editor with `sifr studio <scene.json>` to edit a file.';
});
editor.on('problem', () => {
  const p = editor.problem;
  problemBox.hidden = !p;
  if (!p) return;
  const line = (cls: string, text?: string) => {
    if (!text) return null;
    const div = document.createElement('div');
    div.className = cls;
    div.textContent = text;
    return div;
  };
  const head = document.createElement('div');
  const code = document.createElement('span');
  code.className = 'code';
  code.textContent = `error[${p.problem.code}] `;
  head.append(code, p.problem.message);
  problemBox.replaceChildren(
    ...[head, line('at', p.problem.at && `at: ${p.problem.at}`), line('hint', p.problem.hint), line('note', p.note)].filter(
      (x): x is HTMLDivElement => x !== null,
    ),
  );
});

// ------------------------------------------------------------- keyboard

function deleteSelection() {
  const sel = editor.selection;
  if (!sel || !editor.engine) return;
  if (sel.kind === 'node') {
    try {
      const ids = editor.selectedNodes.length > 1 ? editor.selectedNodes : [sel.id];
      editor.tryApply(editor.engine.removeNodesTx(JSON.stringify(ids)));
    } catch (err) {
      editor.complain(err);
    }
  } else if (sel.kind === 'clip') {
    // Clips placed after or with it keep their place; a camera move goes
    // as a whole, as its one bar shows it.
    const move = editor.info?.beats.flatMap((b) => b.moves ?? []).find((m) => m.clips.includes(sel.id));
    try {
      editor.tryApply(move ? editor.engine.removeClipsTx(JSON.stringify(move.clips)) : editor.engine.removeClipTx(sel.id));
    } catch (err) {
      editor.complain(err);
    }
  }
  else if (sel.kind === 'param') editor.tryApply({ op: 'removeParam', id: sel.id });
  else editor.tryApply({ op: 'removeBeat', id: sel.id });
}

function jumpBeat(dir: 1 | -1) {
  const info = editor.info;
  if (!info) return;
  const starts = info.beats.map((b) => b.start);
  const f = editor.frame;
  editor.seek(dir > 0 ? starts.find((s) => s > f) ?? info.totalFrames - 1 : [...starts].reverse().find((s) => s < f) ?? 0);
}

// ------------------------------------------------------------ presenting

/**
 * Beats as slides: each beat plays and stops on its last frame. Next
 * finishes a beat still playing, or plays the next one; previous shows
 * the earlier beat as it ends. Nothing can be edited meanwhile: keys go
 * to the presenter and an overlay takes the clicks.
 */
const presenter = {
  on: false,
  beat: 0,
  overlay: $<HTMLDivElement>('present-overlay'),
  hud: $<HTMLSpanElement>('present-hud'),
  beats() {
    return editor.info?.beats ?? [];
  },
  showHud() {
    this.hud.textContent = `${this.beat + 1} / ${this.beats().length}`;
  },
  /** Beat `i`: played from its start, or (`play` false) at its end. */
  show(i: number, play: boolean) {
    const beats = this.beats();
    if (beats.length === 0) return;
    this.beat = Math.max(0, Math.min(i, beats.length - 1));
    const b = beats[this.beat];
    editor.setPlaying(false);
    if (play) {
      editor.seek(b.start);
      editor.playUntil(b.end - 1);
    } else {
      editor.seek(b.end - 1);
    }
    this.showHud();
  },
  next() {
    const b = this.beats()[this.beat];
    if (!b) return;
    if (editor.playing || editor.frame < b.end - 1) this.show(this.beat, false);
    else if (this.beat < this.beats().length - 1) this.show(this.beat + 1, true);
  },
  prev() {
    if (this.beat > 0) this.show(this.beat - 1, false);
    else this.show(0, true);
  },
  enter() {
    if (this.on || !editor.info) return;
    this.on = true;
    editor.select(null);
    // Presenting shows the video: a world view waits until it ends.
    viewport.asideWorld(true);
    document.body.classList.add('presenting');
    this.overlay.hidden = false;
    // Full screen needs a click or key; refused, the page still presents.
    void document.documentElement.requestFullscreen?.().catch(() => undefined);
    const at = this.beats().findIndex((b) => editor.frame >= b.start && editor.frame < b.end);
    this.show(Math.max(0, at), true);
  },
  exit() {
    if (!this.on) return;
    this.on = false;
    editor.setPlaying(false);
    document.body.classList.remove('presenting');
    viewport.asideWorld(false);
    this.overlay.hidden = true;
    if (document.fullscreenElement) void document.exitFullscreen().catch(() => undefined);
  },
};
presenter.overlay.addEventListener('click', () => presenter.next());
presenter.overlay.addEventListener('contextmenu', (e) => {
  e.preventDefault();
  presenter.prev();
});
// Leaving full screen (Esc) ends the presentation.
document.addEventListener('fullscreenchange', () => {
  if (!document.fullscreenElement) presenter.exit();
});
$<HTMLButtonElement>('present').addEventListener('click', () => presenter.enter());

window.addEventListener(
  'keydown',
  (e) => {
    if (!presenter.on) return;
    // Every key belongs to the presenter: none reaches an edit.
    e.preventDefault();
    e.stopImmediatePropagation();
    if ([' ', 'ArrowRight', 'ArrowDown', 'PageDown', 'Enter'].includes(e.key)) presenter.next();
    else if (['ArrowLeft', 'ArrowUp', 'PageUp', 'Backspace'].includes(e.key)) presenter.prev();
    else if (e.key === 'Home') presenter.show(0, true);
    else if (e.key === 'End') presenter.show(presenter.beats().length - 1, false);
    else if (e.key === 'Escape') presenter.exit();
  },
  { capture: true },
);

window.addEventListener('keydown', (e) => {
  if (typingInto(e.target)) return;
  if (!e.ctrlKey && !e.metaKey && (e.key === 'p' || e.key === 'P' || e.key === 'F5')) {
    e.preventDefault();
    presenter.enter();
    return;
  }
  // Mid-gesture, undo or a seek would pull the document out from under it.
  if (editor.inGesture) {
    e.preventDefault();
    return;
  }
  const mod = e.ctrlKey || e.metaKey;
  // ← and → go back and forward five seconds, as a video player does; with
  // Shift, one frame.
  const step = e.shiftKey ? 1 : 5 * (editor.info?.fps ?? 60);
  let handled = true;
  if (mod && e.key.toLowerCase() === 'z') e.shiftKey ? editor.redo() : editor.undo();
  else if (mod && e.key.toLowerCase() === 'y') editor.redo();
  // Select everything drawn now (not where a click only points: a host's simple view).
  else if (mod && e.key.toLowerCase() === 'a' && !viewport.pointOnly) viewport.selectAll();
  else if (mod) handled = false;
  else if (e.key === ' ') editor.setPlaying(!editor.playing);
  else if (e.key === 'ArrowRight') editor.seek(editor.frame + step);
  else if (e.key === 'ArrowLeft') editor.seek(editor.frame - step);
  else if (e.key === 'Home') editor.seek(0);
  else if (e.key === 'End') editor.seek(editor.info ? editor.info.totalFrames - 1 : 0);
  else if (e.key === ']') jumpBeat(1);
  else if (e.key === '[') jumpBeat(-1);
  // In a host's simple view a click only points at things: no key deletes them.
  else if ((e.key === 'Delete' || e.key === 'Backspace') && !viewport.pointOnly) deleteSelection();
  else if (e.key === 'Escape') editor.select(null);
  else handled = false;
  if (handled) e.preventDefault();
});

// ------------------------------------------------------- scene file sync

let loaded = false;
const loadFromHost = (scene: SceneMessage) => {
  if (scene.text === undefined) {
    editor.setProblem({ code: 'io', message: `cannot read ${scene.path}: ${scene.error}` });
    editor.setStatus('error', 'scene file missing');
  } else if (loaded) editor.incoming(scene.text);
  else {
    editor.load(scene.text, { path: scene.path, editable: scene.editable === true });
    loaded = true;
    viewport.resize();
  }
};
loadFromHost(await transport.loadScene());
viewport.resize();

transport.on<SceneMessage>('scene', (msg) => {
  if (msg.text !== undefined) editor.incoming(msg.text);
  else editor.setProblem({ code: 'io', message: `cannot read ${msg.path}: ${msg.error}` });
});
// Changes made while the connection was down are not replayed: read the scene
// again, then send an edit that could not be saved while it was down.
transport.on('reconnect', () => {
  void transport
    .loadScene()
    .then(loadFromHost)
    .then(() => editor.resave());
});
// An edit still on its way: leaving now would lose it, so the browser asks first.
window.addEventListener('beforeunload', (e) => {
  if (editor.hasUnsaved && !host.leaving?.()) e.preventDefault();
});
transport.on<{ state: 'building' | 'failed'; output?: string }>('build', (msg) => {
  if (msg.state === 'building') editor.setStatus('saving', 'rebuilding engine…');
  else {
    editor.setStatus('error', 'engine build failed');
    editor.setProblem(
      { code: 'build', message: (msg.output ?? '').trim().slice(-4000) },
      'The Rust build failed; the previous engine is still running.',
    );
  }
});

// What the page adds to the editor, before the rest is wired.
await host.mount?.({ editor, viewport, sound });

// ---------------------------------------------------------- layout check

interface Finding {
  code: string;
  nodes: string[];
  frame: number;
  frames: number;
  message: string;
  hint: string;
}

const lintButton = $<HTMLButtonElement>('lint');
const lintStatus = $<HTMLSpanElement>('lint-status');
const lintList = $<HTMLDivElement>('lint-list');

/** Layout findings at the export size (1920x1080 for 16:9; see `sifr lint`). */
function lint(): Finding[] {
  if (!editor.engine) return [];
  const [w, h] = editor.frameSize(1080);
  return JSON.parse(editor.engine.lint(w, h)) as Finding[];
}

// The frame's shape: the picker shows the scene's and sets it (one undo step).
const aspectSelect = $<HTMLSelectElement>('aspect');
const showAspect = () => {
  const a = editor.doc?.aspect;
  const value = a ? `${a[0]},${a[1]}` : '';
  if (![...aspectSelect.options].some((o) => o.value === value)) {
    aspectSelect.add(new Option(`${a![0]}:${a![1]}`, value));
  }
  aspectSelect.value = value;
  aspectSelect.disabled = !editor.editable;
};
editor.on('doc', showAspect);
aspectSelect.addEventListener('change', () => {
  const v = aspectSelect.value;
  try {
    editor.apply({ op: 'setAspect', aspect: v ? v.split(',').map(Number) : null });
  } catch (err) {
    editor.complain(err);
    showAspect();
  }
});

lintButton.addEventListener('click', () => {
  if (!lintList.hidden) {
    lintList.hidden = true;
    return;
  }
  let findings: Finding[];
  try {
    findings = lint();
  } catch (err) {
    editor.complain(err);
    return;
  }
  lintStatus.textContent = findings.length ? `${findings.length} to fix` : 'all clear';
  lintList.replaceChildren(
    ...(findings.length
      ? findings.map((f) => {
          const item = document.createElement('button');
          item.type = 'button';
          item.className = 'lint-item';
          item.title = f.hint;
          item.textContent = `${f.code} · frame ${f.frame} · ${f.message}`;
          item.addEventListener('click', () => {
            editor.seek(f.frame);
            f.nodes.forEach((id, i) => editor.select({ kind: 'node', id }, i > 0));
          });
          return item;
        })
      : [Object.assign(document.createElement('div'), { className: 'muted', textContent: 'No layout problems at the end of any beat.' })]),
  );
  lintList.hidden = false;
});
editor.on('doc', () => {
  lintStatus.textContent = '';
  lintList.hidden = true;
});

// ---------------------------------------------------------------- export

const exportButton = $<HTMLButtonElement>('export');
const exportStatus = $('export-status');
const exportCancel = $<HTMLButtonElement>('export-cancel');

/** A video is being made, or no longer: Export waits, and Cancel shows. */
function exporting(on: boolean): void {
  exportButton.disabled = on;
  exportCancel.hidden = !on;
  exportCancel.disabled = false;
}
let exportWaiter: { resolve: (r: ExportReport) => void; reject: (p: Problem) => void } | undefined;

async function startExport(format?: string, size?: string, where: Where = 'auto', options: object = {}): Promise<ExportReport> {
  const fmt = format ?? $<HTMLSelectElement>('export-format').value;
  const sz =
    size ??
    (() => {
      const [w, h] = editor.frameSize(Number($<HTMLSelectElement>('export-size').value));
      return `${w}x${h}`;
    })();
  const video = host.video;
  if (where === 'browser' && !video) {
    const p: Problem = { code: 'export', message: 'This editor exports with the `sifr` command, not in the browser.', hint: 'export with `server` or `auto`' };
    editor.complain(p);
    throw p;
  }
  if (where === 'browser' && fmt !== 'mp4') {
    const p: Problem = { code: 'export', message: `The browser makes MP4 only, not ${fmt}.`, hint: 'export with `server`' };
    editor.complain(p);
    throw p;
  }
  // A page that can make an MP4 itself does; else its host writes the file.
  if (video && fmt === 'mp4' && (where === 'browser' || (where === 'auto' && video.preferred))) {
    if (exportButton.disabled) {
      const p: Problem = { code: 'busy', message: 'A video is already being made.' };
      editor.complain(p);
      throw p;
    }
    let report: ExportReport | null;
    try {
      report = await video.make(sz, where, options, {
        exporting,
        say: (text) => (exportStatus.textContent = text),
        on: onExport,
      });
    } catch (err) {
      const p = asProblem(err);
      if (p.code !== 'cancelled') editor.complain(p);
      throw p;
    }
    if (report) return report;
  }
  // Export reads the file on disk: let pending saves land first.
  const before = exportStatus.textContent;
  if (!exportButton.disabled) exportStatus.textContent = 'saving…';
  await editor.whenSaved();
  const res = await transport.startExport(fmt, sz);
  const body = (await res.json()) as { error?: string; out?: string };
  if (!res.ok) {
    // Leave a running export's progress in place.
    exportStatus.textContent = res.status === 409 ? before : '';
    const p: Problem = { code: 'export', message: body.error ?? res.statusText };
    editor.complain(p);
    throw p;
  }
  exporting(true);
  return new Promise((resolve, reject) => (exportWaiter = { resolve, reject }));
}

/** Stop the video being made. Resolves with whether one was stopped. */
async function cancelExport(): Promise<boolean> {
  if (host.video?.busy) return host.video.cancel();
  exportCancel.disabled = true;
  try {
    const res = await transport.cancelExport();
    if (res.ok) return true; // its end arrives as an `export` event, `cancelled`
    const body = (await res.json().catch(() => ({}))) as { error?: string; problem?: Problem };
    // None going on (it ended meanwhile) needs no words.
    if (res.status !== 409) editor.complain(body.problem ?? { code: 'export', message: body.error ?? res.statusText });
    return false;
  } finally {
    exportCancel.disabled = false;
  }
}

exportCancel.addEventListener('click', () => {
  void cancelExport();
});

exportButton.addEventListener('click', () => {
  startExport().catch(() => undefined);
});

const onExport = (msg: ExportEvent) => {
  // Going on, also for a page opened meanwhile: it can be stopped.
  if (msg.state === 'building' || msg.state === 'queued' || msg.state === 'rendering') exportCancel.hidden = false;
  if (msg.state === 'building') exportStatus.textContent = 'building exporter…';
  else if (msg.state === 'queued')
    exportStatus.textContent = `waiting for ${msg.ahead === 1 ? 'another export' : `${msg.ahead} other exports`}…`;
  else if (msg.state === 'rendering')
    exportStatus.textContent = msg.total ? `exporting ${Math.round((msg.done / msg.total) * 100)}%` : 'exporting…';
  else if (msg.state === 'done') {
    exporting(false);
    exportStatus.textContent = '';
    const r = msg.report;
    if (msg.url) {
      // A video with an address is offered as a download. One this page
      // made is a blob, which needs its name said.
      const link = Object.assign(document.createElement('a'), {
        href: msg.url,
        textContent: 'download',
        download: msg.url.startsWith('blob:') ? r.written : '',
      });
      exportStatus.replaceChildren(link);
    }
    toast(
      `Exported ${msg.url ? 'the video (download it beside Export)' : r.written}\n${r.frames} frames (${r.seconds.toFixed(2)} s) in ${r.elapsedSeconds.toFixed(1)} s` +
        (r.notes?.length ? `\n${r.notes.join('\n')}` : ''),
      'info',
      9000,
    );
    exportWaiter?.resolve(r);
    exportWaiter = undefined;
  } else if (msg.state === 'failed') {
    exporting(false);
    exportStatus.textContent = '';
    // Stopped on purpose is no failure to complain of.
    if (msg.problem.code === 'cancelled') toast('The export was stopped.', 'info');
    else editor.complain(msg.problem);
    exportWaiter?.reject(msg.problem);
    exportWaiter = undefined;
  }
};
transport.on<ExportEvent>('export', onExport);
// Back after a drop: an export this page waits for may have ended meanwhile
// (its end is passed on), or been cut off by a restart of its host.
transport.on<Hello>('hello', (h) => {
  if (!exportWaiter || h.export) return;
  if (h.exported) onExport(h.exported as unknown as ExportEvent); // the export event as it was sent
  else
    onExport({
      state: 'failed',
      problem: { code: 'export', message: 'The export was cut off when the studio restarted. Export again.' },
    });
});

// ----------------------------------------------------- agent interface

/** The frame pixel arguments are in: 1280x720 for 16:9, else the scene's
 * shape with its shorter side 720 (720x1280 for 9:16). */
const ref = () => editor.frameSize(720);

/**
 * Inspect and edit the scene from the console or a browser-driving agent.
 * In edit mode, every change is saved to the scene file (one undo step per
 * call). Errors are thrown as Problem objects ({code, at, message, hint}).
 */
const api = {
  get frame() {
    return editor.frame;
  },
  get selection() {
    return editor.selection;
  },
  get editable() {
    return editor.editable;
  },
  /** Timeline summary: fps, totalFrames, beats with clips. */
  info: (): Info | undefined => editor.info,
  /** Go to a frame: a number or a spec like "b2@0.5", "2.5s", "end". */
  seek: (target: number | string) => editor.seek(target),
  play: () => editor.setPlaying(true),
  pause: () => editor.setPlaying(false),
  /** Resolved scene state at a frame (default: the current one). */
  scene: (at?: number): SceneState | undefined =>
    at === undefined ? editor.scene() : editor.engine ? (JSON.parse(editor.engine.scene(at)) as SceneState) : undefined,
  /** The run of frames around a frame (default: the current one) in which
   * nothing moves, as [first, last]: all of them show the same picture. */
  still: (at: number = editor.frame): number[] => (editor.engine ? Array.from(editor.engine.still(at)) : [at, at]),
  /** The current frame as an SVG string. */
  svg: (width = ref()[0], height = ref()[1]) => editor.engine?.svg(editor.frame, width, height),
  /** The problem shown in the overlay, if any. */
  problem: (): Problem | undefined => editor.problem?.problem,
  /** The document as JSON text. */
  document: () => editor.engine?.toJson(),
  /** Validate document text without loading it. */
  check: (text: string): Problem | undefined => {
    const p = check(text);
    return p ? (JSON.parse(p) as Problem) : undefined;
  },
  types: () => editor.types,
  /** Select a node, param, clip or beat (or nothing); `add` adds a node to the selected nodes. */
  select: (kind: 'node' | 'param' | 'clip' | 'beat' | null, id?: string, add = false) =>
    editor.select(kind && id ? { kind, id } : null, add),
  /** The selected nodes (several after shift-clicks, a selection box or Select all). */
  get selectedNodes() {
    return editor.selectedNodes;
  },
  /** Select what is drawn entirely inside the box from (x0, y0) to (x1, y1)
   * in the reference frame (see `pixelFrame()`), as a drag on empty canvas
   * does; `add` keeps what is selected. Returns the selected nodes. */
  selectBox: (x0: number, y0: number, x1: number, y1: number, add = false) => {
    const inside = JSON.parse(editor.engine!.within(editor.frame, ...ref(), x0, y0, x1, y1)) as string[];
    editor.selectNodes([...(add ? editor.selectedNodes : []), ...inside]);
    return editor.selectedNodes;
  },
  /** Select every node drawn at the current frame (Ctrl+A). Returns them. */
  selectAll: () => {
    const drawn = JSON.parse(editor.engine!.bounds(editor.frame, ...ref())) as { node: string }[];
    editor.selectNodes(drawn.map((b) => b.node));
    return editor.selectedNodes;
  },
  /** Where an edit of `path` at the current frame lands. */
  editTarget: (path: string) => editor.editTarget(path),
  /** Apply a transaction ({ops}, an op, or an array of ops). Returns the inverse. */
  apply: (tx: unknown) => editor.apply(tx),
  /** Set `path` (`a`, `dot.color`) to `value` as shown at the current frame. */
  set: (path: string, value: unknown) => {
    const tx = editor.engine!.setValueTx(path, editor.frame, JSON.stringify(value));
    return api.apply(tx);
  },
  /** Drag handles of visible nodes, in a frame's pixels (see `pixelFrame()`). */
  handles: () => JSON.parse(editor.engine!.handles(editor.frame, ...ref())) as unknown,
  /** The node at (x, y) in the reference frame (see `pixelFrame()`), if any. */
  pick: (x: number, y: number) => editor.engine!.pick(editor.frame, ...ref(), x, y, 4) ?? undefined,
  /** Drag a handle to (x, y) in the reference frame (see `pixelFrame()`), as one undo step. */
  dragTo: (node: string, prop: string, x: number, y: number, lock?: string) => {
    const tx = editor.engine!.dragTx(node, prop, editor.frame, ...ref(), x, y, lock);
    return api.apply(tx);
  },
  /** Add a node of a type as its starter (helpers it needs come too), at the frame's middle or at `[x, y]` (scene units); selects it and returns its id. */
  addNode: (type: string, at?: [number, number]) => editor.addNode(type, at),
  /** Open the picker ("+ Add object"). */
  openPicker: () => openPicker(editor),
  /** Add a type as a tile dropped on the canvas at (x, y) in the page's pixels would; returns its id (none where a drop is refused). */
  dropType: (type: string, x: number, y: number) => dropType(type, x, y),
  /** Bring a picture in beside the scene and name it in `path` (`image1.src`), as one undo step; resolves with its `src`. */
  importFile: (file: Blob, path: string, name?: string) => importFile(editor, file, path, name),
  /** Remove a node and the clips that refer to it. */
  removeNode: (id: string) => api.apply(editor.engine!.removeNodeTx(id)),
  /** Remove several nodes (and their clips) as one undo step. */
  removeNodes: (ids: string[]) => api.apply(editor.engine!.removeNodesTx(JSON.stringify(ids))),
  /** Move nodes by (dx, dy) reference-frame pixels, by all their handles, as one undo step. */
  moveBy: (nodes: string[], dx: number, dy: number, lock?: string) =>
    api.apply(editor.engine!.moveByTx(JSON.stringify(nodes), editor.frame, ...ref(), dx, dy, lock)),
  /** Put nodes in a new group (nothing moves); returns the group's id. */
  group: (nodes: string[]) => {
    const tx = editor.engine!.groupTx(JSON.stringify(nodes));
    api.apply(tx);
    return (JSON.parse(tx) as { ops: { node: { id: string } }[] }).ops[0].node.id;
  },
  /** Where a point (reference-frame px) snaps to: another node's handle, or the quarter-unit grid. */
  snap: (x: number, y: number, exclude: string[] = [], tolerance = 8) =>
    Array.from(editor.engine!.snap(editor.frame, ...ref(), x, y, JSON.stringify(exclude), tolerance)),
  /** Move clip `id` to `offset` frames into its beat, `frames` long (omit to keep its length). */
  retimeClip: (id: string, offset: number, frames?: number) =>
    api.apply(editor.engine!.retimeClipTx(id, offset, frames ?? -1)),
  /** Remove a clip; clips placed after or with it keep their place. */
  removeClip: (id: string) => api.apply(editor.engine!.removeClipTx(id)),
  undo: () => editor.undo(),
  redo: () => editor.redo(),
  /** Turn the 3D view `view` to yaw and pitch (degrees) at the current frame, as one undo step. */
  orbit: (view: string, yaw: number, pitch: number) => api.apply(editor.engine!.orbitTx(view, editor.frame, yaw, pitch)),
  /** Slide a 3D view (or the view a node is in) by (dx, dy) reference-frame pixels, as one undo step. */
  pan: (view: string, dx: number, dy: number) =>
    api.apply(editor.engine!.panTx(view, editor.frame, ...ref(), dx, dy)),
  /** Zoom a 3D view (or the view a node is in) by `factor` (2 doubles its scale), as one undo step. */
  zoom: (view: string, factor: number) => api.apply(editor.engine!.zoomTx(view, editor.frame, factor)),
  /** What a plain drag in a 3D view does ("orbit", "pan" or "move"); pass one to change it. */
  mode3d: (mode?: Mode3) => {
    if (mode !== undefined) viewport.setMode(mode);
    return viewport.mode3;
  },
  /**
   * The world view: a 3D view seen from outside, the video's camera standing
   * in it. No argument reads where it looks from (null: through the camera);
   * true looks at the selection's view (or the first), a view or node id at
   * that one, false through the camera again. Never part of the document.
   */
  world: (on?: boolean | string): Viewpoint | null => {
    if (on === true) viewport.enterWorld();
    else if (typeof on === 'string') viewport.enterWorld(on);
    else if (on === false) viewport.exitWorld();
    return viewport.world ?? null;
  },
  /** Look from exactly this viewpoint (as `world()` gives it), or through the camera (null). */
  setWorld: (point: Viewpoint | null): Viewpoint | null => {
    viewport.setWorld(point);
    return viewport.world ?? null;
  },
  /** Look from one side along an axis (`+x`, `-z`, ...) at the world view's target (turning it on if need be). */
  lookFrom: (end: string): Viewpoint => world.lookFrom(end),
  /**
   * Put the video's camera where the world view looks from, as one undo
   * step: at the current frame, or as a move (`true`: over the next second
   * of the step, or `{beat, offset?, frames, ease?}`).
   */
  cameraToView: (move?: boolean | CameraMove) => world.toView(move),
  /** Present the beats as slides (true), stop (false); returns whether
   * presenting and the slide (beat index). Full screen is asked for but
   * not needed. */
  present: (on?: boolean) => {
    if (on === true) presenter.enter();
    else if (on === false) presenter.exit();
    return { presenting: presenter.on, beat: presenter.beat };
  },
  /** While presenting: finish the beat, or play the next one. */
  next: () => {
    presenter.next();
    return { presenting: presenter.on, beat: presenter.beat, frame: editor.frame };
  },
  /** While presenting: show the previous beat as it ends. */
  prev: () => {
    presenter.prev();
    return { presenting: presenter.on, beat: presenter.beat, frame: editor.frame };
  },
  /** Layout findings at the export size: off-screen, clipped, overlap, crossing, small-text, orphan. */
  lint: () => lint(),
  /** The frame's shape as [width, height]; pass one (or null for the
   * original 16:9) to set it, as one undo step. */
  aspect: (value?: [number, number] | null) => {
    if (value !== undefined) editor.apply({ op: 'setAspect', aspect: value });
    return editor.aspect;
  },
  /** The pixel frame other calls' coordinates are in: [1280, 720] for 16:9. */
  pixelFrame: () => ref(),
  /** Export a video ("mp4" | "webm" | "mov" | "gif", size like "1920x1080";
   * default the scene's shape at 1080p). Resolves with the export report,
   * `where` chooses who makes it: "server" (the host, which writes it next
   * to the scene file), "browser" (this page, where it can: `host.video`), or
   * "auto". */
  export: (format = 'mp4', size?: string, where: Where = 'auto', options: object = {}) => startExport(format, size, where, options),
  /** Stop the video being made, as the Cancel beside Export does.
   * Resolves with whether one was stopped; the export's own promise then
   * rejects with a Problem of code `cancelled`. */
  cancelExport: () => cancelExport(),
  /** The audio tracks as heard: `on` (some track loaded and not muted),
   * `muted`, the tracks `playing`, and each track's `status` (loading, ready,
   * missing, failed). */
  audio: () => sound?.state() ?? { on: false, muted: false, playing: [], tracks: [] },
  /** Read or set the mute (remembered on this device). */
  mute: (on?: boolean): boolean => {
    if (on !== undefined) sound?.setMuted(on);
    return sound?.muted ?? false;
  },
};
// A file dropped where none is taken would open in place of the editor:
// only a file prop's row takes one (files.ts).
for (const type of ['dragover', 'drop'] as const) {
  window.addEventListener(type, (e) => {
    if (!carriesFiles(e) || e.defaultPrevented) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'none';
  });
}

// The engine throws Problem JSON strings, both when it builds an edit and
// when it applies one: every call rethrows them as Problem objects.
for (const [name, desc] of Object.entries(Object.getOwnPropertyDescriptors(api))) {
  const fn: unknown = desc.value;
  if (typeof fn !== 'function') continue;
  Object.defineProperty(api, name, {
    ...desc,
    value: (...args: unknown[]): unknown => {
      try {
        const out: unknown = fn(...args);
        return out instanceof Promise
          ? out.catch((err: unknown) => {
              throw asProblem(err);
            })
          : out;
      } catch (err) {
        throw asProblem(err);
      }
    },
  });
}
(window as unknown as { sifr: typeof api }).sifr = api;
