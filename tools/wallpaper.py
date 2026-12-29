"""Renders the desktop picture: sheets of glass that run on from one monitor to the next.

    python tools/wallpaper.py            writes shell/assets/ribbons-left.jpg and ribbons-right.jpg
"""
import sys
from pathlib import Path
import numpy as np
from PIL import Image, ImageFilter

W, H = 5120, 1440
SCALE = float(sys.argv[1]) if len(sys.argv) > 1 else 1.0
w, h = int(W * SCALE), int(H * SCALE)
ACCENT, VIOLET, TEAL, ROSE = (np.array(c, np.float32) / 255 for c in ((142, 162, 255), (195, 162, 255), (120, 214, 226), (255, 150, 214)))
DEEP = np.array((34, 52, 235), np.float32) / 255

x = np.linspace(0, 1, w, dtype=np.float32)
y = np.arange(h, dtype=np.float32)[:, None] / h
light = np.zeros((h, w, 3), np.float32)
glow = np.zeros_like(light)


def wave(*parts):
    return sum(a * np.sin(2 * np.pi * (f * x + p)) for a, f, p in parts)


def ribbon(middle, width, tint_a, tint_b, strength, edge=1.0):
    """A sheet seen at an angle: its two edges cross where it twists, and there it is brightest."""
    a, b = middle - width, middle + width
    top, bottom = np.minimum(a, b), np.maximum(a, b)
    span = np.maximum(bottom - top, 1e-4)
    t = np.clip((y - top) / span, 0, 1)
    px = 1.0 / h
    inside = np.clip((y - top) / px + 0.5, 0, 1) * np.clip((bottom - y) / px + 0.5, 0, 1)
    # A thin sheet gathers light: the narrower it looks, the denser it is.
    dense = np.clip(0.030 / (span + 0.030), 0, 1)
    face = np.where(b > a, t, 1 - t)
    # Lit along one edge, with a slow fold in the middle.
    sheen = 0.13 + 0.95 * face ** 2.4 + 0.30 * np.exp(-((face - 0.42) / 0.16) ** 2)
    along = np.clip(0.5 + 0.5 * np.sin(2 * np.pi * (x * 1.3 + 0.1)), 0, 1)[None, :, None]
    tint = tint_a * (1 - along) + tint_b * along
    rich = np.clip(tint - tint.min(axis=2, keepdims=True) * 0.74, 0, 1)
    rich = rich / rich.max(axis=2, keepdims=True)
    body = (inside * sheen * (0.62 + 1.6 * dense) * strength)[..., None] * (rich * 0.86 + tint * 0.14)
    line = np.zeros_like(inside)
    for e, k in ((a, 0.55), (b, 1.0)):
        slope = np.sqrt(1 + (np.gradient(e) * h) ** 2)
        d = np.abs(y - e) * h / slope
        line += k * (np.clip(1.5 * SCALE ** 0.5 - d + 0.5, 0, 1) * 0.85 + 0.22 * np.exp(-d / (5 * SCALE)))
    line = (line * edge * strength)[..., None] * (rich * 0.35 + tint * 0.35 + 0.30)
    global light, glow
    light = 1 - (1 - np.clip(body, 0, 1)) * (1 - np.clip(light, 0, 1))
    light = light + line * 0.62
    glow = glow + body * 1.0 + line * 0.5


# The main sheet climbs from the lower left, crests over the seam and falls away to the right.
crest = 0.60 - 0.30 * np.exp(-((x - 0.50) / 0.21) ** 2) + wave((0.050, 1.0, 0.05), (0.018, 2.3, 0.3))
ribbon(crest + 0.10, 0.130 * np.sin(2 * np.pi * (1.45 * x + 0.10)) + 0.035, DEEP * 0.4 + ACCENT * 0.6, ACCENT, 0.50, 0.55)
ribbon(crest + 0.045 + wave((0.03, 1.7, 0.6)), 0.105 * np.sin(2 * np.pi * (1.15 * x + 0.62)) + 0.018, ACCENT, VIOLET, 0.80)
ribbon(crest + 0.16 + wave((0.045, 1.35, 0.15)), 0.080 * np.sin(2 * np.pi * (1.8 * x + 0.34)) - 0.012, VIOLET, TEAL * 0.6 + ACCENT * 0.4, 0.55, 0.8)
ribbon(crest - 0.03 + wave((0.05, 0.9, 0.42)), 0.060 * np.sin(2 * np.pi * (2.1 * x + 0.80)) + 0.006, VIOLET * 0.7 + ROSE * 0.3, ACCENT, 0.62, 0.9)

# Light spills out of the glass into the dark around it.
small = (max(1, w // 8), max(1, h // 8))
g = Image.fromarray((np.clip(glow, 0, 1) * 255).astype(np.uint8)).resize(small, Image.BOX)
wide = np.asarray(g.filter(ImageFilter.GaussianBlur(52 * SCALE)).resize((w, h), Image.BICUBIC), np.float32) / 255
near = np.asarray(g.filter(ImageFilter.GaussianBlur(9 * SCALE)).resize((w, h), Image.BICUBIC), np.float32) / 255

base = np.array((5, 6, 11), np.float32) / 255
out = base + wide * np.array((0.62, 0.60, 1.0), np.float32) + near * 0.42
out = 1 - (1 - np.clip(out, 0, 1)) * (1 - np.clip(light, 0, 1))
# The bar and the dock keep dark ground; so do the far ends.
fade = np.clip(y / 0.10, 0.25, 1) * np.clip((1 - y) / 0.16, 0.35, 1)
ends = 0.55 + 0.45 * np.clip(np.minimum(x, 1 - x) / 0.16, 0, 1)
out = base * 0.8 + (out - base * 0.8) * (fade * ends)[..., None]
# Fine grain keeps dark gradients free of bands.
out += np.random.default_rng(7).normal(0, 0.0052, (h, w, 1)).astype(np.float32)
image = Image.fromarray((np.clip(out, 0, 1) * 255 + 0.5).astype(np.uint8))
if SCALE != 1.0:
    image.save(".runtime/wall.png")
else:
    where = Path(__file__).parent.parent / "shell/assets"
    image.crop((0, 0, 2560, 1440)).save(where / "ribbons-left.jpg", quality=95, subsampling=0)
    image.crop((2560, 0, 5120, 1440)).save(where / "ribbons-right.jpg", quality=95, subsampling=0)
