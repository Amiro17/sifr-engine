# Authoring Sifr scenes

The README says how to install `sifr`; `sifr demo` shows that it works. In this checkout `cargo sifr` builds
and runs it without installing.

Work in a separate scene file. Run `sifr new scratch/scene.json` once (it
writes a small example to replace), or start from an empty file, then edit the JSON directly or use `sifr set` and `sifr apply`
with `--write`. Without that flag these commands print the proposed change.
Use `sifr types --json` for current properties, names and defaults, or
`sifr types dot plot` for just those types.

After each edit, run `sifr check scratch/scene.json --json`, then
`sifr lint scratch/scene.json`. Inspect the image from
`sifr storyboard scratch/scene.json -o scratch/board.png` and render
key frames where elements move. Check label clearance, clipping and holds.
Use `sifr info scratch/scene.json` to see the timeline and
`sifr eval scratch/scene.json -f end -p dot.pos` to check a value.
A scene without sound needs nothing special: `sifr export scratch/scene.json`.
Keep file references relative to the scene and inside its directory.

`lint` judges frame 0 and the last frame of every beat (or `--frames`), so
it does not see things that touch while they move. Its codes:

- `offscreen`, `clipped`: a node is outside the frame, or cut off by its edge;
- `overlap`: two formulas or labels cover each other;
- `crossing`: an opaque line or outline runs through a formula or label;
- `small-text`: a formula or label is too small to read;
- `orphan`: a node attached to another is shown while that one is not;
- `under-caption`: something is drawn where a caption shows.

The storyboard shows what lint cannot: always look at it.

## The editor

`sifr studio scratch/scene.json` opens the scene in a graphical editor
in the browser. It and you share the file: its edits are saved at once, and
yours (by hand, `set` or `apply`) appear in the open page. If an outside save
leaves the file invalid, the editor shows the problem and pauses editing
until it is fixed. A person can select, drag, group and delete things, edit
every property and clip, bring in pictures (into `files/` beside the scene),
turn 3D views, look at them from outside (World), present and export.

In that page `window.sifr` offers the same to a browser-driving agent.
Changes are saved to the file, and errors are thrown as Problem objects.

- **Look:** `seek("b2@0.5")`, `play()`, `pause()`, `info()`, `scene()`,
  `document()`, `problem()`, `lint()`, `svg()`, `types()`.
- **Edit:** `set(path, value)`, `apply(tx)`, `addNode(type, at?)`,
  `removeNode(id)`, `dragTo(node, prop, x, y)`, `undo()`, `redo()`.
- **Select:** `select("node", id)`, `selectAll()`, `group(nodes)`.
- **Show:** `present(true)`, `world(true)`, `export("mp4", "1920x1080")`.

Pixel arguments are in a 1280x720 frame for 16:9 scenes (`pixelFrame()`).
The comments in `web/src/main.ts` describe every call.

## Voiceover

Audio tracks refer to files beside the scene. Write the transcript in
`caption`. Put brackets around cue words, as in `The [slope] changes.`.
For an audio track called `vo`, a clip can start at `"cue": "vo.slope"`.
Word timing is estimated. A delivery direction such as `{warmly}` affects
expressive narration and stays out of the subtitles.

Use `sifr fit-audio scratch/scene.json --stretch --write` to fit beats
to available audio, then export with FFmpeg using
`sifr export scratch/scene.json --captions -o scratch/scene.mp4`.
When audio is unavailable pass `--no-audio`.

## Document format

```json
{
  "schema": 1,
  "fps": 60,
  "params": [{ "id": "a", "value": -2 }],
  "nodes": [
    { "id": "axes", "type": "axes", "props": { "pos": [-3, 0], "size": [7, 7], "xRange": [-3, 3], "yRange": [-1, 9] } },
    { "id": "parabola", "type": "plot", "props": { "axes": "axes", "fn": { "expr": "x^2" } } },
    { "id": "dot", "type": "dot", "props": { "axes": "axes", "pos": { "expr": "[a, a^2]" } } },
    { "id": "eq1", "type": "math", "props": { "src": "f(x) = x^2", "pos": [4.5, 2] } },
    { "id": "eq2", "type": "math", "props": { "src": "f'(x) = 2x", "pos": [4.5, 2] } }
  ],
  "beats": [
    { "id": "b1", "frames": 60, "clips": [{ "id": "c1", "type": "create", "node": "parabola" }] },
    { "id": "b2", "frames": 120, "clips": [{ "id": "c2", "type": "tween", "target": "a", "to": 2, "ease": "smooth" }] },
    { "id": "b3", "frames": 90, "clips": [{ "id": "c3", "type": "morph", "from": "eq1", "to": "eq2" }] }
  ],
  "audio": []
}
```

- **Ids** match `[A-Za-z_][A-Za-z0-9_]*` and are unique across the whole
  document: params, nodes, beats, clips and audio share one namespace.
- **Names:** a beat takes an optional `name`, a few words saying what it
  shows (`"name": "The slope grows"`). The editor lists the steps by it.
- **Captions:** beats and audio tracks take an optional `caption`
  (subtitles). A beat shows its caption for the whole beat, and a track
  while it plays; see `sifr captions` and `sifr fit-audio`. In a track's
  caption, `[words]` marks a cue and `{warmly}` is a delivery direction for
  an expressive voice, never shown or counted (see Voiceover).
- **Description:** an optional top-level `"description"`: what the video
  explains, in a sentence or two for its viewers (at most 5000
  characters, else code `invalid`). It is shown where the video is
  published. Set it with the op `setDescription` (`null` clears it).
- **Coordinates:** scene units, y up. The default camera shows 16 units
  across (x from -8 to 8) and 9 down at 16:9 (y from -4.5 to 4.5), centred
  on the origin. Add a `camera` node to pan or zoom, and tween its props to
  animate the camera.
- **Frame shape:** `"aspect": [9, 16]` makes vertical video (also `[1, 1]`
  square, `[4, 5]` portrait; neither side more than four times the other).
  - **Framing:** the camera's `width` then counts units across the longer
    side, so 9:16 shows x from -4.5 to 4.5 and y from -8 to 8.
  - **Sizes:** `render`, `export`, `lint`, `storyboard` and the MCP tools
    default to the scene's shape (1080x1920 for 9:16 at 1080p). A `--size`
    of another shape shows the whole frame with more around it, never
    less.
  - **Captions:** in frames narrower than 16:9, burnt-in captions are
    sized by the width and wrap to it.
  - **Editing:** set the shape with the op `setAspect` (`null` for the
    original 16:9) or the editor's shape picker.
  - **Without `aspect`:** scenes keep the original rule, 16 units across
    the frame at any size.
- **Props** are constants or expressions (`{ "expr": "..." }`). Unset props
  use the type's default. Unknown props are errors. `sifr types` lists them
  all with their types and defaults.
- **Colours:** `#rgb`, `#rrggbb`, `#rrggbbaa`, or white, black, red, green,
  blue, yellow, orange, purple, pink, teal, gray.
- **Draw order** is document order: later nodes draw on top.

### Layout rules of thumb

- **Safe area:** keep content inside x from -7.5 to 7.5 and y from -4 to 4
  (half a unit from the edge).
- **Text size:** about 0.5 for labels and 0.6 for formulas (the defaults);
  nothing below 0.35.
- **Labels:** put them beside what they label, not on it. `attach` with an
  `offset` keeps them there as things move.
- **One thing per place:** formulas that replace each other belong in a
  morph, not side by side.
- **Captions:** with captions, keep the bottom fifth clear (scene y above
  about -2.5).
- **Vertical (9:16):** the frame is x from -4.5 to 4.5 and y from -8 to 8:
  keep content within x of ±4 and y of ±7.5, and above y = -4.8 with
  captions.
- **Checks:** run `lint` (it finds the mistakes above), then look at the
  storyboard.

### Node types

