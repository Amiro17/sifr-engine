// Bringing a picture in: the file goes to the host beside the scene
// (`transport.upload`: `sifr studio` writes it into `files/` in the scene's
// folder), and the prop that names it is set to where it
// landed, as one undo step. The inspector's Choose button and a drop on a
// file prop both come here, and so does `window.sifr.importFile`.
//
// Which props name a file, and which files each takes, come from the core
// (`files` on a prop in `types()`); which of those the host takes in, from the
// transport. Nothing here knows a node type.
import { transport } from '../transport';
import type { PropInfo } from '../types';
import type { Editor } from './store';
import { words } from './ui';

/** The extensions `prop` takes that can be brought in here (none: not a file prop, or not one the host takes). */
export function takes(prop: PropInfo | undefined): string[] {
  return (prop?.files ?? []).filter((e) => transport.uploadable.includes(e));
}

/** `.png, .jpg or .jpeg`. */
export function extList(exts: string[]): string {
  const dotted = exts.map((e) => `.${e}`);
  return dotted.length > 1 ? `${dotted.slice(0, -1).join(', ')} or ${dotted[dotted.length - 1]}` : (dotted[0] ?? '');
}

/** Whether a drag carries files from outside the page. */
export function carriesFiles(e: DragEvent): boolean {
  return Array.from(e.dataTransfer?.types ?? []).includes('Files');
}

/**
 * Bring `file` in and name it in `path` (`node.prop`), at the current frame,
 * as one undo step. Resolves with its `src`; throws a Problem (code `asset`
 * for a file the prop does not take, `view-only`, or the host's refusal).
 */
export async function importFile(editor: Editor, file: Blob, path: string, name = (file as File).name ?? ''): Promise<string> {
  const dot = path.indexOf('.');
  const nodeId = path.slice(0, dot);
  const propName = path.slice(dot + 1);
  const node = editor.doc?.nodes.find((n) => n.id === nodeId);
  if (dot < 1 || !node) throw { code: 'unknown-node', message: `no node \`${nodeId}\``, hint: 'give a path like `image1.src`' };
  const prop = editor.types.find((t) => t.name === node.type)?.props.find((p) => p.name === propName);
  if (!takes(prop).length) {
    throw { code: 'invalid', message: `\`${path}\` does not name a file that can be brought in`, hint: 'choose the Source of a picture' };
  }
  const src = await upload(editor, prop!, file, name);
  const now = editor.doc?.nodes.find((n) => n.id === nodeId)?.props[propName];
  if (now !== src) editor.apply(editor.engine!.setValueTx(path, editor.frame, JSON.stringify(src)));
  return src;
}

/**
 * Send `file` to the host beside the scene for `prop` (a prop that names a
 * file, see `takes`), without naming it anywhere yet. Resolves with its
 * `src`; throws a Problem (`asset` for a file the prop does not take,
 * `view-only`, or the host's refusal). Adding a picture names it in the
 * same step as the node (picker.ts).
 */
export async function upload(editor: Editor, prop: PropInfo, file: Blob, name = (file as File).name ?? ''): Promise<string> {
  const exts = takes(prop);
  if (!editor.editable) throw { code: 'view-only', message: 'this editor is view-only' };
  const ext = /\.([^.]+)$/.exec(name)?.[1]?.toLowerCase() ?? '';
  if (!exts.includes(ext)) {
    throw { code: 'asset', message: `\`${name || 'this file'}\`: ${words(prop.name)} takes a ${extList(exts)} file` };
  }
  const src = await transport.upload(name, file);
  // A name the scene already used (a file that was missing) is fetched again.
  editor.refetchAsset(src);
  return src;
}
