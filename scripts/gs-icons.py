#!/usr/bin/env python3
"""Write the Gradespace Video app icon and every file made from it.

  python3 scripts/gs-icons.py

Needs Pillow and, for the .icns, macOS's iconutil. The outputs are committed, so builds never need
these tools. File names keep upstream's (filmcraft.*), because build scripts and packaging look for
them. The icon is the Gradespace family's: the white ring and its bar on the app's own colour,
teal #0B7285, with a play triangle inside the ring.

The drawing is described once, in the numbers below: this script writes it as SVG
(assets/app-icon/filmcraft.svg) and draws the same shapes itself for the bitmaps, so nothing has to
render the SVG. Each file gets its `.attribution` sidecar, and ATTRIBUTION.md its rows.
"""
import math, pathlib, re, shutil, subprocess, tempfile
from PIL import Image, ImageChops, ImageDraw

ROOT = pathlib.Path(__file__).resolve().parent.parent
DIR = ROOT / "assets" / "app-icon"
ID = "com.gradespace.video"

TOP, BOTTOM = (0x0B, 0x72, 0x85), (0x05, 0x3F, 0x4B)  # the tile, top left to bottom right
WHITE, TINT = (0xFF, 0xFF, 0xFF), (0xB5, 0xEC, 0xF4)
RADIUS = 112  # the tile's corners, of 512
RING_C, RING_R, RING_W, RING_GAP = (257.5, 256.0), 154.0, 64.0, 40.5  # centre, radius, stroke, half the opening in degrees
BAR = (330, 286, 402, 314)  # the ring's bar, a pill
PLAY = [(214, 196), (214, 316), (306, 256)]  # the play triangle, drawn with a round outline
PLAY_W = 20

SVG = f"""<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 512 512">
  <!-- Gradespace Video: the Gradespace ring on the app's teal tile, with a play triangle inside it.
       Written by scripts/gs-icons.py. -->
  <defs>
    <linearGradient id="n" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#0B7285"/>
      <stop offset="1" stop-color="#053F4B"/>
    </linearGradient>
  </defs>
  <rect x="0" y="0" width="512" height="512" rx="112" fill="url(#n)"/>
  <path d="M374.6 156 A154 154 0 1 0 374.6 356" fill="none" stroke="#FFFFFF" stroke-width="64"/>
  <path d="M214 196 V316 L306 256 Z" fill="#B5ECF4" stroke="#B5ECF4" stroke-width="20" stroke-linejoin="round"/>
  <rect x="330" y="286" width="72" height="28" rx="14" fill="#B5ECF4"/>
</svg>
"""


def draw(size: int, margin: float = 0.0) -> Image.Image:
    """The icon `size` pixels square. `margin` is the transparent border as a share of the side
    (Apple's grid puts an 824 px body in a 1024 px icon)."""
    ss = 4 if size >= 256 else 8  # supersampling
    side = size * ss
    scale = side * (1 - 2 * margin) / 512.0
    off = side * margin
    pt = lambda x, y: (off + x * scale, off + y * scale)

    # The tile: a diagonal gradient under a rounded mask.
    ramp = Image.linear_gradient("L").resize((side, side))  # top to bottom
    diagonal = Image.blend(ramp, ramp.rotate(90), 0.5)  # dark to light along the diagonal
    tile = Image.merge("RGB", [diagonal.point(lambda v, a=a, b=b: round(a + (b - a) * v / 255)) for a, b in zip(TOP, BOTTOM)])
    mask = Image.new("L", (side, side), 0)
    ImageDraw.Draw(mask).rounded_rectangle([*pt(0, 0), *pt(512, 512)], radius=RADIUS * scale, fill=255)

    art = Image.new("RGBA", (side, side), (0, 0, 0, 0))
    d = ImageDraw.Draw(art)
    # The ring: everything but the opening on the right, with square ends.
    cx, cy = RING_C
    steps = 720
    angles = [math.radians(RING_GAP + (360 - 2 * RING_GAP) * i / steps) for i in range(steps + 1)]
    outer = [pt(cx + (RING_R + RING_W / 2) * math.cos(a), cy + (RING_R + RING_W / 2) * math.sin(a)) for a in angles]
    inner = [pt(cx + (RING_R - RING_W / 2) * math.cos(a), cy + (RING_R - RING_W / 2) * math.sin(a)) for a in reversed(angles)]
    d.polygon(outer + inner, fill=WHITE)
    # The play triangle, its corners rounded as a round-joined outline rounds them.
    d.polygon([pt(*p) for p in PLAY], fill=TINT)
    r = PLAY_W / 2 * scale
    for (x0, y0), (x1, y1) in zip(PLAY, PLAY[1:] + PLAY[:1]):
        d.line([pt(x0, y0), pt(x1, y1)], fill=TINT, width=round(PLAY_W * scale))
        x, y = pt(x0, y0)
        d.ellipse([x - r, y - r, x + r, y + r], fill=TINT)
    # The bar.
    x0, y0, x1, y1 = BAR
    d.rounded_rectangle([*pt(x0, y0), *pt(x1, y1)], radius=(y1 - y0) / 2 * scale, fill=TINT)

    out = Image.new("RGBA", (side, side), (0, 0, 0, 0))
    out.paste(tile, (0, 0), mask)
    out.alpha_composite(Image.composite(art, Image.new("RGBA", (side, side), (0, 0, 0, 0)), ImageChops.multiply(mask, art.getchannel("A"))))
    return out.resize((size, size), Image.LANCZOS)


