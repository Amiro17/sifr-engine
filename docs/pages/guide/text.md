# Text and formulas

## Text

`text` shows words. Set `font` to `serif`, `sans` or `mono`, and add `bold` or `italic`. With `markup` you can mix styles and formulas in one line:

```json
{
  "schema": 1,
  "fps": 30,
  "nodes": [
    { "id": "title", "type": "text", "props": { "src": "Areas under curves", "pos": [0, 2.4], "size": 0.9, "bold": true } },
    { "id": "body", "type": "text", "props": { "src": "The area under $f(x) = x^2$ from **0** to **1** is *exactly* $\\frac{1}{3}$, a third of the square around it.", "markup": true, "wrap": 11, "size": 0.6 } },
    { "id": "code", "type": "text", "props": { "src": "font: mono", "font": "mono", "size": 0.45, "pos": [0, -2.4], "color": "#78c2a4" } }
  ]
}
```

- `wrap` breaks lines at that width.
- `\n` starts a new line.
- For another typeface, or a script such as Chinese or Hindi, put a font file beside the scene and name it in `fontFile`.

For bullet points use a [`list`](../reference/objects/text.md#list), and for programs a [`code`](../reference/objects/text.md#code) block.

## Formulas

`math` takes TeX, the usual way to write mathematics:

```json
{
  "schema": 1,
  "fps": 30,
  "nodes": [
    { "id": "a", "type": "math", "props": { "src": "\\int_0^1 x^2 \\, dx = \\frac{1}{3}", "pos": [-4, 1.6], "size": 0.8 } },
    { "id": "b", "type": "math", "props": { "src": "\\sum_{n=1}^{\\infty} \\frac{1}{n^2} = \\frac{\\pi^2}{6}", "pos": [4, 1.6], "size": 0.8 } },
    { "id": "c", "type": "math", "props": { "src": "A = \\begin{bmatrix} 2 & 1 \\\\ 0 & 3 \\end{bmatrix}", "pos": [-4, -1.6], "size": 0.8 } },
    { "id": "d", "type": "math", "props": { "src": "\\textcolor{#e2ae4a}{a}^2 + \\textcolor{#58c4dd}{b}^2 = c^2", "pos": [4, -1.6], "size": 0.8 } }
  ]
}
```

!!! warning "Write every backslash twice"

    JSON uses the backslash for itself. So `\frac` becomes `"\\frac"`, and the `\\` that starts a new row becomes `"\\\\"`.

Sifr draws formulas itself, so you do not need to install TeX. [Formulas](../reference/formulas.md) lists what it understands.

## Name a piece of a formula

Put `\part{name}{...}` around a piece, and clips can use it by name:

```json
{
  "schema": 1,
  "fps": 30,
  "nodes": [
    { "id": "f", "type": "math", "props": { "src": "\\frac{d}{dx} \\part{before}{x^2} = \\part{after}{2x}", "size": 1.2 } }
  ],
  "beats": [
    { "id": "left", "frames": 45, "clips": [{ "id": "c1", "type": "indicate", "node": "f", "part": "before", "style": "box", "color": "#58c4dd" }] },
    { "id": "right", "frames": 45, "clips": [{ "id": "c2", "type": "create", "node": "f", "part": "after", "style": "write", "frames": 30 }] },
    { "id": "look", "frames": 45, "clips": [{ "id": "c3", "type": "indicate", "node": "f", "part": "after", "style": "circle", "color": "#e2ae4a" }] }
  ]
}
```

A `morph` between two formulas also uses these names: a part turns into the part with the same name.

## A number that changes

`readout` shows a value and updates it in every frame:

```json
{
  "schema": 1,
  "fps": 30,
  "params": [{ "id": "r", "value": 1 }],
  "nodes": [
    { "id": "disc", "type": "circle", "props": { "pos": [-3, 0], "radius": { "expr": "r" }, "color": "#58c4dd", "fill": "#58c4dd44" } },
    { "id": "n", "type": "readout", "props": { "pos": [4, 0], "size": 0.8, "prefix": "\\pi r^2 = ", "value": { "expr": "pi * r^2" }, "decimals": 1 } }
  ],
  "beats": [{ "id": "grow", "frames": 90, "clips": [{ "id": "c", "type": "tween", "target": "r", "to": 3, "frames": 70 }] }]
}
```
