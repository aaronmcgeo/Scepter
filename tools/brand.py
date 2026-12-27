"""Make every file of assets/brand/ from the approved design in .private/ (docs/brand.md).

The logos are never drawn here. Each `<svg>` is cut out of the design's HTML as it is; what is added
around it (a tile, a page, the name) is measured in the same HTML, shown by Chrome. At the end every
file is compared with the design, pixel by pixel: assets/brand/source/MAPPING.md and compare/.

The design is not in the repository, so this runs on Aaron's machine only. Needs Chrome,
`cargo install resvg`, and Playwright, fonttools, NumPy and Pillow in the venv.

Usage: python tools/brand.py
"""

from __future__ import annotations

import io
import re
import shutil
import subprocess
import sys
from collections.abc import Mapping
from dataclasses import dataclass
from html.parser import HTMLParser
from pathlib import Path

import numpy as np
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer
from PIL import Image
from playwright.sync_api import Page, Route, sync_playwright

ROOT = Path(__file__).resolve().parent.parent
DESIGN = ROOT / ".private" / "brand-dec23"
OUT = ROOT / "assets" / "brand"
SOURCE = OUT / "source"
FONTS = OUT / "fonts"
EXTENSION = ROOT / "editors" / "vscode" / "images"
SIZES = (16, 32, 48, 180, 192, 512, 1024)
INK, BONE, CARD = "#121212", "#F5F1EA", "#F1EAE0"  # CARD: the light background in the design
HOST = "http://brand.local/"

# Every logo of the design that is used: (file, label, which one with that label) and its name here.
LOGOS = {
    ("Main", "Royal mark on ink", 0): "royal-mark-on-ink",
    ("Main", "Royal mark on bone", 0): "royal-mark-on-bone",
    ("Main", "Royal mark app icon", 0): "royal-app-icon",
    ("Main", "Royal mark at 40 pixels", 0): "royal-mark-40",
    ("Main", "Royal mark at 28 pixels", 0): "royal-mark-28",
    ("Main", "Royal mark at 18 pixels", 0): "royal-mark-18",
    ("Ruby", "Ruby mark on ink", 0): "ruby-on-ink",
    ("Ruby", "Ruby mark on bone", 0): "ruby-on-bone",
    ("Ruby", "Ruby mark app icon", 0): "ruby-app-icon",
    ("Ruby", "Ruby mark at 40 pixels", 0): "ruby-40",
    ("Ruby", "Ruby mark at 28 pixels", 0): "ruby-28",
    ("Ruby", "Ruby mark at 18 pixels", 0): "ruby-18",
    ("Lockups", "Royal mark", 0): "lockup-horizontal-dark",
    ("Lockups", "Royal mark", 1): "lockup-horizontal-light",
    ("Lockups", "Royal mark", 2): "lockup-stacked-dark",
    ("Lockups", "Royal mark", 3): "lockup-stacked-light",
    ("SocialPreview", "Scepter mark", 0): "social-preview-mark",
    ("LinkedInBanner", "", 0): "linkedin-banner-background",
    ("LinkedInBanner", "Scepter mark", 0): "linkedin-banner-mark",
}
XMLNS = '<svg xmlns="http://www.w3.org/2000/svg"'


MAPPING = """\
# Where the logos come from

Written by `python tools/brand.py`. The design is "Scepter logo concepts", revision of
23 December 2026.

## Logos

Each file here is an `<svg>` element of the design, character for character. Only `xmlns` was added,
which a file of its own needs.

| Design | Label | File |
| --- | --- | --- |
{logos}

## Compared with the design

The design shown by Chrome and the shipped file shown by `resvg`, both four times as large, on the
same background. Colour values go from 0 to 255. Chrome puts every element on a whole pixel, so a
picture may be moved by one pixel (a quarter of a pixel of the design) before comparing. The name is
text in the design and outlines here, and Chrome smooths the edges of the two differently. No pixel
that is not on an edge differs by more than 32. Pictures: `compare/`, the design on the left.

| File | Largest difference | Pixels that differ by more than 32 | Not on an edge | Moved by |
| --- | --- | --- | --- | --- |
{compared}

`social/github-social-preview.png` and `social/linkedin-banner.png` are the artboards themselves,
photographed by Chrome in their own size.
"""


