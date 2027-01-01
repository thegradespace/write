#!/usr/bin/env python3
"""Builds Gradespace Write's UI icons (crates/ui-egui/icons/*.svg) in one style: soft duotone.

Most icons are Phosphor Icons duotone (MIT, https://phosphoricons.com), adapted: the outline takes the
interface ink (currentColor), and Phosphor's fill layer (raised to 30 %) becomes the `accent` part, which the app tints
with the theme's accent (brand blue in both themes). Where Phosphor has nothing that fits, the icon is drawn
here on the same 256 grid: 16-unit strokes with round caps and joins, turned into filled outlines as Phosphor's
are, and the same 30 % accent fill. A few icons get a badge (plus, check, cross, arrow) in the bottom-right
corner, cut out of the base icon. Colour that carries meaning (the font colour, highlight and shading bars,
accept and reject, delete, an error dot, a missing-font warning) stays a `fixed` part in its own colour.

Kept as drawn (not built here): the Insert › Shapes tiles (`shape.*`), which show the shape a tile inserts,
the Discord marks and `dictate`, whose geometry a test pins.

    uv run --with skia-pathops --with fonttools scripts/gs-ui-icons.py PHOSPHOR_CORE_DIR

writes the icons, `crates/ui-egui/icons/MAPPING.md` and the icon rows of ATTRIBUTION.md.
"""

import math
import re
import sys
from pathlib import Path

import pathops
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.svgLib.path import parse_path

ROOT = Path(__file__).resolve().parent.parent
ICONS = ROOT / "crates/ui-egui/icons"
GREEN, RED, ORANGE, YELLOW = "#2E8B57", "#D13B3B", "#E07B1F", "#F2C811"
SOFT = "0.3"  # our fill opacity (Phosphor draws 0.2; 0.3 reads in dark mode)
KEPT = {"dictate", "discord", "discordPill"}

# ---------------------------------------------------------------------------------------------------------------
# Paths


def path_of(d, dx=0.0, dy=0.0, scale=1.0):
    path = pathops.Path()
    pen = path.getPen()
    if dx or dy or scale != 1.0:
        pen = TransformPen(pen, (scale, 0, 0, scale, dx, dy))
    parse_path(d, pen)
    path.fillType = pathops.FillType.WINDING
    return path


def d_of(path):
    pen = SVGPathPen(None, ntos=lambda v: ("%.2f" % v).rstrip("0").rstrip("."))
    path.draw(pen)
    return pen.getCommands()


def stroked(d, width=16.0):
    path = path_of(d)
    path.stroke(width, pathops.LineCap.ROUND_CAP, pathops.LineJoin.ROUND_JOIN, 4)
    path.convertConicsToQuads()
    return pathops.simplify(path, fix_winding=True)


def union(paths):
    out = pathops.Path()
    for p in paths:
        out = pathops.op(out, p, pathops.PathOp.UNION, fix_winding=True)
    return out


def minus(a, b):
    return pathops.op(a, b, pathops.PathOp.DIFFERENCE, fix_winding=True)


def rect(x, y, w, h, r=8):
    return (f"M{x + r} {y} H{x + w - r} A{r} {r} 0 0 1 {x + w} {y + r} V{y + h - r} A{r} {r} 0 0 1 {x + w - r} {y + h} "
            f"H{x + r} A{r} {r} 0 0 1 {x} {y + h - r} V{y + r} A{r} {r} 0 0 1 {x + r} {y} Z")


def circle(cx, cy, r):
    return f"M{cx - r} {cy} A{r} {r} 0 1 0 {cx + r} {cy} A{r} {r} 0 1 0 {cx - r} {cy} Z"


# An icon is a list of parts: (kind, path, colour, opacity); kind is "accent", "ink" or "fixed".


def phosphor(name, dx=0.0, dy=0.0, scale=1.0):
    text = (PHOSPHOR / f"{name}-duotone.svg").read_text()
    parts = []
    for attrs in re.findall(r"<path ([^>]*)/>", text):
        d = re.search(r'\bd="([^"]*)"', attrs).group(1)
        kind = "accent" if 'opacity="0.2"' in attrs else "ink"
        parts.append([kind, path_of(d, dx, dy, scale), None, SOFT if kind == "accent" else None])
    return parts


