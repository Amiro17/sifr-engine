// The scene's audio tracks, heard while the editor plays.
//
// Each track plays from its beat's start plus its offset, in step with the
// editor's own clock: playing, pausing, seeking, a step that stops on its
// last frame, Present and loops all follow from the editor's `play` and
// `frame` events. Files come from the host (the dev server's
// `/__sifr/asset`, or wherever the page's transport says) and are fetched
// again when a track's file, caption or measured length changes (after
// Voice or `fit-audio`). A track whose file is missing stays silent.
//
// The core reads no files and draws no sound, so this lives in the page;
// renderers stay unaware of it.
//
// **Speed:** a player that plays faster or slower (its `rate`, site/player.ts)
// hears the narration at that speed with the voice at its own pitch. At 1 the
// tracks play from their decoded buffers, to the sample; at any other speed
// each plays through an audio element of its own (`preservesPitch`, which a
// buffer cannot do), routed through the same gain, and is put back in step
// whenever it drifts. An element takes its file as a blob URL, or as a data URL
// where the page's policy refuses blob URLs (an AI app's frame); one the
// browser will not play at all, or will not start without a click, leaves the
// buffers to play at that speed, the voice's pitch moving with it, rather
// than go silent.

import type { Transport } from '../transport';

/** What the sound follows: the editor's store, or a page's own player
 * (site/player.ts, which plays published videos). */
export interface SoundClock {
  readonly doc?: { audio?: unknown[] };
  readonly info?: { fps: number; beats: { id: string; start: number }[] };
  readonly playing: boolean;
  readonly frame: number;
  /** How fast it plays (1 when absent): a page's player can change it. */
  readonly rate?: number;
  /** Where playback is at this instant, in frames (a fraction while playing):
   * read beside the audio clock, so the two compare however long a frame
   * took to draw. Without it, `frame`. */
  position?(): number;
  on(topic: 'doc' | 'play' | 'frame', fn: () => void): void;
}

interface TrackJson {
  id: string;
  src: string;
  beat: string;
  offset?: number;
  gain?: number;
  seconds?: number;
  caption?: string;
}

export type TrackStatus = 'loading' | 'ready' | 'missing' | 'failed';

interface Loaded {
  key: string;
  status: TrackStatus;
  buffer?: AudioBuffer;
  /** The file's bytes and type, for an audio element at another speed. */
  bytes?: Uint8Array;
  type?: string;
  message?: string;
}

/** A track played through an audio element (at a speed other than 1). */
interface Media {
  el: HTMLAudioElement;
  url: string;
  gain: GainNode;
  key: string;
  primed: boolean;
}

/** A track sounding (or scheduled to): how to stop it, and for an element
 * where its file starts in the scene's seconds, to keep it in step. */
interface Sounding {
  id: string;
  stop(): void;
  media?: { el: HTMLAudioElement; from: number; fixed: number };
}

/** How far (seconds) an element may drift from the picture before it is put
 * back in step, and how often at most. */
const MEDIA_DRIFT = 0.2;
const MEDIA_FIX = 1;

const MUTED = 'sifr.muted';

/** How far (in frames) the picture may drift from the sound before the
 * sound is started again where the picture is: a seek, a loop, a jump. */
const DRIFT = 4;

/** How far ahead (seconds) a player looks for narration it should wait for
 * before it starts (`readyAt`). */
const AHEAD = 3;

/** Sound is scheduled this long (seconds) after it is asked for, so it
 * starts on time rather than a little late. */
const LEAD = 0.03;

export class Sound {
  private ctx: AudioContext | undefined;
  private master: GainNode | undefined;
  private loaded = new Map<string, Loaded>();
  private playing: Sounding[] = [];
  private media = new Map<string, Media>();
  /** The frame the sound started from, when (on the audio clock), and how fast. */
  private anchor: { frame: number; at: number; rate: number } | undefined;
  private listeners: (() => void)[] = [];
  /** When each track starts and how loud: a change while playing restarts the sound. */
  private timing = '';
  /** Whether the browser may wake the audio (`unlock` came from a click or key). */
  private mayWake = false;
  /** How elements get their files: blob URLs, data URLs (a policy refused
   * blob URLs), or not at all (the buffers play at the speed instead). */
  private via: 'blob' | 'data' | 'none' = 'blob';
  /** The browser would not start an element without a click or key (a speed
   * set by holding the frame): the buffers play until the next one. */
  private refused = false;
  muted: boolean;
  /** How loud, 0 to 1 (a player's volume; not remembered here). */
  volume = 1;

