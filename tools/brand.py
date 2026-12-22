"""Generate every file of assets/brand/ from the geometry of the "Scepter logo concepts" design
(docs/brand.md): SVGs with all text as outlines, PNG exports (resvg), favicon.ico and the two social
images. Run it again after changing a number here; never edit the outputs by hand.

Needs `cargo install resvg`, and fonttools and Pillow in the venv.

Usage: python tools/brand.py
"""

from __future__ import annotations

import shutil
import subprocess
import sys
from pathlib import Path

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "assets" / "brand"
RUBY, GARNET, EMBER, INK, BONE = "#9B111E", "#C1121F", "#E63946", "#121212", "#F5F1EA"
HEX = "50,6 88.1,28 88.1,72 50,94 11.9,72 11.9,28"  # the gem's outline, in its 100 x 100 space
TABLE = "50,28 69.05,39 69.05,61 50,72 30.95,61 30.95,39"
# Crown facets: (name, outline, gradient from the top left to the bottom right).
CROWN = [
    ("f6", "11.9,28 50,6 50,28 30.95,39", "#FF6170", "#E63946"),
    ("f1", "50,6 88.1,28 69.05,39 50,28", "#F2404F", "#C1121F"),
    ("f5", "11.9,72 11.9,28 30.95,39 30.95,61", "#C8152A", "#9B111E"),
    ("f2", "88.1,28 88.1,72 69.05,61 69.05,39", "#B3101D", "#82101A"),
    ("f3", "88.1,72 50,94 50,72 69.05,61", "#8E0F1B", "#5C0A12"),
    ("f4", "50,94 11.9,72 30.95,61 50,72", "#6E0B15", "#43060C"),
]
LIGHT_CUTS = ["11.9,28 50,28 30.95,39", "50,6 69.05,39 50,28", "11.9,72 30.95,39 30.95,61"]
DARK_CUTS = ["88.1,28 69.05,61 69.05,39", "88.1,72 50,72 69.05,61", "50,94 30.95,61 50,72"]
# The six flat facets around (50, 22), for the app icon and the decoration.
FACETS = [
    "50,6 63.86,14 50,22",
    "63.86,14 63.86,30 50,22",
    "63.86,30 50,38 50,22",
    "50,38 36.14,30 50,22",
    "36.14,30 36.14,14 50,22",
    "36.14,14 50,6 50,22",
]
FLAT = [EMBER, GARNET, RUBY, "#7A0D17", RUBY, GARNET]
BONES = [BONE, "#E2D6C8", "#D4C6B4", "#C4B4A0", "#D4C6B4", "#E2D6C8"]


def poly(points: str, fill: str, extra: str = "") -> str:
    return f'<polygon points="{points}" fill="{fill}"{extra}/>'


def defs(glow: bool) -> str:
    def linear(name: str, a: str, b: str) -> str:
        return (
            f'<linearGradient id="{name}" x1="0" y1="0" x2="1" y2="1"><stop offset="0" '
            f'stop-color="{a}"/><stop offset="1" stop-color="{b}"/></linearGradient>'
        )

    out = [linear(n, a, b) for n, _, a, b in CROWN]
    out.append(
        '<radialGradient id="tb" cx="0.36" cy="0.3" r="0.85">'
        '<stop offset="0" stop-color="#FF9AA4"/>'
        '<stop offset="0.45" stop-color="#E63946"/><stop offset="1" stop-color="#A50F1C"/>'
        "</radialGradient>"
        '<linearGradient id="hl" x1="0" y1="0" x2="1" y2="0.6"><stop offset="0" '
        'stop-color="#FFFFFF" stop-opacity="0.75"/>'
        '<stop offset="1" stop-color="#FFFFFF" stop-opacity="0"/>'
        "</linearGradient>"
        '<filter id="soft" x="-20%" y="-20%" width="140%" height="140%">'
        '<feGaussianBlur stdDeviation="0.9"/></filter>'
    )
    if glow:
        out.append(
            '<filter id="gl" x="-60%" y="-60%" width="220%" height="220%">'
            '<feGaussianBlur stdDeviation="7"/></filter>'
        )
    return f"<defs>{''.join(out)}</defs>"