def drawn(strokes, fills=(), fixed=()):
    """Strokes in the ink, fills in the soft accent, fixed (d, colour, stroke?) parts."""
    parts = [["accent", union([path_of(f) for f in fills]), None, SOFT]] if fills else []
    parts.append(["ink", union([stroked(s) for s in strokes]), None, None])
    for d, colour, is_stroke in fixed:
        parts.append(["fixed", stroked(d) if is_stroke else path_of(d), colour, None])
    return parts


BADGE = (192, 192)
BADGE_GLYPHS = {
    "plus": ["M192 164 V220", "M164 192 H220"],
    "minus": ["M164 192 H220"],
    "check": ["M166 194 L184 212 L218 174"],
    "x": ["M170 170 L214 214", "M214 170 L170 214"],
    "right": ["M164 192 H218", "M196 170 L218 192 L196 214"],
    "left": ["M220 192 H166", "M188 170 L166 192 L188 214"],
    "up": ["M192 220 V166", "M170 188 L192 166 L214 188"],
    "down": ["M192 164 V218", "M170 196 L192 218 L214 196"],
}


def badge(parts, glyph, colour=None):
    """`parts` with a round hole in the bottom-right corner and `glyph` drawn in it, in the ink or `colour`."""
    hole = path_of(circle(*BADGE, 60))
    out = [[k, minus(p, hole), c, o] for k, p, c, o in parts]
    mark = union([stroked(s) for s in BADGE_GLYPHS[glyph]]) if glyph != "dot" else path_of(circle(*BADGE, 30))
    out.append(["fixed" if colour else "ink", mark, colour, None])
    return out


def over_bar(parts, colour):
    """`parts` lifted (and shrunk only if it must) above a colour bar along the bottom, in `colour`."""
    whole = union([p for _, p, _, _ in parts])
    x0, y0, x1, y1 = whole.bounds
    scale = min(1.0, 184.0 / (y1 - y0))
    out = []
    for k, p, c, o in parts:
        moved = pathops.Path()
        pen = TransformPen(moved.getPen(), (scale, 0, 0, scale, 128 - scale * (x0 + x1) / 2, 196 - scale * y1))
        p.draw(pen)
        out.append([k, moved, c, o])
    out.append(["fixed", path_of(rect(32, 212, 192, 32, 8)), colour, None])
    return out


def coloured(parts, colour):
    return [["fixed", p, colour, o] for _, p, _, o in parts]


# ---------------------------------------------------------------------------------------------------------------
# Our own drawings, on the 256 grid

PAGE = rect(48, 32, 160, 192, 12)


def page_break():
    return drawn(
        ["M48 100 V44 A12 12 0 0 1 60 32 H196 A12 12 0 0 1 208 44 V100", "M48 156 V212 A12 12 0 0 0 60 224 H196 A12 12 0 0 0 208 212 V156",
         "M32 128 H64", "M112 128 H144", "M192 128 H224"],
        ["M48 100 V44 A12 12 0 0 1 60 32 H196 A12 12 0 0 1 208 44 V100 Z", "M48 156 V212 A12 12 0 0 0 60 224 H196 A12 12 0 0 0 208 212 V156 Z"],
    )


def endnote():
    return drawn(
        ["M88 32 V28 A12 12 0 0 1 100 16 H212 A12 12 0 0 1 224 28 V188 A12 12 0 0 1 212 200 H208", rect(32, 56, 160, 184, 12),
         "M64 168 H104", "M64 200 H160", "M64 96 H160", "M64 128 H136"],
        [rect(32, 152, 160, 88, 12)],
    )


