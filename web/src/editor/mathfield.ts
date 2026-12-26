// A field that holds math, for the inspector: an expression's source (a
// plot's `fn`, a position given by `{"expr": ...}`) or a formula's TeX.
//
// - **Writing:** a text area in a monospaced face that wraps and grows with
//   what it holds. Enter keeps it (Shift+Enter starts a new line), leaving
//   the field keeps it too, and Esc puts back what is saved. Nothing is
//   applied while typing, so a change is one undo step.
// - **Seeing it:** under the text, what it holds drawn as a formula by the
//   engine's own typesetter (`exprTex`, `formulaSvg` from the core), as it
//   is typed. TeX that does not lay out, or an expression that does not
//   parse, says why there and keeps the last picture, faded.
// - **Inserting:** while it has the cursor, chips under it put in the
//   function's variables, the scene's params, and common functions, at the
//   cursor.
// - **A refusal** (an unknown name, the wrong type) stays with the field,
//   with what was typed kept, until it is changed, kept or put back.

import { exprTex, formulaSvg } from '../wasm/sifr.js';
import { asProblem } from './store';
import { h } from './ui';

export interface MathFieldOptions {
  kind: 'expr' | 'tex';
  /** What the document holds now. */
  get: () => string;
  /** Keep a new source; throws a Problem when it is refused. */
  commit: (source: string) => void;
  /** A function's variables (`u`, `v`): shown before it (u, v ↦ ...) and offered as chips. */
  vars?: string[];
  /** The scene's params, offered as chips. */
  params?: () => string[];
  /** What it comes to now ("= [1.2, 0.5]"), for an expression that is not a function. */
  value?: () => string;
  disabled?: boolean;
  placeholder?: string;
}

/** The fields in the page, by their text area, for the one observer. */
const fields = new WeakMap<HTMLTextAreaElement, MathField>();
const widths = new ResizeObserver((entries) => {
  for (const e of entries) {
    const field = fields.get(e.target as HTMLTextAreaElement);
    if (field && (e.target as HTMLElement).clientWidth !== field.width) field.grow();
  }
});

const FUNCTIONS = ['sin', 'cos', 'sqrt', 'exp', 'abs', 'pi'];
const DELAY = 120;

/** The picture's size: a formula's em in CSS px (the engine draws it at 24 px). */
const SCALE = 0.72;

export class MathField {
  readonly el: HTMLElement;
  private area: HTMLTextAreaElement;
  private view: HTMLElement;
  private note: HTMLElement;
  private shown: HTMLElement;
  /** The source last drawn, to draw only what changed. */
  private drawn?: string;
  private timer = 0;
  /** A refused source, kept in the field until it is changed or put back. */
  private held = false;

