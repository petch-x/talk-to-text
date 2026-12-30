#!/usr/bin/env python3
"""Builds app, tray and header icons from the supplied speech-bubble artwork.

Input: assets/talking-bubbles.png (the PNG provided for the project).
Outputs:
  assets/app-icon.png, assets/AppIcon.icns  - macOS app icon
  assets/tray-icon.png                      - 44 px coloured menu-bar icon (same bubbles and colours)
  assets/logo-bubbles.png                   - transparent coloured mark for the window header
"""
from __future__ import annotations

import shutil
import subprocess
import sys
from pathlib import Path

try:
    import numpy as np
    from PIL import Image, ImageDraw, ImageFilter
except ImportError:
    sys.exit("ต้องติดตั้ง Pillow และ numpy ก่อน: python3 -m pip install pillow numpy")

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"
SOURCE = ASSETS / "talking-bubbles.png"
S = 2  # supersampling factor for the app icon
SIZE = 1024
N = SIZE * S


def sc(*values: float) -> list[float]:
    return [v * S for v in values]


def rounded_mask(box: tuple[float, float, float, float], radius: float) -> Image.Image:
    mask = Image.new("L", (N, N), 0)
    ImageDraw.Draw(mask).rounded_rectangle(sc(*box), radius=radius * S, fill=255)
    return mask


def fit_on_canvas(image: Image.Image, width: int, height: int, padding: int) -> Image.Image:
    """Scales an RGBA image into a transparent canvas without changing its aspect ratio."""
    inner_w = width - 2 * padding
    inner_h = height - 2 * padding
    scale = min(inner_w / image.width, inner_h / image.height)
    resized = image.resize(
        (max(1, round(image.width * scale)), max(1, round(image.height * scale))),
        Image.Resampling.LANCZOS,
    )
    canvas = Image.new("RGBA", (width, height), (0, 0, 0, 0))
    canvas.alpha_composite(resized, ((width - resized.width) // 2, (height - resized.height) // 2))
    return canvas


def make_app_icon(bubbles: Image.Image) -> Image.Image:
    # macOS-style rounded square with a soft shadow and a warm porcelain surface.
    box = (78, 78, 946, 946)
    radius = 212
    mask = rounded_mask(box, radius)
    shadow = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    shadow_alpha = mask.filter(ImageFilter.GaussianBlur(30 * S)).point(lambda a: int(a * 0.34))
    shadow.putalpha(shadow_alpha)
    shifted = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    shifted.paste(shadow, (0, 18 * S), shadow)
    canvas = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    canvas.alpha_composite(shifted)

    yy, xx = np.mgrid[0:N, 0:N].astype(np.float32) / (N - 1)
    progress = np.clip((xx * 0.35 + yy * 0.65 - 0.05) / 0.9, 0.0, 1.0)
    top = np.array([255, 254, 250], dtype=np.float32)   # porcelain highlight
    bottom = np.array([255, 246, 234], dtype=np.float32)  # warm apricot tint
    rgb = top[None, None, :] * (1 - progress[..., None]) + bottom[None, None, :] * progress[..., None]
    gradient = np.zeros((N, N, 4), dtype=np.uint8)
    gradient[..., :3] = rgb.astype(np.uint8)
    gradient[..., 3] = 255
    tile = Image.fromarray(gradient, "RGBA")
    tile.putalpha(mask)
    canvas.alpha_composite(tile)

    # Very soft coloured glows echoing the three bubbles, clipped to the tile.
    glow = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    gd = ImageDraw.Draw(glow)
    gd.ellipse(sc(40, 510, 430, 900), fill=(248, 136, 128, 22))
    gd.ellipse(sc(540, 40, 960, 460), fill=(248, 184, 88, 24))
    gd.ellipse(sc(420, 620, 960, 1080), fill=(104, 216, 208, 22))
    glow = glow.filter(ImageFilter.GaussianBlur(70 * S))
    glow.putalpha(Image.composite(glow.getchannel("A"), Image.new("L", (N, N), 0), mask))
    canvas.alpha_composite(glow)

    # The supplied artwork itself, scaled up and given a gentle contact shadow.
    bbox = bubbles.getchannel("A").getbbox()
    art = bubbles.crop(bbox)
    target_w, target_h = 784 * S, 784 * S
    scale = min(target_w / art.width, target_h / art.height)
    art_scaled = art.resize(
        (round(art.width * scale), round(art.height * scale)), Image.Resampling.LANCZOS
    )
    art_pos = ((N - art_scaled.width) // 2, (N - art_scaled.height) // 2 - 4 * S)

    art_alpha = art_scaled.getchannel("A")
    art_shadow = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    shadow_alpha = art_alpha.filter(ImageFilter.GaussianBlur(16 * S)).point(lambda a: int(a * 0.20))
    shadow_colour = Image.new("RGBA", art_scaled.size, (58, 72, 68, 255))
    shadow_colour.putalpha(shadow_alpha)
    art_shadow.paste(shadow_colour, (art_pos[0], art_pos[1] + 14 * S), shadow_colour)
    canvas.alpha_composite(art_shadow)
    art_layer = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    art_layer.alpha_composite(art_scaled, art_pos)
    canvas.alpha_composite(art_layer)

    # Hairline inner edge for a crisp tile boundary.
    outline = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    ImageDraw.Draw(outline).rounded_rectangle(
        sc(*box), radius=radius * S, outline=(70, 88, 82, 26), width=2 * S
    )
    canvas.alpha_composite(outline)
    return canvas.resize((SIZE, SIZE), Image.Resampling.LANCZOS)


def main() -> None:
    if not SOURCE.exists():
        sys.exit(f"ไม่พบไฟล์ต้นฉบับ {SOURCE}")
    bubbles = Image.open(SOURCE).convert("RGBA")
    bbox = bubbles.getchannel("A").getbbox()

    # Coloured mark for the window header.
    art = bubbles.crop(bbox)
    fit_on_canvas(art, 256, 256, padding=8).save(ASSETS / "logo-bubbles.png", optimize=True)

    # Coloured menu-bar icon: use the supplied artwork (bubbles, faces and colours) unchanged.
    fit_on_canvas(art, 44, 44, padding=2).save(ASSETS / "tray-icon.png", optimize=True)

    # Full-colour app icon and .icns.
    app_icon = make_app_icon(bubbles)
    png_path = ASSETS / "app-icon.png"
    app_icon.save(png_path, optimize=True)

    iconset = ASSETS / "AppIcon.iconset"
    if iconset.exists():
        shutil.rmtree(iconset)
    iconset.mkdir()
    for point in (16, 32, 128, 256, 512):
        for scale in (1, 2):
            px = point * scale
            suffix = f"{point}x{point}" + ("@2x" if scale == 2 else "")
            app_icon.resize((px, px), Image.Resampling.LANCZOS).save(
                iconset / f"icon_{suffix}.png"
            )
    subprocess.run(
        ["iconutil", "-c", "icns", str(iconset), "-o", str(ASSETS / "AppIcon.icns")], check=True
    )
    shutil.rmtree(iconset)
    print(
        "wrote app-icon.png, AppIcon.icns, tray-icon.png and logo-bubbles.png "
        "from assets/talking-bubbles.png"
    )


if __name__ == "__main__":
    main()
