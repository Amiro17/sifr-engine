# Values that follow

Any property can be an expression instead of a fixed value:

```text
"radius": { "expr": "1 + a / 2" }
"pos":    { "expr": "dot.pos + [0, 1]" }
```

Sifr works it out anew in every frame. You never have to keep things in step by hand.

## What you can write

| Write | For |
| --- | --- |
| `a` | a param of yours |
| `dot.pos` | a property of another object |
| `dot.pos[0]` | its first number, here x |
| `[a, a^2]` | a point |
| `curve.fn(a)` | the value of a graph's function |
| `+ - * / ^` | arithmetic; `^` is a power |
| `sin`, `sqrt`, `min`, `lerp`, ... | [functions](../reference/expressions.md) |
| `pi`, `tau` | constants |

## One number drives a whole picture

Here only `x` is animated. The square, its label and the graph are all written in terms of it:

```json
{
  "schema": 1,
  "fps": 30,
  "params": [{ "id": "x", "value": 0.5 }],
  "nodes": [
    { "id": "sq", "type": "rect", "props": { "pos": { "expr": "[-6.5 + x, -2.5 + x]" }, "size": { "expr": "[2*x, 2*x]" }, "color": "#58c4dd", "fill": "#58c4dd44" } },
    { "id": "side", "type": "readout", "props": { "pos": { "expr": "[-6.5 + x, -3.2]" }, "value": { "expr": "x" }, "size": 0.5, "color": "#58c4dd" } },
    { "id": "ax", "type": "axes", "props": { "pos": [3.8, 0], "size": [6.5, 6.5], "xRange": [0, 2.5], "yRange": [0, 6], "xLabel": "\\text{side}", "yLabel": "\\text{area}" } },
    { "id": "curve", "type": "plot", "props": { "axes": "ax", "fn": { "expr": "x^2" }, "color": "#5b5851" } },
    { "id": "p", "type": "dot", "props": { "axes": "ax", "pos": { "expr": "[x, x^2]" }, "radius": 0.14, "color": "#e2ae4a" } }
  ],
  "beats": [{ "id": "grow", "frames": 100, "clips": [{ "id": "c", "type": "tween", "target": "x", "to": 2.3, "frames": 80 }] }]
}
```

## Good to know

- Inside a graph's `fn`, `x` is the graph's own variable, even if you have a param called `x`.
- A property given by an expression cannot also be tweened. Tween the param it depends on.
- Expressions cannot go in a circle: if `a` follows `b`, then `b` cannot follow `a`.
- To see a value, ask for it: `sifr eval scene.json -f end -p dot.pos`.
