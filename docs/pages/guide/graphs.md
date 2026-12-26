# Graphs

## Axes and functions

Place `axes` first, then put graphs on them. `fn` is the function, written in `x`:

```json
{
  "schema": 1,
  "fps": 30,
  "nodes": [
    { "id": "ax", "type": "axes", "props": { "size": [13, 7], "xRange": [-6, 6], "yRange": [-2, 2], "xLabel": "x", "yLabel": "y" } },
    { "id": "s", "type": "plot", "props": { "axes": "ax", "fn": { "expr": "sin(x)" }, "color": "#58c4dd" } },
    { "id": "w", "type": "plot", "props": { "axes": "ax", "fn": { "expr": "sin(x) * exp(-x^2 / 8)" }, "color": "#e2ae4a" } }
  ],
  "beats": [{ "id": "draw", "frames": 90, "clips": [
    { "id": "c1", "type": "create", "node": "s", "frames": 40 },
    { "id": "c2", "type": "create", "node": "w", "after": "c1", "frames": 40 }
  ] }]
}
```

`size` is how big the axes are in the frame. `xRange` and `yRange` are the numbers on them. Anything with an `axes` property then uses those numbers for its position.

## A point on a curve

Any expression can call the graph's function. `[a, curve.fn(a)]` is the point of the curve above `a`:

```json
{
  "schema": 1,
  "fps": 30,
  "params": [{ "id": "a", "value": -2 }],
  "nodes": [
    { "id": "ax", "type": "axes", "props": { "size": [13, 7], "xRange": [-2.5, 2.5], "yRange": [-3, 3] } },
    { "id": "curve", "type": "plot", "props": { "axes": "ax", "fn": { "expr": "x^3/3 - x" }, "color": "#58c4dd" } },
    { "id": "line", "type": "tangent", "props": { "plot": "curve", "x": { "expr": "a" }, "length": 4 } },
    { "id": "p", "type": "dot", "props": { "axes": "ax", "pos": { "expr": "[a, curve.fn(a)]" }, "radius": 0.12 } }
  ],
  "beats": [{ "id": "slide", "frames": 120, "clips": [{ "id": "c", "type": "tween", "target": "a", "to": 2, "frames": 105 }] }]
}
```

## Areas

`area` shades the space under a graph, or between two of them. `riemann` fills it with rectangles:

```json
{
  "schema": 1,
  "fps": 30,
  "nodes": [
    { "id": "ax", "type": "axes", "props": { "size": [12, 6.5], "xRange": [0, 4], "yRange": [0, 5] } },
    { "id": "bars", "type": "riemann", "props": { "plot": "curve", "domain": [0, 4], "count": 4, "sample": "mid", "color": "#78c2a4" } },
    { "id": "curve", "type": "plot", "props": { "axes": "ax", "fn": { "expr": "4 - (x - 2)^2 / 2" }, "color": "#e2ae4a" } }
  ],
  "beats": [{ "id": "refine", "frames": 120, "clips": [{ "id": "c", "type": "tween", "target": "bars.count", "to": 40, "frames": 100 }] }]
}
```

## Other curves and charts

| To draw | Use |
| --- | --- |
| a curve given by `[x(t), y(t)]` | [`curve`](../reference/objects/graphs.md#curve) |
| a curve given by an angle and a radius | [`polar`](../reference/objects/graphs.md#polar) |
| every point where an equation holds | [`implicit`](../reference/objects/graphs.md#implicit) |
| arrows showing a flow | [`vectorField`](../reference/objects/motion.md#vectorfield) |
| the solution of a differential equation | [`ode`](../reference/objects/motion.md#ode) |
| bars, tables and networks | [Charts, tables and diagrams](../reference/objects/charts.md) |

For a logarithmic scale, set `xScale` or `yScale` of the axes to `"log"`.
