---
hide:
  - navigation
  - toc
---

<div class="hero" markdown>

![Sifr](assets/sifr-dark.svg){ .hero-logo }

# The AI-native animation engine

Your AI agent writes a scene as JSON, looks at the frames, fixes what it sees and exports the video. Graphs, formulas, shapes and 3D, on your own computer.

[Use it with your AI](guide/ai.md){ .md-button .md-button--primary }
[Write it yourself](guide/quickstart.md){ .md-button }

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

## Made for AI agents

Give this to an agent that can run commands on your computer:

```text
Install Sifr (https://engine.sifrstudio.app/guide/install/) and read its guide,
https://engine.sifrstudio.app/llms-full.txt. Then make scene.json: show why the
area of a circle is pi r squared. Run sifr check and sifr lint, look at the
picture from sifr storyboard, and fix what you see. Then export the video.
```

It never has to guess what it made:

- **A scene is data, not a program.** One JSON file, easy to write, compare and change.
- **It can see its work.** One command gives a picture of the whole animation, another gives any single frame.
- **Mistakes come with a hint.** `sifr check` names the place, says what is wrong and often lists what is allowed.
- **Layout is checked too.** `sifr lint` finds text that overlaps, is cut off or is too small.
- **You can work together.** Open the scene in the editor, and the agent's changes appear while you watch.

It also speaks [MCP](guide/ai.md#in-an-app-that-speaks-mcp), so AI apps can use it as a tool. The engine itself contains no AI and needs no account or API key: you bring the agent you like.

## Where to go

<div class="ways" markdown>

- **[Work with an AI agent](guide/ai.md)**

    Let it write the scene, look at the frames and fix them.

- **[Install Sifr](guide/install.md)**

    One line, on Windows, macOS and Linux.

- **[Quickstart](guide/quickstart.md)**

    From an empty folder to an MP4.

- **[How a scene works](guide/basics.md)**

    Objects, steps and clips: the three ideas behind every scene.

- **[All objects](reference/objects/index.md)**

    Everything you can draw, with a picture, an example and every property.

- **[The editor](guide/editor.md)**

    Drag things around and edit the timeline in your browser.

</div>

Any frame can be drawn on its own: frame 500 does not need frames 1 to 499. That is what makes looking at a moment quick, for you and for an agent.

Don't want to install anything? [Sifr Studio](https://sifrstudio.app) is the hosted version: it runs in your browser, with the AI included.

Sifr is open source under the AGPL, and you may sell the videos you make with it. [Read the licence notes](https://github.com/Amiro17/sifr-engine/blob/main/LICENSING.md).