  constructor(private o: MathFieldOptions) {
    this.area = h('textarea', {
      class: `math-src ${o.kind}`,
      rows: 1,
      spellcheck: false,
      autocomplete: 'off',
      disabled: !!o.disabled,
      placeholder: o.placeholder ?? '',
      'aria-label': o.kind === 'tex' ? 'TeX' : 'Expression',
    }) as HTMLTextAreaElement;
    this.view = h('div', { class: 'math-view', 'aria-hidden': 'true' });
    this.note = h('div', { class: 'math-note', role: 'status' });
    this.note.hidden = true;
    this.shown = h('div', { class: 'math-value' });
    this.shown.hidden = !o.value;
    const chips = this.chips();
    this.el = h('div', { class: `math-field ${o.kind}` }, this.area, chips, this.view, this.note, this.shown);

    this.area.addEventListener('input', () => {
      this.held = false;
      this.el.classList.remove('refused');
      this.grow();
      this.later();
    });
    this.area.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
        e.preventDefault();
        this.keep();
      } else if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        this.putBack();
        this.area.blur();
      }
    });
    this.area.addEventListener('blur', () => {
      if (this.area.value !== this.o.get()) this.keep();
    });
    // Sized again whenever its width changes (a panel sliding in, resized):
    // where the lines wrap depends on it.
    widths.observe(this.area);
    fields.set(this.area, this);
  }

  /** Bring the field up to date with the document (never while typing in it, nor over a refused source). */
  refresh(): void {
    if (document.activeElement !== this.area && !this.held) {
      const now = this.o.get();
      if (this.area.value !== now) {
        this.area.value = now;
        this.grow();
      }
    }
    if (this.o.value) this.shown.textContent = this.o.value();
    this.draw();
  }

  private keep(): void {
    const source = this.area.value;
    if (source === this.o.get() && !this.held) return;
    try {
      this.o.commit(source);
      this.held = false;
      this.el.classList.remove('refused');
      this.say('');
    } catch (err) {
      const p = asProblem(err);
      this.held = true;
      this.el.classList.add('refused');
      this.say(said(p.message, p.hint));
    }
  }

  private putBack(): void {
    this.held = false;
    this.el.classList.remove('refused');
    this.area.value = this.o.get();
    this.grow();
    this.draw();
  }

  private say(text: string): void {
    this.note.textContent = text;
    this.note.hidden = !text;
  }

  /** The width the field was last sized at: wrapping depends on it. */
  width = 0;

  /** Size the field to what it holds, at the width it has now. */
  grow(): void {
    const a = this.area;
    const width = a.clientWidth;
    // Not laid out yet (a panel still hidden): sized when it is.
    if (!width) return;
    this.width = width;
    a.style.height = 'auto';
    a.style.height = `${a.scrollHeight + 2}px`;
  }

  private later(): void {
    clearTimeout(this.timer);
    this.timer = window.setTimeout(() => this.draw(), DELAY);
  }

  /** Draw what the field holds as a formula. */
  private draw(): void {
    const source = this.area.value.trim();
    if (source === this.drawn) return;
    this.drawn = source;
    if (!source) {
      this.view.replaceChildren();
      this.view.hidden = true;
      if (!this.held) this.say('');
      return;
    }
    try {
      let tex = this.o.kind === 'tex' ? source : exprTex(source);
      if (this.o.kind === 'expr' && this.o.vars?.length) tex = `${this.o.vars.join(', ')} \\mapsto ${tex}`;
      // Drawn in a stand-in colour, then made the field's own text colour, so
      // it follows the theme without being drawn again.
      const svg = formulaSvg(tex, INK).replace(INK_IN_SVG, 'currentColor');
      this.view.innerHTML = svg;
      const pic = this.view.firstElementChild as SVGSVGElement | null;
      const box = pic?.viewBox.baseVal;
      if (pic && box) {
        pic.style.width = `${box.width * SCALE}px`;
        pic.removeAttribute('width');
        pic.removeAttribute('height');
      }
      this.view.hidden = false;
      this.view.classList.remove('stale');
      if (!this.held) this.say('');
    } catch (err) {
      // Keep the last picture, faded, and say why this one cannot be drawn.
      this.view.classList.add('stale');
      if (!this.held) this.say(said(asProblem(err).message));
    }
  }

  /** Words to put in at the cursor: the variables, the params, functions. */
  private chips(): HTMLElement {
    const row = h('div', { class: 'math-chips' });
    const add = (text: string, insert: string, cls: string, title: string) => {
      const chip = h('button', { type: 'button', class: `math-chip ${cls}`, title, tabindex: -1 }, text);
      // Keep the cursor in the field: a press would take it away.
      chip.addEventListener('pointerdown', (e) => e.preventDefault());
      chip.addEventListener('click', () => this.insert(insert));
      row.append(chip);
    };
    if (this.o.kind === 'tex') {
      for (const [text, insert] of [
        ['a/b', '\\frac{}{}'],
        ['√', '\\sqrt{}'],
        ['x²', '^{}'],
        ['xᵢ', '_{}'],
        ['θ', '\\theta'],
        ['π', '\\pi'],
        ['·', '\\cdot '],
        ['text', '\\text{}'],
      ] as const) {
        add(text, insert, 'fn', `Insert ${insert.trim()}`);
      }
      return row;
    }
    for (const v of this.o.vars ?? []) add(v, v, 'var', `The function's variable ${v}`);
    const params = this.o.params?.() ?? [];
    for (const p of params.slice(0, 8)) add(p, p, 'param', `The param ${p}`);
    for (const f of FUNCTIONS) add(f, f === 'pi' ? 'pi' : `${f}()`, 'fn', f === 'pi' ? 'π' : `${f}(…)`);
    return row;
  }

  private insert(text: string): void {
    const a = this.area;
    const [s, e] = [a.selectionStart, a.selectionEnd];
    a.setRangeText(text, s, e, 'end');
    // Inside the first pair of brackets just put in: sin(|), \frac{|}{}.
    const open = text.search(/\(\)|\{\}/);
    if (open >= 0) a.selectionStart = a.selectionEnd = s + open + 1;
    a.dispatchEvent(new Event('input'));
    a.focus();
  }
}

/** A problem in this field's own words: without the node and prop it
 * names (the field is that prop), as sentences, its hint after it. */
function said(message: string, hint?: string): string {
  const sentence = (t: string) => {
    const s = t.trim().replace(/^node `[^`]*` prop `[^`]*`:\s*/, '');
    return s ? `${s[0].toUpperCase()}${s.slice(1)}${/[.!?]$/.test(s) ? '' : '.'}` : '';
  };
  return [sentence(message), hint ? sentence(hint) : ''].filter(Boolean).join(' ');
}

/** The colour a formula is drawn in, which its SVG then reads as `currentColor`. */
const INK = '#010203';
const INK_IN_SVG = /#010203|rgb\(1,\s*2,\s*3\)/gi;

/** A function prop's variables, from its type (`fn(u, v) -> vec3` → u, v). */
export function fnVars(type: string): string[] {
  const m = /^fn\(([^)]*)\)/.exec(type);
  return m ? m[1].split(',').map((s) => s.trim()).filter(Boolean) : [];
}