  constructor(
    private editor: SoundClock,
    private transport: Pick<Transport, 'assetUrl'>,
  ) {
    let muted = false;
    try {
      muted = localStorage.getItem(MUTED) === '1';
    } catch {
      /* no storage: not muted */
    }
    this.muted = muted;
    editor.on('doc', () => this.sync());
    editor.on('play', () => (editor.playing ? this.start() : this.stop()));
    editor.on('frame', () => this.follow());
    this.sync();
  }

  /** Called when the audio state changes (loaded, muted). */
  onChange(f: () => void): void {
    this.listeners.push(f);
  }

  private changed(): void {
    for (const f of this.listeners) f();
  }

  private tracks(): TrackJson[] {
    return (this.editor.doc?.audio ?? []) as TrackJson[];
  }

  /** Each track as heard now: its file, and whether it is loaded. */
  state(): {
    on: boolean;
    muted: boolean;
    /** Tracks started for this playback (scheduled or sounding). */
    playing: string[];
    /** How tracks play at a speed other than 1: elements fed by `blob` or
     * `data` URLs, or the buffers (`none`; `refused` until a click or key). */
    elements: 'blob' | 'data' | 'none' | 'refused';
    tracks: { id: string; src: string; status: TrackStatus; seconds?: number; message?: string }[];
  } {
    return {
      on: !this.muted && this.tracks().some((t) => this.loaded.get(t.id)?.status === 'ready'),
      muted: this.muted,
      playing: this.ctx?.state === 'running' ? this.playing.map((p) => p.id) : [],
      elements: this.refused ? 'refused' : this.via,
      tracks: this.tracks().map((t) => {
        const l = this.loaded.get(t.id);
        return {
          id: t.id,
          src: t.src,
          status: l?.status ?? 'loading',
          ...(l?.buffer ? { seconds: Math.round(l.buffer.duration * 1000) / 1000 } : {}),
          ...(l?.message ? { message: l.message } : {}),
        };
      }),
    };
  }

  setMuted(on: boolean): void {
    this.muted = on;
    try {
      localStorage.setItem(MUTED, on ? '1' : '0');
    } catch {
      /* not remembered */
    }
    this.level();
    this.changed();
  }

  /** How loud, 0 to 1. A page that offers it remembers it itself. */
  setVolume(v: number): void {
    this.volume = Number.isFinite(v) ? Math.max(0, Math.min(1, v)) : 1;
    this.level();
    this.changed();
  }

  private level(): void {
    if (this.master) this.master.gain.value = this.muted ? 0 : this.volume;
  }

  /** The clock's speed changed: start again where the picture is, at the new speed. */
  retime(): void {
    if (this.editor.playing) this.start();
  }

  private rate(): number {
    const r = this.editor.rate ?? 1;
    return Number.isFinite(r) && r > 0 ? r : 1;
  }

  // ------------------------------------------------------------ loading

  /** Fetch every track whose file, words or length changed; forget the rest. */
  private sync(): void {
    const tracks = this.tracks();
    const ids = new Set(tracks.map((t) => t.id));
    for (const id of [...this.loaded.keys()]) if (!ids.has(id)) this.loaded.delete(id);
    for (const id of [...this.media.keys()]) if (this.loaded.get(id)?.key !== this.media.get(id)?.key) this.dropMedia(id);
    for (const t of tracks) {
      const key = `${t.src}|${t.seconds ?? ''}|${t.caption ?? ''}`;
      if (this.loaded.get(t.id)?.key === key) continue;
      const entry: Loaded = { key, status: 'loading' };
      this.loaded.set(t.id, entry);
      void this.load(t, entry);
    }
    this.changed();
    // New timing (a beat resized, an offset moved): start again where the picture is.
    const timing = JSON.stringify(
      tracks.map((t) => [t.id, this.editor.info?.beats.find((b) => b.id === t.beat)?.start, t.offset, t.gain]),
    );
    if (timing !== this.timing && this.editor.playing) this.start();
    this.timing = timing;
  }

