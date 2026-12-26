# Quickstart

You need [Sifr installed](install.md). To see it work before you write anything, run `sifr demo`: it makes an animation and opens it. This page then takes you from an empty file to a video.

## 1. Write a scene

Save this as `scene.json`:

```json
{
  "schema": 1,
  "fps": 30,
  "nodes": [
    { "id": "ball", "type": "circle", "props": { "pos": [-4, 0], "radius": 1, "color": "#58c4dd", "fill": "#58c4dd55" } }
  ],
  "beats": [
    { "id": "move", "frames": 60, "clips": [
      { "id": "right", "type": "tween", "target": "ball.pos", "to": [4, 0] }
    ] }
  ]
}
```

`nodes` are the things you see. `beats` are the steps of the animation. Here is one circle, and one step of 60 frames in which it moves to the right.

## 2. Make the video

```sh
sifr export scene.json
```

That writes `scene.mp4` beside the scene, with [FFmpeg](install.md#ffmpeg). A GIF needs no FFmpeg. Name one:

```sh
sifr export scene.json -o scene.gif
```

## 3. Add to it

Add a name for the ball, and a second step that turns the circle into a square:

```json
{
  "schema": 1,
  "fps": 30,
  "nodes": [
    { "id": "ball", "type": "circle", "props": { "pos": [-4, 0], "radius": 1, "color": "#58c4dd", "fill": "#58c4dd55" } },
    { "id": "box", "type": "rect", "props": { "pos": [4, 0], "size": [2, 2], "color": "#e2ae4a", "fill": "#e2ae4a55" } },
    { "id": "name", "type": "text", "props": { "src": "a circle", "attach": "ball", "offset": [0, 1.6] } },
    { "id": "name2", "type": "text", "props": { "src": "a square", "attach": "box", "offset": [0, 1.6] } }
  ],
  "beats": [
    { "id": "move", "frames": 60, "clips": [
      { "id": "right", "type": "tween", "target": "ball.pos", "to": [4, 0] }
    ] },
    { "id": "change", "frames": 75, "clips": [
      { "id": "shape", "type": "morph", "from": "ball", "to": "box", "frames": 45 },
      { "id": "word", "type": "morph", "from": "name", "to": "name2", "frames": 45 }
    ] }
  ]
}
```

- `attach` keeps the label above the circle while it moves.
- `morph` turns one object into another. The square stays hidden until then.
- The step has 75 frames and the clips use 45, so the result rests for a second.

## 4. Check it

Make a mistake on purpose: write `"radus"` instead of `"radius"`. Then:

```sh
sifr check scene.json
```

Sifr says where the mistake is and lists the names that would work. Two more commands save time before a long export:

```sh
sifr lint scene.json
sifr storyboard scene.json
```

`lint` finds layout mistakes, such as text that is cut off or covered. `storyboard` puts the start, middle and end of every step into one picture.

## Next

- [How a scene works](basics.md) explains objects, steps and clips.
- [The gallery](../gallery.md) has finished scenes to copy from.
- `sifr new` writes a starter scene with a graph and formulas.