# ---- cutting the logos out ----


class Finder(HTMLParser):
    """Where every <svg> element starts and ends in the text of a file."""

    def __init__(self, text: str) -> None:
        super().__init__(convert_charrefs=False)
        self.lines = [0]
        for line in text.splitlines(keepends=True):
            self.lines.append(self.lines[-1] + len(line))
        self.found: list[tuple[str, int, int]] = []
        self.open: tuple[str, int] | None = None
        self.feed(text)

    def place(self) -> int:
        line, column = self.getpos()
        return self.lines[line - 1] + column

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        if tag == "svg":
            self.open = (dict(attrs).get("aria-label") or "", self.place())

    def handle_endtag(self, tag: str) -> None:
        if tag == "svg" and self.open is not None:
            self.found.append((*self.open, self.place() + len("</svg>")))
            self.open = None


def cut_out() -> dict[str, str]:
    logos: dict[str, str] = {}
    for (file, label, nth), name in LOGOS.items():
        text = (DESIGN / f"{file}.dc.html").read_text(encoding="utf-8")
        _, start, end = [f for f in Finder(text).found if f[0] == label][nth]
        logos[name] = text[start:end]
        assert logos[name].startswith("<svg ") and logos[name].endswith("</svg>")
    return logos


def standalone(svg: str) -> str:
    """The element as a file of its own: only the namespace is added."""
    return svg.replace("<svg", XMLNS, 1) + "\n"


def placed(svg: str, x: float, y: float, size: float) -> str:
    """The element inside another picture: only its place and size are set."""
    head, rest = svg.split(">", 1)
    head = re.sub(r' width="[^"]*" height="[^"]*"', "", head)
    return f'{head} x="{x:g}" y="{y:g}" width="{size:g}" height="{size:g}">{rest}'


def picture(box: tuple[float, float, float, float], content: str, scale: float = 1) -> str:
    x, y, w, h = (round(v, 3) for v in box)
    size = f'width="{w * scale:g}" height="{h * scale:g}" role="img" aria-label="Scepter"'
    return f'{XMLNS} viewBox="{x:g} {y:g} {w:g} {h:g}" {size}>{content}</svg>\n'


# ---- the design, shown by Chrome ----


def font_bytes(name: str, pin: dict[str, float]) -> bytes:
    """Google Fonts leaves axes that a page does not ask for at their default."""
    font = instancer.instantiateVariableFont(TTFont(FONTS / f"{name}.ttf"), pin)
    out = io.BytesIO()
    font.save(out)
    return out.getvalue()


def serve(page: Page) -> None:
    """The files of the design, unchanged, with the fonts of the repository instead of the web."""
    inter = font_bytes("Inter", {"opsz": 14})
    grotesk = (FONTS / "SpaceGrotesk.ttf").read_bytes()
    css = "".join(
        f"@font-face{{font-family:'{family}';font-weight:{weights};src:url({HOST}{file})}}"
        for family, weights, file in (
            ("Inter", "100 900", "inter.ttf"),
            ("Space Grotesk", "300 700", "grotesk.ttf"),
        )
    )

    def answer(route: Route) -> None:
        url = route.request.url
        if url.startswith("https://fonts.googleapis.com/"):
            route.fulfill(content_type="text/css", body=css)
        elif url.endswith("inter.ttf") or url.endswith("grotesk.ttf"):
            route.fulfill(content_type="font/ttf", body=inter if "inter" in url else grotesk)
        elif url.endswith(".dc.html"):
            route.fulfill(content_type="text/html", body=(DESIGN / url[len(HOST) :]).read_bytes())
        else:  # support.js only draws the frame of the design tool
            route.fulfill(content_type="text/javascript", body="")

    page.route("**/*", answer)


def show(page: Page, file: str) -> None:
    page.goto(f"{HOST}{file}.dc.html")
    page.evaluate("document.fonts.ready")
    used = page.evaluate(
        "[...document.fonts].filter(f => f.status === 'loaded').map(f => f.family)"
    )
    assert any("Space Grotesk" in f for f in used), used