def gem(cx: float, cy: float, scale: float, glow: bool) -> str:
    """The polished ruby, its centre at (cx, cy). `scale` maps the 100-unit gem space."""
    parts = [f'<g transform="translate({cx:g} {cy:g}) scale({scale:.5g}) translate(-50 -50)">']
    if glow:
        parts.append(poly(HEX, EMBER, ' opacity="0.5" filter="url(#gl)"'))
    parts += [poly(p, f"url(#{n})") for n, p, _, _ in CROWN]
    parts.append(poly(TABLE, "url(#tb)"))
    parts += [poly(p, "#FFFFFF", ' fill-opacity="0.10"') for p in LIGHT_CUTS]
    parts += [poly(p, "#000000", ' fill-opacity="0.14"') for p in DARK_CUTS]
    parts.append(poly("14,30 48,9.5 50,15 20,33", "url(#hl)", ' filter="url(#soft)"'))
    parts.append(
        '<ellipse cx="42" cy="38" rx="7" ry="2.6" transform="rotate(-30 42 38)" fill="#FFFFFF" '
        'opacity="0.55" filter="url(#soft)"/>'
        '<polyline points="11.9,28 50,6 88.1,28" fill="none" stroke="#FFFFFF" '
        'stroke-opacity="0.35" stroke-width="1"/>'
    )
    parts.append(poly(HEX, "none", ' stroke="#FFC2C8" stroke-opacity="0.3" stroke-width="0.7"'))
    parts.append(poly(TABLE, "none", ' stroke="#FFD5D9" stroke-opacity="0.4" stroke-width="0.7"'))
    return "".join(parts) + "</g>"


def shaft(fill: str, extra: str = "") -> str:
    return (
        f'<rect x="40" y="41" width="20" height="5" rx="2.5" fill="{fill}"{extra}/>'
        + poly("45.5,49 54.5,49 52.5,94 47.5,94", fill, extra)
        + f'<rect x="43" y="74" width="14" height="4" rx="2" fill="{fill}"{extra}/>'
    )


def mark(dark: bool) -> str:
    """The royal mark in its 100 x 100 box."""
    return gem(50, 22, 0.3636, dark) + shaft(BONE if dark else INK)


def small_mark(size: int, dark: bool = False) -> str:
    """40 px and under: a flat hexagon, a thicker shaft, no ring; less and less detail."""
    fill = BONE if dark else INK
    if size <= 18:
        return poly("50,3 65.59,12 65.59,30 50,39 34.41,30 34.41,12", GARNET) + poly(
            "42,46 58,46 55,98 45,98", fill
        )
    hexagon = poly("50,4 64.72,12.5 64.72,29.5 50,38 35.28,29.5 35.28,12.5", GARNET)
    if size < 40:
        return hexagon + poly("44,46 56,46 54,96 46,96", fill)
    return (
        hexagon
        + poly("35.28,12.5 50,4 64.72,12.5 50,21", EMBER)
        + f'<rect x="40" y="41" width="20" height="6" rx="3" fill="{fill}"/>'
        + poly("44.5,49 55.5,49 53,94 47,94", fill)
    )


class Font:
    """Text as outlines of one instance of a variable font."""

    def __init__(self, file: str, **axes: float) -> None:
        self.font = instancer.instantiateVariableFont(
            TTFont(OUT / "fonts" / file), axes, inplace=True
        )
        self.em = self.font["head"].unitsPerEm
        self.glyphs, self.cmap = self.font.getGlyphSet(), self.font.getBestCmap()
        self.cap = self.font["OS/2"].sCapHeight / self.em

    def text(self, s: str, x: float, y: float, size: float, spacing: float = 0.0) -> str:
        """The path of `s` with its baseline at y, starting at x."""
        k, pen = (
            size / self.em,
            SVGPathPen(self.glyphs, lambda v: f"{v:.2f}".rstrip("0").rstrip(".")),
        )
        for ch in s:
            name = self.cmap[ord(ch)]
            self.glyphs[name].draw(TransformPen(pen, (k, 0, 0, -k, x, y)))
            x += self.glyphs[name].width * k + spacing * size
        return pen.getCommands()

    def width(self, s: str, size: float, spacing: float = 0.0) -> float:
        k = size / self.em
        total = sum(self.glyphs[self.cmap[ord(c)]].width * k + spacing * size for c in s)
        return total - spacing * size