  private async load(t: TrackJson, entry: Loaded): Promise<void> {
    const url = this.transport.assetUrl(t.src);
    // The key busts any cache between here and the file.
    const bust = `${url}${url.includes('?') ? '&' : '?'}v=${encodeURIComponent(entry.key)}`;
    try {
      const res = await fetch(bust, { cache: 'no-store' });
      if (!res.ok) {
        entry.status = res.status === 404 ? 'missing' : 'failed';
        entry.message = (await res.text()).slice(0, 200);
      } else {
        const bytes = await res.arrayBuffer();
        // Copied before decoding takes the bytes over.
        entry.bytes = new Uint8Array(bytes.slice(0));
        entry.type = res.headers.get('content-type') ?? '';
        entry.buffer = await this.context().decodeAudioData(bytes);
        entry.status = 'ready';
      }
    } catch (err) {
      entry.status = 'failed';
      entry.message = err instanceof Error ? err.message : String(err);
    }
    if (this.loaded.get(t.id) !== entry) return; // replaced meanwhile
    this.changed();
    if (entry.status !== 'ready' || !this.editor.playing) return;
    // Arrived while playing: this track joins the sound where it is, and
    // nothing else is cut (a video's later tracks arrive in its first seconds).
    if (this.anchor && this.ctx?.state === 'running') {
      this.silence(t.id);
      this.schedule(t);
    } else this.start();
  }

  private context(): AudioContext {
    if (!this.ctx) {
      this.ctx = new AudioContext();
      this.master = this.ctx.createGain();
      this.master.gain.value = this.muted ? 0 : this.volume;
      this.master.connect(this.ctx.destination);
      // A sound the browser held back until a click starts once it may.
      this.ctx.addEventListener('statechange', () => {
        if (this.ctx?.state === 'running' && this.editor.playing) this.start();
      });
    }
    return this.ctx;
  }

  // ------------------------------------------------- a player's start

  /** Wake the browser's audio. Call it from the click or key that asked to
   * play: only then does the browser let sound begin. */
  unlock(): void {
    const ctx = this.context();
    const act = (navigator as { userActivation?: { isActive: boolean } }).userActivation;
    this.mayWake = act ? act.isActive : true;
    if (ctx.state !== 'running') void ctx.resume().catch(() => undefined);
    // At another speed the tracks play through elements, which some browsers
    // let start later only once they were started in a click or key: now.
    if (this.mayWake && this.refused) {
      this.refused = false;
      for (const m of this.media.values()) m.primed = false;
    }
    if (this.rate() !== 1) for (const t of this.tracks()) this.prime(t);
  }

  /** Whether playing from `frame` can start with its sound: the narration
   * heard in the next few seconds is loaded (or never will be: missing,
   * failed) and the audio is awake. Muted, or nothing to hear: yes. A page
   * that never got a click (an agent calling play) does not wait for the
   * audio to wake, which it never would. */
  readyAt(frame: number): boolean {
    const info = this.editor.info;
    if (this.muted || !info) return true;
    const now = frame / info.fps;
    const soon = this.tracks().filter((t) => {
      const beat = info.beats.find((b) => b.id === t.beat);
      if (!beat) return false;
      const from = (beat.start + (t.offset ?? 0)) / info.fps;
      const length = this.loaded.get(t.id)?.buffer?.duration ?? t.seconds ?? Infinity;
      return from < now + AHEAD && from + length > now;
    });
    const status = (id: string) => this.loaded.get(id)?.status ?? 'loading';
    if (soon.some((t) => status(t.id) === 'loading')) return false;
    if (!soon.some((t) => status(t.id) === 'ready')) return true;
    return this.ctx?.state === 'running' || !this.mayWake;
  }

  /** Resolves once `readyAt(frame)`, or after `most` milliseconds whatever
   * happens: a video waits for its sound as it would buffer, never forever. */
  ready(frame: number, most: number): Promise<void> {
    const end = performance.now() + most;
    return new Promise((resolve) => {
      const check = () => (this.readyAt(frame) || performance.now() >= end ? resolve() : setTimeout(check, 40));
      check();
    });
  }

  // ------------------------------------------------------------ playing