DRAWN = {
    "fontcolor": lambda: drawn(["M72 184 L128 48 L184 184", "M94 132 H162"], fixed=[(rect(32, 212, 192, 32, 8), RED, False)]),
    "header": lambda: drawn([PAGE, "M48 84 H208", "M80 124 H176", "M80 156 H176", "M80 188 H144"], [rect(48, 32, 160, 52, 12)]),
    "footer": lambda: drawn([PAGE, "M48 172 H208", "M80 68 H176", "M80 100 H176", "M80 132 H144"], [rect(48, 172, 160, 52, 12)]),
    "footnote": lambda: drawn([PAGE, "M80 72 H152", "M80 104 H176", "M80 156 H120", "M80 188 H176"], [rect(48, 140, 160, 84, 12)],
                              fixed=()) + [["ink", path_of(circle(176, 64, 12)), None, None]],
    "endnote": endnote,
    "pageBreak": page_break,
    "breaks": page_break,
    "borders": lambda: drawn([rect(40, 40, 176, 176, 12), "M128 76 V84", "M128 124 V132", "M128 172 V180", "M76 128 H84", "M172 128 H180"],
                             [rect(40, 40, 176, 176, 12)]),
    "charborder": lambda: drawn([rect(32, 32, 192, 192, 12), "M84 184 L128 72 L172 184", "M101 142 H155"], [rect(32, 32, 192, 192, 12)]),
    "dropCap": lambda: drawn(["M40 160 L84 56 L128 160", "M58 120 H110", "M160 72 H216", "M160 116 H216", "M160 160 H216", "M40 204 H216"],
                             [rect(32, 44, 108, 128, 12)]),
    "hyphenation": lambda: drawn(["M40 72 H216", "M40 128 H152", "M184 128 H208", "M40 184 H136"], [rect(168, 108, 56, 40, 20)]),
    "lineSpacing": lambda: drawn(["M120 64 H216", "M120 128 H216", "M120 192 H216", "M64 44 V212", "M40 68 L64 44 L88 68", "M40 188 L64 212 L88 188"]),
    "paraSpacing": lambda: drawn(["M120 48 H216", "M120 84 H184", "M120 172 H216", "M120 208 H184", "M64 52 V204", "M40 76 L64 52 L88 76",
                                  "M40 180 L64 204 L88 180"], [rect(112, 108, 112, 40, 8)]),
    "mailMerge": lambda: mail_merge(),
    "margins": lambda: drawn([PAGE, "M88 32 V224", "M168 32 V224", "M48 72 H208", "M48 184 H208"], [rect(88, 72, 80, 112, 0)]),
    "pageBorders": lambda: drawn([rect(40, 24, 176, 208, 12), rect(76, 60, 104, 136, 4)], [rect(40, 24, 176, 208, 12)]),
    "tableOfAuthorities": lambda: drawn(["M40 64 H128", "M40 128 H128", "M40 192 H128", "M196 64 H216", "M196 128 H216", "M196 192 H216"],
                                        [rect(28, 40, 200, 48, 12)]) + dots([(160, 64), (160, 128), (160, 192)]),
    "tableOfFigures": lambda: drawn([rect(32, 44, 72, 56, 8), rect(32, 156, 72, 56, 8), "M136 64 H216", "M136 92 H184", "M136 176 H216",
                                     "M136 204 H184"], [rect(32, 44, 72, 56, 8), rect(32, 156, 72, 56, 8)]),
    "thickness": lambda: [["ink", union([stroked("M48 60 H208", 8), stroked("M48 116 H208", 16), path_of(rect(40, 164, 176, 40, 12))]), None, None]],
    "trackChanges": lambda: drawn(["M40 48 V208", "M80 64 H216", "M80 112 H200", "M80 160 H216", "M80 208 H168"], [rect(72, 92, 152, 40, 8)]),
    "wrapText": lambda: drawn([rect(84, 84, 88, 88, 12), "M32 48 H224", "M32 208 H224", "M32 108 H52", "M32 148 H52", "M204 108 H224", "M204 148 H224"],
                              [rect(84, 84, 88, 88, 12)]),
}


def dots(points):
    return [["ink", union([path_of(circle(x, y, 10)) for x, y in points]), None, None]]


def mail_merge():
    envelope = rect(32, 112, 144, 112, 12)
    doc = drawn([rect(96, 24, 128, 160, 12), "M128 64 H192", "M128 96 H192"], [rect(96, 24, 128, 160, 12)])
    cut = path_of(rect(16, 96, 176, 144, 20))
    doc = [[k, minus(p, cut), c, o] for k, p, c, o in doc]
    return doc + drawn([envelope, "M32 124 L104 176 L176 124"], [envelope])


# ---------------------------------------------------------------------------------------------------------------
# Every icon: a Phosphor name, or a function building its parts. MAPPING.md is written from this table.