`sifr types` lists every type and prop. In short:
- **Graphs:**
  - `axes`, with optional `xLabel`, `yLabel`, `grid` and `tips`.
    - **Log scales:** `xScale` or `yScale` `"log"` puts that axis on a
      base-10 log scale: ticks and numbers at powers of ten (1 to 1000 as
      numbers, beyond as 10 to a power), minor ticks at 2 to 9 times
      them, and a fainter grid there.
    - **Ranges:** a log axis needs a positive range; otherwise it stays
      linear. Plots on a log x axis sample evenly in log x, and break
      where a value on a log axis is not positive.
  - `numberLine` (`range`, `length`, `step`, numbers, tips);
  - `plot` (a function of `x` on axes);
  - **Other curves:** each breaks where its formula fails.
    - `curve`: a parametric curve `fn(t) -> [x, y]` over `domain`, around
      `pos`, on axes or in scene units (circles, spirals, cycloids,
      Lissajous figures).
    - `polar`: radius `fn(theta)` around `pos`.
    - `implicit`: where `fn(x, y) = 0` on axes, traced on a grid of
      `resolution` cells (default 60, at most 120) over the axes' ranges
      (or `xRange` and `yRange`). Higher resolutions cost time on every
      frame, in the editor too.
  - **Differential equations:** `ode` solves d[x, y]/dt = `fn(x, y, t)` from
    `start` and draws the solution over the times in `domain` (on axes or
    in scene units).
    - **Method:** fourth-order Runge-Kutta on a fixed grid of steps `dt`
      (default 0.01, at most 200000 steps).
    - **Drawing on:** the grid does not depend on how far it is drawn, so
      tweening the domain's end (`{"expr": "[0, T]"}` with a param `T`)
      draws it on without the curve shifting, chaotic ones included.
    - **Reading it:** `sol.path(t)` in any expression is the solution at
      time t: a dot at `{"expr": "sol.path(T)"}` rides the curve's end, and
      a pendulum's bob is at
      `{"expr": "[sin(sol.path(T)[0]), -cos(sol.path(T)[0])]"}` for
      `"fn": {"expr": "[y, -sin(x)]"}`.
    - **Failures:** a solution that leaves the numbers stops there; reading
      `path` beyond that point is an `eval` error.
    - **Editor:** `start` is a handle, so dragging it re-solves.
  - **Vector fields:** both take `fn(x, y) -> [vx, vy]` over `xRange` and
    `yRange` (the axes' ranges by default, on `axes`), with `color` and an
    optional `colorHigh` that shades the strongest parts.
    - `vectorField`: an arrow from each point of a grid (`step`), the
      longest `length` (0.85) of a step, or each `scale` times its vector.
      They grow in as it is created.
    - `streamLines`: curves following the field from seeds on a grid
      (`step`, each shifted a little), for `length` time units or until
      they leave the ranges.
      - **Flow:** with `window` below 1 each shows that fraction of itself,
        a piece that `phase` slides along it (each line from its own
        point; it wraps at 1). Tween `phase` (say 0 to 3) to make the field
        flow.
      - **Look:** lines fade towards their tails (`fade`).
    - **Limits:** at most 4000 grid points (the step widens).
  - `trail`: where another node (`target`) was drawn over the last `length`
    frames, as a line fading towards the tail (`fade`).
    - **Following:** it follows the target as drawn, through its groups,
      so a point on a turning group traces a circle.
    - **When:** it begins when its own create clip starts (or at frame 0).
    - **Sampling:** a sample every `step` frames, at most 1000.
    - **Gaps:** frames where the target cannot be placed leave gaps.
  - `dot`, and `vector` (an arrow from the origin);
  - `plane`: a coordinate grid in scene units, with lines every `step`,
    `faint` lines between them and the two lines through 0 in
    `axisColor`.
    - **Size:** by default twice the frame (`xRange` -16 to 16, `yRange` -9
      to 9), so a transformed plane still fills it.
    - **Drawing on:** while created, its lines come in turn from the bottom
      left.
    - **Layout checks:** it is a backdrop, so `lint` passes over it.
    - **Transforming:** put it in a bending group (see Groups below).
  - `readout`, a number shown as a formula. Set its `value` to an expression
    such as `{"expr": "a"}` and it updates every frame, with `decimals`,
    `prefix` and `suffix`.
  - Three types read a plot:
    - `tangent`: the tangent line at `x`;
    - `area`: the region between the plot and y = 0 over `domain`, or
      between it and another plot (`bound`);
    - `riemann`: `count` rectangles over `domain`, sampled at the `left`,
      `mid` or `right` of each.
  - **`barChart`:** bars for `values` (a list of numbers) over a value
    axis, with TeX `labels` under them (`&` between them) and, with
    `showValues`, each value on top (`decimals` digits).
    - **Size:** `width` x `height` scene units about `pos`; `size` sets the
      numbers and labels.
    - **Axis:** `yRange` sets its ends; otherwise it rounds out the values
      (with 0) to round ticks every `ticks` (default: about five). Set
      `yRange` when the values move, or the axis jumps when a value
      crosses a tick.
    - **Colours:** `barColor`, or `colors` (a comma-separated list) taken
      in turn; `color` for the axis and text.
    - **Animating:** `values` can be an expression (say
      `{"expr": "lerp([3, 5, 4], [4, 6, 8], k)"}` with a param `k`) or
      tweened to a list of as many numbers.
    - **Parts:** a chart is laid out like a formula: `axis`, then `bar1`,
      `bar2`, ... (each bar with its value and label). So it writes and
      fades like text, its bars come in one at a time or are highlighted
      by part, and a morph between two charts moves the bars.
    - **Rules:** one label per value (when the values are numbers), and
      every entry of `colors` must be a colour (code `invalid`).
  - Dots, lines, arrows, vectors, braces and circles take an `axes` prop,
    which can name axes or a number line. On a number line, x runs along it
    and y goes up in the same unit.
- **Lines:** `line`, `arrow` (`tips`: `end`, `start` or `both`) and `brace`.
  They run `from` → `to`, optionally on `axes`. A brace bulges to the right
  of that direction, so a left-to-right brace points down.
  - **Bowed:** a line or arrow with `arc` runs along a circular arc that
    turns that many degrees on the way (0, the default, is straight; at
    most 340 either way).
    - **Direction:** positive turns counter-clockwise, as an `arc`'s `sweep`
      does, so a left-to-right line bows downwards; `-90` bows it up into a
      quarter circle.
    - **Along the curve:** heads point along it where they meet it, and
      dashes and dots follow it.
    - **Labels:** a label attached to it sits at the middle of the arc.
    - **Animating:** tween `arc` to bend it; a morph between a straight and
      a bowed one bends it too.
  - **Arrowheads:** `head` sets their shape on arrows and vectors.
    - **Shapes:** `triangle` (the default), `stealth` (swept back), `open`
      (a chevron of strokes as wide as the shaft), `circle`, `square`, or
      `bar` across the end (with `tips: "both"`, a dimension line).
    - **Size:** `tip` sets it: a head's length, a circle's or square's width,
      a bar's length. Every head ends at its end point.
  - **Braces along things:** a brace with a `target` runs along one `side`
    (`below`, the default, `above`, `left` or `right`) of that node, or of
    one of its formula parts with `part`, `gap` scene units away (default
    0.1), bulging away from it.
    - **Following:** it follows its target as it moves, and as a pulse
      swells it (like a box); its `from` and `to` are ignored and it has no
      handles of its own.
    - **Labels:** a label attached to it sits at the middle of the side
      (its own `offset` still applies).
    - **Errors:** a part the formula lacks is refused with `unknown-part`.
- **`angle`:** a mark at the vertex `pos` between the arms towards `from`
  and `to`.
  - **Mark:** the arc of the smaller angle, `radius` scene units out, a
    wedge when it has a `fill`; or `mark: "square"` for a right angle.
  - **Measuring:** measured on screen, so unequal axes still mark the angle
    as drawn.
  - **Arms and labels:** draw the arms with lines; attach a label
    (`\theta`) with an offset.
- **Shapes:** `circle`, `ellipse`, `rect` (corner `radius`), `polygon`
  (`points` relative to `pos`), `regularPolygon` and `arc` (`start` and
  `sweep` in degrees). `color` is the outline and `fill` the inside
  (transparent by default).
  - `star`: `points` tips (the first straight up) `radius` from its
    centre, its notches at `inner` times that.
  - `ring`: a disc of `radius` with a round hole `inner` times as wide.
  - `sector`: a pie slice from `start` sweeping `sweep` degrees, or a
    slice of a ring with `inner` above 0. Tween `sweep` to fill a pie.
- **`magnifier`:** an inset showing part of the scene enlarged.
  - **What it shows:** what the nodes before it in the document draw
    around `source`, `zoom` times larger, in a box (or a circle, `shape`)
    of `size` at `pos`.
  - **Look:** an outline of the region and two lines join it to the inset
    (`showSource`), in `color`. The inset is filled with the camera's
    background (or `background`) and bordered `width` wide.
  - **Moving:** tween `source` (or give it an expression that follows a
    dot) to sweep across the scene, and `zoom` to zoom in.
  - **Copies:** the copy is cut on the geometry, so it is plain paths:
    every renderer, `lint` and clicking see exactly the inset.
    - **Images:** they are copied only when wholly inside the region.
    - **Lines:** they keep their look, enlarged.
    - **Cost:** only what meets the region is copied.
  - **Order:** put it after what it shows; nodes after it draw over it.
- **`boolean`:** two closed shapes, `a` and `b`, combined into one
  outline by `op`.
  - **Operations:** `intersection` (the default: inside both, the overlap
    of a Venn diagram), `union`, `difference` (inside `a`, not `b`) or
    `xor` (inside exactly one).
  - **Shapes:** circles, ellipses, rects, polygons, regular polygons,
    stars, rings, sectors or other booleans (so three circles' common
    part is a boolean of a boolean). Other types are refused
    (`type-mismatch`), and booleans may not loop (`cycle`).
  - **Following:** each shape is taken as drawn (its `rotate`, `scale`
    and group), so tweening a circle's `pos` moves the overlap with it.
    Bends are not followed.
  - **Look:** an outline in `color` over a see-through `fill`. It draws on,
    dashes and morphs like any outline, so morphing one boolean into
    another moves the shading from region to region.
  - **Drawing:** curves are cut into short straight pieces. Shapes that do
    not meet have no overlap, which draws nothing.
- **Line styles:** `dash` is `solid` (the default), `dashed` or `dotted`.
  - **Where:** lines, arrows, vectors, plots, curves, braces, boxes,
    tangents, angle marks, Riemann rectangles and every shape take it (not
    areas, which have no outline).
  - **Arrows:** the shaft is cut into dashes or dots and the heads stay
    solid.
  - **Sizes:** dashes and dots are sized to the stroke `width`, closed
    outlines fit whole dashes, and a dashed outline draws on with its dashes
    in place.
  - **Clicking:** the gaps stay clickable in the editor.
- **`box`:** a box around another node: `{"target": "eq", "part": "rhs"}`
  goes around part `rhs` of formula `eq` (`\part{rhs}{...}`).
  - **Shape and look:** `shape` is `rect` or `ellipse`, with `padding`,
    corner `radius`, `color`, `fill` and `width`.
  - **Following:** it follows its target (a group: all its members), and is
    there even before the target is created.
    - **Pulses:** it follows its target as drawn, so it grows and shrinks
      with a pulse on the target, on one of its parts or on its group, and
      is back at its resting size when the pulse ends.
    - **Pulsed together:** a pulse that reaches both the box and its target
      (a group holding both) tints the box without swelling it a second
      time.
  - **Animating:** it draws on, exits and morphs like any outline, so a
    morph from one box to another moves the highlight from part to part.
  - **Draw order:** a box placed before its target in the node list keeps
    its `fill` behind it.
  - **Rules:** targets may not loop (`cycle`); nodes in a 3D view are
    refused (go around the view).
  - **Layout checks:** `lint` does not report a box crossing its own target.
- **Text:** `math` (TeX, below), `text` and `list` (see Text below).
- **Files:** `image` draws a PNG or JPEG file, `svg` an SVG file (see Files
  below).
- **Tables:** `table` lays out `rows` of TeX cells, `&` between cells and
  `\\` between rows (in JSON `"x & x^2 \\\\ 1 & 1"`).
  - **Layout:** `align` sets each column (`l`, `c`, `r`; the last repeats).
    `lines` is `header` (a rule under the first row, the default), `rows`,
    `grid` or `none`.
  - **Parts:** rows are `r1`, `r2`, ... and cells `r1c1`, `r1c2`, ..., so
    clips can bring them in, take them away or highlight them one at a
    time. A row's rule comes with its row. A cell's own `\part` may not
    take one of those names (code `tex`).
  - **Text:** cells are formulas, so a table writes, fades and morphs like
    one (equal glyphs move).
- **`network`:** vertices joined by edges, laid out automatically.
  - **Edges:** `edges` lists them, commas between them.
    - **Syntax:** `a-b` is a line, `a->b` an arrow, and `a-b: 4` writes
      the TeX `4` beside it.
    - **Vertices:** named with letters, digits and `_`. `vertices` gives
      their order (and vertices with no edges); otherwise the edges name
      them in order.
  - **Layouts:** `layout` fills `width` x `height` about `pos`:
    - `circle` (the default): clockwise from the top;
    - `force`: springs along the edges, settling the same way in the
      editor and in an export;
    - `tree`: layers from `root` (the first vertex by default), each
      parent over its children;
    - `grid`: rows from the top left.
  - **Look:** vertices are circles of `radius` in `color`, their names
    inside (or TeX `labels`, `&` between them). With `showLabels` false
    they are filled dots. Edges run from outline to outline in
    `edgeColor`, `lineWidth` wide.
  - **Parts:** each vertex is a part named after it, each edge after its
    ends (`a_b`).
    - **Clips:** vertices and edges come in one by one, and are
      highlighted with indicate or a `box`.
    - **Morphs:** a morph between two layouts of one network moves every
      vertex and edge to its new place.
  - **Rules:** at most 100 vertices and 1000 edges. These are refused
    with code `invalid`, with the reason:
    - an edge given twice;
    - an edge whose name is a vertex's;
    - an unknown `root`;
    - a label count that does not match the vertices.
- **Code:** `code` sets `src` in a monospaced face (DejaVu Sans Mono),
  coloured for its `language`.
  - **Languages:** plain, rust, python, javascript, typescript, json, c,
    cpp, java, go and bash. Keywords, strings, numbers, comments, and
    function and type names get their own colours; `color` is the rest.
  - **Look:** `lineNumbers` adds a gutter, `tabSize` sets tabs (4), and
    `background` is the panel behind it (transparent for none).
  - **Parts:** each line is `line1`, `line2`, ..., so lines can come in one
    by one or be boxed. `write` types the code out; a morph between two
    code nodes moves the characters they share.
  - **Characters:** one the face lacks (emoji, most non-Latin scripts) is
    refused when the scene is checked, never dropped.
- **`group`:** moves, turns, scales and fades its members as one.
- **3D:** `view3d`, `axes3d`, `surface`, `parametricSurface`, `curve3d`,
  `ode3d`, `point3d`, `line3d`, `arrow3d`, the solids `cube`, `prism`,
  `cylinder`, `cone`, `sphere` and `polyhedron`, `mesh` (a body from
  your own points), and `group3d`, which moves members as one (see below).
- `camera`.

Shapes, `math` and `text` also take these props:
- `rotate` (degrees, counter-clockwise) and `scale` turn and size the node
  about its `pos`.
- `attach` and `offset` place the node at another node's anchor plus
  `offset` (scene units) instead of at `pos`, so it follows that node.
  - **Anchor:** the target's position, or the midpoint of its `from` and
    `to`.
  - **Rules:** a node with no position (a plot, axes) cannot be a target,
    and attachments may not loop (`cycle`).

### Text

`text` sets `src` as text, centred on `pos`.
- **Faces:** `font` is `serif` (the default: Latin Modern, the formulas'
  face), `sans` (DejaVu Sans) or `mono` (DejaVu Sans Mono). `bold` and
  `italic` pick the style; italic is oblique in sans and mono.
  - **Regular serif** is the math face's upright letters, set one by one,
    so it morphs with `\text{...}` in formulas.
  - **Shaping:** every other face is shaped: ligatures (fi), kerning,
    joined letters and accents.
  - **Fallback:** a word its face cannot set comes from DejaVu Sans in the
    same style (accented Greek, Cyrillic, Hebrew, Arabic).
  - **Refused:** a character no bundled face has (CJK, Devanagari, emoji)
    is refused with code `tex`, naming it.
- **Font files:** `fontFile` names a `.ttf`, `.otf` or `.ttc` (its first
  font) inside the scene's folder, overriding `font`, `bold` and
  `italic`.
  - **Scripts:** it is shaped like the bundled faces, so it sets any script
    it covers: CJK, Devanagari and other Indic scripts, Thai, Korean.
  - **Hosts:** they hand it over like images (`sifr info` lists it). What
    it lacks comes from the bundled faces.
  - **Before it arrives** (and while validating, which reads no files)
    the text is laid out in `font`.
  - **Problems:** a missing file, one that is not a font, or text with a
    character neither it nor the bundled faces have is an `asset` problem
    in `check` and `export`, naming the node and the character.
- **Lines:** a line break (`\n` in JSON) starts a paragraph.
  - **Parts:** with several paragraphs, each is a part (`line1`, `line2`,
    ...).
  - **Wrapping:** `wrap` (scene units) breaks longer lines at spaces,
    after dashes and slashes, and between CJK characters. A word wider
    than the line stays whole. There are no further line-breaking rules
    (no hyphenation, and CJK punctuation may start a line).
  - **Layout:** `align` (`center`, `left` or `right`) lines the lines up,
    `lineHeight` (em) spaces them, and the block is centred on `pos`.
- **Markup:** with `markup`, `**bold**`, `*italic*` and `$...$` (TeX in
  text style) mix in a line.
  - **Escapes:** `\` makes the next character itself (`\*`, `\$`).
  - **Errors:** a marker left open in its paragraph is refused (code
    `tex`).
- **Directions:** Hebrew and Arabic read right to left, by the Unicode
  bidirectional algorithm.
  - **Direction:** a paragraph's first letter sets its direction. Numbers
    and Latin words inside read left to right, and Arabic letters join.
  - **Order:** lines wrap in reading order. Glyphs stay in reading order
    in the layout, so `write` and morphs follow the reading.
- **Captions** are set the same way, so burnt-in captions show Hebrew and
  Arabic too; there, what no face has is left out.

`list` sets `items`, one per line, as a bulleted or numbered list.
- **Nesting:** two leading spaces nest an item one level deeper, indented
  `indent` em further.
- **Markers:** `bullet` is `dot` (•, then ◦ and ▪ deeper), `dash`,
  `number` (1., then a. and i. deeper, counted per level) or `none`.
- **Items:** they are text in `font`, `bold` and `italic`, with markup on
  by default. With `wrap` (the list's width) long items wrap, hanging
  under their first line; `gap` em separates items.
- **Parts:** each item is a part (`item1`, `item2`, ..., its marker with
  it), so items come in one at a time (`create` with `part`) or are
  highlighted.

### Files

A node can draw a file named by its `src`, relative to the scene file and
inside its folder (absolute paths, `..` and links leading out are refused).
- **Hosts:** the core reads no files. The CLI and MCP tools read them next
  to the scene, and the editor fetches them from its dev server. They hand
  them over (`Session::set_svg`, `set_image`, `set_font`, or
  `set_image_size` when the host draws bitmaps itself). A font file is
  registered by its content, so handing it over again costs nothing.
- **Which props:** `sifr types` gives a prop that names a file its `files`,
  the extensions it takes (`AssetKind::extensions`): `png`, `jpg` and
  `jpeg` for an image, `svg` for an SVG file, `ttf`, `otf` and `ttc` for a
  font. The editor brings pictures in by them (see the editor above).
- **Status:** `sifr info` lists each file with its nodes and a status
  (`ready`, `missing` or `failed`, with why).
- **Problems:** `check` and `export` refuse a scene whose files cannot be
  drawn, with code `asset`. Elsewhere a missing file draws as a crossed
  box, so you can see where it goes.
- **`image`:** a PNG or JPEG file, fitted to `width` (or `height`; with
  both, inside that box keeping its shape; 3 wide by default) about `pos`.
  - **Drawing:** it fades in as it is created (or takes any `style`), turns
    and scales with `rotate`/`scale`, `attach`es, and rides a bending group
    (rigid: it moves with its position, never bends).
  - **Size:** its shape comes from the file's header.
  - **Output:** PNG and video draw it from the decoded file; SVG output
    embeds it as a `data:` URL, so the SVG stands alone.
- **`svg`:** an SVG file drawn as paths, fitted to `width` (or `height`;
  with both, inside that box keeping its shape; 3 wide by default) about
  `pos`.
  - **Colours:** its own flat fills and strokes; `color` recolours all of
    them (keeping their transparency) and is the file's `currentColor`
    (white otherwise).
  - **Supported:** paths and basic shapes (`rect`, `circle`, `ellipse`,
    `line`, `polyline`, `polygon`), groups with transforms, presentation
    attributes and `style="..."`, `opacity`, `fill-rule` (`evenodd` too)
    and line caps and joins. Strokes scale with the fit.
  - **Refused:** text, `<use>`, images, gradients and patterns, clip paths,
    masks, filters and `<style>` sheets are refused with code `asset`,
    naming the element, never dropped. So are DTDs; no external references
    are followed.
  - **Drawing:** it fades in as it is created (or takes any `style`),
    turns and scales with `rotate`/`scale`, `attach`es, and bends with its
    group.

### Groups and copies

- **Groups:** a node joins a group by setting its `group` prop to the
  group's id, and groups can nest. (Naming a `group3d` instead stands a 2D
  node on a plane of a 3D view: see 3D below.)
  - **Coordinates:** members' coordinates are relative to the group. The
    group's `pos`, `rotate` (degrees) and `scale` place them, so a group with
    default props changes nothing.
  - **Opacity:** the group's `opacity` multiplies into every member's.
  - **Order:** members keep their document order (also their draw order).
  - **Clips:** a `create`, `indicate` or `morph` on a group acts on its
    members.
  - **Axes:** nodes placed on axes (plots, dots with `axes`) are drawn in
    their own group's frame, not the axes'. Put the axes and everything
    on them in the same group.
  - **Not attachable:** a group cannot `attach`; give its `pos` an
    expression such as `{"expr": "dot.pos + [0, 1]"}` instead.
  - **Rules:** membership may not loop (`cycle`). Removing a group releases
    its members.
- **Bending groups:** a group can transform its members' coordinates
  before its `pos`, `rotate` and `scale` place them: linear algebra on a
  `plane`, or a complex function bending a grid.
  - **`matrix`:** `[a, b, c, d]` maps (x, y) to (a x + b y, c x + d y).
    Tween it (`"target": "g.matrix", "to": [3, 1, 1, 2]`) to move from one
    map to another; its entries blend.
  - **`warp`:** a function `fn(x, y) -> [x', y']`, applied after the
    matrix, e.g. `{"expr": "cmul([x, y], [x, y])"}` squares the plane as
    complex numbers. Lines curve with it and break where it fails (a pole).
  - **`bend`:** how far both apply, from 0 (not at all) to 1 (fully, the
    default). Tween it from 0 to 1 to animate a warp or a matrix.
  - **What bends:** grids, plots, curves, lines and shapes bend point by
    point (a circle becomes an ellipse).
  - **What rides:** rigid types keep their shape and move with their
    points: dots, vectors, arrows, angle marks, formulas, text and
    readouts. `sifr types` marks them `rigid`. So basis vectors keep upright
    heads and labels stay readable.
  - **Followers:** attached labels, boxes and braces along a target are
    placed by their target, already bent, and are not bent again.
  - **Morphs:** a morph with a bent end crossfades.
  - **Editor:** handles sit where nodes are drawn, and drags go back
    through the bend (Newton's method through a warp). A matrix that
    flattens the plane, or a point the warp never reaches, refuses the drag
    with `not-draggable`.
- **Copies:** `repeat` draws that many copies of a node.
  - **Names:** the node's other expressions can use `i` (the copy: 0, 1, ...)
    and `n` (the count), so
    `"pos": {"expr": "[i - (n - 1) / 2, 0]"}` lines copies up.
  - **Reading:** other nodes that read the node see copy 0.
  - **Counts:** `repeat` is animatable (rounded) and at most 10000.
  - **Clashes:** a param named `i` or `n` may not be used inside a repeated
    node.

### 3D

- **`view3d`:** a 3D viewport placed in the scene at `pos`, with `scale`
  scene units per 3D unit.
  - **Camera:** it orbits `target`. `yaw` (degrees around the vertical z
    axis) and `pitch` (degrees up; 90 looks straight down) set the angle.
    `roll` (degrees) turns the picture counter-clockwise about the line of
    sight.
  - **Perspective:** `distance` (3D units) gives perspective; 0 is
    orthographic.
  - **Orientation:** coordinates are right-handed with z up. The default
    yaw 30 and pitch 25 show x coming towards you on the left, y going
    right and z up.
  - **Animating:** tween `yaw` and `pitch` to turn the camera.
- **Members:** nodes with a `view` prop are drawn by their view.
  - **Types:**
    - **Placing:**
      - `pos`: where a `point3d` is, and where the origin of an `axes3d`,
        `surface`, `parametricSurface` or `curve3d` goes, so it moves the
        whole thing.
      - Lines and arrows are placed by their two ends.
    - `axes3d`: ranges, ticks, numbers, axis names and a floor `grid`.
    - `surface`: z = `fn` of x and y over `xRange` and `yRange`, as a
      shaded mesh, with `resolution` up to 120.
    - `parametricSurface`: `fn` of u and v giving `[x, y, z]`; spheres,
      tori and cylinders.
    - **A surface's colours** (both kinds), by height (z):
      - `color` alone, or shading from `color` at the lowest point to
        `colorHigh` at the highest;
      - `colors`: any number of colours from lowest to highest, commas
        between them (`"#236b8e, #58c4dd, #ffd75e"`), instead of those two.
        One that is not a colour is refused (code `invalid`);
      - `checker`: every other cell is painted over with this colour; a
        see-through one (`#ffffff30`) only tints it.
    - `curve3d`: `fn` of t giving `[x, y, z]` over `domain`. It draws on
      from the start.
    - `ode3d`: the solution of d[x, y, z]/dt = `fn(x, y, z, t)` from
      `start` (as `ode` in 2D), e.g. the Lorenz system
      `[10 * (y - x), x * (28 - z) - y, x * y - 8 / 3 * z]`. A `point3d` at
      `{"expr": "lor.path(T)"}` rides its end.
    - **Solids:** `cube` (`size`), `prism` (`sides`, `radius`, `height`),
      `cylinder` and `cone` (`radius`, `height`, around the z axis, the
      cone's tip up), `sphere` (`radius`; `resolution` 64 by default, up
      to 120 for a smoother ball) and `polyhedron` (`kind`:
      tetrahedron, cube, octahedron, dodecahedron or icosahedron, its
      corners `radius` from its centre).
      - **Placing:** each is centred at `pos` and turned by `rotate`
        (degrees about the x, then y, then z axis, fixed in the view).
      - **Look:** shaded faces in `color` (a transparent colour shows the
        far side), `edges` in a colour with `edgeWidth`, `shade`.
      - **Hiding:** an opaque solid hides exactly what is behind it and
        inside it. Other solids, surfaces, lines and points are cut where
        it covers them, so a cube through a sphere shows each where it is
        in front. What rests on one of its faces (a point, a line, an
        edge) is seen.
      - **Not hiding:** a see-through solid hides nothing. A solid in the
        middle of a morph hides only the lines and points inside it.
      - **Creating:** it grows from its centre.
    - `mesh`: a body from your own points. `vertices` lists its corners,
      `[x1, y1, z1, x2, y2, z2, ...]`, from `pos`; an expression or a
      tween moves them.
      - **Faces:** `faces` joins them: each face as the numbers of its
        corners (from 0) in order around it, commas between faces
        (`"0 1 2, 0 2 3"`). Without `faces` it is the convex hull of the
        corners (at most 64; points inside it take no part).
      - **Solid or not:** a body that closes up convex (a hull always
        does) acts as a solid: it hides what is behind and inside it,
        loses the faces turned away, and morphs like one. Any other
        (open, dented or flat) is drawn face by face, seen from both
        sides, and hides only by being drawn over what is farther.
      - **Look and placing:** as the solids (`color`, `edges`, `shade`,
        and `rotate` about `pos`). It grows from its middle while created.
      - **Rules:** corners come in threes, at least three and at most
        1000; a face names at least three corners that exist, and there
        are at most 2000 faces. Anything else is refused (code `invalid`).
    - `point3d`: at `pos`; `text` and `math` can `attach` to it.
    - `line3d` and `arrow3d`: from `from` to `to`; the arrow has a cone
      head.
    - **Vector functions:** a `fn` that gives a point is written as a
      vector expression, e.g. `{"expr": "[cos(t), sin(t), t / 4]"}`.
      `sifr types` shows it as `fn(t) -> vec3`.
    - **Copies:** members can `repeat`; copies are depth-sorted with
      everything else.
  - **Depth:** the view draws its members together, sorted far to near, so
    they hide each other. Each piece is still named by its own node for
    picking and `lint`.
  - **Visibility:** a member shows with its view and draws on while the
    view is created.
  - **Clips:** members take create, exit, tweens, indicate and morph
    (into another member of the same view). Reshape a surface with a param
    in `fn` and tween the param.
    - **Morph:** worked out from what each end draws at rest.
      - **Solids:** two solids morph through their surfaces: each point
        moves along its direction from the centre, so a cube swells into
        a sphere. Their edges ride along, one set fading out as the other
        fades in, and each end looks as it does at rest.
      - **Others:** two surfaces of one resolution morph point by point,
        curves and lines are resampled to match, and points move.
      - **Crossfade:** anything else crossfades, as does `"match":
        "crossfade"`.
    - **Indicate:** a `pulse` swells the member about its 3D centre and
      tints it (no wiggle); `box`, `circle`, `flash` and `spotlight` go
      around where it is drawn. A `trace` is refused (its outline would be
      every face).
  - **Groups:** a member never joins a 2D `group` (the view itself can);
    it joins a `group3d` of its own view.
- **`group3d`:** moves, turns, scales and shears the members of a view as
  one. It is not drawn; a default one changes nothing.
  - **Joining:** a member sets its `group` prop to the group3d's id. Both
    name the same `view` (anything else is code `invalid`), and group3ds
    nest.
  - **Placing:** members' coordinates are relative to the group. It
    applies its `matrix`, then `scale`, then `rotate` (degrees about x,
    then y, then z, as solids), then `pos`.
  - **`matrix`:** nine numbers by rows, `[a, b, c, d, e, f, g, h, i]`:
    x' = a x + b y + c z, y' = d x + e y + f z, z' = g x + h y + i z.
    Tween it (`"target": "g.matrix", "to": [1, 0.6, 0, 0, 1, 0, 0, 0, 1]`)
    to shear or stretch space: axes, grids, surfaces, curves and solids
    all go with it.
  - **Solids stay solids:** sheared or mirrored, a solid still hides what
    is behind and inside it and loses the faces turned away. A sphere
    stays a ball for morphs only while the group keeps it round.
  - **What does not stretch:** line widths, and the size of points and
    labels.
  - **Clips:** `opacity` multiplies into the members'. A create, exit or
    indicate on the group reaches its members (with `lag`, in turn; no
    `style` or `shift`, as for any member), and a group3d morphs into
    another of the same view member by member: two members of the view
    turn into each other, while 2D nodes on the two groups' planes fade
    out and in where they stand.
  - **Followers:** a label attached to a member follows it through the
    group.
  - **Rules:** nothing goes around a group3d or a member (`box`,
    `brace`).
- **2D nodes in space:** a 2D node whose `group` is a `group3d` stands on
  that group's own xy plane, and the view draws it there: text, formulas,
  shapes, a `plane` grid, `axes` with their plots, images.
  - **Coordinates:** its own, as in any group: `pos: [1, 2]` is the point
    (1, 2, 0) of the group. Turn the group to stand the plane up
    (`"rotate": [90, 0, 0]` puts its y along z) and move it to place it.
    2D groups inside the group3d work as ever, on the plane.
  - **Everything lies in the plane,** text too: squashed when seen from
    the side, mirrored from behind. `"face": "camera"` on the group3d
    keeps its 2D nodes upright towards the camera instead, about the
    group's origin.
  - **Depth:**
    - A node made of lines alone (a grid, a plot, a line, an outline
      without a fill) becomes short pieces that the view sorts and hides
      like its own lines: an opaque solid hides them exactly.
    - Any other node (a filled shape, text, a formula, axes with their
      numbers) is one piece, placed by its middle: a solid in front of its
      middle covers it. For a filled sheet that cuts through something,
      use a `mesh` or a surface.
  - **Clips:** create and exit (with any `style` and `shift`), tweens,
    indicate, and a morph between two nodes on the same plane, all as in
    the frame.
  - **Editing:** handles sit where the node is drawn, and a drag lands on
    the plane. A plane seen edge-on refuses it (`not-draggable`).
  - **Followers:** a label in the frame can `attach` to a node on a plane,
    and follows it.
  - **Not on a plane** (code `invalid`):
    - a `view3d`, a `magnifier` or a `trail`;
    - a node placed by another (`attach`, or a `target`);
    - a `box` or `brace` around a node on a plane;
    - a box, circle, flash or spotlight around one part of a formula there
      (pulse or trace the part, or go around the whole formula);
    - a morph into a node on another plane, or in the frame.
  - **Limits:** line widths do not shrink with distance. With perspective,
    a filled node that reaches behind the camera is left out, and an image
    is placed by three of its corners (exact without perspective).
- **In the editor:** each gesture is one undo step.
  - **Camera:**
    - **Turn:** drag anything in a view to turn the camera (`yaw` and
      `pitch`).
    - **Pan:** Shift-drag slides it (`target`).
    - **Zoom:** the wheel over a view zooms (`scale`); one burst of wheel
      ticks is one undo step.
    - **Move the view:** the view itself moves in the scene by its 2D `pos`
      handle.
  - **Moving things:**
    - **How:** Ctrl-drag a member, or drag the handle of a selected one.
      Lines and arrows move both ends by the same 3D step, so they keep
      their shape.
    - **Depth:** by default a point moves parallel to the screen and keeps
      its depth.
    - **Locks:** while dragging, X, Y or Z locks the move to that axis.
      Pressing the key again moves in the plane without that axis (Z twice
      slides along the floor), and a third press frees it.
    - **In a group3d:** a member moves in the group's own coordinates, so
      a lock is the group's own axis or plane, as turned and sheared. A
      group whose matrix or scale flattens space refuses the drag
      (`not-draggable`). The group's own handle (`pos`) moves all of it.
    - **Snapping:** moved coordinates snap to quarter units unless Alt is
      held.
    - **Expressions:** a point given by an expression of one param (the
      helix point in `space3d.json`) slides along its path by solving for
      the param.
  - **Mode buttons:** **Orbit / Pan / Move** choose what a plain drag
    does; Shift and Ctrl switch while held. **Camera / World** choose what
    the canvas looks through. They are in the editor's header.
  - **Refusals:** an axis that points at the camera, or a plane seen
    edge-on, is refused with `not-draggable`; turn the view or pick another
    lock.

Every type has `opacity`. `points` props (`[x1, y1, x2, y2, ...]`) and
`numbers` props (`[a, b, c, ...]`) are animatable: they can be
expressions, and a tween's `to` must have the same length. A `choice` prop takes one of the words `sifr types` lists for it.

### Formulas (`math` nodes)

`src` is TeX math, typeset in display style with the bundled Latin Modern
Math font. Supported:
- letters (math italic) and digits;
- `+ - * / = < > , ; ( ) [ ] |`;
- `^` and `_` scripts, and primes (`f'` is `f^{\prime}`);
- groups `{...}`;
- `\frac{a}{b}` (and `\dfrac`, `\tfrac`), `\binom{n}{k}`, `\sqrt{x}` and
  `\sqrt[n]{x}`;
- `\left( ... \right)` with growing delimiters (`( ) [ ] | < > \{ \}
  \langle \rangle \lfloor \rfloor \lceil \rceil \lvert \rvert \lVert
  \rVert .`);
- Greek letters (`\alpha` ... `\omega`, `\Gamma` ... `\Omega`);
- **Symbols:** LaTeX's and amssymb's usual names, each with its TeX
  spacing.
  - **Operators and relations:** `\cdot \times \pm \land \lor \leq \geq
    \neq \approx \equiv \sim \cong \ll \gg \subseteq \supseteq \in \ni
    \mid \parallel \perp \vdash \models`.
  - **Arrows:** `\to \gets \mapsto \Rightarrow \Leftrightarrow \iff
    \implies \impliedby \uparrow \downarrow`, and the long ones.
  - **Others:** `\infty \partial \nabla \forall \exists \neg \angle
    \degree \ldots \cdots \vdots \ddots \aleph \checkmark`, the card
    suits, and the dotless `\imath` and `\jmath` for `\hat{\imath}`.
  - **Negations:** `\not` before a relation (`\not=`, `\not\in`,
    `\not\subseteq`), or `\notin \nmid \nleq \nexists`.
- **Special characters:** `\% \$ \& \# \_` draw the character, in math and
  inside `\text{...}`. Bare `%`, `$` and `#` are refused.
- set and operator symbols: `\cup \cap \setminus \subset \oplus \otimes
  \odot \emptyset \varnothing`, and `\triangle` (an ordinary symbol, so
  write `A \,\triangle\, B` for the symmetric difference);
- `\sum \prod \coprod \bigcup \bigcap \bigoplus \bigotimes \bigvee
  \bigwedge` take their limits above and below; `\int \iint \iiint \oint`
  keep theirs at the side;
- function names (`\sin \cos \tan \log \ln \exp \lim \max \min \ker` ...);
  `\lim \max \min \sup \inf \det \gcd \Pr` take their limits below;
  `a \bmod n`;
- `\text{...}`, `\mathrm{...}` and `\operatorname{...}`;
- spaces `\, \: \; \! \quad \qquad`, and `~`;
- colour: `\textcolor{red}{x}` or `{\color{#58c4dd} x + y}`, which runs to
  the end of the braces. A coloured relation keeps its spacing. Morphs blend
  the colours of paired glyphs.
- **Rows:**
  - `\\` starts a new row and `&` aligns them, as in `align*`: columns pair
    up right/left at each `&`, so `(a+b)^2 &= ... \\ &= ...` lines up the
    `=` signs.
  - A trailing `\\` adds no row.
  - A multi-row formula is centred on `pos`.
- accents `\vec \hat \bar \dot \ddot \tilde` and `\overline{...}`;
- **Math alphabets:**
  - `\mathbb{R}` (ℝ), `\mathbf{v}`, `\boldsymbol{\omega}` (or `\bm`),
    `\mathcal{L}` (or `\mathscr`; capitals only), `\mathfrak{g}`, `\mathsf`,
    `\mathtt` and `\mathit`;
  - the bold ones also restyle Greek letters and `\nabla`.
- **Braces, marks and stacks:**
  - `\underbrace{a+b}_{\text{sum}}` and `\overbrace{...}^{...}` (the label
    goes under or over the brace);
  - `\boxed{...}`, `\cancel{...}`, `\bcancel{...}` and `\xcancel{...}`;
  - `\overset{a}{b}`, `\underset{a}{b}` and `\stackrel{a}{b}` (`b` keeps
    its spacing, so `\stackrel{\text{def}}{=}` is a relation);
- **Environments:** `\begin{...} ... \end{...}` with
  - `aligned` (or `split`);
  - `gathered` (centred rows);
  - `cases`;
  - `matrix`, `pmatrix` `( )`, `bmatrix` `[ ]`, `Bmatrix` `{ }`,
    `vmatrix` `| |`, `Vmatrix` `‖ ‖`;
  - `equation`, which holds one formula and changes nothing.

  Matrix cells are centred and set in text style.
- **Not supported:** these are refused, and the problem's hint says what
  to write instead. A command is only offered where it draws as LaTeX
  draws it.
  - style switches (`\displaystyle`): a formula is in display style
    already;
  - fixed-size delimiters (`\big(`) and `\middle`: use `\left ... \right`;
  - wide accents (`\widehat`, `\overrightarrow`), `\underline` and
    `\phantom`;
  - `\limits`, `\pmod`, `\textbf`, and the `array` environment (use
    `matrix` or `cases`).

**Parts:** name a piece of a formula with `\part{name}{...}`, as in
`f'(x) = \part{slope}{2x}`, so clips can address it.
- **Layout:** a part changes nothing in the layout, and parts may nest.
- **Names:** like ids (letters, digits and `_`), each used once per
  formula.
- **Listing:** `sifr info` lists each formula's parts.
- **Clips:** `create`, `exit` and `indicate` take `"part": "slope"`, and
  morphs pair parts with the same name first (see Clips and timing).

**In JSON, double every backslash**: `"src": "\\frac{a}{b}"`. A single
backslash turns `\theta`, `\nu`, `\frac`, `\beta` or `\rho` into a control
character; those are rejected with code `tex`, never drawn wrongly.

Plain words are set as italic variables, as in TeX: write `\text{area}`, not
`area`. Anything unsupported is a validation error naming the offset, never
silently dropped. That includes unknown commands and environments, `&` or `\\` inside braces or `\left ... \right` (use an
environment there), unbalanced braces and characters the font lacks. For an
unknown command the hint gives what to write instead, or the nearest names.

`pos` is the centre of the formula's width, on its math axis (the height of
the fraction bars and `=`), so formulas of different heights line up. `text`
labels are placed the same way.

