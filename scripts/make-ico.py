"""Builds assets/taco.ico from rustaco.png of taco-editor (assets/icons/rustaco.png).

The mark is 4:3; as in the editor's window icon it fills the width and sits in the middle of a transparent
square. Frames: 16, 24, 32, 48, 64, 128 and 256 px, each a PNG inside the .ico.

    python -I scripts/make-ico.py <rustaco.png> assets/taco.ico
"""
import io
import struct
import sys

from PIL import Image

SIZES = [16, 24, 32, 48, 64, 128, 256]


def frame(src: Image.Image, side: int) -> bytes:
    h = max(1, round(side * src.height / src.width))
    scaled = src.resize((side, h), Image.LANCZOS)
    canvas = Image.new("RGBA", (side, side), (0, 0, 0, 0))
    canvas.paste(scaled, (0, (side - h) // 2))
    out = io.BytesIO()
    canvas.save(out, "PNG", optimize=True)
    return out.getvalue()


def main(src_path: str, dst_path: str) -> None:
    src = Image.open(src_path).convert("RGBA")
    frames = [(s, frame(src, s)) for s in SIZES]
    data = struct.pack("<HHH", 0, 1, len(frames))
    offset = 6 + 16 * len(frames)
    for side, png in frames:
        dim = 0 if side >= 256 else side
        data += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(png), offset)
        offset += len(png)
    for _, png in frames:
        data += png
    with open(dst_path, "wb") as f:
        f.write(data)


main(sys.argv[1], sys.argv[2])