def sidecar(path: pathlib.Path, title: str, notes: str) -> None:
    path.with_name(path.name + ".attribution").write_text(
        f"asset:        {path.name}\n"
        f"title:        {title}\n"
        "author:       Gradespace Ltd\n"
        "source:       original work (drawn in code by scripts/gs-icons.py; no third-party material)\n"
        "license:      MIT OR Apache-2.0\n"
        "license-file: assets/app-icon/LICENSE.txt\n"
        "added:        2026-12-22 by Claude (agent) for Gradespace Ltd\n"
        f"notes:        {notes}\n"
    )


def main() -> None:
    made: dict[pathlib.Path, str] = {}

    def keep(path: pathlib.Path, what: str, notes: str) -> None:
        sidecar(path, f"Gradespace Video app icon, {what}", notes)
        made[path] = what

    tile = lambda s: draw(s)
    mac = lambda s: draw(s, margin=100 / 1024)

    (DIR / "filmcraft.svg").write_text(SVG)
    keep(DIR / "filmcraft.svg", "canonical vector", "The Gradespace ring and bar on a teal tile (#0B7285), with a play triangle. 512 viewBox, rx=112.")
    shutil.copy(DIR / "filmcraft.svg", DIR / "filmcraft-small.svg")
    keep(DIR / "filmcraft-small.svg", "vector (the same file as filmcraft.svg)", "Upstream kept a lighter trace under this name; ours is small already.")
    tile(1024).save(DIR / "filmcraft-1024.png")
    keep(DIR / "filmcraft-1024.png", "1024 px render", "Full-bleed tile.")
    mac(512).save(DIR / "filmcraft-macos-512.png")
    keep(DIR / "filmcraft-macos-512.png", "macOS runtime Dock icon (512 px)", "The tile on Apple's icon grid (824 of 1024, transparent margin). Embedded by apps/filmcraft/src/main.rs.")
    for s in (16, 24, 32, 48, 64, 128, 256, 512):
        d = DIR / "hicolor" / f"{s}x{s}" / "apps"
        d.mkdir(parents=True, exist_ok=True)
        tile(s).save(d / f"{ID}.png")
        keep(d / f"{ID}.png", f"Linux hicolor theme {s} px", "Full-bleed tile.")
    scalable = DIR / "hicolor" / "scalable" / "apps" / f"{ID}.svg"
    shutil.copy(DIR / "filmcraft.svg", scalable)
    keep(scalable, "Linux hicolor theme scalable", "The same file as assets/app-icon/filmcraft.svg.")
    tile(256).save(DIR / "filmcraft.ico", sizes=[(s, s) for s in (16, 20, 24, 32, 40, 48, 64, 128, 256)])
    keep(DIR / "filmcraft.ico", "Windows .ico (16-256 px)", "Embedded in filmcraft.exe by apps/filmcraft/build.rs.")
    with tempfile.TemporaryDirectory() as tmp:
        iconset = pathlib.Path(tmp) / "filmcraft.iconset"
        iconset.mkdir()
        for s in (16, 32, 128, 256, 512):
            mac(s).save(iconset / f"icon_{s}x{s}.png")
            mac(s * 2).save(iconset / f"icon_{s}x{s}@2x.png")
        subprocess.run(["iconutil", "-c", "icns", "-o", str(DIR / "filmcraft.icns"), str(iconset)], check=True)
    keep(DIR / "filmcraft.icns", "macOS .icns", "The tile on Apple's icon grid. The bundle's CFBundleIconFile (as GradespaceVideo.icns).")
    favicon = ROOT / "apps" / "filmcraft-web" / "web" / "favicon.png"
    tile(128).save(favicon)
    keep(favicon, "128 px", "The browser build's favicon and loading image.")
    # There is no separate Nightly channel: its files carry the same icon.
    for ours, nightly, what in [
        ("filmcraft-1024.png", "filmcraft-nightly-1024.png", "1024 px render"),
        ("filmcraft-macos-512.png", "filmcraft-nightly-macos-512.png", "macOS runtime Dock icon (512 px)"),
        ("filmcraft.icns", "filmcraft-nightly.icns", "macOS .icns"),
        ("filmcraft.ico", "filmcraft-nightly.ico", "Windows .ico (16-256 px)"),
    ]:
        shutil.copy(DIR / ours, DIR / nightly)
        keep(DIR / nightly, f"{what}, under the Nightly channel's file name", f"A copy of {ours}: this fork ships no Nightly channel.")
    tile(256).save(DIR / "filmcraft-nightly.png")
    keep(DIR / "filmcraft-nightly.png", "256 px, under the Nightly channel's file name", "This fork ships no Nightly channel.")

    # ATTRIBUTION.md: one row for each file, in place of upstream's row for it.
    attribution = ROOT / "ATTRIBUTION.md"
    text = attribution.read_text()
    for path, what in made.items():
        rel = path.relative_to(ROOT).as_posix()
        row = f"| `{rel}` | Gradespace Ltd | Original work: Gradespace Video app icon (ring, bar and play triangle on teal), drawn in code by `scripts/gs-icons.py`; {what} | MIT OR Apache-2.0 (`assets/app-icon/LICENSE.txt`) |"
        text, n = re.subn(r"^\| `" + re.escape(rel) + r"` \|.*$", lambda _m, row=row: row, text, flags=re.M)
        if n != 1:
            raise SystemExit(f"ATTRIBUTION.md has {n} rows for {rel}")
    attribution.write_text(text)
    print("icons written to", DIR)


main()
