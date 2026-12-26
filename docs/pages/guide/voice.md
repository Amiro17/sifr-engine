# Voice and captions

Sifr mixes your sound files into the video. It does not make speech itself: record your voice, or use any text-to-speech program, and save the files beside the scene.

## Add a sound file

```text
"audio": [
  { "id": "vo", "src": "voice/intro.wav", "beat": "intro", "caption": "The [slope] of this line tells us how fast it climbs." }
]
```

The sound starts with the step named in `beat`. `caption` holds the words, for subtitles.

## Let the voice set the pace

```sh
sifr fit-audio scene.json --stretch --write
```

This makes every step as long as its sound, and spreads the step's clips over it. It measures the files with FFmpeg.

## Start a clip on a word

Put brackets around a word in the caption, as in `[slope]` above. A clip can then start when it is said:

```text
{ "id": "c1", "type": "indicate", "node": "line", "cue": "vo.slope" }
```

The brackets do not show in the subtitles. Sifr estimates when a word is said from the length of the text, so check it by ear.

## Captions

A step can have a caption without any sound:

```json
{
  "schema": 1,
  "fps": 30,
  "nodes": [
    { "id": "c", "type": "circle", "props": { "pos": [0, 0.6], "radius": 2, "color": "#58c4dd" } }
  ],
  "beats": [
    { "id": "one", "frames": 75, "caption": "Every point of a circle is equally far from its centre.", "clips": [{ "id": "c1", "type": "create", "node": "c", "frames": 60 }] }
  ]
}
```

The video above shows no caption, because you choose where captions go when you export:

```sh
sifr export scene.json --captions
sifr export scene.json --burn-captions
sifr captions scene.json -o scene.vtt
```

- `--captions` writes an `.srt` file beside the video, which YouTube and most players read.
- `--burn-captions` draws them into the picture. Keep the bottom fifth of the frame free for them.
- `sifr captions` writes only the file, as `.srt` or `.vtt`.

If a sound file is missing, export with `--no-audio`.
