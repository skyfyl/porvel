#!/usr/bin/env python3
"""
Generate Porvel Desktop application icons and monochrome tray icon.

Design identity (from DESIGN.md):
- Nordic steel-blue (#2e5fa8) rounded squircle with subtle top border highlight
  and clean elevation edge (no purple/blue AI gradients).
- Crisp white geometric 'P' gateway emblem with two aligned routing nodes.
- Monochrome 44x44 PNG tray template icon (transparent background, black glyph)
  for macOS menu bar template rendering.

Outputs in desktop/src-tauri/icons/:
- icon.png (1024x1024)
- 32x32.png
- 128x128.png
- 128x128@2x.png (256x256)
- icon.ico (multi-size: 16, 24, 32, 48, 64, 128, 256)
- icon.icns (generated via macOS iconutil when available, or Pillow fallback)
- tray-icon.png (44x44 monochrome template icon)
"""

from __future__ import annotations

import math
import shutil
import subprocess
import tempfile
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

# Nordic steel-blue palette (DESIGN.md)
NORDIC_BLUE = (46, 95, 168, 255)         # #2e5fa8
NORDIC_BLUE_DEEP = (35, 75, 136, 255)    # #234b88 (subtle lower edge)
NORDIC_HIGHLIGHT = (118, 160, 224, 110)  # subtle top inner highlight
WHITE = (255, 255, 255, 255)
WHITE_SOFT = (232, 241, 252, 255)
BLACK = (0, 0, 0, 255)


def squircle_mask(size: int, margin: float, n: float = 4.6) -> Image.Image:
    """Create a smooth superellipse (Apple-style squircle) alpha mask."""
    mask = Image.new("L", (size, size), 0)
    cx = (size - 1) / 2.0
    cy = (size - 1) / 2.0
    a = (size / 2.0) - margin
    px = mask.load()

    # Fast analytical SDF approximation for crisp supersampled edges
    inv_a = 1.0 / a
    for y in range(size):
        dy = abs(y - cy) * inv_a
        if dy > 1.02:
            continue
        dy_n = dy**n
        for x in range(size):
            dx = abs(x - cx) * inv_a
            if dx > 1.02:
                continue
            val = dx**n + dy_n
            if val <= 0.985:
                px[x, y] = 255
            elif val < 1.015:
                # Smooth anti-aliased edge
                t = (1.015 - val) / 0.030
                px[x, y] = int(max(0, min(255, round(t * 255))))
    return mask


def draw_porvel_emblem(
    draw: ImageDraw.ImageDraw,
    size: int,
    color: tuple[int, int, int, int],
    accent_color: tuple[int, int, int, int] | None = None,
    scale: float = 1.0,
) -> None:
    """
    Draw the crisp geometric Porvel 'P' gateway mark:
    - Bold vertical stem on the left with clean rounded-square caps
    - Geometric precision bowl forming 'P' with an architectural gateway cutout
    - Two aligned routing node ports on the right/bottom representing multi-upstream pool
    """
    if accent_color is None:
        accent_color = color

    s = size * scale
    ox = (size - s) / 2.0
    oy = (size - s) / 2.0

    def p(nx: float, ny: float) -> tuple[float, float]:
        return (ox + nx * s, oy + ny * s)

    def rect(x0: float, y0: float, x1: float, y1: float) -> list[float]:
        return [ox + x0 * s, oy + y0 * s, ox + x1 * s, oy + y1 * s]

    stroke = s * 0.115
    r_cap = stroke * 0.28

    # Vertical stem of P (left pillar)
    draw.rounded_rectangle(
        rect(0.27, 0.22, 0.385, 0.78),
        radius=r_cap,
        fill=color,
    )

    # Top horizontal bar extending seamlessly into semicircular bowl at x=0.575
    draw.rectangle(
        rect(0.32, 0.22, 0.578, 0.335),
        fill=color,
    )

    # Middle horizontal bar closing bowl seamlessly at x=0.575
    draw.rectangle(
        rect(0.32, 0.485, 0.578, 0.60),
        fill=color,
    )

    # Right curved arc of the P bowl (clean semicircular outer ring)
    # Center sits at x=0.575, y=0.41: outer y=[0.22, 0.60], inner y=[0.335, 0.485]
    arc_cx = ox + 0.575 * s
    arc_cy = oy + 0.41 * s
    outer_r = 0.19 * s
    inner_r = 0.075 * s

    outer_pts = []
    inner_pts = []
    steps = 96
    for i in range(steps + 1):
        theta = -math.pi / 2 + (math.pi * i / steps)
        outer_pts.append((arc_cx + outer_r * math.cos(theta), arc_cy + outer_r * math.sin(theta)))
    for i in range(steps, -1, -1):
        theta = -math.pi / 2 + (math.pi * i / steps)
        inner_pts.append((arc_cx + inner_r * math.cos(theta), arc_cy + inner_r * math.sin(theta)))
    draw.polygon(outer_pts + inner_pts, fill=color)

    # Subtle routing node & outbound port line in lower-right quadrant (gateway pool motif)
    # Horizontal precision routing bar + terminal node aligned with stem bottom
    node_y = 0.715
    bar_h = 0.052
    draw.rounded_rectangle(
        rect(0.465, node_y - bar_h / 2, 0.645, node_y + bar_h / 2),
        radius=bar_h * s * 0.45,
        fill=accent_color,
    )

    # Gateway endpoint node circle on bottom-right
    node_cx, node_cy = p(0.695, node_y)
    node_r = 0.068 * s
    draw.ellipse(
        [node_cx - node_r, node_cy - node_r, node_cx + node_r, node_cy + node_r],
        fill=accent_color,
    )


