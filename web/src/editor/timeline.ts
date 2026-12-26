// Bottom panel: the transport, the steps (beats: drag a step's right edge to
// resize it), and one row per object that something animates, each holding
// its animations (clips: click to select, drag to move within its step, drag
// the right edge to change the length). A camera move (tweens of one camera
// that run together) is one bar, and moves as one. The names of the rows
// stay at the left while the track scrolls; the ruler scrubs; step
// boundaries and the playhead run down through every row.

import { host } from '../host';
import type { CameraMoveInfo, ClipJson } from '../types';
import type { Editor } from './store';
import { easeCurve } from '../wasm/sifr.js';
import { clipWords, clockTime, cull, glyph, h, kindIcon, typeIcon, typeKind, typeTitle, words } from './ui';

/** What a step is called beside its number: its name, else its id as words
 * (`intro` → "Intro"), or nothing for an id that is only a letter or two and
 * a number (`b2`), which says no more than the number does. */
function stepName(b: { id: string; name?: string }): string {
  return b.name ?? (/^[A-Za-z]{1,2}\d+$/.test(b.id) ? '' : words(b.id));
}

/** What a clip acts on: the node it shows, hides, highlights or morphs from, or the node (or param) a tween changes. */
function subject(c: ClipJson): string {
  if (c.type === 'tween') return c.target.split('.')[0];
  if (c.type === 'morph') return c.from;
  return c.node;
}

/** A clip's words in its own row: "Appear", "Animate → 1.5", "Animate radius → 0.2", "Transform → eq2". */
function labelIn(summary: string, row: string): string {
  const [verb, rest = ''] = clipWords(summary).split(' · ');
  const detail = rest.startsWith(row) ? rest.slice(row.length).replace(/^\./, '').trim() : rest;
  return detail ? `${verb} ${detail}` : verb;
}

const ROW = 28; // one lane's height, px

/** An ease's curve as a mask for a clip bar: the area under it, faint, and
 * the line itself; drawn there and back for an alternating tween. Cached
 * by ease, since a long scene has hundreds of clips with a handful of eases. */
const curves = new Map<string, string>();
function curveMask(ease: string, alternate: boolean): string {
  const key = `${ease}|${alternate}`;
  const known = curves.get(key);
  if (known !== undefined) return known;
  let url = '';
  try {
    const ys = Array.from(easeCurve(ease, 48));
    const lo = Math.min(0, ...ys);
    const hi = Math.max(1, ...ys);
    const all = alternate ? [...ys, ...ys.slice(0, -1).reverse()] : ys;
    // y from 0 (bottom, 15% up) to 1 (top, 15% down), overshoot included.
    const pts = all.map((y, i) => `${((i / (all.length - 1)) * 100).toFixed(2)},${(85 - ((y - lo) / (hi - lo)) * 70).toFixed(2)}`);
    const line = `M${pts.join('L')}`;
    const svg =
      `<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 100' preserveAspectRatio='none'>` +
      `<path d='${line}L100,100L0,100Z' fill='black' fill-opacity='0.28'/>` +
      `<path d='${line}' fill='none' stroke='black' stroke-width='1.4' vector-effect='non-scaling-stroke'/></svg>`;
    url = `url("data:image/svg+xml,${encodeURIComponent(svg)}")`;
  } catch {
    // an ease the engine does not know: no curve
  }
  curves.set(key, url);
  return url;
}

export class Timeline {
  private track: HTMLElement;
  private ruler: HTMLElement;
  private beatsRow: HTMLElement;
  private lanes: HTMLElement;
  private bounds: HTMLElement;
  private playhead: HTMLElement;
  private playTime: HTMLElement;
  private frameInput: HTMLInputElement;
  private clock: HTMLElement;
  private playButton: HTMLButtonElement;
  private loopButton: HTMLButtonElement;
  private undoButton: HTMLButtonElement;
  private redoButton: HTMLButtonElement;
  private resizing?: { id: string; startX: number; frames: number; pxPerFrame: number };
  /** What the steps and rows show, so an edit that changes none of it rebuilds nothing. */
  private signature = '';
  /** The clip bars and step blocks with their frames, for the playhead; a
   * camera move's bar stands for all its clips (`ids`). */
  private clipEls: { el: HTMLElement; ids: string[]; start: number; end: number; active: boolean }[] = [];
  private beatEls: { el: HTMLElement; id: string; current: boolean }[] = [];
  private nameEls: HTMLElement[] = [];
  private clockNow: HTMLElement;
  private clockTotal: HTMLElement;
  private clockStep: HTMLElement;
  private shownFrame = -1;
  /** The time axis's width in px, measured when the track changes size. */
  private axisWidth = 0;
  /** Rows scrolled out of sight are kept out of layout and paint. */
  private cullRows = cull();

