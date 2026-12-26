# Animation and timing

A step holds clips. This page shows how to time them and make them move well. [Clips and timing](../reference/clips.md) has every option.

## Bringing things in

`create` draws an outline, grows a dot and fades text in. Pick another way with `style`:

```json
{
  "schema": 1,
  "fps": 30,
  "nodes": [
    { "id": "w", "type": "text", "props": { "src": "write", "pos": [-5, 0], "size": 1 } },
    { "id": "f", "type": "text", "props": { "src": "fade", "pos": [0, 0], "size": 1 } },
    { "id": "g", "type": "text", "props": { "src": "grow", "pos": [5, 0], "size": 1 } }
  ],
  "beats": [
    { "id": "in", "frames": 130, "clips": [
      { "id": "c1", "type": "create", "node": "w", "style": "write", "frames": 30 },
      { "id": "c2", "type": "create", "node": "f", "style": "fade", "shift": [0, -0.6], "after": "c1", "frames": 30 },
      { "id": "c3", "type": "create", "node": "g", "style": "grow", "after": "c2", "frames": 30 }
    ] }
  ]
}
```

`shift` slides the object in from that far away. `exit` takes the same options and runs them backwards.

## One after another

A clip can wait for another one in the same step:

- `"after": "c1"` starts when `c1` ends;
- `"with": "c1"` starts when `c1` starts;
- add `"offset": 10` for ten frames later, or `-10` for a little overlap.

Change the length of the first clip, and the rest move along.

## Eases

An ease decides how a movement speeds up and slows down. `smooth` is the default.

```json
{
  "schema": 1,
  "fps": 30,
  "nodes": [
    { "id": "n1", "type": "text", "props": { "src": "linear", "pos": [-6, 3] } },
    { "id": "n2", "type": "text", "props": { "src": "smooth", "pos": [-6, 1] } },
    { "id": "n3", "type": "text", "props": { "src": "overshoot", "pos": [-6, -1] } },
    { "id": "n4", "type": "text", "props": { "src": "easeOutBounce", "pos": [-6, -3] } },
    { "id": "d1", "type": "dot", "props": { "pos": [-3.5, 3], "radius": 0.25, "color": "#58c4dd" } },
    { "id": "d2", "type": "dot", "props": { "pos": [-3.5, 1], "radius": 0.25, "color": "#78c2a4" } },
    { "id": "d3", "type": "dot", "props": { "pos": [-3.5, -1], "radius": 0.25, "color": "#e2ae4a" } },
    { "id": "d4", "type": "dot", "props": { "pos": [-3.5, -3], "radius": 0.25, "color": "#fc6255" } }
  ],
  "beats": [
    { "id": "race", "frames": 90, "clips": [
      { "id": "c1", "type": "tween", "target": "d1.pos", "to": [6, 3], "ease": "linear", "frames": 60 },
      { "id": "c2", "type": "tween", "target": "d2.pos", "to": [6, 1], "ease": "smooth", "frames": 60 },
      { "id": "c3", "type": "tween", "target": "d3.pos", "to": [6, -1], "ease": "overshoot", "frames": 60 },
      { "id": "c4", "type": "tween", "target": "d4.pos", "to": [6, -3], "ease": "easeOutBounce", "frames": 60 }
    ] }
  ]
}
```

## One object into another

`morph` works between any two outlines, and between two formulas or texts. In a formula, characters that stay the same travel to their new place:

```json
{
  "schema": 1,
  "fps": 30,
  "nodes": [
    { "id": "f1", "type": "math", "props": { "src": "(a + b)^2", "size": 1.2 } },
    { "id": "f2", "type": "math", "props": { "src": "a^2 + 2ab + b^2", "size": 1.2 } }
  ],
  "beats": [
    { "id": "wait", "frames": 20, "clips": [] },
    { "id": "expand", "frames": 80, "clips": [{ "id": "m", "type": "morph", "from": "f1", "to": "f2", "frames": 50 }] }
  ]
}
```

## Groups, one by one

Put objects in a `group` and act on all of them. `lag` makes them take turns:

```json
{
  "schema": 1,
  "fps": 30,
  "nodes": [
    { "id": "row", "type": "group", "props": {} },
    { "id": "dots", "type": "dot", "props": { "group": "row", "repeat": 9, "pos": { "expr": "[1.4*(i - 4), 0]" }, "radius": 0.4, "color": "#58c4dd" } }
  ],
  "beats": [
    { "id": "in", "frames": 50, "clips": [{ "id": "c1", "type": "create", "node": "dots", "lag": 0.3, "frames": 45 }] },
    { "id": "wave", "frames": 60, "clips": [{ "id": "c2", "type": "indicate", "node": "dots", "lag": 0.2, "color": "#e2ae4a", "frames": 50 }] },
    { "id": "turn", "frames": 60, "clips": [{ "id": "c3", "type": "tween", "target": "row.rotate", "to": 180, "frames": 50 }] }
  ]
}
```

`repeat` draws an object many times. In its expressions, `i` is the number of the copy, from 0.

## Drawing attention

`indicate` has six styles: `pulse`, `box`, `circle`, `flash`, `trace` and `spotlight`. Add `"part"` to point at one piece of a formula ([see how](text.md#name-a-piece-of-a-formula)).

## Moving the camera

The frame has a camera too. Add a `camera` object, and tween its `center` and `width`:

```json
{
  "schema": 1,
  "fps": 30,
  "nodes": [
    { "id": "cam", "type": "camera", "props": {} },
    { "id": "grid", "type": "plane", "props": {} },
    { "id": "star", "type": "star", "props": { "pos": [4, 2], "radius": 0.5, "color": "#e2ae4a", "fill": "#e2ae4a" } }
  ],
  "beats": [
    { "id": "zoom", "frames": 80, "clips": [
      { "id": "c1", "type": "tween", "target": "cam.center", "to": [4, 2], "frames": 55 },
      { "id": "c2", "type": "tween", "target": "cam.width", "to": 4, "frames": 55 }
    ] }
  ]
}
```

A smaller `width` shows less of the scene, so things look bigger.

## Give people time

Hold the result for about a second before the next step: make the step longer than its clips. In a step that explains something new, two seconds is not too long.
