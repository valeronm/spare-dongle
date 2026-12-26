#!/usr/bin/python3
"""Usage: make-windows-icon.py. Writes the Windows app's icon from the logo.

Run it after a change to the logo or to the small drawing the smallest size is made from. It needs
PyGObject and a GdkPixbuf that reads SVG, on Ubuntu python3-gi, gir1.2-gdkpixbuf-2.0 and
librsvg2-common.
"""

import struct
from pathlib import Path

import gi

gi.require_version("GdkPixbuf", "2.0")
from gi.repository import GdkPixbuf  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
LOGO = ROOT / "app/data/io.github.valeronm.SpareDongle.svg"
# The logo's two arcs run together at 16 pixels.
SMALL = ROOT / "app-windows/data/SpareDongle-small.svg"
ICON = ROOT / "app-windows/data/SpareDongle.ico"
SIZES = {16: SMALL, 24: LOGO, 32: LOGO, 48: LOGO, 256: LOGO}


def bitmap(drawn):
    size, stride, pixels = drawn.get_width(), drawn.get_rowstride(), drawn.get_pixels()
    # An icon's header counts the mask in its height.
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    rows = bytearray()
    for y in reversed(range(size)):
        for x in range(size):
            red, green, blue, alpha = pixels[y * stride + x * 4 : y * stride + x * 4 + 4]
            rows += bytes((blue, green, red, alpha))
    mask = bytes((size + 31) // 32 * 4 * size)
    return header + rows + mask


def image(size, source):
    drawn = GdkPixbuf.Pixbuf.new_from_file_at_size(str(source), size, size)
    # Some programs read PNG only at 256 pixels.
    return drawn.save_to_bufferv("png", [], [])[1] if size == 256 else bitmap(drawn)


def main():
    images = [(size, image(size, source)) for size, source in SIZES.items()]
    icon = struct.pack("<HHH", 0, 1, len(images))
    offset = len(icon) + 16 * len(images)
    for size, data in images:
        # A byte holds 256 as 0.
        icon += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    ICON.write_bytes(icon + b"".join(data for _, data in images))


main()
