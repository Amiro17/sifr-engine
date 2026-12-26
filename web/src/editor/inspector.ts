// Right panel: edit the selected node, param, clip or beat.
//
// Rows are generated from the core's type descriptions (`types()`), so a new
// node type gets an inspector for free. The panel is rebuilt only when the
// selection or the document's structure changes; on every frame, values and
// "where does an edit land" badges are refreshed in place, skipping the
// focused control so typing is never interrupted.

import type { BeatJson, CameraMoveInfo, ClipJson, EditTarget, NodeJson, PropInfo, PropJson, SceneState, TypeInfo, Value } from '../types';
import { isExpr } from '../types';
import { carriesFiles, extList, importFile, takes } from './files';
import type { Editor } from './store';
import { fmtNum, fmtValue, glyph, h, clipWords, kindIcon, typeIcon, typeTitle, words } from './ui';
import { easeCurve } from '../wasm/sifr.js';
import { figure } from './picker';
import { MathField, fnVars } from './mathfield';

/** The section that holds a node's shared props while they are left alone. */
const MORE = 'More';

/**
 * The props most drawn types share (opacity, turning and scaling, joining a
 * group, copies ...), found from the types themselves: those at least 30% of
 * them have. Colours stay out (they are what a thing looks like). A type
 * lists its own props first and the shared ones last; that last run of
 * shared props, while left at their default, unanimated and not an
 * expression, folds away under More, so what is particular to a type comes
 * first. A shared name earlier in the list (an image's `width`, its size)
 * is the type's own and stays.
 */
let sharedProps: { of: TypeInfo[]; names: Set<string> } | undefined;
function shared(types: TypeInfo[]): Set<string> {
  if (sharedProps?.of !== types) {
    const drawn = types.filter((t) => t.drawn);
    const count = new Map<string, number>();
    for (const t of drawn) for (const p of t.props) if (p.type !== 'color') count.set(p.name, (count.get(p.name) ?? 0) + 1);
    sharedProps = { of: types, names: new Set([...count].filter(([, c]) => c >= drawn.length * 0.3).map(([n]) => n)) };
  }
  return sharedProps.names;
}

/** Sections of the panel closed, by title (More starts closed); they stay as left while the page is open. */
const closedSections = new Set<string>([MORE]);

/** An ease's curve as a small drawing, its points from the core (never worked out here). */
function easeDrawing(): { el: SVGSVGElement; show: (name: string) => void } {
  const ns = 'http://www.w3.org/2000/svg';
  const el = document.createElementNS(ns, 'svg');
  el.setAttribute('class', 'ease-curve');
  el.setAttribute('viewBox', '0 0 100 40');
  el.setAttribute('preserveAspectRatio', 'none');
  el.setAttribute('aria-hidden', 'true');
  const base = document.createElementNS(ns, 'path');
  base.setAttribute('class', 'ease-base');
  const line = document.createElementNS(ns, 'path');
  line.setAttribute('class', 'ease-line');
  el.append(base, line);
  let shown = '';
  const show = (name: string) => {
    if (name === shown) return;
    shown = name;
    let ys: number[];
    try {
      ys = Array.from(easeCurve(name, 64));
    } catch {
      line.setAttribute('d', '');
      return;
    }
    // Room for eases that pass their ends (back, elastic, overshoot).
    const lo = Math.min(0, ...ys);
    const hi = Math.max(1, ...ys);
    const y = (v: number) => 36 - ((v - lo) / (hi - lo)) * 32;
    line.setAttribute('d', ys.map((v, i) => `${i ? 'L' : 'M'}${((i / (ys.length - 1)) * 100).toFixed(2)},${y(v).toFixed(2)}`).join(''));
    base.setAttribute('d', `M0,${y(0).toFixed(2)}H100M0,${y(1).toFixed(2)}H100`);
  };
  return { el, show };
}

// The core's `Ease::ALL`, in its order (crates/sifr-core/src/document.rs).
const EASES = [
  'smooth', 'linear', 'smoother', 'easeIn', 'easeOut', 'easeInOut', 'doubleSmooth', 'rushInto', 'rushFrom', 'overshoot',
  'easeInSine', 'easeOutSine', 'easeInOutSine', 'easeInQuad', 'easeOutQuad', 'easeInOutQuad',
  'easeInQuart', 'easeOutQuart', 'easeInOutQuart', 'easeInQuint', 'easeOutQuint', 'easeInOutQuint',
  'easeInExpo', 'easeOutExpo', 'easeInOutExpo', 'easeInCirc', 'easeOutCirc', 'easeInOutCirc',
  'easeInBack', 'easeInOutBack', 'easeInElastic', 'easeOutElastic', 'easeInOutElastic',
  'easeInBounce', 'easeOutBounce', 'easeInOutBounce',
];
/** How a create or exit clip brings its node in or out. */
const APPEAR_STYLES = ['auto', 'write', 'fade', 'grow'];
/** How an indicate clip draws attention. */
const INDICATE_STYLES = ['pulse', 'box', 'circle', 'flash', 'trace', 'spotlight'];

export class Inspector {
  private updaters: (() => void)[] = [];
  private signature = '';

  constructor(
    private editor: Editor,
    private root: HTMLElement,
  ) {
    editor.on('selection', () => this.build(true));
    editor.on('doc', () => this.build(false));
    editor.on('frame', () => this.follow());
    // A file arrived or failed: the rows that name it say so.
    editor.on('assets', () => this.update());
    // Coming on screen: the values were not followed while hidden.
    new ResizeObserver((entries) => {
      const box = entries[entries.length - 1].contentRect;
      this.onScreen = box.width > 0 && box.height > 0;
      this.follow();
    }).observe(root);
  }

  /** Whether the panel takes any room on the page (from its size, so asking
   * does not make the browser lay the page out). */
  private onScreen = true;

  /** The frames and revision the values were last brought up to date for. */
  private fresh?: { revision: number; first: number; last: number };

  /** The playhead moved: show the values there, if they can have changed. */
  private follow(): void {
    // Not while the panel is off screen (the simple view), nor for another
    // frame of the same still run, where every value is the same.
    if (!this.onScreen) {
      this.fresh = undefined;
      return;
    }
    const frame = this.editor.frame;
    const f = this.fresh;
    if (f && f.revision === this.editor.revision && f.first <= frame && frame <= f.last) return;
    this.update();
  }

  private build(force: boolean): void {
    // Never rebuild under an open gesture (an open colour picker, a drag):
    // the store emits `doc` again when the gesture ends.
    if (!force && this.editor.inGesture) {
      this.update();
      return;
    }
    const sig = this.structure();
    if (!force && sig === this.signature) {
      this.update();
      return;
    }
    this.signature = sig;
    this.updaters = [];
    const sel = this.editor.selection;
    const doc = this.editor.doc;
    let content: HTMLElement[];
    if (!sel || !doc) content = [this.empty()];
    else if (sel.kind === 'node' && this.editor.selectedNodes.length > 1) content = this.manyPanel(this.editor.selectedNodes);
    else if (sel.kind === 'node') content = this.nodePanel(sel.id);
    else if (sel.kind === 'param') content = this.paramPanel(sel.id);
    else if (sel.kind === 'clip') content = this.clipPanel(sel.id);
    else content = this.beatPanel(sel.id);
    this.root.replaceChildren(...content);
    this.update();
  }