### Expressions

Numbers, vectors `[x, y]`, `+ - * / ^` (`^` is right-associative and binds
tighter than unary minus, so `-x^2` is `-(x^2)`), indexing `v[0]`, params by
id (`a`), other nodes' props as `node.prop` (`dot.pos`), and the constants
`pi` and `tau`.

Functions: sin cos tan asin acos atan sinh cosh tanh sqrt cbrt abs exp ln
log2 log10 floor ceil round sign atan2 pow mod min max clamp lerp length dot
normalize, and `cross(a, b)` of two 3D vectors (a normal to both).

**Complex numbers** are vectors `[re, im]`:
- **Arithmetic:** add, subtract and scale them as vectors. `cmul(z, w)`,
  `cdiv(z, w)`, `conj(z)`.
- **Functions:** `cexp`, `cln` (the principal branch), `csqrt`, `csin`,
  `ccos`, and `cpow(z, w)`, where `w` is a number or a complex number.
- **Angle and size:** `carg(z)` gives the angle; `length(z)` the size.
- **Use:** they are made for a group's `warp`, e.g. `cexp([x, y])`.

**Calling another node's function:** `parabola.fn(a)` evaluates a plot's
`fn` at `a`; a curve's `fn(t)` gives its point.
- **Riding a curve:** a dot on the parabola is
  `{"axes": "ax", "pos": {"expr": "[a, parabola.fn(a)]"}}`. Dragging it
  solves for `a` alone, so it slides along the curve.