def shot(page: Page, box: Mapping[str, float]) -> Image.Image:
    """Part of the page, cut at the nearest pixel (Chrome's own `clip` rounds to CSS pixels)."""
    whole = Image.open(io.BytesIO(page.screenshot(animations="disabled"))).convert("RGB")
    zoom = page.evaluate("devicePixelRatio")
    x, y, w, h = (round(box[k] * zoom) for k in ("x", "y", "width", "height"))
    return whole.crop((x, y, x + w, y + h))


@dataclass
class Card:
    """A lockup as Chrome lays it out, in CSS pixels of the page."""

    svg: dict[str, float]
    letters: list[tuple[str, float]]  # with their left edges
    baseline: float
    font_size: float
    color: str
    box: dict[str, float]


MEASURE = """svg => {
  const rect = e => { const r = e.getBoundingClientRect();
                      return {x: r.x, y: r.y, width: r.width, height: r.height}; };
  const p = svg.parentElement.querySelector('p'), text = p.firstChild, letters = [];
  for (let i = 0; i < text.length; i++) {
    const r = document.createRange(); r.setStart(text, i); r.setEnd(text, i + 1);
    letters.push([text.data[i], r.getBoundingClientRect().x]);
  }
  const style = getComputedStyle(p), mark = document.createElement('span');
  mark.style.cssText = 'display:inline-block;width:0;height:0';
  p.insertBefore(mark, text);
  const baseline = mark.getBoundingClientRect().bottom;
  mark.remove();
  return {svg: rect(svg), letters, baseline, font_size: parseFloat(style.fontSize),
          color: style.color, box: rect(svg.parentElement)};
}"""


def outlines(font: TTFont, card: Card) -> str:
    """The letters where Chrome puts them, as paths."""
    scale = card.font_size / font["head"].unitsPerEm
    glyphs, names = font.getGlyphSet(), font.getBestCmap()
    pen = SVGPathPen(glyphs, ntos=lambda v: f"{v:.3f}".rstrip("0").rstrip("."))
    for letter, x in card.letters:
        glyphs[names[ord(letter)]].draw(TransformPen(pen, (scale, 0, 0, -scale, x, card.baseline)))
    r, g, b = (int(v) for v in re.findall(r"\d+", card.color)[:3])
    return f'<path d="{pen.getCommands()}" fill="#{r:02X}{g:02X}{b:02X}"/>'


# ---- pictures from files ----


def render(svg: Path, png: Path, width: int, background: str | None = None) -> Image.Image:
    cmd = ["resvg", "-w", str(width), str(svg), str(png)]
    if background:
        cmd[1:1] = ["--background", background]
    subprocess.run(cmd, check=True)
    return Image.open(png).convert("RGB" if background else "RGBA")


def edges(a: np.ndarray) -> np.ndarray:
    """The pixels with another colour next to them."""
    around = [np.roll(a, m, (0, 1)) for m in ((-1, 0), (1, 0), (0, -1), (0, 1))]
    return np.max([np.abs(a - other).max(axis=2) for other in around], axis=0) > 16


@dataclass
class Difference:
    most: int  # the largest one of a colour value
    share: float  # of the pixels: those that differ by more than 32
    inside: int  # such pixels that are not on an edge of the design
    move: tuple[int, int]

    def row(self, name: str) -> str:
        x, y = self.move
        return f"| {name} | {self.most} | {self.share:.3%} | {self.inside} | {x}, {y} |"


def difference(design: Image.Image, shipped: Image.Image) -> Difference:
    """After moving the picture by at most one pixel: Chrome puts each element on a whole pixel."""
    a, b = (np.asarray(i.convert("RGB"), int) for i in (design, shipped))
    assert a.shape == b.shape, (a.shape, b.shape)
    flat, results = ~edges(a), []
    for move in sorted(((x, y) for x in (-1, 0, 1) for y in (-1, 0, 1)), key=lambda m: m != (0, 0)):
        d = np.abs(a - np.roll(b, move, (1, 0))).max(axis=2)
        d[:2], d[-2:], d[:, :2], d[:, -2:] = 0, 0, 0, 0  # what was rolled in
        far = d > 32
        results.append(Difference(int(d.max()), float(far.mean()), int((far & flat).sum()), move))
    return min(results, key=lambda r: (r.share, r.most))