  /** What the panel's layout depends on (not the values shown in it). */
  private structure(): string {
    const sel = this.editor.selection;
    const doc = this.editor.doc;
    if (!sel || !doc) return 'none';
    const ids = doc.nodes.map((n) => `${n.id}:${n.type}`).join(',');
    if (this.editor.selectedNodes.length > 1) return `many|${this.editor.selectedNodes.join(',')}|${ids}|${this.editor.editable}`;
    if (sel.kind === 'node') {
      const node = doc.nodes.find((n) => n.id === sel.id);
      const kinds = node ? Object.entries(node.props).map(([k, v]) => `${k}=${isExpr(v) ? 'ƒ' : 'c'}`) : [];
      return `node|${sel.id}|${kinds.join(';')}|${ids}|${this.editor.editable}`;
    }
    if (sel.kind === 'clip') {
      const clip = doc.beats.flatMap((b) => b.clips).find((c) => c.id === sel.id);
      // Rows shown only for some styles (origin), cued clips (no offset) or
      // clips placed by another (the offset's meaning).
      const shape = clip
        ? `${(clip as { style?: string }).style ?? ''}|${'cue' in clip}|${'node' in clip ? clip.node : ''}|${clip.after ?? ''}|${clip.with ?? ''}`
        : '';
      // A camera move's panel lists its clips.
      const move = this.moveOf(sel.id)?.clips.join(',') ?? '';
      return `clip|${sel.id}|${clip?.type}|${shape}|${move}|${ids}|${doc.params.map((p) => p.id).join(',')}|${this.editor.editable}`;
    }
    return `${sel.kind}|${sel.id}|${this.editor.editable}`;
  }

  private update(): void {
    const [first, last] = this.editor.still();
    this.fresh = { revision: this.editor.revision, first, last };
    for (const fn of this.updaters) fn();
  }

  private empty(): HTMLElement {
    return h(
      'div',
      { class: 'muted empty-panel' },
      this.editor.editable
        ? 'Click an object on the canvas or in the list, or an animation on the timeline, to change it here. Drag objects on the canvas to move them.'
        : 'View only. Start the editor with `npm --prefix web run dev -- <scene.json>` to edit a file.',
    );
  }

  // --------------------------------------------------------- shared bits

