// Small DOM helpers shared by the editor panels.

type Attrs = Record<string, string | number | boolean | undefined | ((e: Event) => void)>;

/** Create an element: `h('button', { class: 'x', onclick: fn }, 'Label')`. */
export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attrs: Attrs = {},
  ...children: (Node | string | null | undefined | false)[]
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) {
    if (value === undefined || value === false) continue;
    if (typeof value === 'function') el.addEventListener(key.replace(/^on/, ''), value as EventListener);
    else if (key === 'class') el.className = String(value);
    else if (key in el && typeof value !== 'string') (el as unknown as Record<string, unknown>)[key] = value;
    else el.setAttribute(key, value === true ? '' : String(value));
  }
  for (const child of children) {
    if (child === null || child === undefined || child === false) continue;
    el.append(child);
  }
  return el;
}

/**
 * Keep the rows of a long list out of the browser's way while they are
 * scrolled out of sight: each gets the class `away` (`visibility: hidden`,
 * so it keeps its place) until it comes near the visible part again. A page
 * with hundreds of rows otherwise lays out and paints all of them whenever
 * anything changes, the playhead sixty times a second. Returns a function
 * that takes the next set of rows (after a rebuild).
 */
export function cull(): (rows: HTMLElement[]) => void {
  if (typeof IntersectionObserver === 'undefined') return () => {};
  let seen: IntersectionObserver | undefined;
  let root: Element | null | undefined;
  return (rows) => {
    seen?.disconnect();
    if (rows.length === 0) return;
    // Watched against the pane that scrolls them (or the window), with a
    // few rows' height to spare, so scrolling and tabbing find rows ready.
    const scroller = scrollerOf(rows[0]);
    if (!seen || scroller !== root) {
      root = scroller;
      seen = new IntersectionObserver(
        (entries) => {
          for (const e of entries) e.target.classList.toggle('away', !e.isIntersecting);
        },
        { root, rootMargin: '400px 0px' },
      );
    }
    for (const row of rows) seen.observe(row);
  };
}

/** The nearest ancestor that scrolls its content up and down, if any. */
function scrollerOf(el: HTMLElement): Element | null {
  for (let at = el.parentElement; at && at !== document.body; at = at.parentElement) {
    const overflow = getComputedStyle(at).overflowY;
    if (overflow === 'auto' || overflow === 'scroll') return at;
  }
  return null;
}

const ICONS = {
  // An outline (the `path` family): a curve.
  path: 'M2 12.5C5 12.5 5 3.5 8 3.5S11 12.5 14 12.5',
  // Text and formulas (the `glyphs` family).
  glyphs: 'M3.5 3.5h9M8 3.5v9.5M6 13h4',
  // A member of a 3D view.
  solid: 'M8 2 13.5 5v6L8 14 2.5 11V5zM8 8v6M2.5 5 8 8l5.5-3',
  // Something not drawn itself: a group.
  layers: 'M8 2.5 14 5.5 8 8.5 2 5.5zM2 8.5l6 3 6-3M2 11.5l6 3 6-3',
  // A camera: the frame's (center, width), or a 3D view's (yaw, pitch, distance).
  camera: 'M2 6h8.5v6.5H2zM10.5 8.2 14 6.2v6.1l-3.5-2zM2.9 3.6a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0-3 0M6.6 3.6a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0-3 0',
  // Anything else drawn: a graph, a chart, an image.
  graph: 'M3 2.5V13h10.5M5.5 10.5c2 0 3-5 7-5.5',
};

type Kinded = { family?: string; drawn: boolean; camera?: string[]; props: { name: string }[] };

/** Which of the icons a node type gets: from its family, whether it is
 * drawn, whether it is a camera and its props, never its name. */
export function typeKind(t: Kinded | undefined): keyof typeof ICONS {
  if (!t) return 'graph';
  const has = (name: string) => t.props.some((p) => p.name === name);
  if (has('view')) return 'solid';
  // A 3D view turns its camera, and the frame's camera pans and zooms:
  // the core lists the props that do (`camera`).
  if (t.camera?.length) return 'camera';
  if (t.family === 'path') return 'path';
  if (t.family === 'glyphs') return 'glyphs';
  return t.drawn ? 'graph' : 'layers';
}

/** A small icon for a node type, chosen from what the core says of it (its
 * morph family, whether it is drawn, whether it lives in a 3D view): never
 * from its name. */
export function typeIcon(t: Kinded | undefined): SVGSVGElement {
  return kindIcon(typeKind(t));
}

/** The icon of one kind of type (`camera` for a camera move). */
export function kindIcon(kind: keyof typeof ICONS): SVGSVGElement {
  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg');
  svg.setAttribute('viewBox', '0 0 16 16');
  svg.setAttribute('class', `type-icon type-${kind}`);
  svg.setAttribute('aria-hidden', 'true');
  const path = document.createElementNS(ns, 'path');
  path.setAttribute('d', ICONS[kind]);
  svg.append(path);
  return svg;
}