  constructor(
    private editor: Editor,
    root: HTMLElement,
  ) {
    this.playButton = h('button', { class: 'play', title: 'Play / pause (Space)', 'aria-label': 'Play', onclick: () => editor.setPlaying(!editor.playing) }, glyph('play'));
    const prev = h('button', { class: 'step-prev', title: 'Previous step ([)', 'aria-label': 'Previous step', onclick: () => this.jump(-1) }, glyph('prev'));
    const next = h('button', { class: 'step-next', title: 'Next step (])', 'aria-label': 'Next step', onclick: () => this.jump(1) }, glyph('next'));
    this.frameInput = h('input', {
      type: 'text',
      class: 'frame',
      spellcheck: false,
      'aria-label': 'Frame',
      title: 'Go to a frame: 130, 2.5s, b2, b2+30, b2@0.5 or end (Enter)',
    });
    this.frameInput.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        editor.seek(this.frameInput.value.trim());
        this.frameInput.blur();
      }
    });
    this.clockNow = h('strong', {});
    this.clockTotal = h('span', { class: 'clock-total' });
    this.clockStep = h('span', { class: 'clock-step' });
    this.clock = h('span', { class: 'clock' }, this.clockNow, this.clockTotal);
    this.loopButton = h('button', {
      class: 'loop on',
      title: 'Loop: play again from the start at the end',
      'aria-pressed': 'true',
      onclick: () => {
        editor.loop = !editor.loop;
        this.loopButton.classList.toggle('on', editor.loop);
        this.loopButton.setAttribute('aria-pressed', String(editor.loop));
      },
    }, glyph('loop'), h('span', {}, 'Loop'));
    this.undoButton = h('button', { class: 'undo', title: 'Undo (Ctrl+Z)', 'aria-label': 'Undo', onclick: () => editor.undo() }, glyph('undo'));
    this.redoButton = h('button', { class: 'redo', title: 'Redo (Ctrl+Shift+Z)', 'aria-label': 'Redo', onclick: () => editor.redo() }, glyph('redo'));
    const addBeat = h('button', {
      class: 'add-step',
      title: 'Add a one-second step at the end',
      onclick: () => {
        const id = editor.freshId('b');
        if (editor.tryApply({ op: 'addBeat', beat: { id, frames: Math.max(1, Math.round(editor.info?.fps ?? 60)), clips: [] } })) editor.select({ kind: 'beat', id });
      },
    }, glyph('plus'), h('span', {}, 'Step'));

    this.ruler = h('div', { class: 'ruler', title: 'Click or drag to move the playhead' });
    this.beatsRow = h('div', { class: 'beats' });
    this.lanes = h('div', { class: 'lanes' });
    this.bounds = h('div', { class: 'tl-bounds' });
    this.playTime = h('span', { class: 'playhead-time' });
    this.playhead = h('div', { class: 'playhead' }, this.playTime);
    const overlay = h('div', { class: 'tl-overlay' }, this.bounds, this.playhead);
    this.track = h('div', { class: 'track' },
      h('div', { class: 'tl-row tl-ruler' }, h('div', { class: 'tl-label' }), this.ruler),
      h('div', { class: 'tl-row tl-steps' }, h('div', { class: 'tl-label', title: 'The steps play one after another' }, 'Steps'), this.beatsRow),
      this.lanes,
      overlay,
    );

    root.replaceChildren(
      h('div', { class: 'controls' },
        h('span', { class: 'transport' }, prev, this.playButton, next),
        // The time and the frame, read together; the frame can be typed.
        h('span', { class: 'readout' },
          this.clock,
          h('label', { class: 'frame-field', title: 'Go to a frame: 130, 2.5s, b2, b2+30, b2@0.5 or end (Enter)' },
            h('span', { class: 'frame-unit', 'aria-hidden': 'true' }, 'f'),
            this.frameInput,
          ),
        ),
        this.clockStep,
        h('span', { class: 'spacer' }),
        this.loopButton,
        this.undoButton, this.redoButton, addBeat,
        h('span', { class: 'keys muted' }, 'Space play · ←/→ 5 s (Shift: frame) · [ ] step · Del delete · Ctrl+Z undo'),
      ),
      h('div', { class: 'track-scroll' }, this.track),
    );

    this.scrubbing(this.ruler);
    window.addEventListener('pointermove', (e) => this.resizeMove(e));
    window.addEventListener('pointerup', () => this.resizeEnd());
    window.addEventListener('pointermove', (e) => this.retimeMove(e));
    window.addEventListener('pointerup', () => this.retimeEnd());
    new ResizeObserver(() => {
      // The playhead is placed in px (moving it must not lay the page out
      // again), so it follows the track's width.
      this.axisWidth = this.ruler.getBoundingClientRect().width;
      this.shownFrame = -1;
      this.position();
      this.ticks();
    }).observe(this.track);
    editor.on('doc', () => this.build());
    editor.on('frame', () => this.position());
    editor.on('selection', () => this.mark());
    editor.on('play', () => {
      this.playButton.replaceChildren(glyph(editor.playing ? 'pause' : 'play'));
      this.playButton.setAttribute('aria-label', editor.playing ? 'Pause' : 'Play');
    });
    editor.on('status', () => this.history());
  }

  private get total(): number {
    return Math.max(1, this.editor.info?.totalFrames ?? 1);
  }

  private pct(frames: number): string {
    return `${(frames / this.total) * 100}%`;
  }

  /** The width of the time axis (the track less its column of names), in px. */
  private get axis(): number {
    return this.ruler.getBoundingClientRect().width || 1;
  }

  /** To the start of the previous or next step (from inside a step, back goes to its own start first). */
  private jump(dir: -1 | 1): void {
    const info = this.editor.info;
    if (!info?.beats.length) return;
    const f = this.editor.frame;
    const i = info.beats.findIndex((b) => f >= b.start && f < b.end);
    const here = i === -1 ? info.beats.length - 1 : i;
    const target = dir < 0 ? (f > info.beats[here].start + 2 ? here : Math.max(0, here - 1)) : Math.min(info.beats.length - 1, here + 1);
    this.editor.seek(info.beats[target].start);
  }

  build(): void {
    const { info, doc, editable } = this.editor;
    if (!info || !doc) return;
    // Rebuilt only when what it shows changes: dragging an object on the
    // canvas, or editing a value, leaves the steps and rows as they are.
    const sig = JSON.stringify([
      editable,
      info.fps,
      info.beats,
      doc.nodes.map((n) => [n.id, n.type]),
      doc.params.map((p) => p.id),
      // What a bar draws beyond the core's summary: a tween's ease.
      doc.beats.flatMap((b) => b.clips.map((c) => (c.type === 'tween' ? [c.id, c.ease ?? '', !!c.alternate] : 0))),
    ]);
    if (sig === this.signature) {
      this.history();
      return;
    }
    // Another panel's gesture (a drag on the canvas that ends a tween
    // elsewhere): wait for it to end, when the store says `doc` again.
    if (this.editor.inGesture && !this.resizing && !this.retiming && this.signature) {
      this.history();
      return;
    }
    this.signature = sig;
    const beatEls: Timeline['beatEls'] = [];
    const clipEls: Timeline['clipEls'] = [];
    this.pending = clipEls;
    // Steps: numbered, named, their length at their end.
    this.beatsRow.replaceChildren(
      ...info.beats.map((b, i) => {
        const handle = h('div', { class: 'grip', title: 'Drag to make this step longer or shorter' });
        handle.addEventListener('pointerdown', (e) => {
          if (!editable) return;
          e.stopPropagation();
          e.preventDefault();
          this.resizing = { id: b.id, startX: e.clientX, frames: b.frames, pxPerFrame: this.axis / this.total };
          this.editor.begin();
        });
        const el = h('div', {
          class: 'beat',
          'data-id': b.id,
          style: `left:${this.pct(b.start)};width:${this.pct(b.frames)}`,
          title: `Step ${i + 1}${b.name ? `: ${b.name}` : ''} (${b.id}), ${clockTime(b.start / info.fps)}–${clockTime(b.end / info.fps)}. Click to select it and go there; drag its right edge to resize it.`,
          onclick: () => {
            this.editor.select({ kind: 'beat', id: b.id });
            this.editor.seek(b.start);
          },
        },
          h('span', { class: 'beat-n' }, String(i + 1)),
          h('span', { class: 'beat-name' }, stepName(b)),
          h('span', { class: 'beat-time' }, `${+(b.frames / info.fps).toFixed(2)}s`),
          editable ? handle : null,
        );
        beatEls.push({ el, id: b.id, current: false });
        return el;
      }),
    );
    // Boundaries between steps, down through every row.
    this.bounds.replaceChildren(...info.beats.slice(1).map((b) => h('span', { class: 'tl-bound', style: `left:${this.pct(b.start)}` })));

    // One row per object (or value) something animates, in drawing order, values last.
    const clips = new Map(doc.beats.flatMap((b) => b.clips).map((c) => [c.id, c]));
    const spans = info.beats.flatMap((b) => b.clips);
    // A camera move is one bar, in place of its first clip; the core says
    // which tweens make one.
    const moveOf = new Map(info.beats.flatMap((b) => b.moves ?? []).flatMap((m) => m.clips.map((id) => [id, m] as const)));
    const rows = new Map<string, typeof spans>();
    for (const s of spans) {
      const move = moveOf.get(s.id);
      if (move && move.id !== s.id) continue;
      const c = clips.get(s.id);
      const who = c ? subject(c) : (s.summary.split(' ')[1] ?? '?');
      if (!rows.has(who)) rows.set(who, []);
      rows.get(who)!.push(s);
    }
    const order = new Map([...doc.nodes.map((n) => n.id), ...doc.params.map((p) => p.id)].map((id, i) => [id, i]));
    const rank = (id: string) => order.get(id) ?? order.size;
    const ids = [...rows.keys()].sort((a, b) => rank(a) - rank(b));
    const nodesById = new Map(doc.nodes.map((n) => [n.id, n]));
    const paramIds = new Set(doc.params.map((p) => p.id));
    const types = new Map(this.editor.types.map((t) => [t.name, t]));
    // Each clip's step, for moving it within that step.
    this.beatOf = new Map(info.beats.flatMap((b) => b.clips.map((c) => [c.id, b] as const)));
    const nameEls: HTMLElement[] = [];

    const rowEls = ids.map((id) => {
      const node = nodesById.get(id);
      const param = !node && paramIds.has(id);
      // Overlapping clips of one object stack in sub-lanes of its row.
      const ends: number[] = [];
      const bars = rows.get(id)!.map((c) => {
        let lane = ends.findIndex((end) => end <= c.start);
        if (lane === -1) {
          lane = ends.length;
          ends.push(0);
        }
        ends[lane] = c.end;
        const clip = clips.get(c.id);
        const tween = clip?.type === 'tween' ? { ease: clip.ease ?? 'smooth', alternate: !!clip.alternate } : undefined;
        return this.clipBar(c, id, lane, editable, tween, moveOf.get(c.id));
      });
      const lane = h('div', { class: 'tl-lane', style: `height:${Math.max(1, ends.length) * ROW}px` }, ...bars);
      lane.addEventListener('pointerdown', (e) => {
        if (e.target !== lane) return;
        this.editor.seek(Math.max(0, Math.min(this.total - 1, Math.floor(((e.clientX - lane.getBoundingClientRect().left) / this.axis) * this.total))));
      });
      const label = h('button', {
        class: 'tl-label tl-name',
        type: 'button',
        title: node
          ? `${id} (${typeTitle(types.get(node.type), node.type)}${typeKind(types.get(node.type)) === 'camera' ? ', its camera' : ''}): click to select it`
          : `${id}: a value; click to select it`,
        onclick: () => this.editor.select(node ? { kind: 'node', id } : { kind: 'param', id }),
      },
        node ? typeIcon(types.get(node.type)) : h('span', { class: 'tl-param' }, param ? '=' : '?'),
        h('span', { class: 'tl-id' }, id),
      );
      label.dataset.kind = node ? 'node' : 'param';
      label.dataset.id = id;
      nameEls.push(label);
      return h('div', { class: 'tl-row' }, label, lane);
    });
    this.beatEls = beatEls;
    this.clipEls = clipEls;
    this.nameEls = nameEls;
    this.shownFrame = -1;
    this.litSpan = '-';
    this.lanes.replaceChildren(
      ...(rowEls.length
        ? rowEls
        : [h('div', { class: 'tl-empty' }, `Nothing animates yet. Select an object and choose Animate in${host.chat ? ', or ask for it in the chat' : ''}.`)]),
    );
    this.cullRows(rowEls);
    this.ticks();
    this.mark();
    this.position();
    this.history();
  }

  private clipBar(
    c: { id: string; start: number; end: number; summary: string; after?: string; with?: string; plays?: number },
    row: string,
    lane: number,
    editable: boolean,
    tween?: { ease: string; alternate: boolean },
    move?: CameraMoveInfo,
  ): HTMLElement {
    const info = this.editor.info!;
    const plays = c.plays ?? 1;
    const anchor = c.after !== undefined ? `after ${c.after}` : c.with !== undefined ? `with ${c.with}` : '';
    const when = `${clockTime(c.start / info.fps)}–${clockTime(c.end / info.fps)}${anchor ? `, starts ${anchor}` : ''}`;
    const ids = move ? move.clips : [c.id];
    const turns = move ? move.props.map((p) => words(p).toLowerCase()).join(', ') : '';
    const bar = h('div', {
      class: `clip${move ? ' move' : ''}${plays > 1 ? ' repeats' : ''}${anchor ? ' anchored' : ''}`,
      'data-id': c.id,
      // The clip's kind (create, tween, morph...), the first word of the
      // core's summary, so a page can colour clips by kind; `move` for a
      // camera move.
      'data-kind': move ? 'move' : c.summary.split(' ')[0],
      'data-start': c.start,
      'data-end': c.end,
      // Each play of a repeated clip is a segment of its bar.
      style: `left:${this.pct(c.start)};width:${this.pct(c.end - c.start)};top:${lane * ROW + 4}px${plays > 1 ? `;--plays:${plays}` : ''}`,
      title: move
        ? `Move camera: ${turns}, ${when} (${move.clips.join(', ')}). Click to edit it; drag to move it within its step; drag its right edge to change its length.`
        : `${clipWords(c.summary)}, ${when}${plays > 1 ? `, plays ${plays} times` : ''} (${c.id}: ${c.summary}). Click to edit it; drag to move it within its step; drag its right edge to change its length.`,
      onclick: () => this.editor.select({ kind: 'clip', id: c.id }),
    },
      // Placed by another clip: a small hook says so (after: from its end; with: beside its start).
      // A tween's ease as its curve, once per play (there and back for an alternating one).
      tween ? this.easeEl(tween, plays) : null,
      anchor ? h('span', { class: 'clip-link', 'data-anchor': c.after !== undefined ? 'after' : 'with', 'aria-hidden': 'true' }) : null,
      move ? h('span', { class: 'clip-icon' }, kindIcon('camera')) : null,
      h('span', { class: 'clip-what' }, move ? 'Move camera' : labelIn(c.summary, row)),
    );
    if (move) bar.dataset.clips = move.clips.join(' ');
    this.pending.push({ el: bar, ids, start: c.start, end: c.end, active: false });
    if (editable) {
      const edge = h('div', { class: 'grip', title: 'Drag to change the length' });
      bar.append(edge);
      const beat = this.beatOf.get(c.id);
      const startDrag = (e: PointerEvent, resize: boolean) => {
        if (e.button !== 0 || !beat) return;
        e.stopPropagation();
        this.retiming = {
          ids,
          startX: e.clientX,
          offset: c.start - beat.start,
          frames: c.end - c.start,
          resize,
          moved: false,
          pxPerFrame: this.axis / this.total,
        };
      };
      edge.addEventListener('pointerdown', (e) => startDrag(e, true));
      bar.addEventListener('pointerdown', (e) => startDrag(e, false));
    }
    return bar;
  }

  private easeEl(tween: { ease: string; alternate: boolean }, plays: number): HTMLElement | null {
    const alternate = tween.alternate && plays > 1;
    const mask = curveMask(tween.ease, alternate);
    if (!mask) return null;
    const tile = `${((alternate ? 2 : 1) / plays) * 100}% 100%`;
    return h('span', {
      class: 'clip-ease',
      'aria-hidden': 'true',
      style: `-webkit-mask-image:${mask};mask-image:${mask};-webkit-mask-size:${tile};mask-size:${tile}`,
    });
  }

  /** The clip bars of the rows being built. */
  private pending: Timeline['clipEls'] = [];
  /** Each clip's step. */
  private beatOf = new Map<string, NonNullable<Editor['info']>['beats'][number]>();

  /** Second marks on the ruler, labelled, as dense as the track's width allows. */
  private ticks(): void {
    const info = this.editor.info;
    const width = this.axis;
    if (!info || width <= 1 || !info.totalFrames) return;
    const seconds = info.totalFrames / info.fps;
    const pxPerSecond = width / seconds;
    // The smallest step that keeps labels about 64 px apart.
    const step = [0.1, 0.25, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300].find((s) => s * pxPerSecond >= 64) ?? 600;
    const minor = step / (step >= 1 && step % 5 === 0 ? 5 : 4);
    // Bars too short for their end keys and words show as plain bars.
    for (const c of this.clipEls) {
      const narrow = ((c.end - c.start) / this.total) * width < 44;
      if (c.el.classList.contains('narrow') !== narrow) c.el.classList.toggle('narrow', narrow);
    }
    // Faint lines down the rows at the labelled marks (one background, no elements).
    this.track.style.setProperty('--major', `${((step / seconds) * 100).toFixed(4)}%`);
    const marks: HTMLElement[] = [];
    const fmt = (t: number) =>
      t >= 60 ? `${Math.floor(t / 60)}:${String(Math.round(t % 60)).padStart(2, '0')}` : `${+t.toFixed(2)}s`;
    for (let t = 0; t <= seconds + 1e-9; t += minor) {
      const major = Math.abs(t / step - Math.round(t / step)) < 1e-6;
      const tick = h('span', { class: major ? 'tick major' : 'tick', style: `left:${(t / seconds) * 100}%` });
      if (major) tick.append(h('span', { class: 'tick-label' }, fmt(Math.round(t / step) * step)));
      marks.push(tick);
    }
    this.ruler.replaceChildren(...marks);
  }

  private position(): void {
    const { info, frame } = this.editor;
    if (!info) return;
    if (frame === this.shownFrame) return;
    this.shownFrame = frame;
    this.playhead.style.transform = `translateX(${(((frame + 0.5) / this.total) * this.axisWidth).toFixed(2)}px)`;
    const now = clockTime(frame / info.fps);
    this.playTime.textContent = now;
    if (document.activeElement !== this.frameInput) this.frameInput.value = String(frame);
    const beat = this.editor.currentBeat();
    const step = beat ? info.beats.indexOf(beat) : -1;
    const set = (el: HTMLElement, text: string) => {
      if (el.textContent !== text) el.textContent = text;
    };
    set(this.clockNow, now);
    set(this.clockTotal, ` / ${clockTime(info.seconds)}`);
    set(this.clockStep, beat ? `Step ${step + 1}${stepName(beat) ? ` · ${stepName(beat)}` : ''}` : '');
    this.clockStep.hidden = !beat;
    // Only what changes with this frame touches the page.
    for (const c of this.clipEls) {
      const active = frame >= c.start && frame < c.end;
      if (active !== c.active) {
        c.active = active;
        c.el.classList.toggle('active', active);
      }
    }
    // The current step's span, faintly lit down the rows (one style write when it changes).
    const span = beat ? `${(beat.start / this.total).toFixed(5)}|${(beat.end / this.total).toFixed(5)}` : '';
    if (span !== this.litSpan) {
      this.litSpan = span;
      const [a = '0', b = '0'] = span.split('|');
      this.lanes.style.setProperty('--now-a', a);
      this.lanes.style.setProperty('--now-b', b);
    }
    for (const b of this.beatEls) {
      const current = b.id === beat?.id;
      if (current !== b.current) {
        b.current = current;
        b.el.classList.toggle('current', current);
      }
    }
  }

  private mark(): void {
    const sel = this.editor.selection;
    const nodes = new Set(this.editor.selectedNodes);
    for (const b of this.beatEls) b.el.classList.toggle('selected', sel?.kind === 'beat' && sel.id === b.id);
    for (const c of this.clipEls) c.el.classList.toggle('selected', sel?.kind === 'clip' && c.ids.includes(sel.id));
    for (const el of this.nameEls) {
      const on = (el.dataset.kind === 'node' && nodes.has(el.dataset.id ?? '')) || (sel?.kind === 'param' && sel.id === el.dataset.id);
      el.classList.toggle('selected', on);
      el.parentElement?.classList.toggle('selected', on);
    }
    // A new selection made elsewhere (the canvas, the outliner) brings its
    // animation or its row into view; rows below the fold were easy to miss.
    const key = sel ? `${sel.kind}:${sel.id}` : '';
    if (key === this.revealed) return;
    this.revealed = key;
    const target =
      sel?.kind === 'clip'
        ? this.clipEls.find((c) => c.ids.includes(sel.id))?.el
        : sel?.kind === 'node' || sel?.kind === 'param'
          ? this.nameEls.find((el) => el.dataset.id === sel.id)
          : undefined;
    target?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }

  /** The current step's span on the lanes, as last set. */
  private litSpan = '-';

  /** The selection last brought into view. */
  private revealed = '';

  private history(): void {
    const engine = this.editor.engine;
    this.undoButton.disabled = !this.editor.editable || !engine?.canUndo;
    this.redoButton.disabled = !this.editor.editable || !engine?.canRedo;
  }

  private scrubbing(el: HTMLElement): void {
    const seekTo = (e: PointerEvent) => {
      const rect = el.getBoundingClientRect();
      this.editor.seek(Math.max(0, Math.min(this.total - 1, Math.floor(((e.clientX - rect.left) / rect.width) * this.total))));
    };
    el.addEventListener('pointerdown', (e) => {
      try {
        el.setPointerCapture(e.pointerId);
      } catch {
        // synthetic pointer: no capture, a click still seeks
      }
      seekTo(e);
    });
    el.addEventListener('pointermove', (e) => {
      if (el.hasPointerCapture(e.pointerId)) seekTo(e);
    });
  }

  private resizeMove(e: PointerEvent): void {
    const r = this.resizing;
    if (!r) return;
    const frames = Math.max(1, Math.round(r.frames + (e.clientX - r.startX) / r.pxPerFrame));
    this.editor.update(() => JSON.stringify({ op: 'resizeBeat', id: r.id, frames }));
  }

  /** A clip being moved or resized (a camera move: all its clips): offset
   * and frames from the core, clamped to its beat. */
  private retiming?: {
    ids: string[];
    startX: number;
    offset: number;
    frames: number;
    resize: boolean;
    moved: boolean;
    pxPerFrame: number;
  };

  private retimeMove(e: PointerEvent): void {
    const r = this.retiming;
    if (!r) return;
    const delta = Math.round((e.clientX - r.startX) / r.pxPerFrame);
    if (!r.moved) {
      if (delta === 0) return;
      r.moved = true;
      this.editor.begin();
    }
    const engine = this.editor.engine!;
    const [offset, frames] = r.resize ? [r.offset, Math.max(1, r.frames + delta)] : [r.offset + delta, -1];
    this.editor.update(() =>
      r.ids.length > 1 ? engine.retimeClipsTx(JSON.stringify(r.ids), offset, frames) : engine.retimeClipTx(r.ids[0], offset, frames),
    );
  }

  private retimeEnd(): void {
    const r = this.retiming;
    if (!r) return;
    this.retiming = undefined;
    if (r.moved) this.editor.end();
  }

  private resizeEnd(): void {
    if (!this.resizing) return;
    this.resizing = undefined;
    this.editor.end();
  }
}