def side_by_side(name: str, design: Image.Image, shipped: Image.Image) -> None:
    gap = 12
    both = Image.new("RGB", (design.width * 2 + gap, design.height), "#808080")
    both.paste(design, (0, 0))
    both.paste(shipped, (design.width + gap, 0))
    both.save(SOURCE / "compare" / f"{name}.png", optimize=True)


# ---- the icon of .scep files ----

PAGE = "M22,3 H61 L83,25 V93 Q83,97 79,97 H22 Q18,97 18,93 V7 Q18,3 22,3 Z"
FOLD = "M61,3 V21 Q61,25 65,25 H83"


def file_icon(ruby: str, paper: str, line: str, width: float, box: tuple[float, ...]) -> str:
    """The ruby of the design on a page. The page is the only thing that is drawn here."""
    stroke = f'stroke="{line}" stroke-width="{width:g}" stroke-linejoin="round"'
    page = f'<path d="{PAGE}" fill="{paper}" {stroke}/><path d="{FOLD}" fill="none" {stroke}/>'
    return picture((0, 0, 100, 100), page + placed(ruby, *box))


def main() -> int:
    if not DESIGN.is_dir():
        sys.exit(f"error: the design is not there: {DESIGN}")
    for old in (OUT / "png", OUT / "social", SOURCE):
        shutil.rmtree(old, ignore_errors=True)
    for old in OUT.glob("*.*"):
        old.unlink()
    for folder in (OUT / "png", OUT / "social", SOURCE / "compare"):
        folder.mkdir(parents=True)
    work = ROOT / "target" / "scepter" / "brand"
    work.mkdir(parents=True, exist_ok=True)

    logos = cut_out()
    for name, svg in logos.items():
        (SOURCE / f"{name}.svg").write_text(standalone(svg), encoding="utf-8", newline="\n")

    files: dict[str, str] = {
        "scepter-mark-40": standalone(logos["royal-mark-40"]),
        "scepter-mark-28": standalone(logos["royal-mark-28"]),
        "scepter-mark-18": standalone(logos["royal-mark-18"]),
        # The glow needs room around the 100 x 100 of the logo.
        "scepter-mark-dark": picture(
            (-10, -10, 120, 120), placed(logos["royal-mark-on-ink"], 0, 0, 100)
        ),
        "scepter-mark": picture(
            (-10, -10, 120, 120), placed(logos["royal-mark-on-bone"], 0, 0, 100)
        ),
        "scepter-ruby-dark": picture((-25, -25, 150, 150), placed(logos["ruby-on-ink"], 0, 0, 100)),
        "scepter-ruby": picture((-25, -25, 150, 150), placed(logos["ruby-on-bone"], 0, 0, 100)),
        # On the light page of the design's own card; on a dark one the ruby keeps its glow.
        "scep-file": file_icon(logos["ruby-on-bone"], "#FFFFFF", "#5C5650", 2, (25, 33, 50)),
        "scep-file-dark": file_icon(logos["ruby-on-ink"], INK, "#BDB5AA", 2, (25, 33, 50)),
        "scep-file-48": file_icon(logos["ruby-40"], "#FFFFFF", "#5C5650", 4, (24, 32, 52)),
        "scep-file-32": file_icon(logos["ruby-28"], "#FFFFFF", "#5C5650", 5, (24, 32, 52)),
        "scep-file-16": file_icon(logos["ruby-18"], "#FFFFFF", "#5C5650", 7, (23, 30, 55)),
        "scep-file-16-dark": file_icon(logos["ruby-18"], "none", "#BDB5AA", 7, (23, 30, 55)),
    }
    # The tile of the app icon, as the design's CSS says: 130 px, radius 30, a line of 1 px inside.
    main_page = (DESIGN / "Main.dc.html").read_text(encoding="utf-8")
    tile = (
        "width: 130px; height: 130px; border-radius: 30px; background: #121212; "
        "box-shadow: inset 0 0 0 1px rgba(230,57,70,0.35); display: flex; align-items: center; "
        "justify-content: center"
    )
    assert tile in main_page
    files["scepter-app-icon"] = picture(
        (0, 0, 130, 130),
        f'<rect width="130" height="130" rx="30" fill="{INK}"/><rect x="0.5" y="0.5" width="129" '
        'height="129" rx="29.5" fill="none" stroke="#E63946" stroke-opacity="0.35"/>'
        + placed(logos["royal-app-icon"], 19, 19, 92),
    )

    rows: list[str] = []
    grotesk = instancer.instantiateVariableFont(TTFont(FONTS / "SpaceGrotesk.ttf"), {"wght": 700})
    with sync_playwright() as p:
        # A real scale of 4: with an emulated one, Chrome moves every logo to a whole CSS pixel.
        args = ["--disable-lcd-text", "--force-device-scale-factor=4", "--window-size=1600,900"]
        browser = p.chromium.launch(channel="chrome", args=args)
        page = browser.new_page(no_viewport=True)
        serve(page)

        def compare(name: str, design: Image.Image, background: str, split: int = 0) -> None:
            """`split`: where the name begins in a lockup, for a row of its own."""
            shipped = render(OUT / f"{name}.svg", work / f"{name}.png", design.width, background)
            side_by_side(name, design, shipped)
            w, h = design.size
            parts = {"": (0, 0, w, h)}
            if split:
                wide = w > 2 * h
                parts = {
                    ", the mark": (0, 0, split, h) if wide else (0, 0, w, split),
                    ", the name": (split, 0, w, h) if wide else (0, split, w, h),
                }
            for part, area in parts.items():
                found = difference(design.crop(area), shipped.crop(area))
                assert found.inside == 0, (name, part, found)
                rows.append(found.row(f"`{name}.svg`{part}"))
                print(rows[-1])

        # Lockups: the mark as it is, the name as outlines.
        show(page, "Lockups")
        boxes: dict[str, dict[str, float]] = {}
        splits: dict[str, int] = {}  # in the gap between mark and name, in pixels of the picture
        order = ("horizontal-dark", "horizontal", "stacked-dark", "stacked")
        cut = ("horizontal-dark", "horizontal-light", "stacked-dark", "stacked-light")
        for i, (name, source) in enumerate(zip(order, cut, strict=True)):
            card = Card(**page.locator("svg").nth(i).evaluate(MEASURE))
            # Chrome paints logos and lines of text on whole pixels, here quarters of a CSS pixel.
            card.svg["x"], card.svg["y"] = (round(card.svg[k] * 4) / 4 for k in ("x", "y"))
            card.baseline = round(card.baseline * 4) / 4
            right = card.letters[-1][1] + grotesk["hmtx"]["R"][0] * card.font_size / 1000
            left = min(card.svg["x"], card.letters[0][1])
            right = max(card.svg["x"] + card.svg["width"], right)
            bottom = max(card.svg["y"] + card.svg["height"], card.baseline)
            # Whole pixels, so that both renderings share one grid.
            x, y = int(left) - 8, int(card.svg["y"]) - 8
            box = (x, y, int(right) + 9 - x, int(bottom) + 9 - y)
            mark = placed(
                logos[f"lockup-{source}"], card.svg["x"], card.svg["y"], card.svg["width"]
            )
            files[f"scepter-lockup-{name}"] = picture(box, mark + outlines(grotesk, card), 4)
            end = card.svg["x"] + card.svg["width"] - x, card.svg["y"] + card.svg["height"] - y
            splits[name] = round((end[0] + 6 if "horizontal" in name else end[1] + 6) * 4)
            boxes[name] = dict(zip(("x", "y", "width", "height"), map(float, box), strict=True))

        for name, svg in files.items():
            (OUT / f"{name}.svg").write_text(svg, encoding="utf-8", newline="\n")
        for name, box in boxes.items():
            compare(
                f"scepter-lockup-{name}",
                shot(page, box),
                INK if "dark" in name else CARD,
                splits[name],
            )

        # The single logos, on the background they have in the design.
        single = {
            "Main": ["scepter-mark-dark", "scepter-mark", "scepter-app-icon"],
            "Ruby": ["scepter-ruby-dark", "scepter-ruby"],
        }
        for file, names in single.items():
            show(page, file)
            page.add_style_tag(content="p { visibility: hidden }")  # the captions below the logos
            for i, name in enumerate(names):
                svg = page.locator("svg").nth(i)
                box = svg.bounding_box()
                assert box is not None
                room = {"scepter-app-icon": 19 / 92, "scepter-mark": 0.1, "scepter-mark-dark": 0.1}
                more = room.get(name, 0.25) * box["width"]
                box = {
                    "x": box["x"] - more,
                    "y": box["y"] - more,
                    "width": box["width"] + 2 * more,
                    "height": box["height"] + 2 * more,
                }
                compare(name, shot(page, box), INK if "dark" in name else CARD)
            for i, size in enumerate((40, 28, 18), 3):
                if file == "Main":
                    box = page.locator("svg").nth(i).bounding_box()
                    assert box is not None
                    compare(f"scepter-mark-{size}", shot(page, box), CARD)

        browser.close()

        # The two social pictures are the design itself, at its own size.
        browser = p.chromium.launch(channel="chrome", args=["--disable-lcd-text"])
        page = browser.new_page(viewport={"width": 1600, "height": 700}, device_scale_factor=1)
        serve(page)
        for file, name, w, h in (
            ("SocialPreview", "github-social-preview", 1280, 640),
            ("LinkedInBanner", "linkedin-banner", 1584, 396),
        ):
            show(page, file)
            box = page.locator("x-dc > div").bounding_box()
            assert box is not None and (box["width"], box["height"]) == (w, h), box
            shot(page, box).save(OUT / "social" / f"{name}.png", optimize=True)
        browser.close()

    # PNG files. The small sizes come from the small drawings of the design.
    small = {16: "-18", 32: "-28", 48: "-40"}
    for size in SIZES:
        for name in ("scepter-app-icon", "scepter-mark", "scepter-mark-dark"):
            if name == "scepter-mark-dark" and size in small:
                continue  # the design has no small drawings for dark backgrounds
            svg = name + (small.get(size, "") if name == "scepter-mark" else "")
            render(OUT / f"{svg}.svg", OUT / "png" / f"{name}-{size}.png", size)
    for name in ("horizontal", "horizontal-dark", "stacked", "stacked-dark"):
        svg = f"scepter-lockup-{name}"
        render(OUT / f"{svg}.svg", OUT / "png" / f"{svg}-1024.png", 1024)
    for name in ("scep-file", "scep-file-dark"):
        render(OUT / f"{name}.svg", OUT / "png" / f"{name}-256.png", 256)

    def ico(to: Path, pictures: list[tuple[str, int]]) -> None:
        images = [render(OUT / f"{n}.svg", work / f"ico-{n}-{s}.png", s) for n, s in pictures]
        images[-1].save(
            to, sizes=[(s, s) for _, s in pictures], append_images=images[:-1], bitmap_format="png"
        )

    ico(
        OUT / "favicon.ico",
        [("scepter-mark-18", 16), ("scepter-mark-28", 32), ("scepter-mark-40", 48)],
    )
    pages = [("scep-file-16", 16), ("scep-file-32", 32), ("scep-file-48", 48), ("scep-file", 256)]
    ico(OUT / "scep-file.ico", pages)

    render(OUT / "scepter-app-icon.svg", EXTENSION / "icon.png", 128)
    shutil.copyfile(OUT / "scep-file-16.svg", EXTENSION / "file-light.svg")
    shutil.copyfile(OUT / "scep-file-16-dark.svg", EXTENSION / "file-dark.svg")
    shutil.copyfile(OUT / "scep-file.ico", EXTENSION / "scep-file.ico")

    table = []
    for (file, label, nth), name in LOGOS.items():
        which = f"{label} ({nth + 1})" if file == "Lockups" else label or "(background, no label)"
        table.append(f"| `{file}.dc.html` | {which} | `{name}.svg` |")
    text = MAPPING.format(logos="\n".join(table), compared="\n".join(rows))
    (SOURCE / "MAPPING.md").write_text(text, encoding="utf-8", newline="\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
