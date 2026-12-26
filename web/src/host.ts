// What the page around the editor adds to it. The local editor adds nothing:
// every hook is optional, and main.ts works without them. A page that embeds
// the editor fills `host` in before it loads main.ts.
import type { Sound } from './editor/audio';
import type { Viewport } from './editor/canvas';
import type { Editor } from './editor/store';
import type { Problem } from './types';

export interface ExportReport {
  written: string;
  frames: number;
  seconds: number;
  elapsedSeconds: number;
  renderFps: number;
  notes?: string[];
  /** "browser" when this page made the video itself. */
  where?: string;
}
export type ExportEvent =
  | { state: 'building' }
  | { state: 'queued'; ahead: number }
  | { state: 'rendering'; done: number; total: number }
  | { state: 'done'; report: ExportReport; url?: string }
  | { state: 'failed'; problem: Problem };

/** Who makes a video: the page itself, or the program that serves it (`sifr
 * export`, which writes it next to the scene). `auto`: the page's choice. */
export type Where = 'auto' | 'browser' | 'server';

/** What the editor shows while the page makes a video. */
export interface ExportView {
  /** A video is being made, or no longer. */
  exporting(on: boolean): void;
  /** The words beside the Export button. */
  say(text: string): void;
  /** Its progress and its end, as the host's exports send them. */
  on(event: ExportEvent): void;
}

/** A page that can make an MP4 itself. */
export interface VideoMaker {
  /** `auto` asks the page before the host. */
  readonly preferred: boolean;
  /** One is being made here now. */
  readonly busy: boolean;
  /** Make it; null when it cannot, with `where` `auto`: the host then makes it. */
  make(size: string, where: Where, options: object, view: ExportView): Promise<ExportReport | null>;
  /** Stop it. Resolves with whether one was stopped. */
  cancel(): Promise<boolean>;
}

export interface Host {
  /** The page is being left on purpose: do not ask about an unsaved edit. */
  leaving?: () => boolean;
  /** Add to the editor, once the scene is loaded. */
  mount?: (parts: { editor: Editor; viewport: Viewport; sound: Sound | undefined }) => Promise<void>;
  /** A chat stands beside the editor, so its hints may point to it. */
  chat?: boolean;
  /** Makes a video in the page. */
  video?: VideoMaker;
}

export const host: Host = {};