  /** Start every loaded track where the editor's frame is. Until the
   * browser's audio is awake nothing is scheduled: its clock stands still
   * meanwhile, so sound scheduled then would start late, and be cut and
   * started again as soon as it woke. It starts when it wakes (statechange). */
  private start(): void {
    this.stop();
    const info = this.editor.info;
    if (!info) return;
    const ctx = this.context();
    if (ctx.state !== 'running') {
      // Called from the click or key that started playback, so the browser lets it wake.
      void ctx.resume().catch(() => undefined);
      return;
    }
    // The sound begins a moment from now, where the picture will be then.
    const at = ctx.currentTime + LEAD;
    const rate = this.rate();
    this.anchor = { frame: this.position() + LEAD * info.fps * rate, at, rate };
    for (const t of this.tracks()) this.schedule(t);
  }

  /** Where the picture is now, in frames, read beside the audio clock. */
  private position(): number {
    return this.editor.position?.() ?? this.editor.frame;
  }

  /** One track, scheduled against the anchor: from where the sound will be a
   * moment from now (the anchor itself, when that is still ahead). */
  private schedule(t: TrackJson): void {
    const info = this.editor.info;
    const ctx = this.ctx;
    const anchor = this.anchor;
    const buffer = this.loaded.get(t.id)?.buffer;
    const beat = info?.beats.find((b) => b.id === t.beat);
    if (!info || !ctx || !anchor || !buffer || !beat) return;
    const when = Math.max(anchor.at, ctx.currentTime + LEAD);
    const now = (anchor.frame + (when - anchor.at) * info.fps * anchor.rate) / info.fps; // the scene's seconds at `when`
    const from = (beat.start + (t.offset ?? 0)) / info.fps;
    const into = now - from;
    if (into >= buffer.duration) return;
    if (anchor.rate !== 1 && this.scheduleMedia(t, from, into, when - ctx.currentTime, anchor.rate)) return;
    const source = ctx.createBufferSource();
    source.buffer = buffer;
    // At another speed without an element: in step, the pitch moving with it.
    source.playbackRate.value = anchor.rate;
    const gain = ctx.createGain();
    gain.gain.value = t.gain ?? 1;
    source.connect(gain).connect(this.master!);
    source.start(when + Math.max(0, -into) / anchor.rate, Math.max(0, into));
    this.playing.push({
      id: t.id,
      stop: () => {
        try {
          source.stop();
        } catch {
          /* not started yet */
        }
        source.disconnect();
      },
    });
  }

  // ------------------------------------------- at another speed: elements

  /** The track's element, made (and routed through the master gain) once per
   * file; none when elements cannot play here (the buffers play instead). */
  private mediaFor(t: TrackJson): Media | undefined {
    const l = this.loaded.get(t.id);
    if (!l?.bytes || l.status !== 'ready' || this.via === 'none' || this.refused) return undefined;
    const had = this.media.get(t.id);
    if (had?.key === l.key) return had;
    if (had) this.dropMedia(t.id);
    const ctx = this.context();
    const el = new Audio();
    el.preload = 'auto';
    const type = l.type || 'audio/mpeg';
    const url =
      this.via === 'blob' ? URL.createObjectURL(new Blob([l.bytes as BlobPart], { type })) : dataUrl(l.bytes, type);
    el.addEventListener('error', () => this.mediaFailed(t.id, el));
    el.src = url;
    keepPitch(el);
    const gain = ctx.createGain();
    ctx.createMediaElementSource(el).connect(gain).connect(this.master!);
    const m: Media = { el, url, gain, key: l.key, primed: false };
    this.media.set(t.id, m);
    return m;
  }

  private dropMedia(id: string): void {
    const m = this.media.get(id);
    if (!m) return;
    m.el.pause();
    m.gain.disconnect();
    if (m.url.startsWith('blob:')) URL.revokeObjectURL(m.url);
    this.media.delete(id);
  }

  /** An element that cannot load its file: blob URLs give way to data URLs,
   * and those to the buffers. The sound starts again where the picture is. */
  private mediaFailed(id: string, el: HTMLAudioElement): void {
    if (this.media.get(id)?.el !== el) return; // already set aside
    this.via = this.via === 'blob' ? 'data' : 'none';
    for (const k of [...this.media.keys()]) this.dropMedia(k);
    if (this.editor.playing) this.start();
  }