- **Secants and labels:** both follow the same way.
- **Computed functions:** some types compute a function from their props
  that can be called the same way but not set: an `ode`'s or `ode3d`'s
  `path(t)`. `sifr types` lists them. A call depends on all of that node's
  props.
- **Raw values:** calls give the function's own value: axes coordinates, and
  for a `polar` curve the radius.

Rules:
- Expressions are typed: a `vec2` prop needs a `vec2` result.
- A plot's `fn` may use `x`.
- Expressions may not depend on themselves, directly or through other props
  (calls included).
- Only `number` and `vecN` props can be read or animated. Function props are
  called, not read, and a function may not call another node's function.

### Clips and timing

- Beats play in order. A beat's start frame is computed, never stored.
  Frames are half-open: a beat covers `[start, start + frames)`.
- A clip runs from `offset` (default 0) for `frames` frames. Without
  `frames` it runs to the end of its beat and follows the beat when it is
  resized. Progress is `(frame - start) / frames`.
- **Placing a clip by another:** `"after": "c1"` starts it when clip `c1`
  ends, and `"with": "c1"` when `c1` starts, plus its `offset`, which may
  then be negative (`"after": "c1", "offset": -10` starts 10 frames before
  `c1` ends).
  - **Why:** change one clip's length or place and everything placed by
    it follows, so a sequence never needs its offsets worked out again.
  - **Rules:** the anchor is a clip of the same beat (anchors may chain,
    not loop: `cycle`); an unknown one is `unknown-clip`, whose hint lists
    the beat's clips. A clip starts by its `cue`, by an anchor or at its
    offset, one of them. It must still start and end inside its beat.
  - **Something to follow:** a clip without `frames` runs to the end of
    its beat, so nothing can start after it; give it a length.
  - **Editing:** dragging or retiming a placed clip keeps its anchor.
    Removing a clip (the editor, `window.sifr.removeClip`, or removing its
    node) pins what was placed by it where it is; a bare `removeClip` op
    refuses with `unknown-clip` instead (with `sifr apply`, give those
    clips an `offset` of their own in the same transaction). `sifr info`
    gives each clip's `after` or `with`.
