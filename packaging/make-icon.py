#!/usr/bin/env python3
"""Make the app icons from icon-source.webp (needs Pillow): tidy its edge, centre
the drawing on a square and write one PNG per size."""
import os

from PIL import Image, ImageChops, ImageFilter

SIZES = (48, 64, 128, 256, 512)

here = os.path.dirname(os.path.abspath(__file__))
icon = Image.open(os.path.join(here, "icon-source.webp")).convert("RGBA")

# the background is already clear; drop the specks and ragged rim around the drawing
alpha = icon.getchannel("A")
solid = alpha.point(lambda v: 255 if v > 128 else 0).filter(ImageFilter.MedianFilter(7)).filter(ImageFilter.MinFilter(3))
icon.putalpha(ImageChops.darker(alpha, solid.filter(ImageFilter.GaussianBlur(1.0))))
icon = icon.crop(solid.getbbox())
side = int(max(icon.size) * 1.04)
square = Image.new("RGBA", (side, side))
square.paste(icon, ((side - icon.width) // 2, (side - icon.height) // 2))

os.makedirs(os.path.join(here, "icons"), exist_ok=True)
for size in SIZES:
    square.resize((size, size), Image.LANCZOS).save(os.path.join(here, "icons", f"{size}.png"), optimize=True)
# the one built into the program, for its own window
square.resize((256, 256), Image.LANCZOS).save(os.path.join(here, "linrar.png"), optimize=True)
