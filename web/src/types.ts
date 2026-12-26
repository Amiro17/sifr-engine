// TypeScript mirrors of the core's JSON shapes. The Rust types in
// crates/sifr-core are the source of truth; keep these in step.

export type Point = [number, number];

export type PathCmd =
  | { c: 'moveTo'; p: Point }
  | { c: 'lineTo'; p: Point }
  | { c: 'quadTo'; p: [Point, Point] }
  | { c: 'cubicTo'; p: [Point, Point, Point] }
  | { c: 'close' };

export interface Paint {
  rgba: [number, number, number, number];
}

export type Transform = [number, number, number, number, number, number];

export type DisplayItem =
  | { cmd: 'fill'; node: string; path: PathCmd[]; paint: Paint; rule?: 'nonzero' | 'evenOdd' }
  | { cmd: 'image'; node: string; src: string; path: PathCmd[]; size: [number, number]; opacity: number }
  | {
      cmd: 'stroke';
      node: string;
      path: PathCmd[];
      paint: Paint;
      width: number;
      cap?: 'round' | 'butt' | 'square';
      join?: 'round' | 'miter' | 'bevel';
    }
  | { cmd: 'pushLayer'; node: string; opacity: number; transform: Transform }
  | { cmd: 'popLayer' };

export interface DisplayList {
  width: number;
  height: number;
  items: DisplayItem[];
}

export type Value = number | number[] | string | boolean;

export interface Problem {
  code: string;
  at?: string;
  message: string;
  hint?: string;
}

export interface ClipInfo {
  id: string;
  start: number;
  end: number;
  summary: string;
  /** The clip it starts after (at its end), if placed by one. */
  after?: string;
  /** The clip it starts with (at its start), if placed by one. */
  with?: string;
  /** How many times it plays (absent: once). */
  plays?: number;
}

export interface BeatInfo {
  id: string;
  name?: string;
  start: number;
  end: number;
  frames: number;
  clips: ClipInfo[];
  /** Its camera moves: tweens of one camera that run together, shown and edited as one. */
  moves?: CameraMoveInfo[];
}

/** Two or more tweens of one camera's props (yaw, pitch, ... of a 3D view; centre and width of a camera) that start and end together with one ease. */
export interface CameraMoveInfo {
  /** The first of its clips, which stands for the move. */
  id: string;
  /** The node whose camera moves. */
  camera: string;
  /** Its clips, `id` first. */
  clips: string[];
  /** The props they tween, in the same order. */
  props: string[];
  start: number;
  end: number;
}

export interface Info {
  fps: number;
  totalFrames: number;
  seconds: number;
  params: { id: string; value: Value }[];
  /** `parts`: a formula's named parts (`\part{name}{...}`), outermost first. */
  nodes: { id: string; type: string; parts?: string[] }[];
  beats: BeatInfo[];
  /** Words marked in audio captions (`[slope]`), as `track.cue`. */
  cues: string[];
  /** The files the scene draws, each with its status (and, failed, why). */
  assets?: AssetInfo[];
}

export interface AssetInfo {
  src: string;
  kind: 'image' | 'vector' | 'font';
  status: 'ready' | 'missing' | 'failed';
  problem?: string;
  nodes: string[];
}

export interface NodeState {
  id: string;
  type: string;
  visible: boolean;
  created: number;
  props: Record<string, Value>;
  /** The group this node belongs to. */
  parent?: string;
  /** Group opacity (and group-morph fade) multiplied into the node's. */
  alpha: number;
  /** Copies 1, 2, ... of a repeated node. */
  copies?: NodeState[];
}

export interface SceneState {
  frame: number;
  beat: number | null;
  params: Record<string, Value>;
  nodes: NodeState[];
  morphs: { clip: string; from: string; to: string; match: string; progress: number }[];
  /** Indicate clips in progress: 0..1 emphasis, swell, tint and current wiggle angle. */
  emphasis: { clip: string; node: string; copy?: number; amount: number; scale: number; color: string; rotate: number }[];
}

// ------------------------------------------------------------ documents

export interface PropInfo {
  name: string;
  type: string; // number, vec2, text, bool, color, tex, label, points, choice, ref, ref<axes>, fn(x)
  /** The allowed words of a `choice` prop. */
  options?: string[];
  default?: Value;
  required: boolean;
  animatable: boolean;
  help: string;
  /** For a prop naming a file the node draws: the extensions it takes (`png`, `jpg`, `jpeg`). */
  files?: string[];
}

export interface TypeInfo {
  name: string;
  /** What a person calls it ("Graph of a function"), from the core's catalogue. */
  title?: string;
  /** Where a picker files it: an id of `typeCategories()`. */
  category?: string;
  help: string;
  drawn: boolean;
  /** Morph family: types in one family morph into each other. */
  family?: string;
  handles: string[];
  /** Keeps its shape in a bending group (its handle points move). */
  rigid?: boolean;
  /** Drawn across the frame behind everything; layout checks pass over it. */
  backdrop?: boolean;
  /** The props that turn, move or zoom the camera it is; tweens of them that run together are one camera move. */
  camera?: string[];
  props: PropInfo[];
}

export type PropJson = Value | { expr: string };

export interface NodeJson {
  id: string;
  type: string;
  props: Record<string, PropJson>;
}

export interface ParamJson {
  id: string;
  name?: string;
  value: Value;
}

export type ClipJson = {
  id: string;
  /** Frames into the beat, or from the anchor (`after`, `with`), where it may be negative. */
  offset?: number;
  frames?: number;
  ease?: string;
  lag?: number;
  cue?: string;
  /** Start when this clip of the same beat ends (plus `offset`). */
  after?: string;
  /** Start when this clip of the same beat starts (plus `offset`). */
  with?: string;
} & (
  | { type: 'create'; node: string }
  | { type: 'exit'; node: string }
  | { type: 'tween'; target: string; to: Value; repeat?: number; alternate?: boolean }
  | { type: 'morph'; from: string; to: string; match?: string }
  | { type: 'indicate'; node: string; scale?: number; color?: string; wiggle?: number; repeat?: number }
);

export interface BeatJson {
  id: string;
  name?: string;
  /** On-screen text (subtitles) for the whole beat. */
  caption?: string;
  frames: number;
  clips: ClipJson[];
}

export interface DocJson {
  schema: number;
  fps: number;
  /** The frame's shape, [width, height]; absent for the original 16:9. */
  aspect?: [number, number];
  params: ParamJson[];
  nodes: NodeJson[];
  beats: BeatJson[];
  audio: unknown[];
}

// -------------------------------------------------------------- editing

export type EditTarget =
  | { kind: 'base' }
  | { kind: 'tweenEnd'; clip: string }
  | { kind: 'animating'; clip: string; before: number; after?: number };

export interface HandleInfo {
  node: string;
  prop: string;
  pos: Point;
  expression: boolean;
  /** For a 3D point: the view it is drawn in. */
  view?: string;
  /** For a 3D point: its value in the view's 3D units. */
  point?: [number, number, number];
}

export interface NodeBounds {
  node: string;
  rect: { x: number; y: number; w: number; h: number };
}

export type Selection = { kind: 'node' | 'clip' | 'param' | 'beat'; id: string } | null;

export const isExpr = (p: PropJson | undefined): p is { expr: string } =>
  typeof p === 'object' && p !== null && !Array.isArray(p) && 'expr' in p;