  /** What became of an element's `play()`: a load that failed is
   * `mediaFailed`; a start the browser wants a click for leaves the buffers
   * to play until one comes. Stopped by a pause: nothing. */
  private played(id: string, el: HTMLAudioElement, err: unknown): void {
    const name = (err as { name?: string } | null)?.name;
    if (name === 'NotSupportedError') this.mediaFailed(id, el);
    else if (name === 'NotAllowedError' && this.media.get(id)?.el === el && !this.refused) {
      this.refused = true;
      if (this.editor.playing) this.start();
    }
  }

  /** Started and stopped at once in a click or key, so it may start later by itself. */
  private prime(t: TrackJson): void {
    const m = this.mediaFor(t);
    if (!m || m.primed) return;
    m.primed = true;
    const p = m.el.play();
    m.el.pause();
    void p?.catch(() => undefined);
  }

  /** One track through its element: from `into` seconds of its file (now), or
   * from its start once the picture gets there (`into` below 0). False when
   * elements cannot play here. */
  private scheduleMedia(t: TrackJson, from: number, into: number, lead: number, rate: number): boolean {
    const m = this.mediaFor(t);
    if (!m) return false;
    m.gain.gain.value = t.gain ?? 1;
    const el = m.el;
    el.playbackRate = rate;
    keepPitch(el);
    // Starting takes an element a moment: it is first put back in step a second later.
    const media = { el, from, fixed: 0 };
    const go = (at: number) => {
      media.fixed = performance.now() / 1000;
      try {
        el.currentTime = at;
      } catch {
        /* not loaded yet: it starts from the beginning */
      }
      void el.play().catch((err: unknown) => this.played(t.id, el, err));
    };
    let timer: ReturnType<typeof setTimeout> | undefined;
    if (into >= 0) go(into);
    else {
      media.fixed = Infinity; // silent until it starts
      timer = setTimeout(() => go(0), (lead + -into / rate) * 1000);
    }
    this.playing.push({
      id: t.id,
      stop: () => {
        clearTimeout(timer);
        el.pause();
      },
      media,
    });
    return true;
  }

  /** Stop one track's sound (it is about to be scheduled again). */
  private silence(id: string): void {
    for (const p of this.playing.filter((p) => p.id === id)) p.stop();
    this.playing = this.playing.filter((p) => p.id !== id);
  }

  private stop(): void {
    for (const p of this.playing) p.stop();
    this.playing = [];
    this.anchor = undefined;
  }

  /** While playing, the picture far from where the sound is means a seek or
   * a loop: start the sound again there. Both are read at this instant, so a
   * frame that was slow to draw is no reason. */
  private follow(): void {
    const info = this.editor.info;
    const anchor = this.anchor;
    if (!this.editor.playing || !anchor || this.ctx?.state !== 'running' || !info) return;
    if (anchor.rate !== this.rate()) return this.start();
    const expected = anchor.frame + (this.ctx.currentTime - anchor.at) * info.fps * anchor.rate;
    if (Math.abs(this.position() - expected) > DRIFT * Math.max(1, anchor.rate)) return this.start();
    // Elements keep their own time: one that has wandered goes back where the picture is.
    const now = this.position() / info.fps;
    const wall = performance.now() / 1000;
    for (const p of this.playing) {
      const m = p.media;
      if (!m || m.el.paused || m.el.seeking || wall - m.fixed < MEDIA_FIX) continue;
      const want = now - m.from;
      if (want < 0 || want >= m.el.duration) continue;
      if (Math.abs(m.el.currentTime - want) > MEDIA_DRIFT) {
        m.fixed = wall;
        m.el.currentTime = want;
      }
    }
  }
}

/** A file's bytes as a data URL, for a page whose policy refuses blob URLs. */
function dataUrl(bytes: Uint8Array, type: string): string {
  let text = '';
  for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return `data:${type};base64,${btoa(text)}`;
}

/** Keep the voice at its own pitch at another speed (every engine's name for it). */
function keepPitch(el: HTMLAudioElement): void {
  const e = el as HTMLAudioElement & { webkitPreservesPitch?: boolean; mozPreservesPitch?: boolean };
  e.preservesPitch = true;
  e.webkitPreservesPitch = true;
  e.mozPreservesPitch = true;
}

/** The editor's sound, when the page can make any (not in tests or old browsers). */
export function mountSound(editor: SoundClock, transport: Pick<Transport, 'assetUrl'>): Sound | undefined {
  return typeof AudioContext === 'undefined' ? undefined : new Sound(editor, transport);
}