def wordmark(f: Font, x: float, base: float, size: float, fill: str, ruby: bool, glow: bool) -> str:
    """SCEPTER with its baseline at `base`; the ruby sits centred above the T."""
    spacing = 0.04
    out = f'<path d="{f.text("SCEPTER", x, base, size, spacing)}" fill="{fill}"/>'
    if ruby:
        before = f.width("SCEP", size, spacing) + spacing * size
        middle = x + before + f.width("T", size) / 2
        cap = f.cap * size
        height = 0.6 * cap  # the design's 17 px gem on 34 px text; its hexagon is 88% of the box
        out += gem(middle, base - cap - 0.15 * cap - height / 2, height / 88, glow)
    return out


def svg(w: float, h: float, body: str, label: str, glow: bool = False, gems: bool = True) -> str:
    over = ' overflow="visible"' if gems else ""
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w:g} {h:g}" width="{w:g}" '
        f'height="{h:g}"{over} role="img" aria-label="{label}">'
        f"{defs(glow) if gems else ''}{body}</svg>\n"
    )


def app_icon() -> str:
    gem_ = "".join(poly(p, c) for p, c in zip(FACETS, BONES, strict=True))
    k = 92 / 130  # the mark's share of the square in the design
    return (
        f'<rect width="100" height="100" rx="23" fill="{RUBY}"/>'
        f'<g transform="translate({50 - 50 * k:g} {50 - 50 * k:g}) scale({k:.5g})">'
        f"{gem_}{shaft(BONE)}</g>"
    )


def social(title: Font, body: Font) -> str:
    w, h = 1280, 640
    centre = w / 2
    out = [f'<rect width="{w}" height="{h}" fill="{INK}"/>']
    out.append(f'<g transform="translate({centre - 70:g} 100) scale(1.4)">{mark(True)}</g>')
    size = 64
    word = title.width("SCEPTER", size, 0.04)
    out.append(wordmark(title, centre - word / 2, 344, size, BONE, True, True))
    tag = "A compiled language with Python syntax, built to run AI fast on small machines."
    lines = [tag] if body.width(tag, 26) <= 1100 else tag.split(", ", 1)
    for i, line in enumerate(lines):
        x = centre - body.width(line, 26) / 2
        out.append(f'<path d="{body.text(line, x, 412 + 36 * i, 26)}" fill="#E9E2D7"/>')
    a, b = "Open source · Apache 2.0 · ", "github.com/aaronmcgeo/Scepter"
    x = centre - body.width(a + b, 18) / 2
    out.append(f'<path d="{body.text(a, x, 472, 18)}" fill="#BDB5AA"/>')
    x += body.width(a, 18)
    out.append(f'<path d="{body.text(b, x, 472, 18)}" fill="{EMBER}"/>')
    return svg(w, h, "".join(out), "Scepter", glow=True)


def banner(title: Font, body: Font) -> str:
    w, h, left = 1584, 396, 640
    out = [f'<rect width="{w}" height="{h}" fill="{INK}"/>']
    faint = "".join(poly(p, c, ' fill-opacity="0.3"') for p, c in zip(FACETS, FLAT, strict=True))
    faint += poly("45.5,49 54.5,49 52.5,94 47.5,94", BONE, ' fill-opacity="0.06"')
    faint += (
        f'<rect x="40" y="41" width="20" height="5" rx="2.5" fill="{BONE}" fill-opacity="0.06"/>'
    )
    out.append(f'<g transform="translate(150 -40) scale(4.2)">{faint}</g>')
    out.append(f'<g transform="translate({left} 106) scale(0.76)">{mark(True)}</g>')
    out.append(wordmark(title, left + 94, 163, 52, BONE, True, True))
    tag = "A compiled language with Python syntax, built to run AI fast on small machines."
    out.append(f'<path d="{body.text(tag, left, 226, 21.5)}" fill="#E9E2D7"/>')
    x = float(left)
    labels = ["Python syntax", "Native speed", "AI-first", "Open source", "Building in public"]
    for label in labels:
        lw = body.width(label, 15) + 28
        style = f'fill="{RUBY}"' if label == labels[-1] else 'fill="none" stroke="#4A2A2D"'
        out.append(f'<rect x="{x:g}" y="256.5" width="{lw:.1f}" height="33" rx="16.5" {style}/>')
        out.append(f'<path d="{body.text(label, x + 14, 278.5, 15)}" fill="{BONE}"/>')
        x += lw + 10
    return svg(w, h, "".join(out), "Scepter banner", glow=True)


def render(source: Path, target: Path, width: int, height: int | None = None) -> None:
    cmd = ["resvg", "--width", str(width), str(source), str(target)]
    if height is not None:
        cmd[1:1] = ["--height", str(height)]
    subprocess.run(cmd, check=True)
    with Image.open(target) as im:
        want = (width, height or im.size[1])
        if im.size != want:
            sys.exit(f"brand: {target.name} is {im.size}, expected {want}")


