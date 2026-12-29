# Brand

The mark is a scepter with a polished, hexagonal cut ruby. Beside or below it stands the plain name SCEPTER. A `.scep` file is a
page with the scepter on it, and in VS Code a small, tilted scepter. The ruby is always on the scepter, never alone.

**The logos are copied, never redrawn.** The design is "Scepter logo concepts", revision of 23 December 2026. It is not in the
repository, but every logo cut out of it is, unchanged, in [assets/brand/source](../assets/brand/source/MAPPING.md), with
a comparison of each shipped file with the design. `python tools/brand.py` makes all files from it; never edit them by hand.

## Files (`assets/brand/`)

| File | Use it for |
| --- | --- |
| `scepter-app-icon.svg` | **The icon:** the mark on an ink-black tile. Apps, avatars, the VS Code extension |
| `scepter-lockup-horizontal.svg`, `-dark.svg` | Mark and name side by side: README, website header, slides |
| `scepter-lockup-stacked.svg`, `-dark.svg` | Mark over name: covers, square spaces |
| `scepter-mark.svg`, `scepter-mark-dark.svg` | The mark alone, for light and for dark backgrounds |
| `scepter-mark-40.svg`, `-28.svg`, `-18.svg` | The mark at about 40, 28 and 18 px, with less detail; for light backgrounds |
| `scepter-ruby.svg`, `scepter-ruby-dark.svg` | The ruby alone |
| `scep-file.svg` | The icon of `.scep` files in the Explorer and on Linux, from 32 px up |
| `scep-file-16.svg`, `scep-file-16-dark.svg` | The same for 16 to 24 px, with less detail, for light and for dark backgrounds |
| `scep-file.ico`, `favicon.ico` | 16 to 256 px, and 16 to 48 px, in one file |
| `editors/vscode/images/file-light.svg`, `file-dark.svg` | The icon of `.scep` files in VS Code, for light and for dark themes |
| `png/` | The same as PNG, 16 to 1024 px |
| `social/github-social-preview.png` | GitHub: Settings, General, Social preview (1280 x 640) |
| `social/linkedin-banner.png` | LinkedIn background photo (1584 x 396) |
| `archive/2026-12-21/`, `archive/2026-12-28/` | The logos before this revision, and the icons of `.scep` files before the present ones. Do not use them |

The name in the SVGs is outlines, so no font is needed. The dark versions have a soft glow behind the ruby.

## Colours

| Name | Hex | Use |
| --- | --- | --- |
| Ruby | `#9B111E` | The main brand colour, buttons, links on light backgrounds |
| Garnet | `#C1121F` | Facets, the flat ruby at small sizes |
| Ember | `#E63946` | Highlights, the lit facet of the ruby, links on dark backgrounds |
| Ink | `#121212` | Text, dark backgrounds, code, the tile of the icon |
| Bone | `#F5F1EA` | Light backgrounds, the shaft on dark backgrounds |

## Fonts

Space Grotesk 700 for headings and the name; Inter 400 and 600 for text. Both are in `assets/brand/fonts/` under the SIL
Open Font License.

## Rules

- **Clear space:** at least the height of the ruby on every side.
- **Smallest size:** 16 px. Up to 48 px use the drawings for small sizes.
- Do not recolour, stretch or rotate the logo, and do not add shadows, outlines or sparkles.
- No ruby above the T of the name: that was another concept.
- Do not put the light version on a dark background, or the dark one on a light background.
