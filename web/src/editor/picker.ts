// "+ Add object": a dialog in the middle of the page with every type as a
// tile showing what adding one gives (its starter, drawn by the core:
// `typeFigure`) and its title, in the core's categories (`typeCategories`),
// the ones added lately first. A click (or Enter) adds one at the middle of
// the frame; a tile dragged onto the canvas adds it where it is dropped.
//
// Everything about a type comes from the core: its title, category, figure,
// help, and which prop names a file (a picture asks for its file first).
// Nothing here knows a type by its name.

import { typeCategories, typeFigure } from '../wasm/sifr.js';
import { host } from '../host';
import type { TypeInfo } from '../types';
import { takes, upload } from './files';
import type { Editor } from './store';
import { glyph, h, typeIcon, typeTitle } from './ui';

/** What a tile dragged out of the picker carries: the type's name. */
export const DRAG_TYPE = 'application/x-sifr-type';

/** Set when a dragged tile was added where it was dropped, so the picker closes. */
let landed = false;

const RECENT_KEY = 'sifr.recentTypes';
const RECENT_MAX = 6;

/** A type's help, its first sentence: enough to choose by. */
const gist = (help: string) => (/^[^.]*\./.exec(help)?.[0] ?? help).replace(/`/g, '').trim();

/** Each type's figure as an image address, made once a page (null: it could not be drawn). */
const figures = new Map<string, string | null>();

/** A type's figure (its starter, drawn by the core) as an image address,
 * made once a page: the picker's tiles and the inspector's title show it.
 * Null when it could not be drawn. */
export function figure(name: string): string | null {
  if (!figures.has(name)) {
    let url: string | null = null;
    try {
      url = URL.createObjectURL(new Blob([typeFigure(name)], { type: 'image/svg+xml' }));
    } catch {
      // The tile keeps its icon.
    }
    figures.set(name, url);
  }
  return figures.get(name)!;
}

function recent(): string[] {
  try {
    const list: unknown = JSON.parse(localStorage.getItem(RECENT_KEY) ?? '[]');
    return Array.isArray(list) ? list.filter((x): x is string => typeof x === 'string') : [];
  } catch {
    return [];
  }
}

function remember(type: string): void {
  try {
    localStorage.setItem(RECENT_KEY, JSON.stringify([type, ...recent().filter((t) => t !== type)].slice(0, RECENT_MAX)));
  } catch {
    // Storage refused (private mode): nothing to remember.
  }
}

/** Each category's dot, in turn: soft hues that tell them apart at a glance. */
const DOTS = ['#e2ae4a', '#78c2a4', '#9d94e8', '#6cb2ec', '#e98a5e', '#d98c8c', '#8cc69b', '#c9a0dc', '#b9b2a4'];

/** Categories folded away, for as long as the page is open. */
const folded = new Set<string>();

/** Add a type at `at` (scene units; the frame's middle without), remembered as recent. */
function add(editor: Editor, type: string, at?: [number, number], props?: Record<string, string>): string | undefined {
  try {
    const id = editor.addNode(type, at, props);
    remember(type);
    return id;
  } catch (err) {
    editor.complain(err);
    return undefined;
  }
}

/**
 * Add a type picked by a click: a type that draws a file (a picture) asks
 * for one first, sends it beside the scene, then comes with it, as one undo
 * step; cancelling adds nothing. Runs inside the click, which a file
 * chooser needs.
 */
function addPicked(editor: Editor, t: TypeInfo): void {
  const prop = t.props.find((p) => takes(p).length > 0);
  if (!prop) {
    add(editor, t.name);
    return;
  }
  const chooser = h('input', { type: 'file', accept: takes(prop).map((e) => `.${e}`).join(',') });
  chooser.hidden = true;
  const done = () => chooser.remove();
  chooser.addEventListener('cancel', done);
  chooser.addEventListener('change', () => {
    const file = chooser.files?.[0];
    done();
    if (!file) return;
    upload(editor, prop, file)
      .then((src) => add(editor, t.name, undefined, { [prop.name]: src }))
      .catch((err: unknown) => editor.complain(err));
  });
  document.body.append(chooser);
  chooser.click();
}

/**
 * Let `canvas` take tiles dragged out of the picker: the type is added
 * where it lands. Refused while `refuse()` says so (the world view, where
 * the canvas does not show the frame; a view where a click only points).
 */
export function takeDrops(editor: Editor, canvas: HTMLCanvasElement, refuse: () => boolean): (type: string, clientX: number, clientY: number) => string | undefined {
  const carries = (e: DragEvent) => Array.from(e.dataTransfer?.types ?? []).includes(DRAG_TYPE);
  const open = () => editor.editable && !!editor.engine && !refuse();
  const drop = (type: string, clientX: number, clientY: number) => {
    if (!open()) return undefined;
    const rect = canvas.getBoundingClientRect();
    const scale = canvas.width / Math.max(1, rect.width);
    const [x, y] = editor.engine!.scenePoint(editor.frame, canvas.width, canvas.height, (clientX - rect.left) * scale, (clientY - rect.top) * scale);
    return add(editor, type, [x, y]);
  };
  canvas.addEventListener('dragover', (e) => {
    if (!carries(e) || !open()) return;
    e.preventDefault();
    e.dataTransfer!.dropEffect = 'copy';
  });
  canvas.addEventListener('drop', (e) => {
    if (!carries(e)) return;
    e.preventDefault();
    if (drop(e.dataTransfer!.getData(DRAG_TYPE), e.clientX, e.clientY)) landed = true;
  });
  return drop;
}

/** A figure as an image; the tile, not the image, is what a drag carries. */
function picture(url: string): HTMLImageElement {
  const img = h('img', { src: url, alt: '', decoding: 'async' });
  img.draggable = false;
  return img;
}

interface Category {
  id: string;
  title: string;
  /** Its types, in the order to show them. */
  types: string[];
}

/** Open the picker over the page; `anchor` gets the focus back when it closes. */
export function openPicker(editor: Editor, anchor?: HTMLElement): void {
  document.querySelector('.picker-backdrop')?.remove();
  const types = editor.types;
  const byName = new Map(types.map((t) => [t.name, t]));
  let categories: Category[] = [];
  try {
    categories = JSON.parse(typeCategories()) as Category[];
  } catch {
    // One list then.
  }

  const search = h('input', {
    type: 'search',
    class: 'picker-search-input',
    placeholder: 'Search: circle, formula, graph, arrow…',
    spellcheck: false,
    autocomplete: 'off',
    role: 'combobox',
    'aria-expanded': 'true',
    'aria-controls': 'picker-list',
    'aria-autocomplete': 'list',
    'aria-label': 'Search objects',
  });
  const close = h('button', { type: 'button', class: 'picker-close', title: 'Close (Esc)', 'aria-label': 'Close' }, glyph('close'));
  const list = h('div', { class: 'picker-list', id: 'picker-list', role: 'listbox', 'aria-label': 'Objects' });
  // Not a live region: the active tile is announced through the search's
  // active descendant, and hovering would make this one chatter.
  const about = h('div', { class: 'picker-about' });
  const dialog = h('div', { class: 'picker', role: 'dialog', 'aria-modal': 'true', 'aria-labelledby': 'picker-title' },
    h('div', { class: 'picker-head' },
      h('h2', { id: 'picker-title' }, 'Add an object'),
      h('label', { class: 'picker-search' }, glyph('search'), search, h('kbd', {}, 'Esc')),
      close,
    ),
    list,
    h('div', { class: 'picker-foot' },
      about,
      h('div', { class: 'picker-hint' }, 'Click to add', h('span', { class: 'picker-dot', 'aria-hidden': 'true' }), 'or drag it onto the canvas'),
    ),
  );
  const backdrop = h('div', { class: 'picker-backdrop' }, dialog);

  /** The tiles shown now, in order, and the one the keys move. */
  let tiles: HTMLElement[] = [];
  let active: HTMLElement | undefined;
  /** Whether the arrows are moving through the tiles (left and right then do too). */
  let navigating = false;
  /** Figures still to fill in, a few per frame. */
  let pending: [HTMLElement, string][] = [];
  let filling = 0;

  const shut = () => {
    cancelAnimationFrame(filling);
    backdrop.remove();
    document.removeEventListener('keydown', keys, true);
    anchor?.setAttribute('aria-expanded', 'false');
    anchor?.focus();
  };

  const describe = (t?: TypeInfo) => {
    about.replaceChildren(...(t ? [h('strong', {}, typeTitle(t, t.name)), h('span', {}, gist(t.help))] : []));
  };

  const setActive = (tile: HTMLElement | undefined, scroll = false) => {
    active?.classList.remove('active');
    active?.setAttribute('aria-selected', 'false');
    active = tile;
    if (tile) {
      tile.classList.add('active');
      tile.setAttribute('aria-selected', 'true');
      search.setAttribute('aria-activedescendant', tile.id);
      if (scroll) tile.scrollIntoView({ block: 'nearest' });
    } else search.removeAttribute('aria-activedescendant');
    describe(tile ? byName.get(tile.dataset.type ?? '') : undefined);
  };

  const fill = () => {
    filling = 0;
    // A frame's worth: figures are drawn by the core, a few milliseconds each.
    const until = performance.now() + 12;
    while (pending.length && performance.now() < until) {
      const [box, name] = pending.shift()!;
      const url = figure(name);
      if (!url) continue;
      box.replaceChildren(picture(url));
      box.classList.add('drawn');
    }
    if (pending.length) filling = requestAnimationFrame(fill);
  };

  const tile = (t: TypeInfo, key: string) => {
    const art = h('span', { class: 'picker-art' }, typeIcon(t));
    const known = figures.get(t.name);
    if (known) {
      art.replaceChildren(picture(known));
      art.classList.add('drawn');
    } else if (known === undefined) pending.push([art, t.name]);
    const el = h('div', {
      class: 'picker-tile',
      id: `picker-${key}-${t.name}`,
      role: 'option',
      'aria-selected': 'false',
      'data-type': t.name,
      draggable: editor.editable,
      title: t.help.replace(/`/g, ''),
    }, art, h('span', { class: 'picker-name' }, typeTitle(t, t.name)));
    el.addEventListener('click', () => {
      shut();
      addPicked(editor, t);
    });
    el.addEventListener('pointermove', () => {
      if (active !== el) setActive(el);
    });
    el.addEventListener('dragstart', (e) => {
      const dt = e.dataTransfer!;
      landed = false;
      dt.setData(DRAG_TYPE, t.name);
      dt.effectAllowed = 'copy';
      const img = art.querySelector('img');
      if (img) dt.setDragImage(img, img.width / 2, img.height / 2);
      // Out of the way, so the canvas under it takes the drop (hidden a
      // moment later: hiding the source at once would end the drag).
      requestAnimationFrame(() => backdrop.classList.add('dragging'));
    });
    el.addEventListener('dragend', () => {
      if (landed) shut();
      else backdrop.classList.remove('dragging');
    });
    tiles.push(el);
    return el;
  };

  const section = (id: string, title: string, members: TypeInfo[], foldable: boolean, dot?: string) => {
    const grid = h('div', { class: 'picker-grid', role: 'group', 'aria-labelledby': `picker-h-${id}` }, ...members.map((t) => tile(t, id)));
    const head = foldable
      ? h('button', {
          type: 'button',
          class: 'picker-section-head',
          id: `picker-h-${id}`,
          'aria-expanded': String(!folded.has(id)),
          onclick: () => {
            const fold = !folded.has(id);
            if (fold) folded.add(id);
            else folded.delete(id);
            box.classList.toggle('folded', fold);
            head.setAttribute('aria-expanded', String(!fold));
            if (active && box.contains(active) && fold) setActive(undefined);
          },
        }, h('span', { class: 'picker-cat-dot', 'aria-hidden': 'true' }), h('span', { class: 'picker-cat' }, title), h('span', { class: 'picker-count' }, String(members.length)), glyph('caret'))
      : h('div', { class: 'picker-section-head static', id: `picker-h-${id}` }, h('span', { class: 'picker-cat-dot', 'aria-hidden': 'true' }), h('span', { class: 'picker-cat' }, title), h('span', { class: 'picker-count' }, String(members.length)));
    const box = h('section', { class: `picker-section${foldable && folded.has(id) ? ' folded' : ''}`, 'data-category': id, style: dot ? `--dot: ${dot}` : undefined }, head, grid);
    return box;
  };

  const build = () => {
    const q = search.value.trim().toLowerCase();
    tiles = [];
    pending = [];
    cancelAnimationFrame(filling);
    const sections: HTMLElement[] = [];
    if (q) {
      // Searching: one list, titles and names that match first, then what they are.
      const named = (t: TypeInfo) => typeTitle(t, t.name).toLowerCase().includes(q) || t.name.toLowerCase().includes(q);
      const found = [...types.filter(named), ...types.filter((t) => !named(t) && t.help.toLowerCase().includes(q))];
      if (found.length) sections.push(section('found', found.length === 1 ? 'One match' : 'Matches', found, false, 'var(--muted)'));
    } else {
      const lately = recent().map((n) => byName.get(n)).filter((t): t is TypeInfo => !!t);
      if (lately.length) sections.push(section('recent', 'Recent', lately, false, 'var(--muted)'));
      const placed = new Set<string>();
      categories.forEach((c, i) => {
        const members = c.types.map((n) => byName.get(n)).filter((t): t is TypeInfo => !!t);
        members.forEach((t) => placed.add(t.name));
        if (members.length) sections.push(section(c.id, c.title, members, true, DOTS[i % DOTS.length]));
      });
      // Anything the catalogue does not file (it files every type; a check holds it to that).
      const rest = types.filter((t) => !placed.has(t.name));
      if (rest.length) sections.push(section('more', 'More', rest, true));
    }
    list.replaceChildren(
      ...(sections.length
        ? sections
        : [h('p', { class: 'picker-none' }, `Nothing by that name. Try another word${host.chat ? ', or ask for it in the chat' : ''}.`)]),
    );
    list.scrollTop = 0;
    setActive(q ? tiles[0] : undefined);
    fill();
  };

  /** The tiles the arrows can reach: not in a folded category. */
  const reachable = () => tiles.filter((t) => !t.closest('.folded'));

  /** Move the active tile: across its row, or to the nearest tile in the row above or below. */
  const move = (key: string) => {
    const all = reachable();
    if (!all.length) return;
    if (!active || !all.includes(active)) {
      setActive(all[0], true);
      return;
    }
    const i = all.indexOf(active);
    if (key === 'ArrowLeft') return setActive(all[Math.max(0, i - 1)], true);
    if (key === 'ArrowRight') return setActive(all[Math.min(all.length - 1, i + 1)], true);
    const r = active.getBoundingClientRect();
    const x = r.left + r.width / 2;
    const down = key === 'ArrowDown';
    const rows = all
      .map((t) => [t, t.getBoundingClientRect()] as const)
      .filter(([, b]) => (down ? b.top > r.top + 4 : b.top < r.top - 4));
    if (!rows.length) return;
    const rowTop = down ? Math.min(...rows.map(([, b]) => b.top)) : Math.max(...rows.map(([, b]) => b.top));
    const row = rows.filter(([, b]) => Math.abs(b.top - rowTop) < 4);
    row.sort(([, a], [, b]) => Math.abs(a.left + a.width / 2 - x) - Math.abs(b.left + b.width / 2 - x));
    setActive(row[0][0], true);
  };

  /** The dialog owns the keyboard while open: nothing reaches the editor's shortcuts. */
  const keys = (e: KeyboardEvent) => {
    if (!backdrop.isConnected) return;
    e.stopPropagation();
    if (e.key === 'Escape') {
      e.preventDefault();
      if (search.value) {
        search.value = '';
        build();
      } else shut();
    } else if (e.key === 'ArrowUp' || e.key === 'ArrowDown' || ((e.key === 'ArrowLeft' || e.key === 'ArrowRight') && (navigating || !search.value || e.target !== search))) {
      // Up and down always move among the tiles; left and right move the
      // caret in typed words until the tiles are being moved through.
      e.preventDefault();
      navigating = true;
      if (e.target !== search) search.focus();
      move(e.key);
    } else if (e.key === 'Enter' && e.target === search) {
      e.preventDefault();
      const t = active && byName.get(active.dataset.type ?? '');
      if (t) {
        shut();
        addPicked(editor, t);
      }
    } else if (e.key === 'Tab') {
      // Kept inside the dialog.
      const stops = [search, close, ...dialog.querySelectorAll<HTMLElement>('button.picker-section-head')];
      const i = stops.indexOf(document.activeElement as HTMLElement);
      e.preventDefault();
      stops[(i + (e.shiftKey ? -1 : 1) + stops.length) % stops.length].focus();
    } else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey && e.target !== search) {
      // Typing anywhere in the dialog searches.
      search.focus();
    }
  };

  search.addEventListener('input', () => {
    navigating = false;
    build();
  });
  close.addEventListener('click', shut);
  backdrop.addEventListener('pointerdown', (e) => {
    if (e.target === backdrop) shut();
  });
  document.addEventListener('keydown', keys, true);
  document.body.append(backdrop);
  anchor?.setAttribute('aria-expanded', 'true');
  build();
  search.focus();
}
