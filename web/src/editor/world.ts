// The world view's tools, over the canvas: the camera's preview (what the
// video shows while the canvas looks from outside), the axes gizmo (which
// way x, y and z point; as in Blender, a click on an end turns the view to
// look along that axis, and a drag turns the view), and putting the video's
// camera where the world view looks from. The viewpoint itself lives in the
// engine and the Viewport (`canvas.ts`); the geometry in the core (`world.rs`).

import { Renderer } from '../renderer';
import type { DisplayList } from '../types';
import { Engine } from '../wasm/sifr.js';
import type { Viewport, Viewpoint } from './canvas';
import type { Editor } from './store';
import { h } from './ui';

/** The gizmo's axes, in the colours 3D tools use for them. */
const AXES = [
  { name: 'x', color: '#f0606a' },
  { name: 'y', color: '#8fd35f' },
  { name: 'z', color: '#5d9ff0' },
] as const;

/** Where to stand to look along an axis from its + or - side: its yaw (kept
 * when null) and pitch, as the core turns a camera. */
const FROM: Record<string, [number | null, number]> = {
  '+x': [0, 0],
  '-x': [180, 0],
  '+y': [90, 0],
  '-y': [-90, 0],
  '+z': [null, 90],
  '-z': [null, -90],
};

/** A camera move, as `Engine.cameraToViewTx` takes it. */
export interface CameraMove {
  beat: string;
  offset?: number;
  frames: number;
  ease?: string;
}

/** An angle in degrees, brought into (-180, 180]: the short way round. */
function wrap(deg: number): number {
  const d = ((deg % 360) + 360) % 360;
  return d > 180 ? d - 360 : d;
}

const GIZMO = 76; // CSS px
/** How far the gizmo turns the view, in degrees per CSS px: as a drag on the canvas does. */
const TURN_SPEED = 0.4;
/** How far a press may wander and still be a click, in CSS px. */
const CLICK_SLOP = 3;
/** How long a click takes to turn the view to an axis, in ms (Blender's smooth view). */
const TURN_MS = 260;
const PREVIEW_SHARE = 0.26; // of the canvas's width
const PREVIEW_MIN = 150; // CSS px
const PREVIEW_MAX = 320; // CSS px
const MARGIN = 12; // CSS px

export class WorldTools {
  private preview: HTMLElement;
  private previewCanvas: HTMLCanvasElement;
  private previewName: HTMLElement;
  /** With more than one 3D view: which one the world shows. Each view is a
   * space of its own, so the world shows one at a time. */
  private viewPick: HTMLSelectElement;
  private renderer = new Renderer();
  /** What the preview shows now (as the canvas keeps its picture). */
  private shown?: { revision: number; first: number; last: number; width: number; height: number };
  private gizmo: SVGSVGElement;
  private gizmoKey = '';
  /** The canvas's height when it was last placed, CSS px. */
  private canvasHeight = 0;
  /** A press on the gizmo: a click on an end if it stays put, else a drag
   * that turns the view from where it looked at the press. */
  private press?: { id: number; x: number; y: number; end?: string; turning: boolean; yaw: number; pitch: number };
  /** A turn to an axis under way: its animation frame, and the viewpoint it
   * last set (anything else setting one stops it). */
  private turn?: { frame: number; set?: string };
  /** The preview's width in CSS px, as last placed. */
  private previewWidth = PREVIEW_MIN;