- **Camera moves:** tweens of one camera's props that run together are
  one move.
  - **Which:** in one beat, two or more tweens of the props a type lists
    as its `camera` in `sifr types` (a `view3d`'s `yaw`, `pitch`, `roll`,
    `target`, `distance` and `scale`; a `camera`'s `center` and `width`)
    on the same node, starting and ending on the same frames with one
    ease, each playing once. Nothing new is stored: they stay tweens.
  - **Seen:** `sifr info` lists each move under its beat (its first clip,
    which stands for it, its camera, clips, props and frames; `moves` in
    `--json`), and the editor shows it as one bar.
  - **Edited as one** (`edit::retime_clips`, `remove_clips`,
    `camera_moves`): retiming moves and stretches all its clips (a clip
    placed `with` another of them keeps its anchor), and removing takes
    them all, keeping clips placed after them where they are. The world
    view's Animate makes one, its others `with` its first.
  - **Splitting:** a tween given another ease or timing of its own leaves
    the move and shows as a clip again.
- **Playing more than once:** a `tween` or an `indicate` takes `repeat`, how
  many times it plays (1, the default). The clip's `frames` are the whole
  clip: each play takes an equal share.
  - **A tween** starts each play again from the value it began with, so
    `"to": 360, "repeat": 3, "ease": "linear"` on a `rotate` turns three
    times. With `"alternate": true` every other play runs backwards: there
    and back. An even number of alternating plays ends where it began (the
    target then keeps the value from before the tween, and an edit at a
    later frame lands there); otherwise it ends at its `to`.
  - **An indicate** pulses (or boxes, flashes, ...) once per play.
  - **With `lag`,** each copy or member plays its own turn `repeat` times.
  - **Rules:** `repeat` is at least 1, and at most the clip's frames;
    `alternate` needs a `repeat` of 2 or more and only tweens take it. Other
    clips have neither. `sifr info` gives a clip's `plays`, and its summary
    shows them (`×3`, and `⇄` for there and back).
- Clip types:
  - `create {node}` hides the node until the clip starts, then draws it on
    (axes; outlines first, then the fill fades in), grows it (dots) or fades
    it in (math, text). Nodes without a create clip are visible from frame 0.
  - `exit {node}` is `create` run backwards (outlines draw off, text fades
    out); the node is hidden after it. On a group, `lag` takes the members
    off in turn. An exit may not start before the node's create.
  - **How things come and go:** `create` and `exit` take a `style`:
    - `auto` (the default) is the type's own way, as above.
    - `write`: a formula's glyphs draw their outlines, then fill, letter by
      letter (outline types draw on as with `auto`).
    - `fade`: drawn whole and faded in.
    - `grow`: drawn whole and grown from its centre, or from `origin`:
      `center`, `left`, `right`, `top` or `bottom` (the middle of that edge
      of the node) or a point `[x, y]` in scene units (not moved by
      groups). On an exit it shrinks back to it. `origin` is only for
      `grow`.

    `shift: [dx, dy]` (scene units) slides the node in from that far away
    (or, on an exit, out to it), e.g. `"style": "fade", "shift": [0, -0.5]`
    rises into place.
    - **Exits** run the same way backwards.
    - **Groups:** a group's create or exit brings each member in its way
      (with `lag`, in turn).
    - **3D:** members of a 3D view come with their view and take no
      `style` or `shift`.
  - **On a part of a formula:** `create` and `exit` with `"part": "rhs"`
    bring in or take away just that part (`\part{rhs}{...}` in its TeX),
    with any `style` and `shift`.
    - **The rest:** the rest of the formula follows the node's own create,
      or shows from frame 0 if it has none.
    - **Limits:** each part has at most one create and one exit.
    - **Clicking:** a hidden part is not clickable.
    - **Errors:** a part the formula lacks is refused with `unknown-part`,
      whose hint lists its parts.
  - `tween {target, to, ease}` animates a param (`"a"`) or a constant node
    prop (`"dot.radius"`) to `to`. The start value is whatever the target
    held when the clip began. Two tweens on the same target may not overlap.
  - `morph {from, to, match}`: `from` turns into `to`. It must be the same
    node type or the same morph family (`sifr types` shows each type's
    `family`):
    - **`path`:** every outline type (plots, lines, arrows, braces, shapes,
      dots, tangent, area, riemann) turns into any other. The outlines are
      aligned (curves split until both have as many) and their points and
      colours blended. A closed shape paired with an open one opens at the
      point nearest the open one's start. `rotate` and `scale` blend too.
    - **`glyphs`:** `math` and `text`. Formulas match glyph by glyph: equal
      characters are paired in order (a longest common subsequence), then
      leftover equal characters pair in order. So in `f(x) = x^2` to
      `f'(x) = 2x`, the exponent `2` flies down to become the coefficient.
      Paired glyphs move and scale; the rest fade out in the first half and
      in during the second. Math letters are italic and text letters upright,
      so they do not pair with each other.
      - **Parts first:** parts with the same name (`\part{name}{...}` in both)
        pair among themselves first, so you can say which piece becomes
        which. A part hidden at the time stays out of the morph.

    With `match: "crossfade"`, or for types without a morph function (axes),
    the two nodes crossfade.
    - **Groups:** a group morphs only into a group.
      - Members pair in order. Pairs of one type or family morph, other
        pairs crossfade.
      - Members without a partner fade out or in.
      - A repeated node morphs as a whole, with all its copies.
  - `indicate {node, style, color}` draws attention to a node. Nothing
    changes outside the clip.
    - **`style`:**
      - `pulse` (the default): the node swells to `scale` (default 1.2)
        about its centre and takes on `color` (default `#ffff00`). With
        `wiggle` (degrees, default 0) it rocks from side to side, then
        settles back. Each half follows the ease.
      - `box` and `circle`: a box or an ellipse in `color` draws itself
        around the node, then draws itself away.
      - `flash`: short rays burst out from around it.
      - `trace`: a highlight runs along the node's own outline.
      - `spotlight`: everything else dims through a hole that closes in on
        the node, then the dimming lifts.
    - **`part`:** with `"part": "rhs"` only that part of a formula is
      emphasised, or boxed, circled and so on.
    - **Groups and copies:** a `pulse` emphasises each member of a group
      (or copy of a repeated node) about its own centre, and a `trace` runs
      along each one's outline. `box`, `circle`, `flash` and `spotlight` go
      around them all as one, drawn over the scene.
  - `lag` (default 0) staggers the parts of a clip:
    - **Parts:** on `create` and `indicate`, a group's members in document
      order or a repeated node's copies; on a `tween` of a repeated node's
      prop, its copies.
    - **Timing:** each part runs for the same time d, and part k starts
      `k * lag * d` after the first. The last part ends with the clip:
      `d = frames / (1 + (parts - 1) * lag)`.
    - **Values:** 0 runs the parts together and 1 runs them one after
      another.
    - **Ease:** each part follows the ease on its own.
- Eases:
  - `linear`, `smooth` (default, `3t² − 2t³`) and `smoother`
    (`6t⁵ − 15t⁴ + 10t³`, gentler at both ends);
  - `easeIn`, `easeOut` and `easeInOut` (cubic);
  - `doubleSmooth`: smooth to the middle, a pause, then on to the end;
  - `rushInto` and `rushFrom`: a slow start or a slow end;
  - `overshoot`: past the end by about 10%, then back;
  - **The usual families:** `easeIn`, `easeOut` or `easeInOut` followed by
    a family.
    - **Gentle to sharp:** `Sine`, `Quad`, `Quart`, `Quint`, `Expo` and
      `Circ`, so `easeOutQuart` or `easeInOutExpo`.
    - **Springy:** `Back` goes about 10% back before starting (`easeInBack`,
      `easeInOutBack`), `Elastic` springs past the end by up to 37% and rings
      down, and `Bounce` bounces off the end.
    - **Twins:** `easeInCubic`, `easeOutCubic`, `easeInOutCubic` and
      `easeOutBack` are read as `easeIn`, `easeOut`, `easeInOut` and
      `overshoot`, and saved under those names.
  - **Ends:** every ease starts at 0 and ends at exactly 1, so a finished
    tween shows its `to`. None comes back to where it started: use two
    tweens (or an `indicate`).
  - **Passing the ends:** `overshoot`, back and elastic go past their ends.
    - **Followed:** a tween (a tween from 0 can dip below 0), a pulse's swell
      and wiggle, and a morph's blended turn, scale and group placement.
    - **Held between the ends:** create and exit, the drawing of a morph's
      outlines and glyphs, opacity, and the other indicate styles. A create
      eases into place without passing it, so for a springy pop, tween
      `scale` instead.
- Frame specs accepted by every command and `window.sifr.seek`: `130`,
  `2.5s`, `b2`, `b2+30` (frames into a beat), `b2@0.5` (fraction of a beat)
  and `end`.

### Operations (for `sifr apply` and `window.sifr.apply`)

A transaction is `{"label"?: "...", "ops": [...]}`, an array of ops, or a
single op. It is applied as a whole, validated once, and is one undo step.

```json
{"op": "addParam",    "param": {"id": "b", "value": 1}, "index": 0}
{"op": "removeParam", "id": "b"}
{"op": "setParam",    "id": "a", "value": 0.5}
{"op": "addNode",     "node": {"id": "d2", "type": "dot", "props": {"pos": [1, 1]}}}
{"op": "removeNode",  "id": "d2"}
{"op": "setProp",     "node": "dot", "prop": "pos", "value": {"expr": "[a, 2*a]"}}
{"op": "setProp",     "node": "dot", "prop": "color", "value": null}
{"op": "addBeat",     "beat": {"id": "b4", "frames": 60, "clips": []}}
{"op": "removeBeat",  "id": "b4"}
{"op": "resizeBeat",  "id": "b2", "frames": 90}
{"op": "addClip",     "beat": "b3", "clip": {"id": "g", "type": "tween", "target": "dot.radius", "to": 0.2}}
{"op": "addClip",     "beat": "b3", "clip": {"id": "h", "type": "indicate", "node": "eq2", "frames": 30}}
{"op": "removeClip",  "id": "g"}
{"op": "setClip",     "clip": {"id": "c2", "type": "tween", "target": "a", "to": 1, "ease": "linear"}}
{"op": "addAudio",    "track": {"id": "vo", "src": "vo.wav", "beat": "b1", "caption": "What it says."}}
{"op": "removeAudio", "id": "vo"}
{"op": "setAudio",    "track": {"id": "vo", "src": "vo2.wav", "beat": "b1"}}
{"op": "setBeat",     "id": "b2", "caption": "Shown for the whole beat.", "name": null}
{"op": "setAspect",   "aspect": [9, 16]}
{"op": "setDescription", "description": "Why the slope of x² is 2x."}
```

A `"value": null` in `setProp` unsets the prop, so its default applies. In `setBeat`, a missing
`name` or `caption` is left alone and `null` clears it.

### Problem codes

`json`, `schema-version`, `invalid-fps`, `invalid-id`, `reserved-id`,
`duplicate-id`, `unknown-node-type`, `unknown-prop`, `missing-prop`,
`unknown-node`, `unknown-param`, `unknown-beat`, `type-mismatch`,
`expression`, `cycle`, `non-finite`, `invalid`, `not-found`,
`index-out-of-range`, `eval` (a frame failed numerically, e.g. `sqrt(-1)`),
`frame`, `io`, `usage`, `tex` (a formula that does not parse or lay out),
`unknown-part` (a clip names a part its formula lacks), `unknown-cue` (a
clip's `cue` names no marked word), `unknown-clip` (a clip starts `after` or
`with` a clip its beat lacks), `caption` (a track's delivery direction
left open, empty or mixed with a cue's brackets); for edits, `cued` (moving
a clip that starts on a word);
for edits, `animating`, `is-expression`,
`not-draggable`, `no-handle`; in the editor, `view-only`, `file-invalid` and
`cancelled` (a video being made, stopped on purpose);
over MCP, `outside-root`, `exists` and `internal`. File errors include `asset`.
Export can report `ffmpeg-missing`, `ffmpeg`, `render` and `export`.

## Working on the code

See README.md and CONTRIBUTING.md. Check changes with `cargo fmt --all --check`,
`cargo test --workspace --locked` and `cargo clippy --workspace --all-targets --locked -- -D warnings`.
