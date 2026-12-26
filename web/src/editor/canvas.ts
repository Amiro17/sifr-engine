// The canvas: draws the display list, then an overlay (selection outline and
// drag handles), and turns pointer input into selection and drag gestures.
// Picking and drag solving happen in the core; this file only converts
// pointer positions from CSS pixels to canvas pixels.

import { Renderer } from '../renderer';
import type { DisplayList, HandleInfo, NodeBounds } from '../types';
import { Engine } from '../wasm/sifr.js';
import { asProblem, type Editor } from './store';
import { glyph } from './ui';

/**
 * Where the world view looks from: a 3D view seen from outside, with the
 * video's camera standing in it (the core's `world.rs`). It lives in the
 * engine and this page only, never in the document.
 */
export interface Viewpoint {
  view: string;
  yaw: number;
  pitch: number;
  target: [number, number, number];
  distance: number;
  scale: number;
}

/** What changed for those who follow the canvas: the viewpoint, or where the canvas sits. */
export type ViewportChange = 'world' | 'layout';

const HANDLE_RADIUS = 6; // CSS px
const PICK_TOLERANCE = 5; // CSS px
const DRAG_THRESHOLD = 3; // CSS px
const SNAP_TOLERANCE = 7; // CSS px
const ORBIT_SPEED = 0.4; // degrees per CSS px
const ZOOM_SPEED = 0.0015; // per wheel pixel
const ZOOM_IDLE = 350; // ms without wheel events that ends a zoom

/** What dragging in a 3D view does. */
export type Mode3 = 'orbit' | 'pan' | 'move';
export const MODES3: Mode3[] = ['orbit', 'pan', 'move'];

/** The plane without each axis: pressing an axis key again moves in it. */
const PLANE: Record<string, string> = { x: 'yz', y: 'xz', z: 'xy' };

const LOCK_TEXT: Record<string, string> = {
  view: 'with the screen',
  x: 'along x',
  y: 'along y',
  z: 'along z',
  yz: 'in the yz plane',
  xz: 'in the xz plane',
  xy: 'in the xy plane',
};

/**
 * A drag: one handle (grabbed on the handle), or every movable handle of
 * the selected nodes (grabbed by a body), moved by the pointer's travel.
 * Targets are absolute, so each update replaces the last one.
 */
interface Drag {
  handles: HandleInfo[];
  /** The handle that snaps; the others keep their distance to it. */
  lead: HandleInfo;
  press: Press;
  started: boolean;
  failed: boolean;
}

/**
 * Where a drag was pressed: the pointer's place on the page, and how wide
 * the canvas was (in its own px). A drag goes by how far the pointer has
 * travelled since, not by where it is on the canvas: the canvas can move
 * or change size under a still pointer (a press that selects something
 * brings the inspector in), and the object must not jump with it.
 */
interface Press {
  client: [number, number];
  width: number;
}

/** The pointer's travel since a press, in canvas px as the canvas is now;
 * `scale`: how much the canvas has grown since (handle positions measured
 * at the press are multiplied by it). */
interface Travel {
  dx: number;
  dy: number;
  scale: number;
}

/**
 * A drag in a 3D view: turning its camera, sliding it (pan), or moving 3D
 * handles. Every update is computed from the gesture's start (the angles,
 * the target, where the handles began), so each replaces the last.
 */
/** A selection box drawn from a press on empty canvas (canvas pixels):
 * `base` is what was selected before it, kept when it adds (Shift, Ctrl). */
interface Box {
  from: [number, number];
  to: [number, number];
  base: string[];
  started: boolean;
}

interface Drag3 {
  kind: Mode3;
  view: string;
  press: Press;
  /** The pointer's travel at its latest position. */
  moved: Travel;
  /** Alt held: no snapping. */
  free: boolean;
  started: boolean;
  failed: boolean;
  yaw: number;
  pitch: number;
  target: number[];
  /** For a move: the lead handle first; 3D ones carry where they began. */
  handles: HandleInfo[];
  /** For a move: view, x, y, z, yz, xz or xy. */
  lock: string;
  /** A Shift-press: if the pointer never travels, it adds this node to the selection. */
  addOnClick?: string;
  /** A press on empty space in the world: if the pointer never travels, it clears the selection. */
  clearOnClick?: boolean;
  /** In the world view: the viewpoint at the press, which an orbit or a
   * pan turns or slides (the document is not edited). */
  world?: string;
  /** A camera handle (`eye` or `target`) grabbed by itself: the camera
   * keeps looking at its target, or keeps its place. */
  aim?: boolean;
}

/** A burst of wheel events zooming one 3D view: one undo step. */
interface Zoom {
  view: string;
  scale: number;
  factor: number;
  timer: number;
  failed: boolean;
}

export class Viewport {
  private ctx: CanvasRenderingContext2D;
  private renderer = new Renderer();
  private drag?: Drag;
  private drag3?: Drag3;
  private box?: Box;
  private zoom?: Zoom;
  private hover?: string;
  /**
   * What the canvas shows now: the picture (the document's revision, the
   * still run of frames it holds for, its size) and the overlay drawn on
   * it. A render that would show the same again does nothing; one that
   * changes only the overlay redraws the kept display list.
   */
  private shown?: {
    revision: number;
    first: number;
    last: number;
    width: number;
    height: number;
    world: string;
    list: DisplayList;
    overlay: string;
  };
  /** Handles and bounds of the picture shown, fetched when first needed. */
  private kept: { handles?: HandleInfo[]; bounds?: NodeBounds[] } = {};
  /** The scene's 3D views, by the nodes they were worked out from. */
  private views3 = { doc: undefined as unknown, nodes: '', ids: [] as string[] };
  private aspectShown = '';
  /** The world view's viewpoint as the engine holds it (JSON), while the
   * canvas looks into a 3D view from outside. */
  private worldText?: string;
  private worldPoint?: Viewpoint;
  /** The viewpoint put aside while presenting (the video shows), put back after. */
  private worldAside?: string;
  private followers = new Set<(change: ViewportChange) => void>();
  private pointing = false;
  /** The Camera and World buttons, in the mode bar. */
  private lookButtons = new Map<'camera' | 'world', HTMLButtonElement>();
  /** The selection's colour (as "r, g, b") and the handles', from the page's
   * CSS (`--select-rgb`, `--handle` on the canvas), read on resize. */
  private chrome = { select: '88, 196, 221', handle: '#58c4dd' };
  /** What a plain drag in a 3D view does; Shift pans and Ctrl moves while held. */
  private mode: Mode3 = 'orbit';
  private held = { shift: false, ctrl: false };
  /** The 3D drag modes, in the header; shown when the scene has a 3D view. */
  private bar: HTMLElement;
  private barButtons = new Map<Mode3, HTMLButtonElement>();
  /** What a 3D drag is doing, over the canvas while it lasts. */
  private hint: HTMLElement;

