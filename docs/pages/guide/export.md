# Export

```sh
sifr export scene.json
```

This writes `scene.mp4` at 1920x1080 beside the scene. FFmpeg must be [installed](install.md#ffmpeg), except for a GIF, which Sifr writes itself.

## Formats

The end of the file name picks the format:

| File | What it is | Good for |
| --- | --- | --- |
| `.mp4` | H.264 | almost everything |
| `.webm` | VP9 | web pages |
| `.mov` | ProRes 422 HQ | editing in a video program |
| `.gif` | GIF, without sound | short loops |

```sh
sifr export scene.json -o clip.gif -s 640x360
```

## Size and quality

```sh
sifr export scene.json -s 3840x2160
sifr export scene.json --crf 14
```

`-s` sets the size in pixels. `--crf` sets the quality: a lower number looks better and makes a bigger file. The default for MP4 is 18.

For vertical or square video, put the shape in the scene instead: `"aspect": [9, 16]` or `"aspect": [1, 1]`.

## Only a part

```sh
sifr export scene.json --from b2 --to b3 -o part.mp4
```

`b2` and `b3` are the ids of two steps. `--from b2` begins with the first frame of `b2`, and `--to b3` ends with the first frame of `b3`. There are [other ways to name a frame](../reference/commands.md#naming-a-frame).

## One picture

```sh
sifr render scene.json -f 2.5s -o frame.png
sifr render scene.json -f end -o frame.svg
```

An SVG stays sharp at any size, which suits papers and slides.

## Every step at a glance

```sh
sifr storyboard scene.json -o board.png
```