def P(name, how=None):
    return ("phosphor", name, how)


def B(base, glyph, colour=None):
    return ("badge", base, (glyph, colour))


def D(note=""):
    return ("drawn", None, note)


MAP = {
    "accept": B("file", "check", GREEN), "accessibility": P("person-arms-spread"), "addNote": P("note"), "addPen": B("pen-nib", "plus"),
    "addShape": B("shapes", "plus"), "addText": B("textbox", "plus"), "addins": P("puzzle-piece"), "addressBlock": P("address-book"),
    "align": P("align-left"), "alignCenter": P("text-align-center"), "alignLeft": P("text-align-left"), "alignRight": P("text-align-right"),
    "alignText": P("align-center-vertical"), "altText": P("subtitles"), "arrangeAll": P("squares-four"),
    "autofit": P("arrows-in-line-horizontal"), "bibliography": P("books"), "blankPage": P("file-plus"), "blockAuthors": P("user-minus"),
    "bold": P("text-b"), "bookmark": P("bookmark-simple"), "borderPainter": P("paint-brush-broad"), "borders": D(), "breaks": D("as pageBreak"),
    "bringForward": P("selection-foreground"), "bullets": P("list-bullets"), "canvas": P("rectangle-dashed"), "caption": P("closed-captioning"),
    "case": P("text-aa"), "ccCheckBox": P("check-square"), "ccComboBox": P("list-plus"), "ccDate": P("calendar-blank"),
    "ccDropDown": P("caret-circle-down"), "ccGallery": P("cards"), "ccPicture": P("image-square"), "ccPlainText": P("textbox"),
    "ccRepeat": P("repeat-once"), "ccRichText": P("pencil-line"), "cellAlign": P("align-center-horizontal"), "cellMargins": P("corners-in"),
    "changeChartType": P("chart-pie-slice"), "charborder": D(), "chart": P("chart-bar"), "chartData": P("grid-four"), "chartTitle": P("chart-line-up"),
    "check": P("check"), "checkErrors": B("file", "dot", RED), "chevronDoubleRight": P("caret-double-right"), "chevronDown": P("caret-down"),
    "chevronLeft": P("caret-left"), "chevronRight": P("caret-right"), "chevronUp": P("caret-up"), "citation": P("quotes"),
    "clear": P("text-t-slash"), "close": P("x"), "closeOutline": P("x-square"), "colWidth": P("arrows-horizontal"), "colors": P("palette"),
    "columns": P("text-columns"), "combine": P("git-merge"), "comment": P("chat-centered"), "compare": P("git-diff"), "copy": P("copy"),
    "coverPage": P("book"), "crop": P("crop"), "crossRef": P("link-simple-horizontal"), "cut": P("scissors"), "darkMode": P("moon"),
    "dataLabels": P("tag-simple"), "dateTime": P("calendar-dots"), "deleteComment": B("chat-centered", "x", RED), "deleteTable": B("table", "x", RED),
    "demote": P("arrow-fat-line-right"), "designMode": P("pencil-ruler"), "distributeCols": P("columns"), "distributeRows": P("rows"),
    "docPrefs": P("sliders-horizontal"), "documentTemplate": P("file-dashed"), "draft": P("note-blank"), "draw": P("scribble"),
    "drawTable": P("pencil-simple-line"), "dropCap": D(), "dropdown": P("caret-down"), "editRecipients": P("user-list"), "editor": P("seal-check"),
    "effects": P("drop-half"), "effectsDesign": P("circle-half-tilt"), "enclose": P("copyright"), "endnote": D(), "envelope": P("envelope-simple"),
    "equation": P("pi"), "eraser": P("eraser"), "export": P("export"), "file": P("file"), "find": P("magnifying-glass"), "finish": P("check-square-offset"),
    "first": P("skip-back"), "fitOnePage": P("arrows-in"), "focus": P("target"), "folder": P("folder"), "fontMissing": ("coloured", "warning", ORANGE),
    "fontcolor": D("letter A over a red bar"), "fontdialog": P("arrow-square-down-right"), "fonts": P("text-t"), "footer": D(), "footnote": D(),
    "formula": P("function"), "fullScreen": P("corners-out"), "greetingLine": P("hand-waving"), "gridlines": P("grid-nine"),
    "group": P("bounding-box"), "grow": B("text-t", "up"), "header": D(), "heart": P("heart"), "help": P("question"), "hideInk": P("eye-slash"),
    "highlight": ("bar", "highlighter", YELLOW), "highlightFields": P("highlighter-circle"), "highlightNoColor": P("highlighter"),
    "homeFolder": P("house"), "hyphenation": D(), "icons": P("smiley"), "immersive": P("book-open-user"), "indent": P("text-indent"),
    "indentLeft": P("align-left-simple"), "indentRight": P("align-right-simple"), "index": P("list-magnifying-glass"), "info": P("info"),
    "inkToMath": P("math-operations"), "inkToShape": P("polygon"), "insertAbove": P("rows-plus-top"), "insertBelow": P("rows-plus-bottom"),
    "insertLeft": P("columns-plus-left"), "insertRight": P("columns-plus-right"), "interfaceTheme": P("circle-half"), "italic": P("text-italic"),
    "justify": P("text-align-justify"), "labels": P("tag"), "language": P("globe"), "lasso": P("lasso"), "last": P("skip-forward"),
    "launcher": P("arrow-square-down-right"), "legend": P("map-trifold"), "lightbulb": P("lightbulb"), "lineNumbers": P("hash"),
    "lineSpacing": D(), "link": P("link"), "macros": P("code"), "mailMerge": D("a page going into an envelope"), "margins": D(),
    "markCitation": B("quotes", "plus"), "markEntry": P("tag-chevron"), "markdownSource": P("markdown-logo"), "markup": P("note-pencil"),
    "matchFields": P("arrows-left-right"), "merge": P("arrows-merge"), "mergeField": P("brackets-angle"), "minus": P("minus"), "models3d": P("cube"),
    "more": P("dots-three"), "multilevel": P("tree-view"), "multiplePages": P("files"), "navPane": P("sidebar"),
    "newComment": B("chat-centered", "plus"), "newWindow": P("arrow-square-out"), "next": P("caret-circle-right"), "nextChange": P("arrow-circle-right"),
    "nextComment": B("chat-centered", "right"), "nextFootnote": P("caret-circle-double-down"), "numbering": P("list-numbers"), "object": P("package"),
    "onePage": P("file-text"), "onlinePicture": P("images"), "open": P("folder-open"), "options": P("gear"), "orientation": P("device-rotate"),
    "outdent": P("text-outdent"), "outline": P("tree-structure"), "outlineBody": P("arrow-line-right"), "outlineCollapse": P("minus-square"),
    "outlineDemote": P("arrow-right"), "outlineDown": P("arrow-down"), "outlineExpand": P("plus-square"), "outlinePromote": P("arrow-left"),
    "outlineTop": P("arrow-line-left"), "outlineUp": P("arrow-up"), "pageBorders": D(), "pageBreak": D(), "pageColor": P("paint-bucket"),
    "pageNumber": P("number-square-one"), "pageWidth": P("arrows-out-line-horizontal"), "painter": P("paint-brush-household"),
    "paraSpacing": D(), "pastCitation": P("clipboard-text"), "paste": P("clipboard"), "pen": P("pen"), "pencil": P("pencil-simple"),
    "phonetic": P("ear"), "picture": P("image"), "pilcrow": P("paragraph"), "pin": P("push-pin"), "plus": P("plus"), "position": P("crosshair-simple"),
    "prevChange": P("arrow-circle-left"), "prevComment": B("chat-centered", "left"), "preview": P("eye"), "previous": P("caret-circle-left"),
    "print": P("printer"), "printLayout": P("article"), "promote": P("arrow-fat-line-left"), "properties": P("list-checks"), "protect": P("lock"),
    "quickParts": P("stack-simple"), "readAloud": P("speaker-high"), "readMode": P("book-open"), "recipients": P("users"),
    "recover": P("clock-counter-clockwise"), "redo": P("arrow-u-up-right"), "reject": B("file", "x", RED), "repeatHeader": P("repeat"),
    "replace": P("swap"), "replay": P("arrow-counter-clockwise"), "replayForward": P("fast-forward"), "replayPause": P("pause"),
    "replayPlay": P("play"), "replayRewind": P("rewind"), "researcher": P("graduation-cap"), "resetGraphic": P("arrows-counter-clockwise"),
    "resolve": P("check-circle"), "restrict": P("lock-key"), "reviewingPane": P("sidebar-simple"), "robot": P("robot"), "rotate": P("arrow-clockwise"),
    "rowHeight": P("arrows-vertical"), "ruler": P("ruler"), "rules": P("flow-arrow"), "save": P("floppy-disk"), "saveAs": P("floppy-disk-back"),
    "screenshot": P("camera"), "search": P("magnifying-glass"), "select": P("cursor"), "selectTable": P("selection-all"), "selectionPane": P("stack"),
    "sendBackward": P("selection-background"), "setDefault": P("star"), "shading": ("bar", "paint-bucket", YELLOW), "shadingNoBar": P("paint-bucket"),
    "shapeEffects": P("sphere"), "shapes": P("shapes"), "share": P("share-network"), "showComments": P("chats"), "showNotes": P("notepad"),
    "shrink": B("text-t", "down"), "sideBySide": P("square-split-horizontal"), "sideToSide": P("book-open-text"), "signature": P("signature"),
    "size": P("resize"), "smartArt": P("graph"), "smartArtColors": P("swatches"), "smartArtLayouts": P("layout"), "sort": P("sort-ascending"),
    "sources": P("book-bookmark"), "spaceAfter": P("arrow-line-down"), "spaceBefore": P("arrow-line-up"), "spelling": B("text-aa", "check", GREEN),
    "split": P("square-split-vertical"), "splitCells": P("arrows-split"), "splitTable": P("split-vertical"), "strike": P("text-strikethrough"),
    "styles": P("text-h-one"), "stylesPane": P("text-h"), "subscript": P("text-subscript"), "superscript": P("text-superscript"),
    "switchWindows": P("browsers"), "symbol": P("sigma"), "syncScroll": P("arrows-down-up"), "table": P("table"), "tableOfAuthorities": D(),
    "tableOfFigures": D(), "tableStyleOptions": P("toggle-right"), "tableStyles": P("grid-four"), "textBox": P("textbox"),
    "textBoxLink": P("link-simple"), "textBoxUnlink": P("link-simple-break"), "textDirection": P("arrow-elbow-down-right"), "textFill": P("drop"),
    "textLtr": B("paragraph", "right"), "textOutline": P("text-a-underline"), "textPane": P("article-medium"), "textRtl": B("paragraph", "left"),
    "themes": P("paint-roller"), "thesaurus": P("book-open-text"), "thickness": D(), "toText": P("text-align-left"), "toc": P("list-dashes"),
    "trackChanges": D("change bar beside lines"), "transform": P("wave-sine"), "translate": P("translate"), "underline": P("text-underline"),
    "undo": P("arrow-u-up-left"), "unlinkCitations": P("link-break"), "update": P("arrows-clockwise"), "updateTable": P("clock-clockwise"),
    "user": P("user"), "vertical": P("line-vertical"), "video": P("video"), "warning": P("warning"), "watermark": P("stamp"), "webLayout": P("globe-simple"),
    "wordArt": P("flag-banner"), "wordCount": P("hash-straight"), "wrapText": D(), "zoom": P("scan"), "zoom100": P("frame-corners"),
    "zoomIn": P("magnifying-glass-plus"), "zoomOut": P("magnifying-glass-minus"),
}
BANNED = {"sparkle", "magic-wand", "star-four", "lightning-a"}