  /** The panel's title: a mark saying what it is (the type's icon, a clip's kind, a step's number), the name, what it is in words. */
  /**
   * The panel's title: a mark (the type's picture, or a clip's kind, a
   * step's number), the name over what it is, and Delete as an icon at its
   * right; then the help, then what can be done to it as a row of tiles.
   */
  private header(mark: Node | null, title: string, subtitle: string, help?: string, ...actions: HTMLElement[]): HTMLElement {
    const remove = actions.filter((a) => a.classList.contains('danger'));
    const rest = actions.filter((a) => !a.classList.contains('danger'));
    const plain = help?.replace(/`/g, '');
    const helpEl = plain ? h('div', { class: 'muted help', title: plain }, plain) : null;
    // Long help folds to two lines; a click shows it all.
    helpEl?.addEventListener('click', () => helpEl.classList.toggle('open'));
    return h(
      'div',
      { class: 'panel-head' },
      h('div', { class: 'title' },
        mark ? h('span', { class: `head-mark${mark instanceof HTMLImageElement ? ' head-figure' : ''}`, 'aria-hidden': 'true' }, mark) : null,
        h('span', { class: 'head-words' }, h('strong', { title }, title), h('span', { class: 'head-sub' }, h('span', { class: 'tag' }, subtitle))),
        remove.length ? h('span', { class: 'head-tools' }, ...remove) : null,
      ),
      helpEl,
      rest.length ? h('div', { class: 'actions' }, ...rest) : null,
    );
  }

  /**
   * One of the header's actions: a tile with its icon (coloured as the clip
   * it adds, `kind`) and its words. A `danger` one (Delete) is an icon at
   * the title's right, named for screen readers. `always` keeps it usable
   * when the scene is only viewed (going somewhere edits nothing).
   */
  private button(
    label: string,
    title: string,
    onclick: () => void,
    danger = false,
    look: { icon?: string; kind?: string; always?: boolean } = {},
  ): HTMLButtonElement {
    const disabled = !look.always && !this.editor.editable;
    if (danger) return h('button', { class: 'danger head-delete', type: 'button', title, 'aria-label': label, disabled, onclick }, glyph('trash'));
    return h(
      'button',
      { class: 'act', type: 'button', title, disabled, onclick, ...(look.kind ? { 'data-kind': look.kind } : {}) },
      look.icon ? glyph(look.icon) : null,
      h('span', { class: 'act-word' }, label),
    );
  }

  /** A titled group of rows; its title opens and closes it. */
  private section(title: string, ...rows: (HTMLElement | null)[]): HTMLElement {
    const closed = closedSections.has(title);
    const count = rows.filter(Boolean).length;
    const body = h('div', { class: 'insp-body' }, ...rows);
    const el = h('section', { class: `insp-section${closed ? ' closed' : ''}` });
    const head = h('button', {
      type: 'button',
      class: 'insp-head',
      'aria-expanded': String(!closed),
      onclick: () => {
        const close = !el.classList.contains('closed');
        el.classList.toggle('closed', close);
        head.setAttribute('aria-expanded', String(!close));
        if (close) closedSections.add(title);
        else closedSections.delete(title);
      },
    },
      h('span', { class: 'insp-title' }, title),
      count ? h('span', { class: 'insp-count' }, String(count)) : null,
      h('span', { class: 'insp-rule', 'aria-hidden': 'true' }),
      h('span', { class: 'insp-chevron', 'aria-hidden': 'true' }),
    );
    el.append(head, body);
    return el;
  }

  /** A labelled row; the label reads as words (`labelSize` → "Label size"), its name and help in the tooltip. */
  private row(label: string, help: string, control: HTMLElement, ...extra: (HTMLElement | null)[]): HTMLElement {
    return h('div', { class: 'field' }, h('label', { title: `${label}: ${help}` }, words(label)), h('div', { class: 'control' }, control, ...extra));
  }

  /** A row whose field needs the panel's width (math): the name and its
   * buttons on one line, the field under them. */
  private wideRow(label: string, help: string, control: HTMLElement, ...extra: (HTMLElement | null)[]): HTMLElement {
    return h(
      'div',
      { class: 'field wide' },
      h('label', { title: `${label}: ${help}` }, words(label)),
      h('div', { class: 'tools' }, ...extra),
      h('div', { class: 'control' }, control),
    );
  }

  /** Where a row's button would be, kept empty, so the fields of rows
   * with and without it line up. */
  private slot(): HTMLElement {
    return h('span', { class: 'icon slot', 'aria-hidden': 'true' });
  }

  /** A math field kept up to date with the document. */
  private math(o: ConstructorParameters<typeof MathField>[0]): HTMLElement {
    const field = new MathField({ ...o, disabled: !this.editor.editable });
    this.updaters.push(() => field.refresh());
    return field.el;
  }

  /** Keep an input showing `get()` unless the user is typing in it. */
  private bind(input: HTMLInputElement | HTMLSelectElement, get: () => string): void {
    this.updaters.push(() => {
      if (document.activeElement !== input) input.value = get();
    });
  }

  private numberInput(get: () => number | undefined, commit: (v: number) => void): HTMLInputElement {
    const input = h('input', { type: 'text', inputmode: 'decimal', class: 'num', disabled: !this.editor.editable });
    input.addEventListener('change', () => {
      const v = Number(input.value);
      if (input.value.trim() !== '' && Number.isFinite(v)) commit(v);
      else this.update();
    });
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') input.blur();
    });
    this.bind(input, () => {
      const v = get();
      return v === undefined ? '' : fmtNum(v);
    });
    return input;
  }

  private vectorInput(n: number, get: () => number[] | undefined, commit: (v: number[]) => void): HTMLElement {
    const inputs: HTMLInputElement[] = [];
    for (let i = 0; i < n; i++) {
      inputs.push(
        this.numberInput(
          () => get()?.[i],
          (v) => {
            const current = get() ?? new Array<number>(n).fill(0);
            const next = [...current];
            next[i] = v;
            commit(next);
          },
        ),
      );
    }
    // Each number with its axis (x, y, z) inside its field.
    return h('div', { class: 'vec' }, ...inputs.map((input, i) => {
      const axis = 'xyzw'[i] ?? String(i + 1);
      return h('label', { class: 'axis', 'data-axis': axis }, h('span', { class: 'axis-k' }, axis), input);
    }));
  }

  /** "There and back": every other play of a tween runs backwards. */
  private alternateRow(get: () => boolean, commit: (on: boolean) => void): HTMLElement {
    const box = h('input', { type: 'checkbox', disabled: !this.editor.editable }) as HTMLInputElement;
    box.addEventListener('change', () => commit(box.checked));
    this.updaters.push(() => {
      box.checked = get();
    });
    return this.row('alternate', 'Every other play runs backwards, so it goes there and back (an even number of plays ends where it began)', box);
  }

  private textInput(get: () => string, commit: (v: string) => void, cls = ''): HTMLInputElement {
    const input = h('input', { type: 'text', class: cls, spellcheck: false, disabled: !this.editor.editable });
    input.addEventListener('change', () => commit(input.value));
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') input.blur();
    });
    this.bind(input, get);
    return input;
  }

  /**
   * A prop naming a file: its name as text, and Choose, which brings a file
   * from this computer in beside the scene and names it (see files.ts).
   * Returns the field, the button and what brings a file in (for a drop).
   */
  private fileInput(path: string, exts: string[], get: () => string, commit: (v: string) => void): [HTMLInputElement, HTMLElement, (file?: File) => void] {
    const editor = this.editor;
    const input = this.textInput(get, commit, 'file-name');
    const picker = h('input', { type: 'file', accept: exts.map((e) => `.${e}`).join(',') });
    picker.hidden = true;
    const choose = h('button', {
      class: 'icon file-choose',
      title: `Choose a ${extList(exts)} file from this computer (or drop one on this row)`,
      'aria-label': 'Choose a file',
      disabled: !editor.editable,
      onclick: () => picker.click(),
    }, glyph('picture'), picker);
    const bring = (file?: File) => {
      if (!file || !editor.editable) return;
      choose.classList.add('busy');
      importFile(editor, file, path)
        .catch((err: unknown) => editor.complain(err))
        .finally(() => choose.classList.remove('busy'));
    };
    picker.addEventListener('change', () => {
      bring(picker.files?.[0]);
      picker.value = '';
    });
    picker.addEventListener('click', (e) => e.stopPropagation());
    return [input, choose, bring];
  }

  /** A row that takes a file dropped on it (from outside the page). */
  private dropTarget(row: HTMLElement, bring: (file?: File) => void): HTMLElement {
    let depth = 0;
    const over = (on: boolean) => row.classList.toggle('drop', on);
    row.addEventListener('dragenter', (e) => {
      if (!carriesFiles(e) || !this.editor.editable) return;
      depth++;
      over(true);
    });
    row.addEventListener('dragleave', () => {
      depth = Math.max(0, depth - 1);
      if (!depth) over(false);
    });
    row.addEventListener('dragover', (e) => {
      if (!carriesFiles(e) || !this.editor.editable) return;
      e.preventDefault();
      e.dataTransfer!.dropEffect = 'copy';
    });
    row.addEventListener('drop', (e) => {
      if (!carriesFiles(e)) return;
      e.preventDefault();
      depth = 0;
      over(false);
      bring(e.dataTransfer?.files[0]);
    });
    return row;
  }

  private select(options: [string, string][], get: () => string, commit: (v: string) => void): HTMLSelectElement {
    const select = h('select', { disabled: !this.editor.editable }, ...options.map(([v, l]) => h('option', { value: v }, l)));
    select.addEventListener('change', () => commit(select.value));
    this.bind(select, get);
    return select;
  }

  /** A badge saying where an edit at this frame lands; disables inputs mid-tween. */
  private targetBadge(path: string, controls: () => HTMLElement[]): HTMLElement {
    const badge = h('span', { class: 'badge' });
    this.updaters.push(() => {
      const t: EditTarget | undefined = this.editor.editTarget(path);
      const animating = t?.kind === 'animating';
      badge.className = `badge ${t?.kind ?? ''}`;
      badge.textContent = t?.kind === 'tweenEnd' ? `→ ${t.clip}` : animating ? `◆ ${t.clip}` : '';
      badge.title =
        t?.kind === 'tweenEnd'
          ? `Edits here change the end value of clip ${t.clip}.`
          : t?.kind === 'animating'
            ? `Animated by clip ${t.clip} at this frame. Edit at frame ${t.before}${t.after !== undefined ? ` or ${t.after}` : ''}, or change the clip's end value.`
            : 'Edits here change the value in the document.';
      for (const el of controls()) {
        el.querySelectorAll<HTMLInputElement>('input, select').forEach((i) => (i.disabled = !this.editor.editable || animating));
        if (el instanceof HTMLInputElement) el.disabled = !this.editor.editable || animating;
      }
    });
    return badge;
  }

  private addTween(target: string): void {
    const beat = this.editor.currentBeat();
    const value = this.currentValue(target);
    if (!beat || value === undefined) return;
    const id = this.editor.freshId('tw');
    const clip = { id, type: 'tween', target, to: value, offset: this.editor.frame - beat.start };
    if (this.editor.tryApply({ op: 'addClip', beat: beat.id, clip })) this.editor.select({ kind: 'clip', id });
  }

  private currentValue(path: string): Value | undefined {
    const scene = this.editor.scene();
    if (!scene) return undefined;
    const [node, prop] = path.split('.');
    if (prop === undefined) return scene.params[node];
    return scene.nodes.find((n) => n.id === node)?.props[prop];
  }

  // ---------------------------------------------------- several nodes

  private manyPanel(ids: string[]): HTMLElement[] {
    const editor = this.editor;
    return [
      this.header(typeIcon(undefined), `${ids.length} objects`, 'selected', 'Shift-click on the canvas or in the list adds or removes objects. Drag any of them to move them all.',
        this.button('Group', 'Put these objects in a new group (nothing moves)', () => {
          try {
            const tx = editor.engine!.groupTx(JSON.stringify(ids));
            const id = (JSON.parse(tx) as { ops: { node: { id: string } }[] }).ops[0].node.id;
            if (editor.tryApply(tx)) editor.select({ kind: 'node', id });
          } catch (err) {
            editor.complain(err);
          }
        }, false, { icon: 'group' }),
        this.button('Delete', 'Delete these objects and their animations (Del)', () => {
          try {
            editor.tryApply(editor.engine!.removeNodesTx(JSON.stringify(ids)));
          } catch (err) {
            editor.complain(err);
          }
        }, true)),
      h('div', { class: 'muted state' }, ids.join(', ')),
    ];
  }

  // ---------------------------------------------------------------- node

  private nodePanel(id: string): HTMLElement[] {
    const editor = this.editor;
    const node = (): NodeJson | undefined => editor.doc!.nodes.find((n) => n.id === id);
    const n = node();
    if (!n) return [this.empty()];
    const type = editor.typeOf(n.type);
    // Morph targets: the same type, or any type of the same morph family.
    const peers = editor.doc!.nodes.filter(
      (o) => o.id !== id && (o.type === n.type || (!!type?.family && editor.typeOf(o.type)?.family === type.family)),
    );
    const actions = [
      this.button('Animate in', 'Make it appear (drawn on, grown or faded in) from the playhead, in this step', () => {
        const beat = editor.currentBeat();
        if (!beat) return;
        const cid = editor.freshId('cr');
        const clip = { id: cid, type: 'create', node: id, offset: editor.frame - beat.start };
        if (editor.tryApply({ op: 'addClip', beat: beat.id, clip })) editor.select({ kind: 'clip', id: cid });
      }, false, { icon: 'enter', kind: 'create' }),
      this.button('Animate out', 'Make it disappear (its appearance in reverse) from the playhead to the end of the step', () => {
        const beat = editor.currentBeat();
        if (!beat) return;
        const cid = editor.freshId('ex');
        const clip = { id: cid, type: 'exit', node: id, offset: editor.frame - beat.start };
        if (editor.tryApply({ op: 'addClip', beat: beat.id, clip })) editor.select({ kind: 'clip', id: cid });
      }, false, { icon: 'leave', kind: 'exit' }),
      this.button('Highlight', 'Draw attention to it briefly (it swells and takes a colour) from the playhead to the end of the step', () => {
        const beat = editor.currentBeat();
        if (!beat) return;
        const cid = editor.freshId('in');
        const clip = { id: cid, type: 'indicate', node: id, offset: editor.frame - beat.start };
        if (editor.tryApply({ op: 'addClip', beat: beat.id, clip })) editor.select({ kind: 'clip', id: cid });
      }, false, { icon: 'spark', kind: 'indicate' }),
      ...(peers.length
        ? [
            this.button(`Transform into ${peers[0].id}`, `Turn it into ${peers[0].id} from the playhead (another ${type?.family ? `${type.family}-family object` : n.type}); the clip can name another`, () => {
              const beat = editor.currentBeat();
              if (!beat) return;
              const cid = editor.freshId('mo');
              const clip = { id: cid, type: 'morph', from: id, to: peers[0].id, offset: editor.frame - beat.start };
              if (editor.tryApply({ op: 'addClip', beat: beat.id, clip })) editor.select({ kind: 'clip', id: cid });
            }, false, { icon: 'morph', kind: 'morph' }),
          ]
        : []),
      this.button('Delete', 'Delete this object and its animations (Del)', () => {
        try {
          editor.tryApply(editor.engine!.removeNodeTx(id));
        } catch (err) {
          editor.complain(err);
        }
      }, true),
    ];
    // Whether it shows at the playhead, as a dot and a word beside what it is.
    const visibility = h('span', { class: 'head-status', title: 'At the playhead' });
    this.updaters.push(() => {
      const s = editor.scene()?.nodes.find((x) => x.id === id);
      const state = !s ? '' : !s.visible ? 'off' : s.created < 1 ? 'appearing' : 'on';
      visibility.dataset.state = state;
      visibility.textContent = state === 'off' ? 'Not shown here' : state === 'appearing' ? `Appearing ${Math.round(s!.created * 100)}%` : state === 'on' ? 'On screen' : '';
    });
    // What is particular to it first; shared props left alone fold under More.
    const common = shared(editor.types);
    const animated = (prop: string) => editor.doc!.beats.some((b) => b.clips.some((c) => c.type === 'tween' && c.target === `${id}.${prop}`));
    const props = type?.props ?? [];
    let tail = props.length;
    while (tail > 0 && common.has(props[tail - 1].name)) tail--;
    const folds = (prop: PropInfo, i: number) =>
      i >= tail && !prop.required && !type?.handles.includes(prop.name) && n.props[prop.name] === undefined && !animated(prop.name);
    const rows = props.filter((p, i) => !folds(p, i)).map((prop) => this.propRow(id, prop, node));
    const more = props.filter(folds).map((prop) => this.propRow(id, prop, node));
    // The mark is the type's own picture, as the Add object dialog shows it;
    // its icon where the picture cannot be drawn.
    const picture = figure(n.type);
    const head = this.header(
      picture ? h('img', { src: picture, alt: '', draggable: 'false' }) : typeIcon(type),
      id, typeTitle(type, n.type), type?.help, ...actions,
    );
    head.querySelector('.head-sub')?.append(visibility);
    // The tiles add an animation where the playhead is: say so over them.
    head.querySelector('.actions')?.before(h('div', { class: 'act-label' }, 'At the playhead'));
    return [
      head,
      this.section('Properties', ...rows),
      ...(more.length ? [this.section(MORE, ...more)] : []),
    ];
  }

  private propRow(nodeId: string, prop: PropInfo, node: () => NodeJson | undefined): HTMLElement {
    const editor = this.editor;
    const path = `${nodeId}.${prop.name}`;
    const raw = (): PropJson | undefined => node()?.props[prop.name];
    const resolved = (): Value | undefined =>
      editor.scene()?.nodes.find((n) => n.id === nodeId)?.props[prop.name];
    const setProp = (value: PropJson | null) => editor.tryApply({ op: 'setProp', node: nodeId, prop: prop.name, value });
    const vec = /^vec(\d+)$/.exec(prop.type);
    const current = raw();
    const help = `${prop.help} (${prop.type}${prop.default !== undefined ? `, default ${fmtValue(prop.default)}` : ''})`;

    // The row says what it holds: left at the type's default (dim), set in
    // the scene (marked), or changed by an animation (its key lit).
    const tweened = () => editor.doc!.beats.some((b) => b.clips.some((c) => c.type === 'tween' && c.target === path));
    const mark = (field: HTMLElement): HTMLElement => {
      this.updaters.push(() => {
        const r = raw();
        const animated = tweened();
        field.classList.toggle('unset', r === undefined && !prop.required);
        field.classList.toggle('set', r !== undefined && !prop.required);
        field.classList.toggle('animated', animated);
        field.querySelector('.icon.key')?.classList.toggle('on', animated);
      });
      return field;
    };

    const reset =
      !prop.required && current !== undefined
        ? h('button', { class: 'icon', title: 'Reset to default', disabled: !editor.editable, onclick: () => setProp(null) }, glyph('reset'))
        : null;

    // Function props (a plot's fn) and expression-valued props: edit the source.
    if (prop.type.startsWith('fn(') || isExpr(current)) {
      const source = () => {
        const r = raw();
        return isExpr(r) ? r.expr : '';
      };
      const isFn = prop.type.startsWith('fn(');
      const field = this.math({
        kind: 'expr',
        get: source,
        commit: (v) => editor.apply({ op: 'setProp', node: nodeId, prop: prop.name, value: { expr: v } }),
        vars: isFn ? fnVars(prop.type) : undefined,
        params: () => editor.doc?.params.map((p) => p.id) ?? [],
        value: isFn
          ? undefined
          : () => {
              const v = resolved();
              return v === undefined ? '' : `= ${fmtValue(v)}`;
            },
      });
      const toConst =
        !prop.type.startsWith('fn(') && prop.animatable
          ? h('button', {
              class: 'icon on',
              title: 'Replace the expression with its current value',
              disabled: !editor.editable,
              onclick: () => {
                const v = resolved();
                if (v !== undefined) setProp(v);
              },
            }, glyph('expr'))
          : null;
      return mark(this.wideRow(prop.name, help, field, toConst, reset));
    }

    let control: HTMLElement;
    if (prop.type === 'number') {
      control = this.numberInput(
        () => resolved() as number | undefined,
        (v) => editor.setValue(path, v),
      );
    } else if (vec) {
      control = this.vectorInput(Number(vec[1]), () => resolved() as number[] | undefined, (v) => editor.setValue(path, v));
    } else if (prop.type === 'color') {
      const text = this.textInput(() => String(resolved() ?? ''), (v) => editor.setValue(path, v), 'color-text');
      const picker = h('input', { type: 'color', disabled: !editor.editable, title: 'Pick a colour' });
      this.bind(picker, () => {
        const v = String(resolved() ?? '');
        return /^#[0-9a-f]{6}$/i.test(v) ? v : /^#[0-9a-f]{8}$/i.test(v) ? v.slice(0, 7) : '#ffffff';
      });
      let active = false;
      picker.addEventListener('input', () => {
        if (!active) {
          editor.begin();
          active = true;
        }
        editor.update(() => editor.engine!.setValueTx(path, editor.frame, JSON.stringify(picker.value)));
      });
      picker.addEventListener('change', () => {
        active = false;
        editor.end();
      });
      // Unset, with no default: says so, its swatch faded.
      text.placeholder = prop.default !== undefined ? fmtValue(prop.default) : 'none';
      control = h('div', { class: 'color' }, picker, text);
      const box = control;
      this.updaters.push(() => box.classList.toggle('none', resolved() === undefined));
    } else if (prop.type === 'choice' && prop.options) {
      control = this.select(prop.options.map((o) => [o, o]), () => String(resolved() ?? ''), (v) => editor.setValue(path, v));
    } else if (prop.type === 'points' || prop.type === 'numbers') {
      const what = prop.type === 'points' ? 'a list of points [x1, y1, x2, y2, ...]' : 'a list of numbers [a, b, c, ...]';
      control = this.textInput(() => JSON.stringify(resolved() ?? []), (v) => {
        // `[1, 2, 3]`, or the numbers alone: `1, 2, 3`.
        const text = v.trim().startsWith('[') ? v : `[${v}]`;
        try {
          const list = JSON.parse(text) as unknown;
          if (!Array.isArray(list) || !list.every((x) => typeof x === 'number')) throw new Error(what);
          editor.setValue(path, list as Value);
        } catch {
          editor.complain({ code: 'json', message: `\`${v}\` is not ${what}` });
          this.update();
        }
      }, 'num');
    } else if (prop.type === 'bool') {
      const box = h('input', { type: 'checkbox', disabled: !editor.editable });
      box.addEventListener('change', () => editor.setValue(path, box.checked));
      this.updaters.push(() => {
        box.checked = resolved() === true;
      });
      control = box;
    } else if (prop.type === 'code' || prop.type === 'label') {
      // Several lines: a text area, saved when it loses focus.
      const rows = prop.type === 'code' ? 6 : 3;
      const area = h('textarea', { rows, spellcheck: false, class: prop.type === 'code' ? 'code' : 'label', disabled: !editor.editable }) as HTMLTextAreaElement;
      area.value = String(resolved() ?? '');
      area.onchange = () => editor.setValue(path, area.value);
      this.updaters.push(() => {
        if (document.activeElement !== area) area.value = String(resolved() ?? '');
      });
      control = area;
    } else if (prop.type === 'tex') {
      // A formula's TeX: written in a math field that shows it as it is typed.
      const field = this.math({
        kind: 'tex',
        get: () => String(resolved() ?? ''),
        commit: (v) => editor.apply(editor.engine!.setValueTx(path, editor.frame, JSON.stringify(v))),
      });
      return mark(this.wideRow(prop.name, help, field, reset));
    } else if (prop.type.startsWith('ref')) {
      const want = /^ref<(.+)>$/.exec(prop.type)?.[1];
      const choices = editor.doc!.nodes.filter((n) => n.id !== nodeId && (!want || want.split('|').includes(n.type)));
      const options: [string, string][] = [
        ...(prop.required ? [] : [['', '(none)'] as [string, string]]),
        ...choices.map((n) => [n.id, n.id] as [string, string]),
      ];
      control = this.select(options, () => String(resolved() ?? ''), (v) => {
        if (v === '') setProp(null);
        else editor.setValue(path, v);
      });
    } else if (takes(prop).length) {
      // A file the node draws: its name, or a file from this computer brought in beside the scene.
      const [input, choose, bring] = this.fileInput(path, takes(prop), () => String(resolved() ?? ''), (v) => editor.setValue(path, v));
      const row = this.dropTarget(mark(this.row(prop.name, help, input, choose, reset)), bring);
      // Why the file cannot be drawn (it shows as a crossed box), for as long
      // as that holds: not there (a placeholder, or a scene from elsewhere),
      // or there and refused.
      const note = h('div', { class: 'file-note', role: 'status' });
      note.hidden = true;
      row.append(note);
      this.updaters.push(() => {
        const src = String(resolved() ?? '');
        const asset = editor.info?.assets?.find((a) => a.src === src);
        const why =
          asset?.status === 'failed'
            ? `Not drawn: ${asset.problem ?? 'it cannot be drawn'}`
            : asset?.status === 'missing' && src
              ? `No file \`${src}\` beside the scene yet: choose one, or drop it on this row.`
              : '';
        note.hidden = !why;
        note.textContent = why;
      });
      return row;
    } else {
      const input = this.textInput(() => String(resolved() ?? ''), (v) => editor.setValue(path, v));
      input.placeholder = prop.default !== undefined ? fmtValue(prop.default) : 'none';
      control = input;
    }

    if (!prop.animatable) return mark(this.row(prop.name, help, control, reset ?? this.slot()));
    const toExpr = h('button', {
      class: 'icon',
      title: 'Make this an expression (it can then read params and other nodes)',
      disabled: !editor.editable,
      onclick: () => {
        const v = resolved();
        if (v !== undefined) setProp({ expr: Array.isArray(v) ? `[${v.map(fmtNum).join(', ')}]` : fmtNum(v as number) });
      },
    }, glyph('expr'));
    const animate = h('button', {
      class: 'icon key',
      title: 'Animate: add a tween from the current frame to the end of the beat, ending at the current value',
      disabled: !editor.editable,
      onclick: () => this.addTween(path),
    }, glyph('key'));
    const badge = this.targetBadge(path, () => [control]);
    return mark(this.row(prop.name, help, control, badge, toExpr, animate, reset ?? this.slot()));
  }

  // --------------------------------------------------------------- param

  private paramPanel(id: string): HTMLElement[] {
    const editor = this.editor;
    const param = editor.doc!.params.find((p) => p.id === id);
    if (!param) return [this.empty()];
    const resolved = () => editor.scene()?.params[id];
    let control: HTMLElement;
    if (Array.isArray(param.value)) {
      control = this.vectorInput(param.value.length, () => resolved() as number[] | undefined, (v) => editor.setValue(id, v));
    } else {
      control = this.numberInput(() => resolved() as number | undefined, (v) => editor.setValue(id, v));
    }
    const badge = this.targetBadge(id, () => [control]);
    const animate = h('button', {
      class: 'icon key',
      title: 'Animate: add a tween from the current frame to the end of the beat',
      disabled: !editor.editable,
      onclick: () => this.addTween(id),
    }, glyph('key'));
    this.updaters.push(() => {
      animate.classList.toggle('on', editor.doc!.beats.some((b) => b.clips.some((c) => c.type === 'tween' && c.target === id)));
    });
    const readers = editor.doc!.nodes
      .filter((n) => Object.values(n.props).some((p) => isExpr(p) && new RegExp(`\\b${id}\\b`).test(p.expr)))
      .map((n) => n.id);
    return [
      this.header(h('span', { class: 'head-sym' }, '='), id, 'value', 'A named number. Objects can follow it (in an expression), and an animation can change it over time.',
        this.button('Delete', 'Delete this value', () => editor.tryApply({ op: 'removeParam', id }), true)),
      this.row('value', 'The value at this frame', control, badge, animate),
      h('div', { class: 'muted state' }, readers.length ? `read by ${readers.join(', ')}` : 'not read by any expression'),
    ];
  }

  // ---------------------------------------------------------------- clip

  private clipPanel(id: string): HTMLElement[] {
    const editor = this.editor;
    // A clip of a camera move is edited with the move.
    const move = this.moveOf(id);
    if (move) return this.movePanel(move);
    const find = (): { beat: BeatJson; clip: ClipJson } | undefined => {
      for (const beat of editor.doc!.beats) {
        const clip = beat.clips.find((c) => c.id === id);
        if (clip) return { beat, clip };
      }
      return undefined;
    };
    const found = find();
    if (!found) return [this.empty()];
    const setClip = (change: (clip: ClipJson & Record<string, unknown>) => void) => {
      const current = find();
      if (!current) return;
      const clip = structuredClone(current.clip) as ClipJson & Record<string, unknown>;
      change(clip);
      editor.tryApply({ op: 'setClip', clip });
    };
    const field = <K extends string>(key: K) => () => {
      const c = find()?.clip as Record<string, unknown> | undefined;
      return c?.[key];
    };
    const span = editor.info?.beats.flatMap((b) => b.clips).find((c) => c.id === id);
    const nodes: [string, string][] = editor.doc!.nodes.map((n) => [n.id, `${n.id} (${n.type})`]);
    // A clip on a formula can name one of its parts (\part{name}{...}).
    const partRow = (help: string): HTMLElement[] => {
      const parts = editor.info?.nodes.find((n) => n.id === field('node')())?.parts ?? [];
      if (parts.length === 0 && field('part')() === undefined) return [];
      const options: [string, string][] = [['', '(the whole node)'], ...parts.map((p) => [p, p] as [string, string])];
      return [
        this.row('part', help, this.select(options, () => String(field('part')() ?? ''), (v) =>
          setClip((c) => {
            if (v === '') delete c.part;
            else c.part = v;
          }),
        )),
      ];
    };
    const styleRow = (styles: string[], fallback: string, help: string): HTMLElement =>
      this.row('style', help, this.select(styles.map((s) => [s, s]), () => String(field('style')() ?? fallback), (v) =>
        setClip((c) => {
          if (v === fallback) delete c.style;
          else c.style = v;
          // Only `grow` has an origin.
          if (v !== 'grow') delete c.origin;
        }),
      ));
    const cues = editor.info?.cues ?? [];
    const cued = field('cue')() !== undefined;
    const anchored = found.clip.after !== undefined || found.clip.with !== undefined;
    // Clips it can start by: not itself, and not one placed (through others) by it.
    const anchorOf = (cid: string) => {
      const c = found.beat.clips.find((x) => x.id === cid);
      return c?.after ?? c?.with;
    };
    const follows = (cid: string) => {
      const seen = new Set<string>();
      for (let at: string | undefined = cid; at !== undefined && !seen.has(at); at = anchorOf(at)) {
        if (at === id) return true;
        seen.add(at);
      }
      return false;
    };
    const peers = found.beat.clips.filter((c) => !follows(c.id));
    const rows: HTMLElement[] = [
      this.row('beat', 'The beat this clip belongs to', h('span', {}, found.beat.id)),
      ...(cues.length > 0 || cued
        ? [
            this.row('cue', 'Start on a word of the narration (marked in a track\'s caption with brackets, like [slope])', this.select(
              [['', '(none: use the offset)'], ...cues.map((c) => [c, c] as [string, string])],
              () => String(field('cue')() ?? ''),
              (v) =>
                setClip((c) => {
                  if (v === '') delete c.cue;
                  else {
                    c.cue = v;
                    delete c.offset;
                  }
                }),
            )),
          ]
        : []),
      ...(cued || peers.length === 0
        ? []
        : [
            this.row('start', 'Where it starts: in the beat (at its offset), after another clip of the beat ends, or with it as it starts (plus the offset). Placed by another clip, it moves when that one does', this.select(
              [['', 'in the beat'], ...peers.flatMap((c) => [[`after:${c.id}`, `after ${c.id}`], [`with:${c.id}`, `with ${c.id}`]] as [string, string][])],
              () => {
                const c = find()?.clip;
                return c?.after ? `after:${c.after}` : c?.with ? `with:${c.with}` : '';
              },
              (v) =>
                setClip((c) => {
                  // Keep the clip where it is: its offset counts from the new point.
                  const beatStart = editor.info?.beats.find((b) => b.id === found.beat.id)?.start ?? 0;
                  const spans = editor.info?.beats.flatMap((b) => b.clips) ?? [];
                  const own = spans.find((s) => s.id === id);
                  const start = own ? own.start - beatStart : Math.max(0, c.offset ?? 0);
                  delete c.after;
                  delete c.with;
                  let point = 0;
                  if (v !== '') {
                    const [side, other] = v.split(':');
                    const anchor = spans.find((s) => s.id === other);
                    point = anchor ? (side === 'after' ? anchor.end : anchor.start) - beatStart : 0;
                    if (side === 'after') c.after = other;
                    else c.with = other;
                  }
                  if (start - point === 0) delete c.offset;
                  else c.offset = start - point;
                }),
            )),
          ]),
      ...(cued
        ? []
        : [
            this.row('offset', anchored ? 'Frames from the clip it starts by (negative starts before that point)' : 'Frames from the start of the beat', this.numberInput(() => field('offset')() as number ?? 0, (v) =>
              setClip((c) => {
                const n = anchored ? Math.round(v) : Math.max(0, Math.round(v));
                if (n === 0) delete c.offset;
                else c.offset = n;
              }),
            )),
          ]),
      this.row('frames', 'Length in frames; empty runs to the end of the beat', this.textInput(
        () => (field('frames')() === undefined ? '' : String(field('frames')())),
        (v) =>
          setClip((c) => {
            if (v.trim() === '') delete c.frames;
            else c.frames = Math.max(1, Math.round(Number(v)));
          }),
        'num',
      )),
      (() => {
        const curve = easeDrawing();
        const pick = this.select(EASES.map((e) => [e, e]), () => String(field('ease')() ?? 'smooth'), (v) =>
          setClip((c) => {
            c.ease = v;
          }),
        );
        this.updaters.push(() => curve.show(String(field('ease')() ?? 'smooth')));
        // Shown at once while choosing, before the change is saved.
        pick.addEventListener('input', () => curve.show(pick.value));
        return this.row('ease', 'Easing curve: how progress speeds up and slows down over the clip', h('div', { class: 'ease-pick' }, pick, curve.el as unknown as HTMLElement));
      })(),
      ...(found.clip.type === 'morph'
        ? []
        : [
            this.row('lag', 'Stagger a group\'s members (or a repeated node\'s copies): 0 together, 1 one after another', this.numberInput(
              () => (field('lag')() as number | undefined) ?? 0,
              (v) =>
                setClip((c) => {
                  if (v <= 0) delete c.lag;
                  else c.lag = v;
                }),
            )),
          ]),
      ...(found.clip.type === 'tween' || found.clip.type === 'indicate'
        ? [
            this.row('repeat', 'How many times it plays in the clip, each play an equal share of its frames; a tween starts each play again from where it began', this.numberInput(
              () => (field('repeat')() as number | undefined) ?? 1,
              (v) =>
                setClip((c) => {
                  const n = Math.max(1, Math.round(v));
                  if (n === 1) {
                    delete c.repeat;
                    delete c.alternate;
                  } else c.repeat = n;
                }),
            )),
          ]
        : []),
      ...(found.clip.type === 'tween' ? [this.alternateRow(() => field('alternate')() === true, (on) =>
        setClip((c) => {
          if (on) {
            c.alternate = true;
            if (((c.repeat as number | undefined) ?? 1) < 2) c.repeat = 2;
          } else delete c.alternate;
        }),
      )] : []),
    ];
    const timingCount = rows.length;
    if (found.clip.type === 'create' || found.clip.type === 'exit') {
      rows.push(this.row('node', found.clip.type === 'exit' ? 'The node this clip takes off screen' : 'The node this clip creates', this.select(nodes, () => String(field('node')()), (v) =>
        setClip((c) => {
          c.node = v;
          delete c.part;
        }),
      )));
      rows.push(...partRow('Bring in (or take away) just this part of the formula'));
      rows.push(
        styleRow(
          APPEAR_STYLES,
          'auto',
          'auto: the type\'s own way (outlines draw on, text fades); write: letters outline then fill; fade; grow from the centre (or an origin)',
        ),
      );
      if (field('style')() === 'grow') {
        const edges = ['center', 'left', 'right', 'top', 'bottom'];
        rows.push(
          this.row('origin', 'Where it grows from: center, left, right, top or bottom (that edge of the node), or a point [x, y] in scene units; empty for the centre', this.textInput(
            () => {
              const o = field('origin')();
              return o === undefined ? '' : typeof o === 'string' ? o : JSON.stringify(o);
            },
            (v) => {
              const t = v.trim();
              if (t === '' || edges.includes(t)) {
                setClip((c) => {
                  if (t === '' || t === 'center') delete c.origin;
                  else c.origin = t;
                });
                return;
              }
              try {
                const p = JSON.parse(t) as unknown;
                if (!Array.isArray(p) || p.length !== 2 || !p.every((n) => typeof n === 'number')) throw new Error();
                setClip((c) => {
                  c.origin = p as number[];
                });
              } catch {
                editor.complain({ code: 'json', message: `\`${v}\` is not an edge (${edges.join(', ')}) or an [x, y] point` });
                this.update();
              }
            },
          )),
        );
      }
      rows.push(
        this.row('shift', 'Slide in from (or out to) this offset, [dx, dy] in scene units; empty for none', this.textInput(
          () => (field('shift')() === undefined ? '' : JSON.stringify(field('shift')())),
          (v) => {
            if (v.trim() === '') {
              setClip((c) => {
                delete c.shift;
              });
              return;
            }
            try {
              const shift = JSON.parse(v) as unknown;
              if (!Array.isArray(shift) || shift.length !== 2 || !shift.every((n) => typeof n === 'number')) throw new Error();
              setClip((c) => {
                c.shift = shift as number[];
              });
            } catch {
              editor.complain({ code: 'json', message: `\`${v}\` is not an [x, y] offset` });
              this.update();
            }
          },
          'num',
        )),
      );
    } else if (found.clip.type === 'tween') {
      const targets: [string, string][] = [
        ...editor.doc!.params.map((p) => [p.id, `${p.id} (param)`] as [string, string]),
        ...editor.doc!.nodes.flatMap((n) =>
          (editor.typeOf(n.type)?.props ?? [])
            .filter((p) => p.animatable && !isExpr(n.props[p.name]))
            .map((p) => [`${n.id}.${p.name}`, `${n.id}.${p.name}`] as [string, string]),
        ),
      ];
      rows.push(
        this.row('target', 'What the tween animates', this.select(targets, () => String(field('target')()), (v) =>
          setClip((c) => {
            c.target = v;
          }),
        )),
        this.row('to', 'End value: a number or [x, y]', this.textInput(() => JSON.stringify(field('to')()), (v) => {
          try {
            const to = JSON.parse(v) as Value;
            setClip((c) => {
              c.to = to;
            });
          } catch {
            editor.complain({ code: 'json', message: `\`${v}\` is not a number or [x, y] vector` });
            this.update();
          }
        }, 'num')),
      );
    } else if (found.clip.type === 'indicate') {
      rows.push(
        this.row('node', 'The node to emphasise', this.select(nodes, () => String(field('node')()), (v) =>
          setClip((c) => {
            c.node = v;
            delete c.part;
          }),
        )),
        ...partRow('Emphasise just this part of the formula'),
        styleRow(
          INDICATE_STYLES,
          'pulse',
          'pulse: swell and tint; box, circle: draw around it; flash: rays; trace: run along its outline; spotlight: dim the rest',
        ),
        this.row('scale', 'Size at the peak (1 = no swell)', this.numberInput(() => (field('scale')() as number | undefined) ?? 1.2, (v) =>
          setClip((c) => {
            c.scale = v;
          }),
        )),
        this.row('color', 'Tint at the peak', this.textInput(() => String(field('color')() ?? '#ffff00'), (v) =>
          setClip((c) => {
            c.color = v;
          }),
          'color-text',
        )),
        this.row('wiggle', 'Rocking angle in degrees (0 = none)', this.numberInput(() => (field('wiggle')() as number | undefined) ?? 0, (v) =>
          setClip((c) => {
            if (v === 0) delete c.wiggle;
            else c.wiggle = v;
          }),
        )),
      );
    } else {
      rows.push(
        this.row('from', 'The node that disappears', this.select(nodes, () => String(field('from')()), (v) =>
          setClip((c) => {
            c.from = v;
          }),
        )),
        this.row('to', 'The node that appears (same type or morph family)', this.select(nodes, () => String(field('to')()), (v) =>
          setClip((c) => {
            c.to = v;
          }),
        )),
        this.row('match', 'auto: pair matching glyphs or blend outlines; crossfade: fade one out and the other in', this.select(
          [['auto', 'auto'], ['crossfade', 'crossfade']],
          () => String(field('match')() ?? 'auto'),
          (v) =>
            setClip((c) => {
              c.match = v;
            }),
        )),
      );
    }
    // Where the playhead is in the clip: its frames, and a line that fills.
    const timingText = h('span', {});
    const fill = h('span', { class: 'clip-progress-fill' });
    const timing = h('div', { class: 'muted state clip-state' }, timingText, h('span', { class: 'clip-progress', 'aria-hidden': 'true' }, fill));
    this.updaters.push(() => {
      const s = editor.info?.beats.flatMap((b) => b.clips).find((c) => c.id === id) ?? span;
      if (!s) return;
      const f = editor.frame;
      const p = Math.min(1, Math.max(0, (f - s.start) / Math.max(1, s.end - s.start)));
      const t = f < s.start ? 'not started' : f >= s.end ? 'done' : `${Math.round(p * 100)}%`;
      timingText.textContent = `frames ${s.start}–${s.end - 1} · ${t}`;
      fill.style.width = `${(f >= s.end ? 1 : p) * 100}%`;
    });
    return [
      this.header(h('span', { class: 'head-kind', 'data-kind': found.clip.type }, glyph('key')), id, clipWords(found.clip.type), span ? clipWords(span.summary) : undefined,
        this.button('Go to start', 'Go to the clip start', () => span && editor.seek(span.start), false, { icon: 'prev', always: true }),
        this.button('Delete', 'Delete this clip (Del); clips placed after or with it keep their place', () => {
          try {
            editor.tryApply(editor.engine!.removeClipTx(id));
          } catch (err) {
            editor.complain(err);
          }
        }, true)),
      timing,
      this.section('Timing', ...rows.slice(0, timingCount)),
      this.section(clipWords(found.clip.type), ...rows.slice(timingCount)),
    ];
  }

  // --------------------------------------------------------- camera move

  /** The camera move clip `id` belongs to, as the core reports it. */
  private moveOf(id: string): CameraMoveInfo | undefined {
    return this.editor.info?.beats.flatMap((b) => b.moves ?? []).find((m) => m.clips.includes(id));
  }

  /** A camera move (tweens of one camera that run together): their timing
   * and ease as one, and what each setting goes from and to. */
  private movePanel(first: CameraMoveInfo): HTMLElement[] {
    const editor = this.editor;
    // The move as it is now: its timing changes under the panel.
    const now = () => this.moveOf(first.id) ?? first;
    const beat = () => editor.info?.beats.find((b) => b.clips.some((c) => c.id === first.id));
    type Tween = Extract<ClipJson, { type: 'tween' }>;
    const tween = (cid: string) => editor.doc!.beats.flatMap((b) => b.clips).find((c) => c.id === cid) as Tween | undefined;
    const ids = () => JSON.stringify(now().clips);
    const offset = () => now().start - (beat()?.start ?? 0);
    const retime = (at: number, frames: number) => {
      try {
        editor.tryApply(editor.engine!.retimeClipsTx(ids(), at, frames));
      } catch (err) {
        editor.complain(err);
        this.update();
      }
    };
    const ease = () => String(tween(first.id)?.ease ?? 'smooth');
    // What the camera holds as the move begins, worked out once a revision.
    let seen = -1;
    let from: Record<string, Value> = {};
    const before = () => {
      if (seen !== editor.revision) {
        seen = editor.revision;
        try {
          const scene = JSON.parse(editor.engine!.scene(now().start)) as SceneState;
          from = scene.nodes.find((n) => n.id === first.camera)?.props ?? {};
        } catch {
          from = {};
        }
      }
      return from;
    };
    const curve = easeDrawing();
    const pick = this.select(EASES.map((e) => [e, e]), ease, (v) =>
      editor.tryApply({
        label: `ease of the camera move ${first.id}`,
        ops: now().clips.flatMap((cid) => {
          const clip = tween(cid);
          return clip ? [{ op: 'setClip', clip: { ...clip, ease: v } }] : [];
        }),
      }),
    );
    this.updaters.push(() => curve.show(ease()));
    pick.addEventListener('input', () => curve.show(pick.value));
    const timingRows = [
      this.row('beat', 'The step this move belongs to', h('span', {}, beat()?.id ?? '')),
      this.row('offset', 'Frames from the start of the step to where the move begins', this.numberInput(offset, (v) => retime(Math.max(0, Math.round(v)), -1))),
      this.row('frames', 'How long the move takes, in frames', this.numberInput(() => now().end - now().start, (v) => retime(offset(), Math.max(1, Math.round(v))))),
      this.row('ease', 'Easing curve: how the move speeds up and slows down', h('div', { class: 'ease-pick' }, pick, curve.el as unknown as HTMLElement)),
    ];
    const settings = first.props.map((prop, i) => {
      const cid = first.clips[i];
      const start = h('span', { class: 'move-from muted' });
      this.updaters.push(() => {
        const v = before()[prop];
        start.textContent = v === undefined ? '' : `${fmtValue(v)} →`;
      });
      const end = this.textInput(() => fmtValue(tween(cid)?.to), (v) => {
        const clip = tween(cid);
        if (!clip) return;
        try {
          editor.tryApply({ op: 'setClip', clip: { ...clip, to: JSON.parse(v) as Value } });
        } catch {
          editor.complain({ code: 'json', message: `\`${v}\` is not a number or a vector such as [1, 0, 0]` });
          this.update();
        }
      }, 'num');
      return this.row(prop, `Where the camera's ${words(prop).toLowerCase()} is when the move begins (left), and where the move takes it`, h('div', { class: 'move-to' }, start, end));
    });
    // Where the playhead is in the move.
    const timingText = h('span', {});
    const fill = h('span', { class: 'clip-progress-fill' });
    this.updaters.push(() => {
      const m = now();
      const f = editor.frame;
      const p = Math.min(1, Math.max(0, (f - m.start) / Math.max(1, m.end - m.start)));
      timingText.textContent = `frames ${m.start}–${m.end - 1} · ${f < m.start ? 'not started' : f >= m.end ? 'done' : `${Math.round(p * 100)}%`}`;
      fill.style.width = `${(f >= m.end ? 1 : p) * 100}%`;
    });
    const toView = () => {
      if (!editor.engine?.world()) {
        editor.complain({ code: 'invalid', message: 'Look from the World view first (World, in the 3D bar), then set the end of the move to it.' });
        return;
      }
      const was = now();
      try {
        if (!editor.tryApply(editor.engine.moveToViewTx(was.id))) return;
      } catch (err) {
        editor.complain(err);
        return;
      }
      // Its tweens are made again: keep the move (or what is left of it) selected.
      const again = editor.info?.beats.flatMap((b) => b.moves ?? []).find((m) => m.camera === was.camera && m.start === was.start && m.end === was.end);
      const alone = editor.info?.beats
        .flatMap((b) => b.clips)
        .find((c) => c.start === was.start && c.end === was.end && (tween(c.id)?.target ?? '').startsWith(`${was.camera}.`));
      const next = again?.id ?? alone?.id;
      if (next) editor.select({ kind: 'clip', id: next });
    };
    return [
      this.header(h('span', { class: 'head-kind', 'data-kind': 'move' }, kindIcon('camera')), 'Move camera', `camera move · ${first.camera}`,
        `Tweens of ${first.camera}'s camera that run together (${first.clips.join(', ')}): they move, stretch and go as one.`,
        this.button('Go to start', 'Go to where the move begins', () => editor.seek(now().start), false, { icon: 'prev', always: true }),
        this.button('Set end to view', 'End the move where the World view looks from, over the same frames with the same ease', toView, false, { icon: 'camera', kind: 'move' }),
        this.button('Delete', 'Delete the move (Del): all its tweens', () => {
          try {
            editor.tryApply(editor.engine!.removeClipsTx(ids()));
          } catch (err) {
            editor.complain(err);
          }
        }, true)),
      h('div', { class: 'muted state clip-state' }, timingText, h('span', { class: 'clip-progress', 'aria-hidden': 'true' }, fill)),
      this.section('Timing', ...timingRows),
      this.section('Camera', ...settings),
    ];
  }

  // ---------------------------------------------------------------- beat

  private beatPanel(id: string): HTMLElement[] {
    const editor = this.editor;
    const beat = () => editor.doc!.beats.find((b) => b.id === id);
    const b = beat();
    if (!b) return [this.empty()];
    const index = editor.doc!.beats.indexOf(b);
    const clips = b.clips.map((c) =>
      h('button', { class: 'chip', onclick: () => editor.select({ kind: 'clip', id: c.id }) }, `${clipWords(c.type)} · ${c.id}`),
    );
    const info = h('div', { class: 'muted state' });
    this.updaters.push(() => {
      const s = editor.info?.beats.find((x) => x.id === id);
      if (s) info.textContent = `Step ${index + 1} · ${(s.frames / (editor.info!.fps || 1)).toFixed(2)} s · frames ${s.start}–${s.end - 1}`;
    });
    return [
      this.header(h('span', { class: 'head-sym' }, String(index + 1)), b.name ?? id, 'step', 'A part of the animation. Steps play one after another; each holds the animations that happen in it.',
        this.button('Step after', 'Insert a one-second step after this one', () => {
          const nid = editor.freshId('b');
          if (editor.tryApply({ op: 'addBeat', beat: { id: nid, frames: Math.max(1, Math.round(editor.info?.fps ?? 60)), clips: [] }, index: index + 1 })) editor.select({ kind: 'beat', id: nid });
        }, false, { icon: 'plus' }),
        this.button('Delete', 'Delete this step and its animations', () => editor.tryApply({ op: 'removeBeat', id }), true)),
      info,
      this.row('frames', 'Length in frames', this.numberInput(() => beat()?.frames, (v) =>
        editor.tryApply({ op: 'resizeBeat', id, frames: Math.max(1, Math.round(v)) }),
      )),
      this.row('caption', 'On-screen text (subtitles) for this beat; exported as captions', this.textInput(
        () => beat()?.caption ?? '',
        (v) => editor.tryApply({ op: 'setBeat', id, caption: v.trim() === '' ? null : v }),
      )),
      this.row('animations', 'The animations in this step', h('div', { class: 'chips' }, ...(clips.length ? clips : [h('span', { class: 'muted' }, 'none')]))),
    ];
  }
}
