// Left panel: objects (nodes) and values (params). Click to select; add
// new ones. "+ Add object" opens the picker (picker.ts): every type as a
// tile with its figure, in the core's categories.

import { host } from '../host';
import type { Editor } from './store';
import { openPicker } from './picker';
import { cull, fmtValue, glyph, h, typeIcon, typeTitle } from './ui';

export class Outliner {
  constructor(
    private editor: Editor,
    private root: HTMLElement,
  ) {
    editor.on('doc', () => this.build());
    editor.on('selection', () => this.mark());
    editor.on('frame', () => this.refresh());
    // Coming on screen (its tab chosen, the advanced view opened): the rows
    // were not kept up to date while hidden.
    new ResizeObserver((entries) => {
      const box = entries[entries.length - 1].contentRect;
      this.onScreen = box.width > 0 && box.height > 0;
      this.refresh();
    }).observe(root);
  }

  /** Whether the list takes any room on the page (from its size, so asking
   * does not make the browser lay the page out). */
  private onScreen = true;

  /** What the list shows, so an edit that changes none of it rebuilds nothing. */
  private signature = '';
  private items: HTMLElement[] = [];
  /** Rows scrolled out of sight are kept out of layout and paint. */
  private cullRows = cull();

  build(): void {
    const { doc, editable } = this.editor;
    if (!doc) return;
    const sig = JSON.stringify([
      editable,
      doc.params.map((p) => p.id),
      doc.nodes.map((n) => [n.id, n.type, n.props.group ?? null, n.props.repeat ?? null]),
    ]);
    if (sig === this.signature) {
      // Only values changed (a drag, an edit in the inspector).
      this.refresh(true);
      return;
    }
    this.signature = sig;
    const section = (title: string, help: string, action?: HTMLElement) =>
      h('div', { class: 'section-head' }, h('h2', { title: help }, title), action ?? null);

    const addParam = h('button', {
      class: 'mini',
      title: 'Add a named number that objects can follow and animations can change',
      disabled: !editable,
      onclick: () => {
        const id = this.editor.freshId('p');
        if (this.editor.tryApply({ op: 'addParam', param: { id, value: 0 } })) this.editor.select({ kind: 'param', id });
      },
    }, '+ Value');

    const addNode = h('button', {
      class: 'mini add-object',
      type: 'button',
      title: 'Add an object: choose from every kind, with a picture of each',
      disabled: !editable,
      'aria-haspopup': 'dialog',
      onclick: (e: Event) => openPicker(this.editor, e.currentTarget as HTMLElement),
    }, glyph('plus'), 'Add object');

    const params = doc.params.map((p) =>
      h('div', {
        class: 'item',
        'data-kind': 'param',
        'data-id': p.id,
        onclick: () => this.editor.select({ kind: 'param', id: p.id }),
      }, h('span', { class: 'name' }, p.id), h('span', { class: 'value' }, fmtValue(p.value))),
    );
    // Members are listed under their group, indented; otherwise document order.
    const groupOf = (n: { props: Record<string, unknown> }) =>
      typeof n.props.group === 'string' ? (n.props.group as string) : undefined;
    const ordered: { node: (typeof doc.nodes)[number]; depth: number }[] = [];
    const listed = new Set<(typeof doc.nodes)[number]>();
    const members = new Map<string | undefined, (typeof doc.nodes)[number][]>();
    for (const n of doc.nodes) {
      const g = groupOf(n);
      if (!members.has(g)) members.set(g, []);
      members.get(g)!.push(n);
    }
    const visit = (parent: string | undefined, depth: number) => {
      for (const n of members.get(parent) ?? []) {
        if (listed.has(n)) continue;
        listed.add(n);
        ordered.push({ node: n, depth });
        if (depth < 16) visit(n.id, depth + 1);
      }
    };
    visit(undefined, 0);
    // Anything unreachable (a member of a missing group) still shows.
    for (const n of doc.nodes) {
      if (listed.has(n)) continue;
      listed.add(n);
      ordered.push({ node: n, depth: 0 });
    }
    const types = new Map(this.editor.types.map((t) => [t.name, t]));
    const nodes = ordered.map(({ node: n, depth }) => {
      const repeat = n.props.repeat;
      const copies = typeof repeat === 'number' ? ` ×${repeat}` : repeat !== undefined ? ' ×ƒ' : '';
      return h('div', {
        class: 'item',
        style: depth ? `padding-left: ${8 + depth * 14}px` : '',
        'data-kind': 'node',
        'data-id': n.id,
        title: `${n.id} (${typeTitle(types.get(n.type), n.type)}): shift-click to select several`,
        onclick: (e: Event) => this.editor.select({ kind: 'node', id: n.id }, (e as MouseEvent).shiftKey),
      },
        typeIcon(types.get(n.type)),
        h('span', { class: 'name' }, n.id),
        h('span', { class: 'tag' }, `${typeTitle(types.get(n.type), n.type)}${copies}`),
      );
    });

    // Objects first: what is drawn. Values after: the numbers they can follow.
    this.root.replaceChildren(
      section('Objects', 'What the scene draws, in drawing order (later ones on top)', addNode),
      ...(nodes.length ? nodes : [h('div', { class: 'muted empty' }, `Nothing yet: add an object${host.chat ? ', or ask in the chat' : ''}.`)]),
      section('Values', 'Named numbers: objects can follow them, and animations change them over time', addParam),
      ...(params.length ? params : [h('div', { class: 'muted empty' }, 'None')]),
    );
    this.items = [...nodes, ...params];
    this.cullRows(this.items);
    this.mark();
    this.refresh(true);
  }

  private mark(): void {
    const sel = this.editor.selection;
    const nodes = new Set(this.editor.selectedNodes);
    for (const el of this.items) {
      const picked =
        (el.dataset.kind === 'node' && nodes.has(el.dataset.id ?? '')) ||
        (!!sel && el.dataset.kind === sel.kind && el.dataset.id === sel.id);
      el.classList.toggle('selected', picked);
    }
  }

  /** The frames and revision the rows were last brought up to date for. */
  private fresh?: { revision: number; first: number; last: number };

  /** Per-frame state: hidden nodes are dimmed, params show their value now. */
  private refresh(force = false): void {
    // Nothing to keep up to date while the list is not on screen (another
    // tab of the side pane, the simple view); it catches up when shown.
    if (!this.onScreen && !force) {
      this.fresh = undefined;
      return;
    }
    const frame = this.editor.frame;
    const revision = this.editor.revision;
    const f = this.fresh;
    // The same still run of the same document: nothing changed.
    if (!force && f && f.revision === revision && f.first <= frame && frame <= f.last) return;
    const shown = this.editor.shown();
    if (!shown) return;
    const [first, last] = this.editor.still();
    this.fresh = { revision, first, last };
    for (const el of this.items) {
      if (el.dataset.kind === 'node') {
        el.classList.toggle('hidden', shown.hidden.has(el.dataset.id ?? ''));
      } else if (el.dataset.kind === 'param') {
        const v = shown.params[el.dataset.id!];
        const value = el.lastElementChild;
        if (value && v !== undefined) {
          const text = fmtValue(v);
          if (value.textContent !== text) value.textContent = text;
        }
      }
    }
  }
}
