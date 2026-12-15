"""Generate the Rdrive application icons (light and dark variants).

Design: rounded tile with a bold geometric "R" painted with Google's four
colours distributed smoothly across the letter:

    stem  -> red at the top joint fading into blue down the stem
    bowl  -> red along the top fading into yellow around the right curve,
             and blending back into blue where the lower bar meets the stem
    leg   -> starts yellow (joining the bowl) and fades into green

All colour boundaries are smooth gradients (no hard cuts or seams), rendered
with supersampling and gamma-friendly interpolation.

Two versions are generated to match the app theme:
  - icon-light-* : white tile, subtle grey border
  - icon-dark-*  : dark navy tile, subtle slate border

Generic aliases `icon.png` / `icon.ico` point to the light version.

Run from the repository root:
    python scripts/generate_icon.py
"""

from __future__ import annotations

from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

# Logical coordinate space (1.0 x 1.0) rendered with 4x supersampling.
SS = 4
BASE = 512
S = BASE * SS

RED = np.array([234, 67, 53], dtype=np.float32)
YELLOW = np.array([251, 188, 4], dtype=np.float32)
GREEN = np.array([52, 168, 83], dtype=np.float32)
BLUE = np.array([66, 133, 244], dtype=np.float32)

OUT_DIR = Path(__file__).resolve().parent.parent / "assets" / "icons"
ICO_SIZES = [(256, 256), (128, 128), (64, 64), (48, 48), (32, 32), (24, 24), (16, 16)]
PNG_SIZES = (16, 24, 32, 48, 64, 128, 256)


def px(v: float) -> float:
    return v * S


def pt(x: float, y: float) -> tuple[float, float]:
    return (px(x), px(y))


def cubic(p0, p1, p2, p3, t: float):
    mt = 1.0 - t
    mt2 = mt * mt
    t2 = t * t
    return (
        mt2 * mt * p0[0] + 3 * mt2 * t * p1[0] + 3 * mt * t2 * p2[0] + t2 * t * p3[0],
        mt2 * mt * p0[1] + 3 * mt2 * t * p1[1] + 3 * mt * t2 * p2[1] + t2 * t * p3[1],
    )


def new_mask() -> tuple[Image.Image, ImageDraw.ImageDraw]:
    mask = Image.new("L", (S, S), 0)
    return mask, ImageDraw.Draw(mask)


def draw_stroke(
    draw: ImageDraw.ImageDraw,
    points: list[tuple[float, float]],
    width: float,
    round_caps: tuple[bool, bool] = (True, True),
):
    """Stamps a thick round pen along the polyline.

    Dense circles along each segment produce a clean, seam-free stroke without
    relying on polyline joint rendering (which can leave tiny wedge gaps).
    """
    radius = width / 2.0
    step = 1.25

    def stamp(x: float, y: float) -> None:
        draw.ellipse((x - radius, y - radius, x + radius, y + radius), fill=255)

    if len(points) == 1:
        stamp(*points[0])
        return

    for i in range(len(points) - 1):
        x0, y0 = points[i]
        x1, y1 = points[i + 1]
        dist = ((x1 - x0) ** 2 + (y1 - y0) ** 2) ** 0.5
        n = max(1, int(dist / step))
        for k in range(n + 1):
            t = k / n
            stamp(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t)

    if not round_caps[0]:
        # Not used in the current geometry, kept for completeness.
        pass
    if not round_caps[1]:
        pass