def build(name):
    kind, base, how = MAP[name]
    if kind == "phosphor":
        return phosphor(base)
    if kind == "badge":
        return badge(phosphor(base), *how)
    if kind == "bar":
        return over_bar(phosphor(base), how)
    if kind == "coloured":
        return coloured(phosphor(base), how)
    return DRAWN[name]()


def svg(parts):
    rows = []
    for kind, path, colour, opacity in parts:
        d = d_of(path)
        if not d:
            continue
        cls = {"accent": ' class="accent"', "fixed": ' class="fixed"', "ink": ""}[kind]
        fill = colour or ("#1E6FD9" if kind == "accent" else "currentColor")
        op = f' opacity="{opacity}"' if opacity else ""
        rows.append(f'  <path d="{d}" fill="{fill}"{cls}{op}/>')
    return '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="20" height="20">\n' + "\n".join(rows) + "\n</svg>\n"


def main():
    global PHOSPHOR
    PHOSPHOR = Path(sys.argv[1]) / "assets/duotone"
    files = sorted(p.stem for p in ICONS.glob("*.svg"))
    ours = [n for n in files if not n.startswith("shape.") and n not in KEPT and n != "painter-fill"]
    missing = [n for n in ours if n not in MAP]
    extra = [n for n in MAP if n not in files]
    assert not missing and not extra, (missing, extra)
    for name, (kind, base, _) in MAP.items():
        assert base not in BANNED, name
    for name in ours:
        (ICONS / f"{name}.svg").write_text(svg(build(name)))
    write_mapping(files)
    write_attribution(files)


