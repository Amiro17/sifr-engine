# Picture fixtures

`generate.py` draws all three fixtures from original coordinates and colors
for Sifr Engine. They use no photographs, imported icons, fonts or other
external artwork. The generator and its outputs share the repository's
[AGPL-3.0-only license](../../LICENSE).

[The picture example](../files.json) uses the bulb to demonstrate SVG
recoloring. Its five rays, two rims and translucent filament exercise the
SVG parser. The PNG and JPEG encode the same 320 × 180 landscape so that
the renderer tests can compare the two image formats. [The magnifier
example](../magnifier.json) also uses the PNG.

The files are checked in. To regenerate them, run
`python examples/files/generate.py` from the repository root with FFmpeg
on your PATH. The script replaces all three files. The reference build
used FFmpeg 8.0.1. Encoder versions can change the compressed bytes.