def main() -> int:
    if shutil.which("resvg") is None:
        sys.exit("brand: resvg is missing (cargo install resvg)")
    title = Font("SpaceGrotesk.ttf", wght=700)
    body = Font("Inter.ttf", wght=400, opsz=18)
    files: dict[str, str] = {
        "scepter-mark.svg": svg(100, 100, mark(False), "Scepter"),
        "scepter-mark-dark.svg": svg(100, 100, mark(True), "Scepter", glow=True),
        "scepter-mark-small.svg": svg(100, 100, small_mark(40), "Scepter", gems=False),
        "scepter-app-icon.svg": svg(100, 100, app_icon(), "Scepter", gems=False),
    }
    size, pad = 100.0, 12.0
    cap = title.cap * size
    word = title.width("SCEPTER", size, 0.04)
    crown = 0.75 * cap  # the ruby and its gap, above the letters
    for name, dark in (("", False), ("-dark", True)):
        fill = BONE if dark else INK
        body_ = wordmark(title, pad, pad + crown + cap, size, fill, True, dark)
        files[f"scepter-wordmark{name}.svg"] = svg(
            word + 2 * pad, crown + cap + 2 * pad, body_, "Scepter", glow=dark
        )
        # Horizontal: the design's 76 px mark, 18 px gap and 52 px text, scaled to 100 px text.
        m, gap = 146.0, 34.0
        base = pad + m / 2 + cap / 2 + 4
        body_ = f'<g transform="translate({pad:g} {pad:g}) scale({m / 100:g})">{mark(dark)}</g>'
        body_ += wordmark(title, pad + m + gap, base, size, fill, True, dark)
        files[f"scepter-lockup-horizontal{name}.svg"] = svg(
            m + gap + word + 2 * pad, m + 2 * pad, body_, "Scepter", glow=dark
        )
        # Stacked: the design's 140 px mark over 64 px text; no ruby on the T under the mark.
        m, gap = 219.0, 34.0
        w = max(word, m) + 2 * pad
        body_ = f'<g transform="translate({w / 2 - m / 2:g} {pad:g}) scale({m / 100:g})">'
        body_ += f"{mark(dark)}</g>"
        body_ += wordmark(title, w / 2 - word / 2, pad + m + gap + cap, size, fill, False, dark)
        files[f"scepter-lockup-stacked{name}.svg"] = svg(
            w, m + gap + cap + 2 * pad, body_, "Scepter", glow=dark
        )
    for name, text in files.items():
        (OUT / name).write_text(text, encoding="utf-8", newline="\n")
    # Marks as PNG: the small variants up to 40 px, the polished gem from 48 px.
    png = OUT / "png"
    png.mkdir(exist_ok=True)
    (OUT / "social").mkdir(exist_ok=True)
    tmp = png / "_tmp.svg"
    for px in (16, 32, 48, 180, 192, 512, 1024):
        for name, dark in (("", False), ("-dark", True)):
            if px <= 40:
                tmp.write_text(svg(100, 100, small_mark(px, dark), "Scepter", gems=False), "utf-8")
                source = tmp
            else:
                source = OUT / f"scepter-mark{name}.svg"
            render(source, png / f"scepter-mark{name}-{px}.png", px, px)
        render(OUT / "scepter-app-icon.svg", png / f"scepter-app-icon-{px}.png", px, px)
    tmp.unlink()
    for name in files:
        if "wordmark" in name or "lockup" in name:
            render(OUT / name, png / name.replace(".svg", "-1024.png"), 1024)
    icons = [Image.open(png / f"scepter-mark-{px}.png") for px in (16, 32, 48)]
    icons[2].save(
        OUT / "favicon.ico", append_images=icons[:2], sizes=[(16, 16), (32, 32), (48, 48)]
    )
    for name, text, w, h in (
        ("github-social-preview", social(title, body), 1280, 640),
        ("linkedin-banner", banner(title, body), 1584, 396),
    ):
        source = OUT / "social" / f"{name}.svg"
        source.write_text(text, encoding="utf-8", newline="\n")
        render(source, OUT / "social" / f"{name}.png", w, h)
    print(f"brand: wrote {len(files)} SVGs, the PNG exports, favicon.ico and 2 social images")
    return 0


if __name__ == "__main__":
    sys.exit(main())