  constructor(
    private editor: Editor,
    private viewport: Viewport,
    stage: HTMLElement,
  ) {
    const set = h('button', { type: 'button', class: 'wp-set', title: 'Put the video\'s camera where you are looking from, at this frame' }, 'Set to view');
    set.addEventListener('click', () => this.run(() => this.toView()));
    const animate = h('button', {
      type: 'button',
      class: 'wp-animate',
      title: 'Move the video\'s camera to where you are looking from, over the next second of this step',
    }, 'Animate');
    animate.addEventListener('click', () => this.run(() => this.toView(true)));
    this.previewName = h('span', { class: 'wp-view' });
    this.viewPick = h('select', {
      class: 'wp-views',
      title: 'Each 3D view is a space of its own: the world shows one at a time. Pick which one to look at',
      'aria-label': 'The 3D view to look at',
    });
    this.viewPick.addEventListener('change', () => this.run(() => this.viewport.enterWorld(this.viewPick.value)));
    this.previewCanvas = h('canvas', { class: 'wp-canvas', title: 'What the video shows. Click to look through the camera' });
    this.previewCanvas.addEventListener('click', () => this.viewport.exitWorld());
    this.preview = h(
      'div',
      { class: 'world-preview', role: 'group', 'aria-label': 'The camera' },
      h('div', { class: 'wp-head' }, h('span', { class: 'wp-name' }, h('i', { class: 'wp-dot' }), 'Camera', this.previewName, this.viewPick), set, animate),
      this.previewCanvas,
    );
    this.preview.hidden = true;

    const ns = 'http://www.w3.org/2000/svg';
    this.gizmo = document.createElementNS(ns, 'svg');
    this.gizmo.setAttribute('class', 'world-gizmo');
    this.gizmo.setAttribute('viewBox', `0 0 ${GIZMO} ${GIZMO}`);
    this.gizmo.setAttribute('width', String(GIZMO));
    this.gizmo.setAttribute('height', String(GIZMO));
    this.gizmo.setAttribute('role', 'group');
    this.gizmo.setAttribute('aria-label', 'Axes: click one to look along it, drag to turn the view');
    this.gizmo.addEventListener('pointerdown', (e) => this.down(e));
    this.gizmo.addEventListener('pointermove', (e) => this.move(e));
    this.gizmo.addEventListener('pointerup', (e) => this.up(e));
    this.gizmo.addEventListener('pointercancel', () => this.release());
    // The wheel over the gizmo zooms as it does over the rest of the canvas.
    this.gizmo.addEventListener('wheel', (e) => this.forwardWheel(e), { passive: false });
    this.gizmo.style.display = 'none';
    stage.append(this.preview, this.gizmo);

    // Each frame redraws what changed; only a canvas that moved or changed
    // size (or a new viewpoint) is measured again.
    for (const topic of ['doc', 'frame'] as const) editor.on(topic, () => this.draw());
    editor.on('selection', () => this.drawGizmo());
    viewport.follow(() => {
      this.place();
      this.draw();
    });
    this.place();
    this.draw();
  }

  /** Run an action from a button: a refusal is told, not thrown. */
  private run(action: () => unknown): void {
    try {
      action();
    } catch (err) {
      this.editor.complain(err);
    }
  }

  private draw(): void {
    this.drawPreview();
    this.drawGizmo();
  }

  /** Float the preview at the canvas's lower right, the gizmo at its upper right. */
  private place(): void {
    const box = this.viewport.canvasBox();
    const stage = this.preview.parentElement;
    if (!stage || box.width === 0) return;
    const right = stage.clientWidth - (box.left + box.width) + MARGIN;
    const width = Math.round(Math.max(PREVIEW_MIN, Math.min(PREVIEW_MAX, box.width * PREVIEW_SHARE)));
    this.previewWidth = width;
    const [aw, ah] = this.editor.aspect;
    this.previewCanvas.style.width = `${width}px`;
    this.previewCanvas.style.height = `${Math.round((width * ah) / aw)}px`;
    this.preview.style.right = `${right}px`;
    this.preview.style.bottom = `${stage.clientHeight - (box.top + box.height) + MARGIN}px`;
    this.gizmo.style.right = `${right}px`;
    this.gizmo.style.top = `${box.top + MARGIN}px`;
    // Where the gizmo stands, for tools that float with it (the studio's 3D
    // bar, under the axes; beside them when the canvas is short).
    stage.style.setProperty('--gizmo-top', `${box.top + MARGIN}px`);
    stage.style.setProperty('--gizmo-right', `${right}px`);
    stage.style.setProperty('--gizmo-size', `${GIZMO}px`);
    // And where the frame's left edge is (on a phone the bar rests there).
    stage.style.setProperty('--canvas-left', `${box.left}px`);
    this.canvasHeight = box.height;
    this.fitTools();
  }

  /** `data-short` on the stage: too little room under the gizmo for a column
   * of tools, with the camera's preview at the lower right in the world. */
  private fitTools(): void {
    const stage = this.preview.parentElement;
    if (!stage || !this.canvasHeight) return;
    stage.toggleAttribute('data-short', this.canvasHeight < (this.viewport.world ? 430 : 320));
  }

  // ------------------------------------------------------------ the preview

