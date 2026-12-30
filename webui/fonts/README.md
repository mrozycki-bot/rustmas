# Fonts

Bundled so that the WebUI works without internet access. Both are under the SIL Open Font
License 1.1 (the `OFL-*.txt` files next to them).

| Files | Font | Source |
|---|---|---|
| `Silkscreen-Regular-latin.woff2`, `Silkscreen-Regular-latin-ext.woff2`, `Silkscreen-Bold-latin.woff2`, `Silkscreen-Bold-latin-ext.woff2` | Silkscreen 400 and 700 (the "Rustmas" wordmark, headings, and digits, the colon and Z everywhere) | Google Fonts, v6 |
| `PixelifySans-latin.woff2`, `PixelifySans-latin-ext.woff2` | Pixelify Sans, variable weight 400–700 (everything else; its 5 looks like an S and its Z like a 2) | Google Fonts, v3 |

The files are Google Fonts' Latin and Latin Extended subsets, as served by
`fonts.googleapis.com/css2?family=Silkscreen:wght@400;700&family=Pixelify+Sans:wght@400..700`;
the `unicode-range` of each is in `style.css`.
