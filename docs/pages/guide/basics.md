# How a scene works

A scene is one JSON file with three main parts:

- **nodes**: the objects, what is there;
- **beats**: the steps, in the order they play;
- **clips**: what happens inside a step.

There can also be **params**, numbers of your own that objects follow, and **audio**.

## The frame

The middle of the picture is `[0, 0]`. The frame is 16 units wide and 9 high: x goes from -8 to 8, and y from -4.5 to 4.5, with up being positive.

```json
{
  "schema": 1,
  "fps": 30,
  "nodes": [
    { "id": "grid", "type": "plane", "props": {} },
    { "id": "middle", "type": "dot", "props": { "pos": [0, 0], "color": "#e2ae4a" } },
    { "id": "t0", "type": "text", "props": { "src": "[0, 0]", "font": "mono", "attach": "middle", "offset": [0, 0.5] } },
    { "id": "right", "type": "dot", "props": { "pos": [5, 2], "color": "#e2ae4a" } },
    { "id": "t1", "type": "text", "props": { "src": "[5, 2]", "font": "mono", "attach": "right", "offset": [0, 0.5] } },
    { "id": "left", "type": "dot", "props": { "pos": [-5, -3], "color": "#e2ae4a" } },
    { "id": "t2", "type": "text", "props": { "src": "[-5, -3]", "font": "mono", "attach": "left", "offset": [0, 0.5] } }
  ]
}
```

Units do not depend on the size of the video. A scene looks the same at 720p and at 4K. For vertical video, add `"aspect": [9, 16]` at the top of the file.

Keep half a unit free at the edges, and make text about 0.5 high. [Layout](../reference/layout.md) has more rules like these.

## Objects

Every object has an `id`, a `type`, and `props`, its properties:

```text
{ "id": "ball", "type": "circle", "props": { "pos": [2, 0], "radius": 1 } }
```

- You choose the `id`. Letters, digits and `_`, and each one only once in the file.
- A property you leave out has a sensible default.
- Later objects are drawn on top of earlier ones.
- Colours are `#rrggbb`, `#rrggbbaa` (the last two digits make it see-through) or a name such as `red`.

[All objects](../reference/objects/index.md) shows what there is.

## Steps and clips

A step, or beat, has a length in frames. At 60 frames a second, 120 frames are two seconds. Inside it, clips say what happens. There are five kinds:

| Clip | What it does |
| --- | --- |
| `create` | brings an object in: draws, writes or fades it |
| `exit` | takes it away again |
| `tween` | moves a number, position or size to a new value |
| `morph` | turns one object into another |
| `indicate` | draws attention to an object for a moment |

```json
{
  "schema": 1,
  "fps": 30,
  "nodes": [
    { "id": "star", "type": "star", "props": { "pos": [-3, 0], "radius": 1.5, "color": "#e2ae4a", "fill": "#e2ae4a44" } },
    { "id": "ring", "type": "ring", "props": { "pos": [3, 0], "radius": 1.5, "color": "#78c2a4", "fill": "#78c2a444" } }
  ],
  "beats": [
    { "id": "appear", "frames": 40, "clips": [{ "id": "c1", "type": "create", "node": "star", "frames": 30 }] },
    { "id": "turn", "frames": 40, "clips": [{ "id": "c2", "type": "tween", "target": "star.rotate", "to": 72, "frames": 30 }] },
    { "id": "look", "frames": 40, "clips": [{ "id": "c3", "type": "indicate", "node": "star", "frames": 30 }] },
    { "id": "become", "frames": 40, "clips": [{ "id": "c4", "type": "morph", "from": "star", "to": "ring", "frames": 30 }] },
    { "id": "leave", "frames": 40, "clips": [{ "id": "c5", "type": "exit", "node": "ring", "frames": 30 }] }
  ]
}
```

An object without a `create` clip is there from the start. One that something morphs into appears with the morph.

A clip starts with its step and lasts until the step ends. Give it an `offset` to start later, and `frames` to end sooner. [Animation and timing](animation.md) goes further.

## Values that follow

Write a property as `{ "expr": "..." }` and it is worked out anew in every frame:

```json
{
  "schema": 1,
  "fps": 30,
  "params": [{ "id": "t", "value": 0 }],
  "nodes": [
    { "id": "path", "type": "circle", "props": { "radius": 3, "color": "#5b5851" } },
    { "id": "arm", "type": "line", "props": { "from": [0, 0], "to": { "expr": "planet.pos" }, "color": "#5b5851" } },
    { "id": "planet", "type": "dot", "props": { "pos": { "expr": "[3*cos(t), 3*sin(t)]" }, "radius": 0.25, "color": "#58c4dd" } },
    { "id": "moon", "type": "dot", "props": { "pos": { "expr": "planet.pos + [0.8*cos(5*t), 0.8*sin(5*t)]" }, "color": "#e2ae4a" } }
  ],
  "beats": [
    { "id": "orbit", "frames": 180, "clips": [
      { "id": "go", "type": "tween", "target": "t", "to": 6.2832, "ease": "linear" }
    ] }
  ]
}
```

Only `t` is animated. The planet follows `t`, and the moon and the arm follow the planet. This is the most useful idea in Sifr: animate one number and let everything else follow. [Values that follow](expressions.md) shows more of it.