  constructor(
    private editor: Editor,
    private canvas: HTMLCanvasElement,
  ) {
    this.ctx = canvas.getContext('2d')!;
    // A viewpoint whose view was removed (or a file reloaded without it) is
    // dropped by the engine: follow it before drawing.
    editor.on('doc', () => this.syncWorld());
    for (const topic of ['doc', 'frame', 'selection'] as const) editor.on(topic, () => this.render());
    editor.on('doc', () => this.showBar());
    // The canvas changes size with the frame's shape, not with every edit
    // (measuring it forces a layout).
    editor.on('doc', () => {
      const aspect = this.editor.aspect.join(':');
      if (aspect !== this.aspectShown) this.resize();
    });
    new ResizeObserver(() => this.resize()).observe(canvas);
    if (canvas.parentElement) new ResizeObserver(() => this.resize()).observe(canvas.parentElement);
    window.addEventListener('resize', () => this.resize());
    canvas.addEventListener('pointerdown', (e) => this.down(e));
    canvas.addEventListener('pointermove', (e) => this.move(e));
    canvas.addEventListener('pointerup', (e) => this.up(e));
    canvas.addEventListener('pointercancel', (e) => {
      if (this.box) this.up(e);
    });
    canvas.addEventListener('pointercancel', (e) => this.up(e));
    canvas.addEventListener('pointerleave', () => {
      if (!this.drag && !this.drag3 && this.hover) {
        this.hover = undefined;
        this.render();
      }
    });
    canvas.addEventListener('wheel', (e) => this.wheel(e), { passive: false });
    // Capture phase: axis keys during a move are the canvas's, even with
    // Ctrl held (Ctrl+Z would otherwise undo mid-drag).
    window.addEventListener('keydown', (e) => this.key(e), true);
    window.addEventListener('keyup', (e) => this.modifiers(e));
    // A press anywhere (the timeline, a panel) ends a zoom burst first, so
    // its timer cannot end the next gesture.
    window.addEventListener('pointerdown', () => this.endZoom(), true);
    window.addEventListener('blur', () => {
      this.held = { shift: false, ctrl: false };
      // A drag whose pointerup went elsewhere ends here, so it does not keep
      // the keyboard.
      if (this.drag3?.started && !this.drag3.world) this.editor.end();
      this.drag3 = undefined;
      if (this.box) {
        this.box = undefined;
        this.render();
      }
      this.endZoom();
      this.showBar();
    });

    this.bar = document.getElementById('mode3d') ?? document.createElement('span');
    this.bar.hidden = true;
    // A button of the bar: its icon, its word, and what it does (the
    // studio shows the word and the hint beside it; the dev editor the word,
    // the hint as its tooltip).
    const barButton = (icon: string, word: string, hint: string) => {
      const b = document.createElement('button');
      b.type = 'button';
      b.title = `${word}: ${hint}`;
      b.setAttribute('aria-label', word);
      const tip = Object.assign(document.createElement('span'), { className: 'mode3d-tip' });
      tip.append(
        Object.assign(document.createElement('span'), { className: 'mode3d-word', textContent: word }),
        Object.assign(document.createElement('span'), { className: 'mode3d-hint', textContent: hint }),
      );
      b.append(glyph(icon), tip);
      return b;
    };
    // What the canvas looks through: the video's camera, or the world from
    // outside with the camera standing in it.
    const looks = {
      camera: ['camera', 'Camera', 'the frame as the video shows it'],
      world: ['world', 'World', 'the 3D view from outside, its camera standing in it (the video is unchanged)'],
    } as const;
    const lookGroup = Object.assign(document.createElement('span'), { className: 'mode3d-group mode3d-looks' });
    lookGroup.setAttribute('role', 'group');
    lookGroup.setAttribute('aria-label', 'Look through');
    for (const look of ['camera', 'world'] as const) {
      const [lookIcon, lookWord, lookHint] = looks[look];
      const b = barButton(lookIcon, lookWord, lookHint);
      b.classList.add('look', `look-${look}`);
      b.addEventListener('click', () => {
        try {
          if (look === 'world') this.enterWorld();
          else this.exitWorld();
        } catch (err) {
          this.editor.complain(err);
        }
      });
      this.lookButtons.set(look, b);
      lookGroup.append(b);
    }
    this.bar.append(lookGroup, Object.assign(document.createElement('span'), { className: 'mode3d-sep' }));
    const modeGroup = Object.assign(document.createElement('span'), { className: 'mode3d-group mode3d-modes' });
    modeGroup.setAttribute('role', 'group');
    modeGroup.setAttribute('aria-label', 'A drag in 3D');
    modeGroup.append(
      Object.assign(document.createElement('span'), {
        className: 'mode3d-label muted',
        textContent: '3D drag',
        title: 'What dragging in a 3D view does. Hold Shift to pan, Ctrl to move; the wheel zooms.',
      }),
    );
    const modes: Record<Mode3, [string, string]> = {
      orbit: ['orbit', 'dragging turns the camera around its target'],
      pan: ['pan', 'dragging slides the camera (or hold Shift)'],
      move: ['move', 'dragging moves the object; X, Y, Z lock an axis (or hold Ctrl)'],
    };
    for (const m of MODES3) {
      const b = barButton(modes[m][0], m[0].toUpperCase() + m.slice(1), modes[m][1]);
      b.addEventListener('click', () => this.setMode(m));
      this.barButtons.set(m, b);
      modeGroup.append(b);
    }
    modeGroup.append(
      Object.assign(document.createElement('span'), {
        className: 'mode3d-keys muted',
        textContent: 'Shift pan · Ctrl move · wheel zoom',
      }),
    );
    this.bar.append(modeGroup);
    this.hint = Object.assign(document.createElement('div'), { className: 'drag-hint' });
    this.hint.hidden = true;
    canvas.parentElement?.append(this.hint);
  }

