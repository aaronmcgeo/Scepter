# Where the logos come from

Written by `python tools/brand.py`. The design is "Scepter logo concepts", revision of
23 December 2026.

## Logos

Each file here is an `<svg>` element of the design, character for character. Only `xmlns` was added,
which a file of its own needs.

| Design | Label | File |
| --- | --- | --- |
| `Main.dc.html` | Royal mark on ink | `royal-mark-on-ink.svg` |
| `Main.dc.html` | Royal mark on bone | `royal-mark-on-bone.svg` |
| `Main.dc.html` | Royal mark app icon | `royal-app-icon.svg` |
| `Main.dc.html` | Royal mark at 40 pixels | `royal-mark-40.svg` |
| `Main.dc.html` | Royal mark at 28 pixels | `royal-mark-28.svg` |
| `Main.dc.html` | Royal mark at 18 pixels | `royal-mark-18.svg` |
| `Ruby.dc.html` | Ruby mark on ink | `ruby-on-ink.svg` |
| `Ruby.dc.html` | Ruby mark on bone | `ruby-on-bone.svg` |
| `Ruby.dc.html` | Ruby mark app icon | `ruby-app-icon.svg` |
| `Ruby.dc.html` | Ruby mark at 40 pixels | `ruby-40.svg` |
| `Ruby.dc.html` | Ruby mark at 28 pixels | `ruby-28.svg` |
| `Ruby.dc.html` | Ruby mark at 18 pixels | `ruby-18.svg` |
| `Lockups.dc.html` | Royal mark (1) | `lockup-horizontal-dark.svg` |
| `Lockups.dc.html` | Royal mark (2) | `lockup-horizontal-light.svg` |
| `Lockups.dc.html` | Royal mark (3) | `lockup-stacked-dark.svg` |
| `Lockups.dc.html` | Royal mark (4) | `lockup-stacked-light.svg` |
| `SocialPreview.dc.html` | Scepter mark | `social-preview-mark.svg` |
| `LinkedInBanner.dc.html` | (background, no label) | `linkedin-banner-background.svg` |
| `LinkedInBanner.dc.html` | Scepter mark | `linkedin-banner-mark.svg` |

## Compared with the design

The design shown by Chrome and the shipped file shown by `resvg`, both four times as large, on the
same background. Colour values go from 0 to 255. Chrome puts every element on a whole pixel, so a
picture may be moved by one pixel (a quarter of a pixel of the design) before comparing. The name is
text in the design and outlines here, and Chrome smooths the edges of the two differently. No pixel
that is not on an edge differs by more than 32. Pictures: `compare/`, the design on the left.

| File | Largest difference | Pixels that differ by more than 32 | Not on an edge | Moved by |
| --- | --- | --- | --- | --- |
| `scepter-lockup-horizontal-dark.svg`, the mark | 70 | 0.004% | 0 | 0, 0 |
| `scepter-lockup-horizontal-dark.svg`, the name | 139 | 0.923% | 0 | 0, 0 |
| `scepter-lockup-horizontal.svg`, the mark | 68 | 0.003% | 0 | 0, 0 |
| `scepter-lockup-horizontal.svg`, the name | 86 | 0.515% | 0 | 0, 0 |
| `scepter-lockup-stacked-dark.svg`, the mark | 28 | 0.000% | 0 | 0, 0 |
| `scepter-lockup-stacked-dark.svg`, the name | 152 | 2.395% | 0 | 0, 0 |
| `scepter-lockup-stacked.svg`, the mark | 27 | 0.000% | 0 | 0, 0 |
| `scepter-lockup-stacked.svg`, the name | 90 | 0.787% | 0 | 0, 0 |
| `scepter-mark-dark.svg` | 31 | 0.000% | 0 | 0, 1 |
| `scepter-mark.svg` | 31 | 0.000% | 0 | 0, 1 |
| `scepter-app-icon.svg` | 69 | 0.001% | 0 | 0, 1 |
| `scepter-mark-40.svg` | 55 | 0.023% | 0 | 0, 0 |
| `scepter-mark-28.svg` | 51 | 0.016% | 0 | 0, 0 |
| `scepter-mark-18.svg` | 28 | 0.000% | 0 | 0, 0 |
| `scepter-ruby-dark.svg` | 26 | 0.000% | 0 | 0, 1 |
| `scepter-ruby.svg` | 42 | 0.000% | 0 | 0, 1 |

`social/github-social-preview.png` and `social/linkedin-banner.png` are the artboards themselves,
photographed by Chrome in their own size.
