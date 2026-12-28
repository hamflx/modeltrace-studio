"""
Generate high-craft multi-resolution application icons for ModelTrace Studio.

Produces:
  - desktop/assets/icon.ico        (16, 24, 32, 48, 64, 128, 256 px Windows ICO)
  - desktop/assets/icon_512.png    (512x512 RGBA showcase PNG)
  - desktop/assets/icon_64.rgba    (raw 64x64 RGBA8 for runtime WindowIcon)
  - desktop/assets/icon_32.rgba    (raw 32x32 RGBA8 for crisp small titlebar icon)
  - desktop/assets/icon_preview.png (contact sheet on light & dark backgrounds)
"""

from __future__ import annotations

import math
import struct
from pathlib import Path
import numpy as np
from PIL import Image


def smoothstep(edge0: float, edge1: float, x: np.ndarray) -> np.ndarray:
    t = np.clip((x - edge0) / (edge1 - edge0), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def seg_dist(px: np.ndarray, py: np.ndarray, ax: float, ay: float, bx: float, by: float) -> np.ndarray:
    vx, vy = bx - ax, by - ay
    wx, wy = px - ax, py - ay
    denom = vx * vx + vy * vy
    t = np.clip((wx * vx + wy * vy) / max(denom, 1e-12), 0.0, 1.0)
    dx = wx - t * vx
    dy = wy - t * vy
    return np.sqrt(dx * dx + dy * dy)


def render_icon(size: int, optical_small: bool = False) -> Image.Image:
    """Analytical SDF renderer at 4x supersampling for razor-sharp output at any size."""
    ss = 4 if size <= 64 else 2
    n = size * ss
    coords = (np.arange(n, dtype=np.float32) + 0.5) / n * 2.0 - 1.0
    x, y = np.meshgrid(coords, coords)

    aa = 2.2 / n  # smooth antialiased pixel edge in [-1, 1] coords

    # 1. Continuous Superellipse Squircle (Apple / Win11 icon silhouette)
    # Inset slightly on large icons for soft elevation shadow; fill tighter on 16-24px.
    half = 0.90 if optical_small else 0.87
    p_exp = 4.6
    sq_norm = (np.abs(x / half) ** p_exp + np.abs(y / half) ** p_exp) ** (1.0 / p_exp)
    sq_sdf = (sq_norm - 1.0) * half  # negative inside

    # Soft bottom elevation shadow outside the squircle (large sizes only)
    rgba = np.zeros((n, n, 4), dtype=np.float32)
    if not optical_small:
        sy = y - 0.045
        sh_norm = (np.abs(x / half) ** p_exp + np.abs(sy / half) ** p_exp) ** (1.0 / p_exp)
        sh_sdf = (sh_norm - 1.0) * half
        sh_alpha = (1.0 - smoothstep(-0.02, 0.11, sh_sdf)) * 0.28
        rgba[..., 0] = 0.14
        rgba[..., 1] = 0.03
        rgba[..., 2] = 0.03
        rgba[..., 3] = sh_alpha

    # 2. Rich Cinnabar-Vermilion to Deep Garnet gradient + warm top-left radial glow
    diag = np.clip((x + y + 1.6) / 3.2, 0.0, 1.0)
    # Top-left: vibrant vermilion (#E44D3A) -> Mid: cinnabar (#BD2C24) -> Bottom-right: deep garnet (#76151B)
    c_tl = np.array([0.894, 0.302, 0.227], dtype=np.float32)
    c_mid = np.array([0.741, 0.173, 0.141], dtype=np.float32)
    c_br = np.array([0.463, 0.082, 0.106], dtype=np.float32)

    t1 = np.clip(diag * 2.0, 0.0, 1.0)[..., None]
    t2 = np.clip((diag - 0.5) * 2.0, 0.0, 1.0)[..., None]
    base_rgb = np.where(diag[..., None] < 0.5, c_tl * (1.0 - t1) + c_mid * t1, c_mid * (1.0 - t2) + c_br * t2)

    # Subtle warm gold-coral studio sheen near top-left
    glow_r = np.sqrt((x + 0.38) ** 2 + (y + 0.44) ** 2)
    sheen = np.exp(-glow_r * glow_r * 2.4)[..., None] * 0.19
    base_rgb = np.clip(base_rgb + sheen * np.array([1.0, 0.72, 0.38], dtype=np.float32), 0.0, 1.0)

    # Subtle dark vignette at inner perimeter for jewel-like depth
    inner_edge = smoothstep(-0.24, 0.0, sq_sdf)[..., None]
    base_rgb = base_rgb * (1.0 - 0.16 * inner_edge)

    # Composite squircle body onto canvas
    body_cov = 1.0 - smoothstep(-aa, aa, sq_sdf)

    def blend_over(dst: np.ndarray, src_rgb: np.ndarray, src_a: np.ndarray) -> np.ndarray:
        a = np.clip(src_a, 0.0, 1.0)[..., None]
        da = dst[..., 3:4]
        out_a = a + da * (1.0 - a)
        out_rgb = (src_rgb * a + dst[..., :3] * da * (1.0 - a)) / np.maximum(out_a, 1e-6)
        return np.concatenate([out_rgb, out_a], axis=-1)

    rgba = blend_over(rgba, base_rgb, body_cov)

    # 3. Delicate Champagne-Gold Specular Inner Rim
    rim_w = 0.032 if optical_small else 0.022
    rim_center = -0.028 if optical_small else -0.024
    rim_band = 1.0 - smoothstep(rim_w * 0.5 - aa, rim_w * 0.5 + aa, np.abs(sq_sdf - rim_center))
    # Brighter on top-left, softer on bottom-right
    rim_light = np.clip(0.85 - 0.38 * (x + y) * 0.5, 0.25, 0.95)
    gold_rgb = np.array([0.976, 0.835, 0.545], dtype=np.float32)  # #F9D58B
    rgba = blend_over(rgba, gold_rgb[None, None, :], rim_band * rim_light * (0.48 if optical_small else 0.56) * body_cov)

    # 4. Subtle Concentric Fingerprint / Signal Arcs (hidden on 16px to preserve razor clarity)
    if size >= 24:
        r_arc = np.sqrt(x * x + (y - 0.02) ** 2)
        ang = np.arctan2(y - 0.02, x)  # [-pi, pi]
        arc_thick = 0.030 if size <= 32 else 0.024
        for radius, a_lo, a_hi, alpha_k in [
            (0.56, -2.52, -0.62, 0.34),  # top fingerprint arc
            (0.41, -2.35, -0.79, 0.24),  # inner top arc
            (0.56, 0.62, 2.52, 0.26),    # bottom radar arc
        ]:
            # Smooth angular endcaps
            ang_cov = smoothstep(a_lo, a_lo + 0.14, ang) * (1.0 - smoothstep(a_hi - 0.14, a_hi, ang))
            ring_cov = 1.0 - smoothstep(arc_thick * 0.5 - aa, arc_thick * 0.5 + aa, np.abs(r_arc - radius))
            rgba = blend_over(rgba, gold_rgb[None, None, :], ring_cov * ang_cov * alpha_k * body_cov)

    # 5. Iconic Trace Pulse Waveform (ModelTrace signature: steady baseline -> precision peak -> changepoint beacon!)
    # Points in [-1, 1] space
    pts = [
        (-0.62, 0.14),
        (-0.27, 0.14),
        (-0.08, -0.34),  # sharp diagnostic peak
        (0.14, 0.28),    # valley dip
        (0.32, -0.10),   # changepoint beacon!
        (0.62, -0.10),
    ]
    d_wave = np.full_like(x, 10.0)
    for (ax, ay), (bx, by) in zip(pts[:-1], pts[1:]):
        d_wave = np.minimum(d_wave, seg_dist(x, y, ax, ay, bx, by))

    stroke_r = 0.072 if optical_small else 0.056

    # Soft shadow behind waveform for crisp floating legibility
    if not optical_small:
        d_wave_sh = np.full_like(x, 10.0)
        for (ax, ay), (bx, by) in zip(pts[:-1], pts[1:]):
            d_wave_sh = np.minimum(d_wave_sh, seg_dist(x, y - 0.04, ax, ay, bx, by))
        sh_cov = (1.0 - smoothstep(stroke_r * 0.5, stroke_r * 2.2, d_wave_sh)) * 0.34
        rgba = blend_over(rgba, np.array([0.24, 0.02, 0.03], dtype=np.float32)[None, None, :], sh_cov * body_cov)

    # Warm ivory-white stroke (#FFF9F0)
    ivory_rgb = np.array([1.0, 0.976, 0.941], dtype=np.float32)
    wave_cov = 1.0 - smoothstep(stroke_r - aa, stroke_r + aa, d_wave)
    rgba = blend_over(rgba, ivory_rgb[None, None, :], wave_cov * body_cov)

    # 6. Glowing Champagne-Gold Changepoint Beacon Node at (-0.08, -0.34) AND small accent dot at (0.32, -0.10)
    for (cx, cy, dot_r, halo_r, halo_a) in [
        (-0.08, -0.34, 0.125 if optical_small else 0.108, 0.26, 0.45),
        (0.32, -0.10, 0.085 if optical_small else 0.072, 0.18, 0.30),
    ]:
        dist_c = np.sqrt((x - cx) ** 2 + (y - cy) ** 2)
        # Warm golden halo
        halo = np.exp(-(dist_c / halo_r) ** 2 * 2.5) * halo_a
        rgba = blend_over(rgba, np.array([1.0, 0.85, 0.45], dtype=np.float32)[None, None, :], halo * body_cov)
        # Crimson separator ring around main beacon so the gold jewel pops cleanly
        ring_r = dot_r + (0.040 if optical_small else 0.032)
        sep_cov = 1.0 - smoothstep(ring_r - aa, ring_r + aa, dist_c)
        rgba = blend_over(rgba, c_mid[None, None, :], sep_cov * 0.90 * body_cov)
        # Luminous champagne-gold core (#FFE08A -> #F4B942)
        dot_cov = 1.0 - smoothstep(dot_r - aa, dot_r + aa, dist_c)
        highlight = np.exp(-((x - (cx - dot_r * 0.28)) ** 2 + (y - (cy - dot_r * 0.28)) ** 2) / (dot_r * dot_r * 0.9))
        dot_rgb = (
            np.array([0.96, 0.72, 0.24], dtype=np.float32)[None, None, :] * (1.0 - 0.55 * highlight[..., None])
            + np.array([1.0, 0.97, 0.82], dtype=np.float32)[None, None, :] * (0.55 * highlight[..., None])
        )
        rgba = blend_over(rgba, dot_rgb, dot_cov * body_cov)

    # Convert to straight-alpha RGBA8 and downsample cleanly with Lanczos
    out_u8 = np.clip(np.round(rgba * 255.0), 0, 255).astype(np.uint8)
    hi_img = Image.fromarray(out_u8, mode="RGBA")
    if ss > 1:
        return hi_img.resize((size, size), Image.Resampling.LANCZOS)
    return hi_img


def save_multi_ico(path: Path, images: list[Image.Image]) -> None:
    """Write a standards-compliant multi-resolution Windows ICO (PNG-encoded payloads for >=48, BMP/PNG crisp)."""
    import io

    entries = []
    payloads = []
    for img in images:
        buf = io.BytesIO()
        img.save(buf, format="PNG")
        data = buf.getvalue()
        w, h = img.size
        entries.append((w, h, len(data)))
        payloads.append(data)

    # ICONDIR: reserved(2), type=1(2), count(2)
    header = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    dir_bytes = bytearray()
    for w, h, sz in entries:
        wb = 0 if w >= 256 else w
        hb = 0 if h >= 256 else h
        dir_bytes += struct.pack("<BBBBHHII", wb, hb, 0, 0, 1, 32, sz, offset)
        offset += sz

    with open(path, "wb") as f:
        f.write(header)
        f.write(dir_bytes)
        for p in payloads:
            f.write(p)


def main() -> None:
    root = Path(__file__).resolve().parent.parent
    assets = root / "assets"
    assets.mkdir(parents=True, exist_ok=True)

    img_512 = render_icon(512, optical_small=False)
    img_512.save(assets / "icon_512.png")

    ico_sizes = [16, 24, 32, 48, 64, 128, 256]
    ico_imgs = [render_icon(s, optical_small=(s <= 24)) for s in ico_sizes]
    save_multi_ico(assets / "icon.ico", ico_imgs)

    # Raw RGBA blobs embedded directly in Rust binary (zero PNG decode deps needed!)
    img_64 = ico_imgs[ico_sizes.index(64)]
    img_32 = ico_imgs[ico_sizes.index(32)]
    (assets / "icon_64.rgba").write_bytes(img_64.tobytes())
    (assets / "icon_32.rgba").write_bytes(img_32.tobytes())
    img_64.save(assets / "icon_64.png")

    # Build a crisp light/dark preview sheet to visually verify EVERY size!
    sheet_w, sheet_h = 820, 420
    sheet = Image.new("RGBA", (sheet_w, sheet_h), (250, 245, 238, 255))
    dark_strip = Image.new("RGBA", (sheet_w, sheet_h // 2), (18, 15, 22, 255))
    sheet.paste(dark_strip, (0, sheet_h // 2))

    show_sizes = [160, 64, 48, 32, 24, 16]
    for row_idx, y_center in enumerate([105, 315]):
        cx = 40
        for sz in show_sizes:
            im = render_icon(sz, optical_small=(sz <= 24))
            sheet.alpha_composite(im, (cx, y_center - sz // 2))
            cx += sz + 34
    sheet.save(assets / "icon_preview.png")
    print(f"[OK] Generated icons in {assets}")
    print(f"  icon.ico: {(assets / 'icon.ico').stat().st_size} bytes ({ico_sizes})")
    print(f"  icon_64.rgba: {(assets / 'icon_64.rgba').stat().st_size} bytes")
    print(f"  icon_32.rgba: {(assets / 'icon_32.rgba').stat().st_size} bytes")


if __name__ == "__main__":
    main()