  private get dpr(): number {
    return this.canvas.width / Math.max(1, this.canvas.getBoundingClientRect().width);
  }

  /** What a plain drag in a 3D view does. */
  get mode3(): Mode3 {
    return this.mode;
  }

  setMode(mode: Mode3): void {
    if (!MODES3.includes(mode)) throw new Error(`unknown mode ${String(mode)}`);
    this.mode = mode;
    this.showBar();
  }

  /** A click only selects (to point at something); nothing is dragged,
   * and the canvas shows the video. A host's simple view sets it. */
  get pointOnly(): boolean {
    return this.pointing;
  }

  set pointOnly(on: boolean) {
    this.pointing = on;
    if (on && this.worldText) this.setWorld(null);
    this.showBar();
    this.tell('world');
  }

  // ------------------------------------------------------------ the world view

  /** Where the world view looks from, while the canvas shows one. */
  get world(): Viewpoint | undefined {
    return this.worldPoint;
  }

  /** The same, as the engine takes it (JSON). */
  get worldJson(): string | undefined {
    return this.worldText;
  }

  /** Follow the viewpoint and where the canvas sits. */
  follow(fn: (change: ViewportChange) => void): void {
    this.followers.add(fn);
  }

  private tell(change: ViewportChange): void {
    for (const fn of this.followers) fn(change);
  }

  /** The scene's 3D views, in document order. */
  views(): string[] {
    const engine = this.editor.engine;
    const doc = this.editor.doc;
    if (doc === this.views3.doc) return this.views3.ids;
    const nodes = doc?.nodes ?? [];
    // Asked of the engine only when the nodes or their types change.
    const key = nodes.map((n) => `${n.id}:${n.type}`).join(',');
    if (key !== this.views3.nodes) {
      const ids = engine ? nodes.filter((n) => engine.orbitTarget(n.id) === n.id).map((n) => n.id) : [];
      this.views3 = { doc, nodes: key, ids };
    } else this.views3.doc = doc;
    return this.views3.ids;
  }

  /** The 3D view the selection is in, or else the first. */
  currentView(): string | undefined {
    const sel = this.editor.selection;
    return (sel?.kind === 'node' ? this.viewOf(sel.id) : undefined) ?? this.views()[0];
  }

  /**
   * Look from `point` (a viewpoint, or its JSON), or back through the
   * video's camera (`null`). The engine checks it; a Problem is thrown.
   * Nothing in the document changes, and there is nothing to undo.
   */
  setWorld(point: string | Viewpoint | null): void {
    const engine = this.editor.engine;
    if (!engine) return;
    engine.setWorld(point === null ? undefined : typeof point === 'string' ? point : JSON.stringify(point));
    this.worldAside = undefined;
    this.syncWorld(true);
  }

  /** Look at `view` (a 3D view, or a node in one; by default the selection's
   * or the first) from outside, framing its camera; returns the viewpoint.
   * Already looking at that view, nothing changes. */
  enterWorld(view?: string): Viewpoint {
    const engine = this.editor.engine;
    const v = view ?? this.currentView();
    if (!engine || !v) {
      throw { code: 'not-found', message: 'the scene has no 3D view to look at', hint: 'add a view3d and put things in it' };
    }
    const now = this.worldPoint;
    if (now && (now.view === v || this.viewOf(v) === now.view)) return now;
    const { width, height } = this.canvas;
    this.setWorld(engine.worldStart(v, this.editor.frame, width, height));
    return this.worldPoint!;
  }

  /** Look through the video's camera again. */
  exitWorld(): void {
    if (this.worldText) this.setWorld(null);
  }

  /** Put the world view aside (presenting shows the video), or back. */
  asideWorld(on: boolean): void {
    if (on) {
      if (!this.worldText) return;
      const kept = this.worldText;
      this.setWorld(null);
      this.worldAside = kept;
      return;
    }
    const kept = this.worldAside;
    this.worldAside = undefined;
    if (!kept) return;
    try {
      this.setWorld(kept);
    } catch {
      // its view went meanwhile: the camera it is
    }
  }

  /** Read the viewpoint back from the engine; draw and tell if it changed. */
  private syncWorld(force = false): void {
    const now = this.editor.engine?.world() ?? undefined;
    if (now === this.worldText && !force) return;
    const changed = now !== this.worldText;
    this.worldText = now;
    this.worldPoint = now ? (JSON.parse(now) as Viewpoint) : undefined;
    if (!changed) return;
    this.render();
    this.showBar();
    this.tell('world');
  }

  /** Where the canvas sits in the stage (CSS px), for what floats over it. */
  canvasBox(): { left: number; top: number; width: number; height: number } {
    const c = this.canvas;
    return { left: c.offsetLeft, top: c.offsetTop, width: c.offsetWidth, height: c.offsetHeight };
  }