def source_of(name):
    if name.startswith("shape.") or name in KEPT:
        return "kept", "WordCraft contributors, original"
    kind, base, how = MAP[name]
    if kind == "drawn":
        return "drawn" + (f" ({how})" if how else ""), "Gradespace Ltd, original"
    if kind == "badge":
        glyph, colour = how
        return f"`{base}` with a {glyph} badge" + (" in a fixed colour" if colour else ""), "Phosphor Icons (MIT), adapted"
    if kind == "bar":
        return f"`{base}` over a fixed colour bar", "Phosphor Icons (MIT), adapted"
    if kind == "coloured":
        return f"`{base}` in a fixed colour", "Phosphor Icons (MIT), adapted"
    return f"`{base}`", "Phosphor Icons (MIT), adapted"


def write_mapping(files):
    rows = ["# Icon mapping", "",
            "Each UI icon, and where its drawing comes from. Built by `scripts/gs-ui-icons.py` (soft duotone: Phosphor Icons duotone, MIT,",
            "adapted; our own drawings on the same 256 grid). `kept` icons are drawn by hand and not rebuilt.", "",
            "| Icon | Phosphor | Source |", "| --- | --- | --- |"]
    for name in files:
        if name == "painter-fill":
            continue
        how, who = source_of(name)
        rows.append(f"| `{name}` | {how} | {who} |")
    (ICONS / "MAPPING.md").write_text("\n".join(rows) + "\n")