def render_app_icon(out_size: int = 1024) -> Image.Image:
    """Render the main Porvel app icon at 2x supersampling then downsample."""
    work = out_size * 2
    # Standard macOS icon canvas margin (~9.5% on each side)
    margin = work * 0.095

    canvas = Image.new("RGBA", (work, work), (0, 0, 0, 0))

    # Build squircle mask
    mask = squircle_mask(work, margin)

    # Subtle drop shadow beneath the squircle for macOS/desktop depth
    shadow = Image.new("RGBA", (work, work), (12, 24, 46, 0))
    shadow_alpha = mask.point(lambda v: int(v * 0.24))
    shadow_layer = Image.new("RGBA", (work, work), (10, 22, 44, 255))
    shadow_layer.putalpha(shadow_alpha)
    shadow_layer = shadow_layer.filter(ImageFilter.GaussianBlur(radius=work * 0.022))
    canvas.alpha_composite(shadow_layer, (0, int(work * 0.014)))

    # Flat Nordic steel-blue fill with very subtle vertical tone craft (same hue family, NO purple/neon)
    body = Image.new("RGBA", (work, work), NORDIC_BLUE)
    body_px = body.load()
    top_y = int(margin)
    bot_y = int(work - margin)
    span = max(1, bot_y - top_y)
    for y in range(top_y, min(work, bot_y + 1)):
        t = (y - top_y) / span
        # Subtle 8% tonal depth from #3469b8 (top) to #265294 (bottom) — pure steel blue
        r = int(round(52 * (1 - t) + 38 * t))
        g = int(round(105 * (1 - t) + 82 * t))
        b = int(round(184 * (1 - t) + 148 * t))
        for x in range(work):
            body_px[x, y] = (r, g, b, 255)
    body.putalpha(mask)
    canvas.alpha_composite(body)

    # Subtle crisp top border highlight (inner rim shifted down 1px)
    inner_mask = squircle_mask(work, margin + work * 0.006)
    rim_alpha = Image.new("L", (work, work), 0)
    m_px = mask.load()
    im_px = inner_mask.load()
    r_px = rim_alpha.load()
    for y in range(top_y, int(top_y + span * 0.45)):
        fade = max(0.0, 1.0 - (y - top_y) / (span * 0.45))
        for x in range(work):
            diff = max(0, m_px[x, y] - im_px[x, y])
            if diff > 0:
                r_px[x, y] = int(diff * 0.42 * fade)
    rim = Image.new("RGBA", (work, work), (220, 236, 255, 255))
    rim.putalpha(rim_alpha)
    canvas.alpha_composite(rim)

    # Draw crisp white geometric Porvel emblem
    emblem_layer = Image.new("RGBA", (work, work), (0, 0, 0, 0))
    emblem_draw = ImageDraw.Draw(emblem_layer)
    draw_porvel_emblem(emblem_draw, work, WHITE, WHITE_SOFT, scale=0.80)

    # Subtle emblem shadow for optical crispness
    e_shadow = Image.new("RGBA", (work, work), (15, 36, 72, 255))
    e_shadow_a = emblem_layer.getchannel("A").point(lambda v: int(v * 0.22))
    e_shadow.putalpha(e_shadow_a)
    e_shadow = e_shadow.filter(ImageFilter.GaussianBlur(radius=work * 0.008))
    canvas.alpha_composite(e_shadow, (0, int(work * 0.008)))
    canvas.alpha_composite(emblem_layer)

    return canvas.resize((out_size, out_size), Image.Resampling.LANCZOS)