  resize(): void {
    const css = getComputedStyle(this.canvas);
    this.chrome = {
      select: css.getPropertyValue('--select-rgb').trim() || '88, 196, 221',
      handle: css.getPropertyValue('--handle').trim() || '#58c4dd',
    };
    // The canvas takes the frame's shape, as large as the stage allows.
    const [aw, ah] = this.editor.aspect;
    this.aspectShown = `${aw}:${ah}`;
    const stage = this.canvas.parentElement;
    if (stage) {
      const box = stage.getBoundingClientRect();
      const style = getComputedStyle(stage);
      const room = [
        box.width - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight),
        box.height - parseFloat(style.paddingTop) - parseFloat(style.paddingBottom),
      ];
      // A stage starved of height (a small window) still shows the frame
      // at a usable width.
      const cssW = Math.max(16, Math.min(room[0], Math.max((room[1] * aw) / ah, Math.min(room[0], 240))));
      const width = `${Math.floor(cssW)}px`;
      const height = `${Math.floor((cssW * ah) / aw)}px`;
      if (this.canvas.style.width !== width || this.canvas.style.height !== height) {
        this.canvas.style.width = width;
        this.canvas.style.height = height;
      }
    }
    const rect = this.canvas.getBoundingClientRect();
    const w = Math.max(16, Math.round(rect.width * (window.devicePixelRatio || 1)));
    const h = Math.max(9, Math.round((w * ah) / aw));
    if (this.canvas.width !== w || this.canvas.height !== h) {
      this.canvas.width = w;
      this.canvas.height = h;
      this.shown = undefined;
      this.render();
    }
    this.placeHint();
    this.tell('layout');
  }

  render(): void {
    const { engine } = this.editor;
    if (!engine || !this.editor.info) return;
    const { width, height } = this.canvas;
    const frame = this.editor.frame;
    const revision = this.editor.revision;
    const world = this.worldText ?? '';
    const overlay = this.overlayKey();
    let shown = this.shown;
    const same =
      shown !== undefined &&
      shown.revision === revision &&
      shown.world === world &&
      shown.width === width &&
      shown.height === height &&
      shown.first <= frame &&
      frame <= shown.last;
    // The frame draws what is shown, so a frame that failed before is past.
    if (same && this.editor.problem?.problem.code === 'eval') this.editor.setProblem(undefined);
    // The same picture under the same overlay: it is on the canvas already
    // (a hold while playing, a second event for one change).
    if (same && shown!.overlay === overlay) return;
    if (!same) {
      try {
        const list = JSON.parse(engine.displayList(frame, width, height)) as DisplayList;
        const [first, last] = this.editor.still();
        shown = { revision, first, last, width, height, world, list, overlay };
        this.kept = {};
        if (this.editor.problem?.problem.code === 'eval') this.editor.setProblem(undefined);
      } catch (err) {
        // One frame can fail on its own (say sqrt of a negative): report it
        // and keep the last good image.
        this.editor.setProblem(asProblem(err), `Frame ${frame} could not be evaluated.`);
        return;
      }
    }
    this.shown = shown;
    shown!.overlay = overlay;
    this.renderer.images = this.editor.images;
    this.renderer.draw(this.ctx, shown!.list);
    this.overlay();
  }

  /** What the overlay depends on, besides the picture under it. */
  private overlayKey(): string {
    const sel = this.editor.selection;
    const box = this.box?.started ? [...this.box.from, ...this.box.to].map(Math.round).join(',') : '';
    return [
      this.editor.selectedNodes.join(','),
      box,
      this.hover ?? '',
      sel ? `${sel.kind}:${sel.id}` : '',
      this.pointOnly,
      this.editor.editable,
      this.editor.images.size,
    ].join('|');
  }

  /** The drag handles of the picture shown (fetched once per picture). */
  private get handles(): HandleInfo[] {
    const { engine } = this.editor;
    if (!engine) return [];
    if (!this.kept.handles) {
      const { width, height } = this.canvas;
      try {
        this.kept.handles = JSON.parse(engine.handles(this.editor.frame, width, height)) as HandleInfo[];
      } catch {
        return [];
      }
    }
    return this.kept.handles;
  }

  /** The bounds of what the picture shown draws (fetched once per picture). */
  private get bounds(): NodeBounds[] {
    const { engine } = this.editor;
    if (!engine) return [];
    if (!this.kept.bounds) {
      const { width, height } = this.canvas;
      try {
        this.kept.bounds = JSON.parse(engine.bounds(this.editor.frame, width, height)) as NodeBounds[];
      } catch {
        return [];
      }
    }
    return this.kept.bounds;
  }

  private overlay(): void {
    const { engine, selection } = this.editor;
    if (!engine) return;
    const ctx = this.ctx;
    const dpr = this.dpr;
    const chosen = this.editor.selectedNodes;
    const ids = [...chosen, this.hover].filter(Boolean) as string[];
    const box = this.box?.started ? this.box : undefined;
    if (ids.length === 0 && !box) return;
    const bounds = this.bounds;
    ctx.save();
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    // The selection box being drawn: a faint wash with a fine edge.
    if (box) {
      const x = Math.min(box.from[0], box.to[0]);
      const y = Math.min(box.from[1], box.to[1]);
      const w = Math.abs(box.to[0] - box.from[0]);
      const h = Math.abs(box.to[1] - box.from[1]);
      ctx.fillStyle = `rgba(${this.chrome.select}, 0.08)`;
      ctx.fillRect(x, y, w, h);
      ctx.lineWidth = 1 * dpr;
      ctx.strokeStyle = `rgba(${this.chrome.select}, 0.7)`;
      ctx.strokeRect(x + 0.5, y + 0.5, w, h);
    }
    for (const id of ids) {
      // A group has no drawing of its own: outline its members together.
      const parts = bounds.filter((x) => x.node === id || this.within(x.node, id));
      if (parts.length === 0) continue;
      const x0 = Math.min(...parts.map((p) => p.rect.x));
      const y0 = Math.min(...parts.map((p) => p.rect.y));
      const x1 = Math.max(...parts.map((p) => p.rect.x + p.rect.w));
      const y1 = Math.max(...parts.map((p) => p.rect.y + p.rect.h));
      const b = { rect: { x: x0, y: y0, w: x1 - x0, h: y1 - y0 } };
      const selected = chosen.includes(id);
      const pad = 6 * dpr;
      ctx.setLineDash(selected ? [6 * dpr, 4 * dpr] : []);
      ctx.lineWidth = 1.5 * dpr;
      ctx.strokeStyle = `rgba(${this.chrome.select}, ${selected ? 0.95 : 0.45})`;
      ctx.strokeRect(b.rect.x - pad, b.rect.y - pad, b.rect.w + 2 * pad, b.rect.h + 2 * pad);
    }
    ctx.setLineDash([]);
    // Handles are for dragging: none when a click only points.
    if (selection?.kind === 'node' && !this.pointOnly) {
      for (const handle of this.handles.filter((h) => h.node === selection.id)) {
        ctx.beginPath();
        ctx.arc(handle.pos[0], handle.pos[1], HANDLE_RADIUS * dpr, 0, Math.PI * 2);
        ctx.fillStyle = this.editor.editable ? this.chrome.handle : '#6b7280';
        ctx.fill();
        ctx.lineWidth = 2 * dpr;
        ctx.strokeStyle = '#0d0e11';
        ctx.stroke();
        if (handle.expression) {
          ctx.font = `${11 * dpr}px system-ui, sans-serif`;
          ctx.fillStyle = '#c9ced8';
          ctx.textAlign = 'left';
          ctx.textBaseline = 'middle';
          ctx.fillText('ƒ', handle.pos[0] + 9 * dpr, handle.pos[1] - 9 * dpr);
        }
      }
    }
    ctx.restore();
  }

  /** Whether node `id` is inside group `group` (at any depth). */
  private within(id: string, group: string): boolean {
    const parents = this.parents();
    let at: string | undefined = id;
    for (let depth = 0; at !== undefined && depth < 64; depth++) {
      const parent = parents.get(at);
      if (parent === undefined) return false;
      if (parent === group) return true;
      at = parent;
    }
    return false;
  }

  /** Each node's group, by id; worked out once per document. */
  private parentsOf?: { doc: unknown; map: Map<string, string> };
  private parents(): Map<string, string> {
    const doc = this.editor.doc;
    if (!this.parentsOf || this.parentsOf.doc !== doc) {
      const map = new Map<string, string>();
      for (const n of doc?.nodes ?? []) if (typeof n.props.group === 'string') map.set(n.id, n.props.group);
      this.parentsOf = { doc, map };
    }
    return this.parentsOf.map;
  }

  private point(e: { clientX: number; clientY: number }): [number, number] {
    const rect = this.canvas.getBoundingClientRect();
    const scale = this.canvas.width / rect.width;
    return [(e.clientX - rect.left) * scale, (e.clientY - rect.top) * scale];
  }

  private press(e: { clientX: number; clientY: number }): Press {
    return { client: [e.clientX, e.clientY], width: this.canvas.width };
  }

  private travel(e: { clientX: number; clientY: number }, press: Press): Travel {
    const px = this.canvas.width / Math.max(1, this.canvas.getBoundingClientRect().width);
    return {
      dx: (e.clientX - press.client[0]) * px,
      dy: (e.clientY - press.client[1]) * px,
      scale: this.canvas.width / Math.max(1, press.width),
    };
  }

  private pickAt(p: [number, number]): string | undefined {
    const { engine } = this.editor;
    if (!engine) return undefined;
    const { width, height } = this.canvas;
    try {
      return engine.pick(this.editor.frame, width, height, p[0], p[1], PICK_TOLERANCE * this.dpr) ?? undefined;
    } catch {
      return undefined;
    }
  }

  /** The 3D view a node is (or is drawn in), if any. */
  private viewOf(node: string | undefined): string | undefined {
    if (!node || !this.editor.engine) return undefined;
    return this.editor.engine.orbitTarget(node) ?? undefined;
  }

  /** What a plain drag in a 3D view does now: Shift pans and Ctrl moves while held. */
  private effectiveMode(): Mode3 {
    return this.held.shift ? 'pan' : this.held.ctrl ? 'move' : this.mode;
  }

  private down(e: PointerEvent): void {
    if (e.button !== 0 || !this.editor.engine) return;
    this.endZoom();
    this.modifiers(e);
    const p = this.point(e);
    const dpr = this.dpr;
    const sel = this.editor.selection;
    // A handle of the selected node wins over whatever is underneath.
    const onHandle = this.handles.find(
      (h) => sel?.kind === 'node' && h.node === sel.id && Math.hypot(h.pos[0] - p[0], h.pos[1] - p[1]) <= (HANDLE_RADIUS + 3) * dpr,
    );
    const node = onHandle?.node ?? this.pickAt(p);
    // The 3D view under the pointer: a 3D handle's, or the picked node's.
    const view = onHandle ? onHandle.view : this.viewOf(node);
    if (e.shiftKey && node && (!onHandle || view)) {
      // Shift-drag in a 3D view pans it (even from a handle); a Shift-click
      // still adds to the selection.
      if (view && (this.editor.editable || this.worldText) && !this.pointOnly) {
        this.drag3 = this.start3('pan', view, [], e);
        this.drag3.addOnClick = node;
        this.capture(e);
        return;
      }
      this.editor.select({ kind: 'node', id: node }, true);
      return;
    }
    // In the world view, a press on empty space turns it (or, with Shift or
    // in the Pan mode, slides it); a click there clears the selection. With
    // Ctrl, or in the Move mode, it draws a selection box as in the frame.
    const world = this.worldPoint;
    if (!node && world && !this.pointOnly) {
      const kind = this.effectiveMode();
      if (kind !== 'move') {
        this.drag3 = this.start3(kind, world.view, [], e);
        this.drag3.clearOnClick = true;
        this.capture(e);
        return;
      }
    }
    // A press on empty canvas draws a selection box: what ends up entirely
    // inside it is selected (with Shift or Ctrl, added to the selection). Not
    // where a click only points (a host's simple view).
    if (!node && !this.pointOnly) {
      const add = e.shiftKey || e.ctrlKey || e.metaKey;
      if (!add) this.editor.select(null);
      this.box = { from: p, to: p, base: add ? [...this.editor.selectedNodes] : [], started: false };
      this.capture(e);
      return;
    }
    // Ctrl-click (Cmd on a Mac) adds a node to the selection or takes it out,
    // as Shift-click does; in a 3D view Ctrl moves instead.
    if ((e.ctrlKey || e.metaKey) && node && !view && !onHandle && !this.pointOnly) {
      this.editor.select({ kind: 'node', id: node }, true);
      return;
    }
    // Pressing on a node that is already among several selected, or inside
    // a selected group, keeps the selection, so they move together.
    const chosen = this.editor.selectedNodes;
    const keep =
      node !== undefined &&
      !onHandle &&
      ((chosen.length > 1 && chosen.includes(node)) || chosen.some((g) => this.within(node, g)));
    if (!keep) this.editor.select(node ? { kind: 'node', id: node } : null);
    if (!node || this.pointOnly) return;
    const kind = e.ctrlKey || e.metaKey ? 'move' : this.mode;
    // Turning or sliding the world view edits nothing: a view-only editor
    // does it too.
    const looking = world !== undefined && view !== undefined && !onHandle && kind !== 'move';
    if (!this.editor.editable && !looking) return;
    // A 3D point's handle moves it in 3D. The camera's own handles in the
    // world view keep it aimed: `eye` moves it looking at its target,
    // `target` turns it where it stands.
    if (onHandle?.view) {
      this.drag3 = this.start3('move', onHandle.view, [onHandle], e);
      this.drag3.aim = world !== undefined && onHandle.node === world.view && (onHandle.prop === 'eye' || onHandle.prop === 'target');
      this.capture(e);
      return;
    }
    // Dragging anything else in a 3D view turns, slides or moves in it.
    if (view) {
      let handles: HandleInfo[] = [];
      if (kind === 'move') {
        handles = this.bodyHandles();
        const lead = handles.find((h) => h.node === node) ?? handles[0];
        if (!lead) {
          this.editor.complain({
            code: 'not-draggable',
            message: `\`${node}\` has nothing to move`,
            hint: 'its position is set by an expression of several params, or by another node',
          });
          return;
        }
        handles = [lead, ...handles.filter((h) => h !== lead)];
      }
      this.drag3 = this.start3(kind, view, handles, e);
      this.capture(e);
      return;
    }
    let handles: HandleInfo[];
    if (onHandle) {
      handles = [onHandle];
    } else {
      // By the body: every handle of every selected node, so a line moves
      // both its ends and a group moves its members.
      handles = this.bodyHandles();
    }
    const lead = handles.find((h) => h.node === node) ?? handles[0];
    if (!lead) return;
    this.drag = { handles, lead, press: this.press(e), started: false, failed: false };
    this.capture(e);
  }

  /** Every handle that moves when the selected nodes are dragged by their bodies. */
  private bodyHandles(): HandleInfo[] {
    const { width, height } = this.canvas;
    try {
      return JSON.parse(
        this.editor.engine!.movableHandles(JSON.stringify(this.editor.selectedNodes), this.editor.frame, width, height),
      ) as HandleInfo[];
    } catch {
      return [];
    }
  }

  private start3(kind: Mode3, view: string, handles: HandleInfo[], e: PointerEvent): Drag3 {
    // In the world view, turning and sliding move the viewpoint, not the
    // video's camera.
    const world = this.worldPoint;
    const props: Record<string, unknown> =
      world && kind !== 'move'
        ? { yaw: world.yaw, pitch: world.pitch, target: world.target }
        : (this.editor.scene()?.nodes.find((n) => n.id === view)?.props ?? {});
    const num = (v: unknown, fallback: number) => (typeof v === 'number' ? v : fallback);
    const target = Array.isArray(props.target) ? (props.target as number[]) : [0, 0, 0];
    const g: Drag3 = {
      world: world && kind !== 'move' ? this.worldText : undefined,
      kind,
      view,
      press: this.press(e),
      moved: { dx: 0, dy: 0, scale: 1 },
      free: e.altKey,
      started: false,
      failed: false,
      yaw: num(props.yaw, 30),
      pitch: num(props.pitch, 25),
      target,
      handles,
      lock: 'view',
    };
    this.showBar();
    return g;
  }

  private capture(e: PointerEvent): void {
    try {
      this.canvas.setPointerCapture(e.pointerId);
    } catch {
      // Synthetic pointers (tests, agents) cannot be captured; dragging
      // still works while the pointer stays over the canvas.
    }
  }

  private move(e: PointerEvent): void {
    const p = this.point(e);
    const b = this.box;
    if (b) {
      b.to = p;
      if (!b.started) {
        if (Math.hypot(p[0] - b.from[0], p[1] - b.from[1]) < DRAG_THRESHOLD * this.dpr) return;
        b.started = true;
      }
      this.boxSelect(b);
      return;
    }
    const g = this.drag3;
    if (g) {
      g.moved = this.travel(e, g.press);
      g.free = e.altKey;
      if (g.failed) return;
      if (!g.started) {
        if (Math.hypot(g.moved.dx, g.moved.dy) < DRAG_THRESHOLD * this.dpr) return;
        g.started = true;
        // Turning the world view edits nothing: no undo step.
        if (!g.world) this.editor.begin();
        this.canvas.style.cursor = 'grabbing';
        this.showBar();
      }
      this.update3();
      return;
    }
    const drag = this.drag;
    if (!drag) {
      if (this.editor.playing) return;
      this.modifiers(e);
      const hover = this.pickAt(p);
      this.hoverCursor(hover);
      if (hover !== this.hover) {
        this.hover = hover;
        this.render();
      }
      return;
    }
    if (drag.failed) return;
    const moved = this.travel(e, drag.press);
    if (!drag.started) {
      if (Math.hypot(moved.dx, moved.dy) < DRAG_THRESHOLD * this.dpr) return;
      drag.started = true;
      this.editor.begin();
      this.canvas.style.cursor = 'grabbing';
    }
    const { width, height } = this.canvas;
    const engine = this.editor.engine!;
    const frame = this.editor.frame;
    // Where a handle was at the press, in the canvas as it is now.
    const was = (h: HandleInfo): [number, number] => [h.pos[0] * moved.scale, h.pos[1] * moved.scale];
    const from = was(drag.lead);
    // Move the lead handle by the pointer's travel, snapped (hold Alt to
    // place freely) to other nodes' handles and the quarter-unit grid.
    let lead: [number, number] = [from[0] + moved.dx, from[1] + moved.dy];
    if (!e.altKey) {
      try {
        const moving = JSON.stringify([...new Set(drag.handles.map((h) => h.node))]);
        const snapped = engine.snap(frame, width, height, lead[0], lead[1], moving, SNAP_TOLERANCE * this.dpr);
        lead = [snapped[0], snapped[1]];
      } catch {
        // snapping is a convenience: keep the raw position
      }
    }
    const dx = lead[0] - from[0];
    const dy = lead[1] - from[1];
    const targets = drag.handles.map((h) => ({ node: h.node, prop: h.prop, pos: [was(h)[0] + dx, was(h)[1] + dy] }));
    const ok = this.editor.update(() => engine.dragManyTx(JSON.stringify(targets), frame, width, height));
    if (!ok) drag.failed = true; // e.g. animating at this frame: say so once
  }

  /** Apply a 3D drag at its latest pointer position, from the gesture's start. */
  private update3(): void {
    const g = this.drag3;
    const engine = this.editor.engine;
    if (!g || !engine || !g.started) return;
    const { width, height } = this.canvas;
    const frame = this.editor.frame;
    const { dx, dy, scale } = g.moved;
    if (g.world) {
      // The world view turns or slides from where it was at the press.
      try {
        if (g.kind === 'orbit') {
          const k = ORBIT_SPEED / this.dpr;
          this.setWorld(Engine.orbitWorld(g.world, g.yaw - dx * k, Math.max(-90, Math.min(90, g.pitch + dy * k))));
        } else {
          this.setWorld(engine.panWorld(g.world, frame, width, height, dx, dy));
        }
      } catch (err) {
        g.failed = true;
        this.editor.complain(err);
      }
      return;
    }
    let ok: boolean;
    if (g.aim) {
      // The camera's own handle: it stays aimed (see `world.rs`).
      const h = g.handles[0];
      ok = this.editor.update(() =>
        engine.dragTx(h.node, h.prop, frame, width, height, h.pos[0] * scale + dx, h.pos[1] * scale + dy, g.lock),
      );
    } else if (g.kind === 'orbit') {
      const k = ORBIT_SPEED / this.dpr;
      const yaw = g.yaw - dx * k;
      const pitch = Math.max(-90, Math.min(90, g.pitch + dy * k));
      ok = this.editor.update(() => engine.orbitTx(g.view, frame, yaw, pitch));
    } else if (g.kind === 'pan') {
      ok = this.editor.update(() => engine.panTx(g.view, frame, width, height, dx, dy, new Float64Array(g.target)));
    } else {
      const targets = g.handles.map((h) => ({
        node: h.node,
        prop: h.prop,
        pos: [h.pos[0] * scale + dx, h.pos[1] * scale + dy],
        from: h.point,
      }));
      const snap = g.free ? 0 : SNAP_TOLERANCE * this.dpr;
      ok = this.editor.update(() => engine.dragManyTx(JSON.stringify(targets), frame, width, height, g.lock, snap));
    }
    // A refused orbit or pan stays refused (say, the camera is animating
    // here); a move can recover when the pointer or the lock changes.
    if (!ok && g.kind !== 'move') g.failed = true;
  }

  /** Select what is entirely inside the selection box (and what was selected
   * before it, when it adds), as the box is drawn. */
  private boxSelect(b: Box): void {
    const engine = this.editor.engine;
    if (!engine) return;
    const { width, height } = this.canvas;
    let inside: string[] = [];
    try {
      inside = JSON.parse(engine.within(this.editor.frame, width, height, b.from[0], b.from[1], b.to[0], b.to[1])) as string[];
    } catch {
      // a frame that does not evaluate: nothing to take
    }
    this.editor.selectNodes([...b.base, ...inside]);
    this.render();
  }

  /** Select everything drawn at the frame shown (Ctrl+A). */
  selectAll(): void {
    if (this.pointOnly) return;
    this.editor.selectNodes(this.bounds.map((b) => b.node));
  }

  private up(e: PointerEvent): void {
    if (this.box) {
      this.box = undefined;
      if (this.canvas.hasPointerCapture(e.pointerId)) this.canvas.releasePointerCapture(e.pointerId);
      this.render();
      return;
    }
    const g = this.drag3;
    if (g) {
      if (g.started) {
        if (!g.world) this.editor.end();
      } else if (g.addOnClick) this.editor.select({ kind: 'node', id: g.addOnClick }, true);
      else if (g.clearOnClick) this.editor.select(null);
      this.drag3 = undefined;
      this.canvas.style.cursor = 'default';
      if (this.canvas.hasPointerCapture(e.pointerId)) this.canvas.releasePointerCapture(e.pointerId);
      this.showBar();
      return;
    }
    if (!this.drag) return;
    if (this.drag.started) this.editor.end();
    this.drag = undefined;
    this.canvas.style.cursor = 'default';
    if (this.canvas.hasPointerCapture(e.pointerId)) this.canvas.releasePointerCapture(e.pointerId);
  }

  // ------------------------------------------------------------ keys

  private key(e: KeyboardEvent): void {
    this.modifiers(e);
    const g = this.drag3;
    if (!g) return;
    // The canvas owns the keyboard during a 3D drag.
    e.preventDefault();
    e.stopImmediatePropagation();
    const axis = e.key.toLowerCase();
    if (g.kind !== 'move' || e.repeat || !['x', 'y', 'z'].includes(axis)) return;
    // X locks to the x axis; again, to the plane without x; again, free.
    const plane = PLANE[axis];
    g.lock = g.lock === axis ? plane : g.lock === plane ? 'view' : axis;
    this.update3();
    this.showBar();
  }

  /** Follow Shift and Ctrl: the mode bar and cursor show what a drag would do. */
  private modifiers(e: { shiftKey: boolean; ctrlKey: boolean; metaKey: boolean }): void {
    const held = { shift: e.shiftKey, ctrl: e.ctrlKey || e.metaKey };
    if (held.shift === this.held.shift && held.ctrl === this.held.ctrl) return;
    this.held = held;
    this.showBar();
    if (!this.drag && !this.drag3) this.hoverCursor(this.hover);
  }

  private hoverCursor(hover: string | undefined): void {
    if (this.drag || this.drag3) return;
    // Empty space in the world view turns it, or slides it.
    const empty = this.worldText && !this.pointOnly ? this.effectiveMode() : 'move';
    if (!hover) {
      this.canvas.style.cursor = empty === 'pan' ? 'all-scroll' : empty === 'orbit' ? 'grab' : 'default';
      return;
    }
    if (!this.editor.editable && !this.worldText) {
      this.canvas.style.cursor = 'pointer';
      return;
    }
    const mode = this.viewOf(hover) ? this.effectiveMode() : undefined;
    this.canvas.style.cursor = mode === 'pan' ? 'all-scroll' : mode === 'move' ? 'move' : 'grab';
  }

  // ------------------------------------------------------------ zoom

  private wheel(e: WheelEvent): void {
    const engine = this.editor.engine;
    if (!engine || this.pointOnly || this.drag || this.drag3) return;
    const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? 400 : 1;
    // In the world view the wheel zooms the viewpoint, anywhere on the
    // canvas; nothing is edited.
    if (this.worldText) {
      e.preventDefault();
      try {
        this.setWorld(Engine.zoomWorld(this.worldText, Math.exp(-e.deltaY * unit * ZOOM_SPEED)));
      } catch (err) {
        this.editor.complain(err);
      }
      return;
    }
    if (!this.editor.editable) return;
    let z = this.zoom;
    const view = this.viewOf(this.pickAt(this.point(e)));
    // Outside 3D views the wheel does what it always does.
    if (!view && !z) return;
    e.preventDefault();
    if (z && view && view !== z.view) {
      this.endZoom();
      z = undefined;
    }
    if (!z) {
      if (!view) return;
      const props = this.editor.scene()?.nodes.find((n) => n.id === view)?.props ?? {};
      z = { view, scale: typeof props.scale === 'number' ? props.scale : 1, factor: 1, timer: 0, failed: false };
      this.zoom = z;
      this.editor.begin();
    }
    const zoom = z;
    window.clearTimeout(zoom.timer);
    zoom.timer = window.setTimeout(() => this.endZoom(), ZOOM_IDLE);
    if (zoom.failed) return; // refused once: wait for the burst to end
    zoom.factor *= Math.exp(-e.deltaY * unit * ZOOM_SPEED);
    const frame = this.editor.frame;
    const ok = this.editor.update(() => engine.zoomTx(zoom.view, frame, zoom.factor, zoom.scale));
    if (!ok) zoom.failed = true;
  }

  private endZoom(): void {
    const z = this.zoom;
    if (!z) return;
    window.clearTimeout(z.timer);
    this.zoom = undefined;
    this.editor.end();
  }

  // ------------------------------------------------------------ mode bar

  private showBar(): void {
    const has3d = this.views().length > 0;
    this.bar.hidden = !has3d;
    for (const [look, b] of this.lookButtons) {
      const on = (look === 'world') === !!this.worldText;
      b.classList.toggle('active', on);
      b.classList.toggle('sticky', on);
      b.setAttribute('aria-pressed', String(on));
    }
    this.bar.classList.toggle('in-world', !!this.worldText);
    const g = this.drag3;
    const active = g ? g.kind : this.effectiveMode();
    for (const [m, b] of this.barButtons) {
      b.classList.toggle('active', m === active);
      b.classList.toggle('sticky', m === this.mode);
      b.setAttribute('aria-pressed', String(m === active));
    }
    // While a 3D drag is under way (past the threshold), say what it does.
    this.hint.hidden = !g?.started;
    if (g?.started) {
      const lock = LOCK_TEXT[g.lock] ?? g.lock;
      const keys = 'X Y Z: lock an axis (again: its plane, again: free)';
      const aimed = g.aim ? g.handles[0]?.prop : undefined;
      this.hint.textContent =
        aimed === 'eye'
          ? `Moving the camera ${lock}, aimed at its target  ·  ${keys}`
          : aimed === 'target'
            ? `Aiming the camera: its target moves ${lock}  ·  ${keys}`
            : g.kind === 'move'
              ? `Moving ${lock}  ·  ${keys}  ·  Alt: no snapping`
              : g.world
                ? g.kind === 'pan'
                  ? 'Sliding your view (the video is unchanged)'
                  : 'Turning your view (the video is unchanged)'
                : g.kind === 'pan'
                  ? 'Panning the camera'
                  : 'Turning the camera';
      this.placeHint();
    }
  }

  private placeHint(): void {
    const stage = this.canvas.parentElement;
    if (!stage) return;
    this.hint.style.left = `${this.canvas.offsetLeft + 8}px`;
    this.hint.style.bottom = `${stage.clientHeight - this.canvas.offsetTop - this.canvas.offsetHeight + 8}px`;
  }
}