def write_attribution(files):
    path = ROOT / "ATTRIBUTION.md"
    lines = path.read_text().splitlines()
    out = []
    for line in lines:
        m = re.match(r"\| `crates/ui-egui/icons/([^`]+)\.svg` \|", line)
        if m and m.group(1) in files:
            name = m.group(1)
            how, who = source_of(name)
            if who.startswith("Phosphor"):
                line = (f"| `crates/ui-egui/icons/{name}.svg` | Phosphor Icons, adapted by Gradespace Ltd | https://github.com/phosphor-icons/core "
                        f"(2.1.1, duotone {how}) | MIT (licence text in crates/ui-egui/icons/LICENSE-phosphor.txt) | soft duotone UI icon |")
            elif who.startswith("Gradespace"):
                line = f"| `crates/ui-egui/icons/{name}.svg` | Gradespace Ltd | original, drawn in `scripts/gs-ui-icons.py` | MIT OR Apache-2.0 | soft duotone UI icon |"
        out.append(line)
    # A file with no row yet gets one, in the icons' sorted place.
    listed = {m.group(1) for m in (re.match(r"\| `crates/ui-egui/icons/([^`]+)\.svg` \|", l) for l in out) if m}
    for name in (n for n in files if n not in listed):
        row = f"| `crates/ui-egui/icons/{name}.svg` | |"
        at = next((i for i, l in enumerate(out) if (m := re.match(r"\| `crates/ui-egui/icons/([^`]+)\.svg` \|", l)) and m.group(1) > name), None)
        at = at if at is not None else max(i for i, l in enumerate(out) if l.startswith("| `crates/ui-egui/icons/")) + 1
        out.insert(at, row)
    if any(l.endswith("| |") for l in out):
        return write_attribution_lines(path, out, files)
    path.write_text("\n".join(out) + "\n")


def write_attribution_lines(path, lines, files):
    path.write_text("\n".join(lines) + "\n")
    write_attribution(files)


if __name__ == "__main__":
    main()
