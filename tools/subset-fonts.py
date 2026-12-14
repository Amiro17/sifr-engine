"""Make the DejaVu subsets bundled in crates/sifr-core/fonts.

Sifr draws text in DejaVu Sans (four styles) and DejaVu Sans Mono (bold,
oblique, bold oblique; the regular mono face is bundled whole). To keep the
library small these are cut down to the scripts Sifr lays out: Latin,
Greek, Cyrillic, Hebrew, Arabic, and common punctuation and symbols. Glyph
outlines are not changed; layout tables are kept so shaping still works;
hinting is dropped (outlines are drawn as paths).

Usage (fontTools, from a DejaVu 2.35 directory such as matplotlib's
mpl-data/fonts/ttf):

    python tools/subset-fonts.py <dejavu-dir>
"""

import os
import subprocess
import sys

RANGES = ",".join([
    "U+0020-007E",  # ASCII
    "U+00A0-024F",  # Latin-1, Latin Extended-A and -B
    "U+0300-036F",  # combining diacritics
    "U+0370-03FF",  # Greek
    "U+0400-04FF",  # Cyrillic
    "U+0590-05FF",  # Hebrew
    "U+0600-06FF",  # Arabic
    "U+1E00-1EFF",  # Latin Extended Additional (Vietnamese)
    "U+2000-206F",  # punctuation
    "U+2070-209F",  # super- and subscripts
    "U+20A0-20CF",  # currency
    "U+2100-214F",  # letterlike
    "U+2190-21FF",  # arrows
    "U+2200-22FF",  # mathematical operators
    "U+25A0-25FF",  # geometric shapes (bullets)
    "U+2600-26FF",  # symbols
    "U+2700-27BF",  # dingbats
])

FACES = [
    "DejaVuSans",
    "DejaVuSans-Bold",
    "DejaVuSans-Oblique",
    "DejaVuSans-BoldOblique",
    "DejaVuSansMono-Bold",
    "DejaVuSansMono-Oblique",
    "DejaVuSansMono-BoldOblique",
]


def main():
    source = sys.argv[1]
    out = os.path.join(os.path.dirname(__file__), "..", "crates", "sifr-core", "fonts")
    for face in FACES:
        subprocess.run(
            [
                sys.executable, "-m", "fontTools.subset",
                os.path.join(source, face + ".ttf"),
                "--unicodes=" + RANGES,
                "--layout-features=*",
                "--no-hinting",
                "--output-file=" + os.path.join(out, face + ".ttf"),
            ],
            check=True,
        )


if __name__ == "__main__":
    main()