/** The panels' own icons, drawn on a 16-unit square: filled shapes, or
 * strokes in the current colour (`.ui-icon`). */
const GLYPHS: Record<string, { d: string; filled?: boolean }> = {
  play: { d: 'M5 3.2v9.6c0 .5.5.8.9.5l7.2-4.8c.4-.3.4-.8 0-1L5.9 2.7c-.4-.3-.9 0-.9.5z', filled: true },
  pause: { d: 'M4.5 3.5h2.2v9H4.5zM9.3 3.5h2.2v9H9.3z', filled: true },
  prev: { d: 'M3.5 3.5h1.8v9H3.5zM12.5 4v8c0 .4-.4.6-.7.4L6.4 8.4a.5.5 0 0 1 0-.8l5.4-4c.3-.2.7 0 .7.4z', filled: true },
  next: { d: 'M10.7 3.5h1.8v9h-1.8zM3.5 4v8c0 .4.4.6.7.4l5.4-4a.5.5 0 0 0 0-.8l-5.4-4c-.3-.2-.7 0-.7.4z', filled: true },
  loop: { d: 'M2.8 8a5.2 5.2 0 0 1 9-3.5M13.2 8a5.2 5.2 0 0 1-9 3.5M12.2 1.8v3h-3M3.8 14.2v-3h3' },
  undo: { d: 'M5.5 3 2.5 6l3 3M2.5 6h7.2a3.8 3.8 0 0 1 0 7.6H6.5' },
  redo: { d: 'M10.5 3l3 3-3 3M13.5 6H6.3a3.8 3.8 0 0 0 0 7.6h3.2' },
  reset: { d: 'M3.2 8a4.8 4.8 0 1 0 1.4-3.4M3.2 2.6v3h3' },
  expr: { d: 'M11 2.8c-1.8-.3-2.6.5-2.9 2.2L6.6 11.6c-.4 1.6-1.2 2-2.8 1.7M5.6 6.4h4.8' },
  key: { d: 'M8 2.6 13.4 8 8 13.4 2.6 8z' },
  plus: { d: 'M8 3.2v9.6M3.2 8h9.6' },
  picture: { d: 'M2.5 3.5h11v9h-11zM2.5 10.5l3-3 2.6 2.6 1.9-1.9 3.5 3.5M9.6 6.1a.9.9 0 1 0 1.8 0a.9.9 0 1 0-1.8 0' },
  close: { d: 'M4 4l8 8M12 4l-8 8' },
  search: { d: 'M7 2.8a4.2 4.2 0 1 0 0 8.4a4.2 4.2 0 1 0 0-8.4M10.1 10.1l3.4 3.4' },
  caret: { d: 'M4.5 6.2 8 9.7l3.5-3.5' },
  // What the inspector's actions add: an appearance, a disappearance, a
  // highlight, a transformation; and taking something away.
  enter: { d: 'M2.5 8h7.2M7 5.2 9.8 8 7 10.8M13 3v10' },
  leave: { d: 'M3 3v10M5.8 8h7.4M10.4 5.2 13.2 8l-2.8 2.8' },
  spark: { d: 'M8 2.2 9.4 6.6 13.8 8 9.4 9.4 8 13.8 6.6 9.4 2.2 8 6.6 6.6z' },
  morph: { d: 'M3 5.5h8.6M9.4 3.2l2.3 2.3-2.3 2.3M13 10.5H4.4M6.6 8.2l-2.3 2.3 2.3 2.3' },
  trash: { d: 'M2.8 4.5h10.4M6.3 4.5V2.8h3.4v1.7M4.3 4.5l.7 8.7h6l.7-8.7M6.8 7v3.8M9.2 7v3.8' },
  group: { d: 'M2.5 2.5h4.5v4.5H2.5zM9 9h4.5v4.5H9zM9 4.7h2.3V7M7 11.3H4.7V9' },
  // How the canvas looks at a 3D view, and what a drag does there.
  camera: { d: 'M2 5.5h8.5v6.5H2zM10.5 7.7 14 5.7v6.1l-3.5-2z' },
  world: { d: 'M8 2a6 6 0 1 0 0 12A6 6 0 1 0 8 2M2.2 8h11.6M8 2c-2.1 2.3-2.1 9.7 0 12M8 2c2.1 2.3 2.1 9.7 0 12' },
  orbit: { d: 'M13.4 9.3C12.7 10.9 10.5 12 8 12c-3.3 0-6-1.8-6-4s2.7-4 6-4c1.7 0 3.2.5 4.3 1.2M12.6 2.9l-.2 2.5-2.5-.1M7.1 8a.9.9 0 1 0 1.8 0a.9.9 0 1 0-1.8 0' },
  // Pan: a hand that slides the view; Move: the four ways a thing goes.
  pan: { d: 'M5.6 8.4V4.2a1 1 0 0 1 2 0v3.6M7.6 7.6V3.2a1 1 0 0 1 2 0v4.4M9.6 7.8V4.4a1 1 0 0 1 2 0v5c0 2.6-1.7 4.2-4 4.2-1.7 0-2.8-.8-3.6-2.1L2.6 9.2a1 1 0 0 1 1.7-1l1.3 1.6' },
  move: { d: 'M8 2v12M2 8h12M6.3 3.7 8 2l1.7 1.7M6.3 12.3 8 14l1.7-1.7M3.7 6.3 2 8l1.7 1.7M12.3 6.3 14 8l-1.7 1.7' },
};