  private drawPreview(): void {
    this.fitTools();
    const world = this.viewport.world;
    const engine = this.editor.engine;
    this.preview.hidden = !world;
    if (!world || !engine || !this.editor.info) {
      this.shown = undefined;
      return;
    }
    this.previewName.textContent = world.view;
    this.pickViews(world.view);
    const c = this.previewCanvas;
    const dpr = window.devicePixelRatio || 1;
    const width = Math.max(16, Math.round(this.previewWidth * dpr));
    const [aw, ah] = this.editor.aspect;
    const height = Math.max(9, Math.round((width * ah) / aw));
    if (c.width !== width || c.height !== height) {
      c.width = width;
      c.height = height;
      this.shown = undefined;
    }
    const frame = this.editor.frame;
    const revision = this.editor.revision;
    const s = this.shown;
    // The same picture: a frame of the same still run.
    if (s && s.revision === revision && s.width === width && s.height === height && s.first <= frame && frame <= s.last) return;
    try {
      const list = JSON.parse(engine.previewDisplayList(frame, width, height)) as DisplayList;
      const [first, last] = this.editor.still();
      this.renderer.images = this.editor.images;
      this.renderer.draw(c.getContext('2d')!, list);
      this.shown = { revision, first, last, width, height };
    } catch {
      // a frame that does not evaluate: the canvas says so; keep the last picture
    }
  }

  /** The view's name, or a choice of the scene's 3D views when it has more
   * than one; rebuilt only when they change. */
  private pickViews(current: string): void {
    const views = this.viewport.views();
    const many = views.length > 1;
    this.previewName.hidden = many;
    this.viewPick.hidden = !many;
    if (!many) return;
    const now = [...this.viewPick.options].map((o) => o.value);
    if (now.join(',') !== views.join(',')) {
      this.viewPick.replaceChildren(...views.map((v) => h('option', { value: v }, v)));
    }
    if (this.viewPick.value !== current) this.viewPick.value = current;
  }

  // ------------------------------------------------------------ the gizmo

  /** Which way the axes point now: the world view's, or the video camera's
   * of the selection's view (or the first). */
  private orientation(): { view: string; yaw: number; pitch: number; roll: number } | undefined {
    const world = this.viewport.world;
    if (world) return { view: world.view, yaw: world.yaw, pitch: world.pitch, roll: 0 };
    const view = this.viewport.currentView();
    if (!view) return undefined;
    const props = this.editor.scene()?.nodes.find((n) => n.id === view)?.props ?? {};
    const num = (v: unknown, fallback: number) => (typeof v === 'number' ? v : fallback);
    return { view, yaw: num(props.yaw, 30), pitch: num(props.pitch, 25), roll: num(props.roll, 0) };
  }

