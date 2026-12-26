// Canvas2D renderer: a dumb interpreter of the core's display list. It knows
// nothing about node types, so it always agrees with the SVG/PNG output.
// Everything is a path (formulas arrive as glyph outlines); fills use the
// nonzero winding rule, as the display list specifies.
// This renderer stays as the permanent fallback when a GPU backend arrives.

import type { DisplayItem, DisplayList, Paint, PathCmd } from './types';

function css({ rgba: [r, g, b, a] }: Paint): string {
  return `rgba(${Math.round(r * 255)}, ${Math.round(g * 255)}, ${Math.round(b * 255)}, ${a})`;
}

function path2d(cmds: PathCmd[]): Path2D {
  const path = new Path2D();
  for (const cmd of cmds) {
    switch (cmd.c) {
      case 'moveTo':
        path.moveTo(cmd.p[0], cmd.p[1]);
        break;
      case 'lineTo':
        path.lineTo(cmd.p[0], cmd.p[1]);
        break;
      case 'quadTo':
        path.quadraticCurveTo(cmd.p[0][0], cmd.p[0][1], cmd.p[1][0], cmd.p[1][1]);
        break;
      case 'cubicTo':
        path.bezierCurveTo(cmd.p[0][0], cmd.p[0][1], cmd.p[1][0], cmd.p[1][1], cmd.p[2][0], cmd.p[2][1]);
        break;
      case 'close':
        path.closePath();
        break;
    }
  }
  return path;
}

type Ctx = CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D;

interface Layer {
  ctx: Ctx;
  opacity: number;
}

/**
 * Draw a display list. Layers are composited as groups (drawn to an
 * offscreen canvas, then blended once with their opacity), matching SVG
 * group opacity, so overlapping shapes inside a fading node do not show
 * through each other.
 */
/** The affine map taking a bitmap of `size` pixels onto an image item's quad. */
function imageTransform(path: PathCmd[], size: [number, number]): [number, number, number, number, number, number] | null {
  const corners = path.filter((c) => c.c === 'moveTo' || c.c === 'lineTo').map((c) => (c as { p: [number, number] }).p);
  if (corners.length < 4 || !(size[0] > 0 && size[1] > 0)) return null;
  const [p0, p1, , p3] = corners;
  return [(p1[0] - p0[0]) / size[0], (p1[1] - p0[1]) / size[0], (p3[0] - p0[0]) / size[1], (p3[1] - p0[1]) / size[1], p0[0], p0[1]];
}

export class Renderer {
  /** Loaded bitmaps by `src`; images not here are left out. */
  images: Map<string, CanvasImageSource> = new Map();

  private pool: OffscreenCanvas[] = [];

  draw(target: CanvasRenderingContext2D, list: DisplayList): void {
    const { width, height } = list;
    target.setTransform(1, 0, 0, 1, 0, 0);
    target.globalAlpha = 1;
    target.clearRect(0, 0, target.canvas.width, target.canvas.height);

    const stack: Layer[] = [{ ctx: target, opacity: 1 }];
    let depth = 0;
    for (const item of list.items) {
      const ctx = stack[stack.length - 1].ctx;
      if (item.cmd === 'pushLayer') {
        const canvas = this.layerCanvas(depth++, width, height);
        const layer = canvas.getContext('2d')!;
        layer.setTransform(1, 0, 0, 1, 0, 0);
        layer.clearRect(0, 0, width, height);
        layer.setTransform(...item.transform);
        stack.push({ ctx: layer, opacity: item.opacity });
      } else if (item.cmd === 'popLayer') {
        const layer = stack.pop();
        depth--;
        if (!layer || stack.length === 0) throw new Error('unbalanced popLayer');
        const parent = stack[stack.length - 1].ctx;
        parent.save();
        parent.setTransform(1, 0, 0, 1, 0, 0);
        parent.globalAlpha = layer.opacity;
        parent.drawImage(layer.ctx.canvas, 0, 0);
        parent.restore();
      } else {
        this.paint(ctx, item);
      }
    }
  }

  private layerCanvas(depth: number, width: number, height: number): OffscreenCanvas {
    let canvas = this.pool[depth];
    if (!canvas || canvas.width !== width || canvas.height !== height) {
      canvas = new OffscreenCanvas(width, height);
      this.pool[depth] = canvas;
    }
    return canvas;
  }

  private paint(ctx: Ctx, item: Exclude<DisplayItem, { cmd: 'pushLayer' } | { cmd: 'popLayer' }>): void {
    switch (item.cmd) {
      case 'fill':
        ctx.fillStyle = css(item.paint);
        ctx.fill(path2d(item.path), item.rule === 'evenOdd' ? 'evenodd' : 'nonzero');
        break;
      case 'image': {
        const bitmap = this.images.get(item.src);
        const m = imageTransform(item.path, item.size);
        if (!bitmap || !m) break;
        ctx.save();
        ctx.globalAlpha *= item.opacity;
        ctx.transform(...m);
        ctx.imageSmoothingQuality = 'high';
        ctx.drawImage(bitmap, 0, 0, item.size[0], item.size[1]);
        ctx.restore();
        break;
      }
      case 'stroke':
        ctx.strokeStyle = css(item.paint);
        ctx.lineWidth = item.width;
        ctx.lineCap = item.cap ?? 'round';
        ctx.lineJoin = item.join ?? 'round';
        ctx.miterLimit = 4;
        ctx.stroke(path2d(item.path));
        break;
    }
  }
}