/** One of the panels' icons (`play`, `pause`, `loop`, `key` ...), hidden from screen readers: its button carries the name. */
export function glyph(name: keyof typeof GLYPHS | string): SVGSVGElement {
  const g = GLYPHS[name] ?? GLYPHS.plus;
  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg');
  svg.setAttribute('viewBox', '0 0 16 16');
  svg.setAttribute('class', `ui-icon ui-${name}${g.filled ? ' filled' : ''}`);
  svg.setAttribute('aria-hidden', 'true');
  const path = document.createElementNS(ns, 'path');
  path.setAttribute('d', g.d);
  svg.append(path);
  return svg;
}

/**
 * A name as words: `xRange` → "X range", `labelSize` → "Label size",
 * `numberLine` → "Number line", `view3d` → "View 3D". The name itself stays
 * in tooltips, since it is what the scene file and agents use.
 */
const ALIASES: Record<string, string> = { pos: 'Position', fn: 'Function', src: 'Source' };

export function words(name: string): string {
  if (ALIASES[name]) return ALIASES[name];
  const spaced = name
    .replace(/[_-]+/g, ' ')
    .replace(/([a-z])([A-Z])/g, '$1 $2')
    .replace(/([A-Za-z])(\d)/g, '$1 $2')
    .replace(/(\d)([a-z])/gi, '$1$2')
    .toLowerCase()
    .replace(/\b(\d)d\b/g, '$1D');
  return spaced.charAt(0).toUpperCase() + spaced.slice(1);
}

/** What a person calls a type ("Graph of a function"): its title in the core's catalogue, else its name as words. */
export function typeTitle(t: { title?: string } | undefined, name: string): string {
  return t?.title ?? words(name);
}

/** What a clip does, in words: the first word of the core's summary is its kind. */
const CLIP_VERBS: Record<string, string> = {
  create: 'Appear',
  exit: 'Disappear',
  tween: 'Animate',
  morph: 'Transform',
  indicate: 'Highlight',
};

/** "create ax" → "Appear · ax", "tween a -> 1.5 (smooth)" → "Animate · a → 1.5". */
export function clipWords(summary: string): string {
  const plain = summary.replace(/ \([^)]*\)$/, '').replace(/->/g, '→');
  const [kind, ...rest] = plain.split(' ');
  const verb = CLIP_VERBS[kind];
  return verb ? `${verb}${rest.length ? ` · ${rest.join(' ')}` : ''}` : plain;
}

/** Seconds as a clock: 3.48 → "0:03.48". */
export function clockTime(seconds: number): string {
  const s = Math.max(0, seconds);
  const m = Math.floor(s / 60);
  return `${m}:${(s - m * 60).toFixed(2).padStart(5, '0')}`;
}

/** Format a number compactly (at most 4 decimals). */
export function fmtNum(v: number): string {
  return String(Number(v.toFixed(4)));
}

export function fmtValue(v: unknown): string {
  if (typeof v === 'number') return fmtNum(v);
  if (Array.isArray(v)) return `[${v.map(fmtValue).join(', ')}]`;
  if (typeof v === 'string') return v;
  return JSON.stringify(v);
}

/** True when keyboard focus is in a control that takes typing. */
export function typingInto(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.isContentEditable) return true;
  if (target instanceof HTMLTextAreaElement || target instanceof HTMLSelectElement) return true;
  if (target instanceof HTMLInputElement) return !['checkbox', 'radio', 'range', 'button', 'color'].includes(target.type);
  return false;
}

let toastHost: HTMLElement | undefined;

/** A short notification in the corner. With an `action` it offers one
 * button; `ms` 0 keeps it until that is clicked. */
export function toast(
  message: string,
  kind: 'info' | 'error' = 'info',
  ms = 5000,
  action?: { label: string; run(): void },
): void {
  if (!toastHost) {
    toastHost = h('div', { class: 'toasts', role: 'status', 'aria-live': 'polite' });
    document.body.append(toastHost);
  }
  const el = h('div', { class: `toast ${kind}` }, message);
  if (action) {
    const b = h('button', { type: 'button', class: 'toast-action' }, action.label);
    b.addEventListener('click', () => {
      el.remove();
      action.run();
    });
    el.append(b);
  }
  toastHost.append(el);
  if (ms > 0) setTimeout(() => el.remove(), ms);
  while (toastHost.children.length > 4) toastHost.firstElementChild?.remove();
}