def smoothstep(t):
    t = np.clip(t, 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def mix(a, b, t):
    if t.ndim == 1:
        t = t[:, None]
    elif t.ndim == 2:
        t = t[..., None]
    return a + (b - a) * t


def gradient_rows(stops):
    """Piecewise smoothstep gradient along Y, returns (S, 3) array."""
    out = np.zeros((S, 3), dtype=np.float32)
    for row in range(S):
        yv = (row + 0.5) / S
        if yv <= stops[0][0]:
            out[row] = stops[0][1]
            continue
        if yv >= stops[-1][0]:
            out[row] = stops[-1][1]
            continue
        for i in range(len(stops) - 1):
            y0, c0 = stops[i]
            y1, c1 = stops[i + 1]
            if y0 <= yv <= y1:
                t = float(smoothstep(np.float32((yv - y0) / (y1 - y0))))
                out[row] = c0 + (c1 - c0) * t
                break
    return out


def mask_array(mask: Image.Image) -> np.ndarray:
    return np.asarray(mask, dtype=np.float32) / 255.0


def colored_layer(color: np.ndarray, alpha: np.ndarray) -> Image.Image:
    color = np.clip(color, 0.0, 255.0).astype(np.uint8)
    a = np.clip(alpha * 255.0, 0.0, 255.0).astype(np.uint8)
    return Image.fromarray(np.dstack([color, a[..., None]]), mode="RGBA")


def build_icon(dark: bool) -> Image.Image:
    # Rounded tile with subtle vertical gradient + border.
    tile_margin = 0.035
    tile_radius = 0.225

    if dark:
        top = (36, 43, 57)
        bottom = (18, 22, 30)
        border = (66, 78, 99, 255)
    else:
        top = (255, 255, 255)
        bottom = (242, 246, 252)
        border = (224, 231, 242, 255)

    mask = Image.new("L", (S, S), 0)
    mask_draw = ImageDraw.Draw(mask)
    box = (
        px(tile_margin),
        px(tile_margin),
        px(1.0 - tile_margin),
        px(1.0 - tile_margin),
    )
    mask_draw.rounded_rectangle(box, radius=px(tile_radius), fill=255)

    gradient = Image.new("RGBA", (S, S), (255, 255, 255, 255))
    grad_draw = ImageDraw.Draw(gradient)
    for y in range(S):
        t = y / max(1, S - 1)
        c = tuple(int(round(top[i] + (bottom[i] - top[i]) * t)) for i in range(3))
        grad_draw.line([(0, y), (S, y)], fill=c + (255,))

    canvas = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    canvas.paste(gradient, (0, 0), mask)
    draw = ImageDraw.Draw(canvas)
    draw.rounded_rectangle(
        box,
        radius=px(tile_radius),
        outline=border,
        width=max(1, int(px(0.010))),
    )

    # Geometric "R" geometry.
    width = px(0.155)
    stem_x = 0.295
    top_y = 0.25
    mid_y = 0.545
    bottom_y = 0.795

    # Blue/red stem mask.
    stem_mask, stem_draw = new_mask()
    draw_stroke(stem_draw, [pt(stem_x, top_y), pt(stem_x, bottom_y)], width)

    # Bowl: one continuous path (top bar, right half-ellipse, bottom bar).
    bowl_mask, bowl_draw = new_mask()
    bowl_start = pt(0.50, top_y)
    c1 = pt(0.71, top_y)
    c2 = pt(0.71, mid_y)
    bowl_end = pt(0.50, mid_y)
    curve = [cubic(bowl_start, c1, c2, bowl_end, i / 64.0) for i in range(0, 65)]
    bowl_path = [pt(stem_x, top_y)] + curve + [pt(stem_x, mid_y)]
    draw_stroke(bowl_draw, bowl_path, width)

    # Green diagonal leg.
    leg_mask, leg_draw = new_mask()
    leg_start = (0.465, 0.555)
    leg_end = (0.685, bottom_y)
    draw_stroke(leg_draw, [pt(*leg_start), pt(*leg_end)], width)

    # Coordinate grid (normalised 0..1).
    ys, xs = np.mgrid[0:S, 0:S].astype(np.float32)
    x = (xs + 0.5) / S
    y = (ys + 0.5) / S

    # Colour flow follows the Google palette in adjacent steps so every
    # gradient stays clean (red -> yellow -> green -> blue, never muddy mixes):
    #
    #   stem:  red (top joint) -> yellow -> green (mid joint) -> blue (bottom)
    #   bowl:  red (top) -> yellow (right curve / bottom), blending into green
    #          near the stem so it matches the stem's green mid-joint
    #   leg:   starts yellow-green at the bowl junction, fading into green
    bowl_rows = gradient_rows([(0.28, RED), (0.46, YELLOW)])
    bowl_base = np.broadcast_to(bowl_rows[:, None, :], (S, S, 3)).copy()
    join_green = smoothstep((0.50 - x) / (0.50 - 0.36)) * smoothstep(
        (y - 0.44) / (0.47 - 0.44)
    )
    bowl_color = mix(bowl_base, GREEN, join_green)

    stem_rows = gradient_rows(
        [(0.25, RED), (0.385, YELLOW), (0.545, GREEN), (0.71, BLUE)]
    )
    stem_color = np.broadcast_to(stem_rows[:, None, :], (S, S, 3)).copy()

    dx = leg_end[0] - leg_start[0]
    dy = leg_end[1] - leg_start[1]
    leg_t = ((x - leg_start[0]) * dx + (y - leg_start[1]) * dy) / (dx * dx + dy * dy)
    leg_start_green = float(
        smoothstep(np.float32((0.50 - leg_start[0]) / (0.50 - 0.36)))
    )
    leg_start_color = YELLOW + (GREEN - YELLOW) * leg_start_green
    leg_color = mix(leg_start_color, GREEN, smoothstep(leg_t / 0.32))

    letter = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    for layer_mask, color in [
        (stem_mask, stem_color),
        (bowl_mask, bowl_color),
        (leg_mask, leg_color),
    ]:
        letter = Image.alpha_composite(letter, colored_layer(color, mask_array(layer_mask)))

    canvas = Image.alpha_composite(canvas, letter)
    return canvas.resize((BASE, BASE), Image.Resampling.LANCZOS)


def write_variant(master: Image.Image, prefix: str) -> None:
    master.save(OUT_DIR / f"{prefix}.png")
    for size in PNG_SIZES:
        resized = master.resize((size, size), Image.Resampling.LANCZOS)
        resized.save(OUT_DIR / f"{prefix}-{size}.png")
    ico_base = master.resize((256, 256), Image.Resampling.LANCZOS)
    ico_base.save(OUT_DIR / f"{prefix}.ico", format="ICO", sizes=ICO_SIZES)


def main() -> None:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    light = build_icon(dark=False)
    dark = build_icon(dark=True)

    write_variant(light, "icon-light")
    write_variant(dark, "icon-dark")

    # Logo for the Google Cloud OAuth consent screen (120x120 px, square).
    light.resize((120, 120), Image.Resampling.LANCZOS).save(
        OUT_DIR / "oauth-logo-120.png"
    )

    # Generic aliases (light version).
    light.save(OUT_DIR / "icon.png")
    light.resize((256, 256), Image.Resampling.LANCZOS).save(
        OUT_DIR / "icon.ico", format="ICO", sizes=ICO_SIZES
    )
    print(f"Icons written to {OUT_DIR}")


if __name__ == "__main__":
    main()
