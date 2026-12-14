"""Generate the three Sifr image fixtures from coordinates and colors."""

import math
from pathlib import Path
import subprocess


HERE = Path(__file__).resolve().parent

# Five currentColor strokes, three solid shapes and a translucent ring.
# The two extreme stroke endpoints exercise fitting the viewBox to a node.
BULB = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
  <g fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round">
    <path d="M1 27 L8 27"/>
    <path d="M10 8 L15 13"/>
    <path d="M32 2 L32 7"/>
    <path d="M54 8 L49 13"/>
    <path d="M56 27 L63 27"/>
  </g>
  <path fill="#ffc652" fill-rule="evenodd"
        d="M23 47 C23 40 14 39 14 27 C14 5 50 5 50 27 C50 39 41 40 41 47 Z
           M30 45 L30 39 C30 36 20 34 20 27 C20 13 44 13 44 27
           C44 34 34 36 34 39 L34 45 Z"/>
  <rect x="23" y="50" width="18" height="4" rx="2" fill="#95deef"/>
  <path fill="#66a9d8" d="M24 57 H40 L36 62 H28 Z"/>
  <path style="fill:#ff925e;fill-rule:evenodd;opacity:0.55"
        d="M32 20 L40 27 L32 35 L24 27 Z M32 24 L36 27 L32 31 L28 27 Z"/>
</svg>
"""


def landscape():
    """Produce a 320 by 180 RGB test pattern with curved and straight edges."""
    data = bytearray()
    for y in range(180):
        sky = (255, 143 + y, 117 + y // 2)
        for x in range(320):
            color = sky
            if (x - 213) ** 2 + (y - 65) ** 2 < 33 ** 2:
                color = (255, 249, 191)
            if y > 83 - 15 * math.cos(x / 23) + 7 * math.sin(x / 13):
                color = (172, 95, 105)
            if y > 95 - 22 * math.sin(x / 37) - 5 * math.cos(x / 15):
                color = (86, 74, 108)
            if y > 117:
                color = (64, 159, 170)
                if abs(x - 213) < 14 + (y * 17) % 21 and y % 5 < 2:
                    color = (252, 208, 140)
            if y > 126 - 36 * math.cos(x / 50) - 4 * math.sin(x / 17):
                color = (25, 88, 104)
            if y > 153 - 34 * math.cos(x / 55) + 6 * math.sin(x / 25):
                color = (18, 46, 67)
            data.extend(color)
    return data


def generate():
    (HERE / "bulb.svg").write_text(BULB, encoding="utf-8", newline="\n")
    pixels = landscape()
    for filename, codec in (
        ("hills.png", ["-c:v", "png"]),
        ("hills.jpg", ["-c:v", "mjpeg", "-pix_fmt", "yuvj444p", "-q:v", "2"]),
    ):
        encoded = subprocess.run(
            ["ffmpeg", "-v", "error", "-f", "rawvideo", "-pixel_format", "rgb24",
             "-video_size", "320x180", "-i", "pipe:0", "-frames:v", "1",
             *codec, "-threads", "1", "-flags", "+bitexact", "-f", "image2pipe", "pipe:1"],
            input=pixels, stdout=subprocess.PIPE, check=True,
        )
        (HERE / filename).write_bytes(encoded.stdout)


if __name__ == "__main__":
    generate()
