---
hide:
  - navigation
  - toc
---

<div class="hero" markdown>

![Sifr](assets/sifr-dark.svg){ .hero-logo }

# Animations that explain

Write a scene as JSON. Get a video. Sifr draws graphs, formulas, shapes and 3D, moves them, and exports MP4, WebM, MOV or GIF.

[Make your first video](guide/quickstart.md){ .md-button .md-button--primary }
[See the gallery](gallery.md){ .md-button }

</div>

```json
{
  "schema": 1,
  "fps": 30,
  "description": "A dot slides along a parabola with its tangent",
  "params": [{ "id": "a", "value": -1.5 }],
  "nodes": [
    { "id": "ax", "type": "axes", "props": {
      "pos": [-2.6, 0], "size": [8, 7], "xRange": [-2, 2], "yRange": [-1, 4]
    } },
    { "id": "curve", "type": "plot", "props": {
      "axes": "ax", "fn": { "expr": "x^2" }, "color": "#58c4dd"
    } },
    { "id": "touch", "type": "tangent", "props": {
      "plot": "curve", "x": { "expr": "a" }, "color": "#e2ae4a"
    } },
    { "id": "dot", "type": "dot", "props": { "axes": "ax", "pos": { "expr": "[a, curve.fn(a)]" } } },
    { "id": "rule", "type": "math", "props": { "src": "f(x) = x^2", "pos": [4.7, 1], "size": 0.8 } },
    { "id": "slope", "type": "readout", "props": {
      "prefix": "\\text{slope} = ", "value": { "expr": "2 * a" }, "pos": [4.7, -0.6], "color": "#e2ae4a"
    } }
  ],
  "beats": [
    { "id": "slide", "frames": 120, "clips": [
      { "id": "go", "type": "tween", "target": "a", "to": 1.5 }
    ] }
  ]
}
```

That is the whole file behind the video above it. One number, `a`, moves. The dot, the tangent and the slope follow it, because they are written in terms of `a`.

## Where to go

<div class="ways" markdown>

- **[Install Sifr](guide/install.md)**

    Rust and FFmpeg, then one command.

- **[Quickstart](guide/quickstart.md)**

    From an empty folder to an MP4.

- **[How a scene works](guide/basics.md)**

    Objects, steps and clips: the three ideas behind every scene.

- **[All objects](reference/objects/index.md)**

    Everything you can draw, with a picture, an example and every property.

- **[The editor](guide/editor.md)**

    Drag things around and edit the timeline in your browser.

- **[Work with an AI agent](guide/ai.md)**

    Let it write the scene, look at the frames and fix them.

</div>

## Why it is built this way

- **A scene is data, not a program.** You can read it, compare two versions, change it by hand, or have a tool write it.
- **Any frame can be drawn on its own.** Frame 500 does not need frames 1 to 499, so looking at a moment is instant.
- **Mistakes are explained.** `sifr check` names the place, says what is wrong and suggests what to write.
- **It runs on your computer.** No account and no API key.

Sifr is open source under the AGPL, and you may sell the videos you make with it. [Read the licence notes](https://github.com/Amiro17/sifr-engine/blob/main/LICENSING.md).
