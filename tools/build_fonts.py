"""Build the fonts wexplorer embeds (assets/fonts) from Google's variable fonts.

  python tools/build_fonts.py GoogleSansFlex.ttf material-symbols-outlined.woff2

GoogleSansFlex[ROND,opsz,slnt,wdth,wght].ttf comes from github.com/google/fonts
(ofl/googlesansflex, SIL Open Font License); the variable Material Symbols
Outlined [FILL,GRAD,opsz,wght] from github.com/google/material-design-icons
(variablefont) or the material-symbols npm package (Apache License 2.0). Needs
fontTools and brotli (pip install fonttools brotli).

Text: static Regular, Medium, SemiBold and Bold, upright, normal width, not
rounded, Latin and Greek/Cyrillic subsets. Icons: outlined and filled, weight
400 at the 20 px optical size (strokes that hold up at taskbar sizes), every
symbol kept.
"""
import sys
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer
from fontTools import subset

OUT = "assets/fonts"


def name(font, family, style):
    t = font["name"]
    for rec in list(t.names):
        if rec.nameID in (1, 2, 3, 4, 6, 16, 17, 21, 22, 25):
            t.removeNames(nameID=rec.nameID)
    ribbi = style in ("Regular", "Bold")
    fam1 = family if ribbi else f"{family} {style}"
    sub1 = style if ribbi else "Regular"
    ps = (family + "-" + style).replace(" ", "")
    for nid, val in ((1, fam1), (2, sub1), (3, f"wexplorer;{ps}"), (4, f"{family} {style}"), (6, ps), (16, family), (17, style)):
        t.setName(val, nid, 3, 1, 0x409)
    if "STAT" in font:
        del font["STAT"]
    os2 = font["OS/2"]
    os2.fsSelection &= ~(1 | 32 | 64)
    os2.fsSelection |= 32 if style == "Bold" else 64
    font["head"].macStyle = 1 if style == "Bold" else 0


def text(src):
    unicodes = list(range(0x20, 0x250)) + list(range(0x370, 0x530)) + list(range(0x1E00, 0x1F00)) + list(range(0x2000, 0x2200))
    for style, wght in (("Regular", 400), ("Medium", 500), ("SemiBold", 600), ("Bold", 700)):
        f = TTFont(src)
        f = instancer.instantiateVariableFont(f, {"wght": wght, "wdth": 100, "opsz": 18, "slnt": 0, "ROND": 0})
        f["OS/2"].usWeightClass = wght
        opts = subset.Options()
        opts.layout_features = ["*"]
        opts.name_IDs = ["*"]
        opts.notdef_outline = True
        s = subset.Subsetter(opts)
        s.populate(unicodes=unicodes)
        s.subset(f)
        name(f, "Google Sans Flex", style)
        f.save(f"{OUT}/GoogleSansFlex-{style}.ttf")


def icons(src):
    for fill, family, file in ((0, "wexplorer Symbols", "WexplorerSymbols"), (1, "wexplorer Symbols Filled", "WexplorerSymbolsFilled")):
        f = TTFont(src)
        f = instancer.instantiateVariableFont(f, {"FILL": fill, "GRAD": 0, "opsz": 20, "wght": 400})
        f["OS/2"].usWeightClass = 400
        name(f, family, "Regular")
        f.flavor = None
        f.save(f"{OUT}/{file}.ttf")


if __name__ == "__main__":
    text(sys.argv[1])
    icons(sys.argv[2])