  private drawGizmo(): void {
    const at = this.viewport.pointOnly || document.body.classList.contains('presenting') ? undefined : this.orientation();
    this.gizmo.style.display = at ? '' : 'none';
    if (!at) return;
    const world = !!this.viewport.world;
    const key = `${at.view}|${at.yaw}|${at.pitch}|${at.roll}|${world}`;
    if (key === this.gizmoKey) return;
    this.gizmoKey = key;
    const axes = Engine.axesOnScreen(at.yaw, at.pitch, at.roll);
    const c = GIZMO / 2;
    const r = GIZMO / 2 - 11;
    // Each end of each axis, drawn from the farthest to the nearest.
    const ends = AXES.flatMap((a, i) => {
      const [right, up, toward] = [axes[3 * i], axes[3 * i + 1], axes[3 * i + 2]];
      return [1, -1].map((sign) => ({
        axis: a,
        sign,
        x: c + sign * r * right,
        y: c - sign * r * up,
        depth: sign * toward,
      }));
    }).sort((p, q) => p.depth - q.depth);
    const ns = 'http://www.w3.org/2000/svg';
    const el = (tag: string, attrs: Record<string, string | number>, ...kids: Node[]) => {
      const e = document.createElementNS(ns, tag);
      for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, String(v));
      e.append(...kids);
      return e;
    };
    const backTitle = el('title', {});
    backTitle.textContent = `Drag to turn the view${world ? '' : ' (the world view)'}`;
    const parts: Node[] = [el('circle', { class: 'wg-back', cx: c, cy: c, r: c - 1 }, backTitle)];
    for (const p of ends) {
      const name = `${p.sign > 0 ? '+' : '-'}${p.axis.name}`;
      const title = el('title', {});
      title.textContent = `Look from ${p.sign > 0 ? '+' : '−'}${p.axis.name}${world ? '' : ' (the world view)'}. Drag to turn the view`;
      // Ends pointing away are fainter, as in Blender, so the near side reads first.
      const g = el('g', {
        class: `wg-end ${p.sign > 0 ? 'pos' : 'neg'}`,
        'data-end': name,
        opacity: (0.55 + 0.45 * ((p.depth + 1) / 2)).toFixed(2),
      }, title);
      if (p.sign > 0) {
        g.append(el('line', { x1: c, y1: c, x2: p.x, y2: p.y, stroke: p.axis.color, 'stroke-width': 2, 'stroke-linecap': 'round' }));
        g.append(el('circle', { cx: p.x, cy: p.y, r: 8, fill: p.axis.color }));
        const label = el('text', { x: p.x, y: p.y + 0.5, 'text-anchor': 'middle', 'dominant-baseline': 'central' });
        label.textContent = p.axis.name.toUpperCase();
        g.append(label);
      } else {
        g.append(el('circle', { cx: p.x, cy: p.y, r: 5.5, fill: `${p.axis.color}40`, stroke: p.axis.color, 'stroke-width': 1.2 }));
      }
      parts.push(g);
    }
    this.gizmo.replaceChildren(...parts);
  }

  // ------------------------------------------------------------ actions

  /**
   * Look from one side along an axis (`+x`, `-z`, ...) at the point the
   * world view turns about (its target), turning it on first if need be.
   * The video's camera stays as it is.
   */
  lookFrom(end: string): Viewpoint {
    const turn = FROM[end];
    if (!turn) throw { code: 'invalid', message: `no axis end \`${end}\``, hint: Object.keys(FROM).join(', ') };
    this.stopTurn();
    const at = this.orientation();
    const world = this.viewport.world ?? this.viewport.enterWorld(at?.view);
    const json = this.viewport.worldJson!;
    this.viewport.setWorld(Engine.orbitWorld(json, turn[0] ?? world.yaw, turn[1]));
    return this.viewport.world!;
  }

  /**
   * A click on an end, as in Blender: turn the view over a moment to look
   * from that end; already looking from it, from the other end. From the
   * camera, the world view takes over looking the way the camera looks, so
   * the turn starts from what was on screen.
   */
  private lookAlong(end: string): void {
    if (!FROM[end]) return;
    const world = this.worldHere();
    const [yaw, pitch] = this.anglesFrom(end, world);
    const there = Math.abs(pitch - world.pitch) < 0.5 && (Math.abs(pitch) === 90 || Math.abs(wrap(yaw - world.yaw)) < 0.5);
    const goal = there ? `${end[0] === '+' ? '-' : '+'}${end.slice(1)}` : end;
    const [toYaw, toPitch] = this.anglesFrom(goal, world);
    this.turnTo(toYaw, toPitch);
  }

  /** The yaw and pitch of looking from an end (a pole keeps the view's yaw). */
  private anglesFrom(end: string, world: Viewpoint): [number, number] {
    const [yaw, pitch] = FROM[end];
    return [yaw ?? world.yaw, pitch];
  }

  /** The world view, turned on if need be looking the way the video's camera
   * looks (from outside it, as `world_start` frames it). */
  private worldHere(): Viewpoint {
    const now = this.viewport.world;
    if (now) return now;
    const at = this.orientation();
    this.viewport.enterWorld(at?.view);
    if (at) this.viewport.setWorld(Engine.orbitWorld(this.viewport.worldJson!, at.yaw, Math.max(-90, Math.min(90, at.pitch))));
    return this.viewport.world!;
  }

  /** Turn the world view to `yaw` and `pitch` over a moment, the short way
   * round. Anything else that moves the view (a drag, the wheel) stops it. */
  private turnTo(yaw: number, pitch: number): void {
    this.stopTurn();
    const from = this.viewport.world;
    if (!from) return;
    const turnYaw = wrap(yaw - from.yaw);
    const set = (k: number) => {
      const json = this.viewport.worldJson;
      if (!json) return;
      const y = k >= 1 ? yaw : from.yaw + turnYaw * k;
      const p = k >= 1 ? pitch : from.pitch + (pitch - from.pitch) * k;
      this.viewport.setWorld(Engine.orbitWorld(json, y, p));
    };
    if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
      this.run(() => set(1));
      return;
    }
    const start = performance.now();
    const turn: { frame: number; set?: string } = { frame: 0, set: this.viewport.worldJson };
    const step = (now: number) => {
      if (this.turn !== turn) return;
      // Someone else moved the view meanwhile: theirs wins.
      if (this.viewport.worldJson !== turn.set) {
        this.turn = undefined;
        return;
      }
      // A frame's time can be a little before the click.
      const t = Math.max(0, Math.min(1, (now - start) / TURN_MS));
      try {
        set(t >= 1 ? 1 : t * t * (3 - 2 * t));
      } catch (err) {
        this.turn = undefined;
        this.editor.complain(err);
        return;
      }
      turn.set = this.viewport.worldJson;
      if (t < 1) turn.frame = requestAnimationFrame(step);
      else this.turn = undefined;
    };
    this.turn = turn;
    turn.frame = requestAnimationFrame(step);
  }

  private stopTurn(): void {
    if (this.turn) cancelAnimationFrame(this.turn.frame);
    this.turn = undefined;
  }

  // ------------------------------------------------------------ the gizmo's gestures

  private down(e: PointerEvent): void {
    if (e.button !== 0 || this.press) return;
    e.preventDefault();
    e.stopPropagation();
    this.gizmo.setPointerCapture(e.pointerId);
    const end = (e.target as Element).closest('[data-end]')?.getAttribute('data-end') ?? undefined;
    this.press = { id: e.pointerId, x: e.clientX, y: e.clientY, end, turning: false, yaw: 0, pitch: 0 };
  }

  private move(e: PointerEvent): void {
    const p = this.press;
    if (!p || e.pointerId !== p.id) return;
    const dx = e.clientX - p.x;
    const dy = e.clientY - p.y;
    if (!p.turning) {
      if (Math.hypot(dx, dy) < CLICK_SLOP) return;
      // A drag: it turns the world view (taking over from the camera, as
      // Blender's gizmo leaves the camera's view), from where it looks now.
      this.stopTurn();
      try {
        const world = this.worldHere();
        p.yaw = world.yaw;
        p.pitch = world.pitch;
      } catch (err) {
        this.release();
        this.editor.complain(err);
        return;
      }
      p.turning = true;
      this.gizmo.classList.add('turning');
    }
    const json = this.viewport.worldJson;
    if (!json) return;
    try {
      this.viewport.setWorld(Engine.orbitWorld(json, p.yaw - dx * TURN_SPEED, Math.max(-90, Math.min(90, p.pitch + dy * TURN_SPEED))));
    } catch (err) {
      this.release();
      this.editor.complain(err);
    }
  }

  private up(e: PointerEvent): void {
    const p = this.press;
    if (!p || e.pointerId !== p.id) return;
    this.release();
    if (!p.turning && p.end) this.run(() => this.lookAlong(p.end!));
  }

  private release(): void {
    const p = this.press;
    this.press = undefined;
    this.gizmo.classList.remove('turning');
    if (p && this.gizmo.hasPointerCapture(p.id)) this.gizmo.releasePointerCapture(p.id);
  }

  /** Hand a wheel over the gizmo to the canvas under it, which zooms. */
  private forwardWheel(e: WheelEvent): void {
    const canvas = document.getElementById('view');
    if (!canvas) return;
    e.preventDefault();
    this.stopTurn();
    canvas.dispatchEvent(
      new WheelEvent('wheel', {
        deltaX: e.deltaX,
        deltaY: e.deltaY,
        deltaZ: e.deltaZ,
        deltaMode: e.deltaMode,
        clientX: e.clientX,
        clientY: e.clientY,
        screenX: e.screenX,
        screenY: e.screenY,
        ctrlKey: e.ctrlKey,
        shiftKey: e.shiftKey,
        altKey: e.altKey,
        metaKey: e.metaKey,
        bubbles: true,
        cancelable: true,
      }),
    );
  }

  /**
   * Put the video's camera where the world view looks from: at the current
   * frame, or (`move`) as a camera move. `true` moves it over the next
   * second of the step the playhead is in (or what is left of it), then
   * shows where the move ends. One undo step either way.
   */
  toView(move?: boolean | CameraMove): void {
    const engine = this.editor.engine;
    if (!engine) return;
    if (!this.viewport.world) {
      throw { code: 'invalid', message: 'not looking at the world view', hint: 'switch to World first (window.sifr.world(true))' };
    }
    const frame = this.editor.frame;
    let mv: CameraMove | undefined = typeof move === 'object' ? move : undefined;
    if (move === true) {
      const beat = this.editor.info?.beats.find((b) => frame >= b.start && frame < b.end);
      const fps = this.editor.doc?.fps ?? 60;
      if (!beat) throw { code: 'frame', message: `frame ${frame} is in no step` };
      const frames = Math.min(fps, beat.end - frame);
      if (frames < 2) {
        throw {
          code: 'frame',
          message: 'too close to the end of this step to move the camera',
          hint: 'go back a little in the step, or make the step longer',
        };
      }
      mv = { beat: beat.id, offset: frame - beat.start, frames, ease: 'smooth' };
    }
    const tx = engine.cameraToViewTx(frame, mv ? JSON.stringify(mv) : undefined);
    this.editor.apply(tx);
    if (mv) {
      // Show where the move ends: the camera there is where you look from.
      const beat = this.editor.info?.beats.find((b) => b.id === mv.beat);
      if (beat) this.editor.seek(Math.min(beat.start + (mv.offset ?? 0) + mv.frames, (this.editor.info?.totalFrames ?? frame + 1) - 1));
    }
  }
}