def render_tray_icon(out_size: int = 44) -> Image.Image:
    """
    Render a crisp monochrome 44x44 PNG tray template icon (pure black glyph on
    transparent background). macOS automatically recolors template icons for
    light and dark menu bars.
    """
    work = out_size * 8  # 352x352 supersampled
    canvas = Image.new("RGBA", (work, work), (0, 0, 0, 0))
    draw = ImageDraw.Draw(canvas)

    # Clean monochrome rounded frame + bold Porvel 'P' glyph sized for 22pt@2x menu bar
    # Drawing just the bold geometric 'P' + gateway node at generous scale keeps it razor-sharp at 22pt
    draw_porvel_emblem(draw, work, BLACK, BLACK, scale=1.18)

    return canvas.resize((out_size, out_size), Image.Resampling.LANCZOS)


def build_icns(master_1024: Image.Image, dest: Path) -> None:
    """Generate macOS .icns using iconutil (or Pillow fallback on non-macOS)."""
    iconutil = shutil.which("iconutil")
    if iconutil:
        with tempfile.TemporaryDirectory() as tmp:
            iconset = Path(tmp) / "Porvel.iconset"
            iconset.mkdir()
            specs = [
                ("icon_16x16.png", 16),
                ("icon_16x16@2x.png", 32),
                ("icon_32x32.png", 32),
                ("icon_32x32@2x.png", 64),
                ("icon_128x128.png", 128),
                ("icon_128x128@2x.png", 256),
                ("icon_256x256.png", 256),
                ("icon_256x256@2x.png", 512),
                ("icon_512x512.png", 512),
                ("icon_512x512@2x.png", 1024),
            ]
            for filename, px in specs:
                img = master_1024 if px == 1024 else master_1024.resize((px, px), Image.Resampling.LANCZOS)
                img.save(iconset / filename, format="PNG")
            subprocess.run(
                [iconutil, "-c", "icns", str(iconset), "-o", str(dest)],
                check=True,
            )
    else:
        master_1024.save(dest, format="ICNS")


def main() -> None:
    script_dir = Path(__file__).resolve().parent
    icons_dir = script_dir.parent / "src-tauri" / "icons"
    icons_dir.mkdir(parents=True, exist_ok=True)

    print("Rendering Porvel 1024x1024 master app icon...")
    master = render_app_icon(1024)
    master.save(icons_dir / "icon.png", format="PNG")

    for name, px in [
        ("32x32.png", 32),
        ("128x128.png", 128),
        ("128x128@2x.png", 256),
    ]:
        master.resize((px, px), Image.Resampling.LANCZOS).save(icons_dir / name, format="PNG")

    print("Building Windows icon.ico...")
    master.save(
        icons_dir / "icon.ico",
        format="ICO",
        sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)],
    )

    print("Building macOS icon.icns...")
    build_icns(master, icons_dir / "icon.icns")

    print("Rendering 44x44 monochrome tray-icon.png...")
    tray = render_tray_icon(44)
    tray.save(icons_dir / "tray-icon.png", format="PNG")

    print(f"Generated icons in {icons_dir}:")
    for p in sorted(icons_dir.iterdir()):
        print(f"  - {p.name} ({p.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
