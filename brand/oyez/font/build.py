"""Oyez Display: Archivo, made monoline like the wordmark, with the wordmark's
O Y E Z and its round dot.

From Archivo's variable font (downloaded at a pinned commit, checked by hash):

1. Instance it where its stems and widths meet the wordmark's (WGHT, WDTH).
2. Thicken every horizontal to the wordmark's stroke: each edge moved up or
   down, away from the ink, its corners where the moved edges meet, then
   scaled back to the cap height. Stems keep their width, so every stroke
   is 26 on a cap of 100, as in the mark.
3. Every square dot becomes a circle, sized as the full stop is.
4. O Y E Z and the full stop are the wordmark's own shapes. C G Q F, the
   accented capitals, the comma's family, Ø and Œ follow from them.
5. Spacing: OYEZ. set at the brand's tracking lands on the wordmark.

Units in the rules below are the wordmark's: cap height 100.

Run: uv run build.py
"""

from __future__ import annotations

import hashlib
import math
import re
import sys
import unicodedata
import urllib.request
from pathlib import Path

import pathops
from fontTools import subset
from fontTools.fontBuilder import FontBuilder
from fontTools.otlLib import builder as otl
from fontTools.pens.basePen import BasePen
from fontTools.pens.recordingPen import RecordingPen
from fontTools.pens.t2CharStringPen import T2CharStringPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont
from fontTools.ttLib.tables import otTables
from fontTools.varLib.instancer import instantiateVariableFont

HERE = Path(__file__).parent
CACHE = HERE / ".cache" / "archivo"
WORDMARK = HERE.parent / "assets" / "Logos" / "oyez-wordmark-night.svg"

# Archivo at a pinned commit of its source repository (Omnibus-Type, the one
# Google Fonts builds from). A new release: change the commit, rebuild, and
# update the hashes after looking at the specimen.
ARCHIVO_COMMIT = "211127690e8ff106c36c935f7e5e697114cff103"
ARCHIVO_RAW = f"https://raw.githubusercontent.com/Omnibus-Type/Archivo/{ARCHIVO_COMMIT}"
SOURCES = {
    "Archivo-VF.ttf": (
        f"{ARCHIVO_RAW}/fonts/variable/Archivo%5Bwdth,wght%5D.ttf",
        "664bbeb10522dac35c174a3860aaecad7b1ad3a0fc8b0d26888e26c824ec556d",
    ),
    "OFL.txt": (
        f"{ARCHIVO_RAW}/OFL.txt",
        "108b4e57c9c796d3d38d0428ca7ee39de47ad93187302718d9b2d8864b9b716b",
    ),
}

# ------------------------------------------------------------------ the rules

COPYRIGHT = "Oyez Display: Copyright 2026 The oyez Authors."

# Where Archivo meets the wordmark: stems 26 on a cap of 100, and E, Y, Z
# within two units of the mark's widths.
WGHT = 810
WDTH = 92

CAP_FU = 688  # Archivo's cap height (its flat tops), in font units
U = CAP_FU / 100  # font units per wordmark unit

T = 26  # the stroke, both ways
TD = 27  # a diagonal, measured across: a unit heavier to look the same
R_OUT = 50  # the O: outer diameter 100
R_IN = R_OUT - T  # inner diameter 48
DOT = 15  # the full stop's radius

# The brand sets titles at -4.5% tracking: at that tracking, OYEZ. set in the
# font lands on the wordmark's positions.
TRACKING = -0.045

# A word space: a third of the O. Archivo's (25 units) lets words run
# together at the brand's tracking.
SPACE = 100 / 3

# The wordmark's gaps between ink, measured from its SVG.
WORDMARK_GAPS = {("O", "Y"): -4, ("Y", "E"): 12, ("E", "Z"): 12, ("Z", "period"): 12}

KAPPA = 4 * (math.sqrt(2) - 1) / 3

# What the font holds: capitals (Latin-1 and Latin Extended-A), digits and
# punctuation. Lowercase is left out: the brand sets capitals only.
UNICODES = (
    [*range(0x20, 0x61), *range(0x7B, 0x7F)]
    + [c for c in range(0xA0, 0xDF) if c != 0xD7] + [0xD7]
    + [c for c in range(0x100, 0x17F) if chr(c).isupper() or c == 0x130]
    + [0x2013, 0x2014, 0x2018, 0x2019, 0x201A, 0x201C, 0x201D, 0x201E]
    + [0x2022, 0x2026, 0x2039, 0x203A, 0x20AC, 0x2122, 0x2190, 0x2192]
)


# --------------------------------------------------------------- the source


def fetch() -> Path:
    """Download Archivo once into .cache/, checked against its hash."""
    CACHE.mkdir(parents=True, exist_ok=True)
    for name, (url, sha) in SOURCES.items():
        path = CACHE / name
        if not path.exists():
            print(f"downloading {name}")
            with urllib.request.urlopen(url, timeout=60) as r:
                path.write_bytes(r.read())
        got = hashlib.sha256(path.read_bytes()).hexdigest()
        if got != sha:
            path.unlink()
            sys.exit(f"{name}: sha256 {got}, expected {sha}; deleted, run again")
    return CACHE / "Archivo-VF.ttf"


# ---------------------------------------------------------------- geometry


def path_of(glyphset, name) -> pathops.Path:
    p = pathops.Path()
    glyphset[name].draw(pathops.PathPen(p, glyphSet=glyphset))
    return p


def poly(*pts) -> pathops.Path:
    p = pathops.Path()
    pen = p.getPen()
    pen.moveTo(pts[0])
    for pt in pts[1:]:
        pen.lineTo(pt)
    pen.closePath()
    return p


def rect(x0, y0, x1, y1) -> pathops.Path:
    return poly((x0, y0), (x1, y0), (x1, y1), (x0, y1))


def disk(cx, cy, r) -> pathops.Path:
    """A circle from four cubic quarters, its extremes on-curve."""
    k = KAPPA * r
    p = pathops.Path()
    pen = p.getPen()
    pen.moveTo((cx + r, cy))
    pen.curveTo((cx + r, cy + k), (cx + k, cy + r), (cx, cy + r))
    pen.curveTo((cx - k, cy + r), (cx - r, cy + k), (cx - r, cy))
    pen.curveTo((cx - r, cy - k), (cx - k, cy - r), (cx, cy - r))
    pen.curveTo((cx + k, cy - r), (cx + r, cy - k), (cx + r, cy))
    pen.closePath()
    return p


def _op(a, b, kind) -> pathops.Path:
    return pathops.op(a, b, kind, fix_winding=True, keep_starting_points=False, clockwise=False)


def union(*shapes) -> pathops.Path:
    # One operation at a time: Skia's OpBuilder can lose where two operands
    # overlap (a hole left where Q's tail crosses the ring).
    out = shapes[0]
    for s in shapes[1:]:
        out = _op(out, s, pathops.PathOp.UNION)
    return out if len(shapes) > 1 else _op(out, pathops.Path(), pathops.PathOp.UNION)


def minus(a, b) -> pathops.Path:
    return _op(a, b, pathops.PathOp.DIFFERENCE)


def clip(a, b) -> pathops.Path:
    return _op(a, b, pathops.PathOp.INTERSECTION)


def ring(cx, cy, ro, ri) -> pathops.Path:
    return minus(disk(cx, cy, ro), disk(cx, cy, ri))


def moved(shape: pathops.Path, dx=0.0, dy=0.0, sx=1.0, sy=1.0) -> pathops.Path:
    out = pathops.Path()
    shape.draw(TransformPen(out.getPen(), (sx, 0, 0, sy, dx, dy)))
    if sx * sy < 0:
        out = union(out)  # re-wind mirrored contours
    return out


def bounds(shape: pathops.Path):
    return shape.bounds if shape.points else (0, 0, 0, 0)


def contours(shape: pathops.Path) -> list[pathops.Path]:
    return list(shape.contours)


def across(thickness, dx, dy) -> float:
    """The level-cut width of a stroke `thickness` thick running dx across dy up."""
    return thickness * math.hypot(dx, dy) / dy


# ------------------------------------------------ the monoline transformation


def thicken_y(shape: pathops.Path, d: float) -> pathops.Path:
    """Every edge of the outline moved d up or down, away from the ink, and
    every point to where its two moved edges meet: a level stroke grows by
    2d, a vertical one not at all, a diagonal keeps its corners on the
    baseline and the cap (A's feet, V's tops), and a round grows smoothly,
    its counters too. FreeType's emboldening, vertical only. Control points
    move with their edges, so the outline keeps its points and its curves."""
    rec = _Explicit()
    shape.draw(rec)
    # The ink's side of each edge: the biggest contour's direction says.
    biggest = max(contours(shape), key=lambda c: abs(c.area), default=None)
    ink_left = biggest is not None and not biggest.clockwise
    out = pathops.Path()
    pen = out.getPen()
    contour: list[tuple[str, tuple]] = []
    for op, args in rec.value:
        if op == "moveTo":
            contour = [(op, args)]
        elif op in ("closePath", "endPath"):
            _draw_thickened(pen, contour, d, ink_left)
        else:
            contour.append((op, args))
    return union(out)


class _Explicit(BasePen, RecordingPen):
    """The outline recorded as single segments: TrueType's implied on-curve
    points (and its contours of only off-curve points) made explicit."""

    def __init__(self):
        BasePen.__init__(self, None)
        RecordingPen.__init__(self)

    def _moveTo(self, pt):
        self.value.append(("moveTo", (pt,)))

    def _lineTo(self, pt):
        self.value.append(("lineTo", (pt,)))

    def _qCurveToOne(self, p1, p2):
        self.value.append(("qCurveTo", (p1, p2)))

    def _curveToOne(self, p1, p2, p3):
        self.value.append(("curveTo", (p1, p2, p3)))

    def _closePath(self):
        self.value.append(("closePath", ()))

    _endPath = _closePath


def _draw_thickened(pen, contour, d, ink_left):
    pts = [pt for _, args in contour for pt in args]
    on = [i == len(args) - 1 for _, args in contour for i in range(len(args))]
    closing = len(pts) > 1 and pts[-1] == pts[0]  # a last segment back onto the start
    ring_ = pts[:-1] if closing else pts
    n = len(ring_)
    new, around = [], []
    for i, p in enumerate(ring_):
        prev = next((j for j in ((i - k) % n for k in range(1, n)) if ring_[j] != p), i)
        nxt = next((j for j in ((i + k) % n for k in range(1, n)) if ring_[j] != p), i)
        around.append((prev, nxt))
        new.append(_offset_point(ring_[prev], p, ring_[nxt], d, ink_left))
    # A smooth on-curve point stays on the line between its moved neighbours,
    # at the same place along it, or the curve kinks there.
    for i, p in enumerate(ring_):
        prev, nxt = around[i]
        a, b = ring_[prev], ring_[nxt]
        la, lb = math.dist(a, p), math.dist(p, b)
        if not on[i] or not la or not lb:
            continue
        cross = (p[0] - a[0]) * (b[1] - p[1]) - (p[1] - a[1]) * (b[0] - p[0])
        if abs(cross) / (la * lb) < 0.02:
            t = la / (la + lb)
            a2, b2 = new[prev], new[nxt]
            new[i] = (a2[0] + (b2[0] - a2[0]) * t, a2[1] + (b2[1] - a2[1]) * t)
    if closing:
        new.append(new[0])
    k = 0
    for op, args in contour:
        getattr(pen, op)(*new[k : k + len(args)])
        k += len(args)
    pen.closePath()


def _offset_point(prev, p, nxt, d, ink_left):
    """Where p goes when the edges prev-p and p-nxt each move d up or down,
    away from the ink."""

    def normal(a, b):
        dx, dy = b[0] - a[0], b[1] - a[1]
        length = math.hypot(dx, dy) or 1.0
        return (dy / length, -dx / length) if ink_left else (-dy / length, dx / length)

    n1, n2 = normal(prev, p), normal(p, nxt)
    t1, t2 = d * abs(n1[1]), d * abs(n2[1])  # a line moved d up or down moves d |ny| across
    det = n1[0] * n2[1] - n1[1] * n2[0]
    if abs(det) < 0.05:  # the two edges run on: move across both
        nx, ny = n1[0] + n2[0], n1[1] + n2[1]
        length = math.hypot(nx, ny) or 1.0
        t = (t1 + t2) / 2
        return (p[0] + nx / length * t, p[1] + ny / length * t)
    dx = (t1 * n2[1] - t2 * n1[1]) / det
    dy = (n1[0] * t2 - n2[0] * t1) / det
    reach = math.hypot(dx, dy)
    if reach > 3 * d:  # a spike: keep its miter short
        dx, dy = dx * 3 * d / reach, dy * 3 * d / reach
    return (p[0] + dx, p[1] + dy)


# ------------------------------------------------------------------ the font


class Font:
    """Archivo instanced, and the new outlines as they are made."""

    def __init__(self, vf_path: Path):
        vf = TTFont(vf_path)
        self.src = instantiateVariableFont(vf, {"wght": WGHT, "wdth": WDTH})
        self.gs = self.src.getGlyphSet()
        self.hmtx = self.src["hmtx"]
        self.cmap = self.src.getBestCmap()
        self.order = self.src.getGlyphOrder()
        # How far each horizontal grows before scaling back: (b + 2d) / (100 + 2d)
        # = T / 100 for Archivo's bar b, in font units.
        b = self.bar_thickness()
        self.d = (T * CAP_FU - 100 * b) / (2 * (100 - T)) if b < T * U else 0.0
        self.sy = CAP_FU / (CAP_FU + 2 * self.d)
        self.period_side = self.dot_squares(path_of(self.gs, "period"))[0][2]

    def bar_thickness(self) -> float:
        """Archivo's E: its top bar's thickness, where its stem ends."""
        ys = sorted({round(p[1], 2) for p in path_of(self.gs, "E").points})
        return CAP_FU - ys[-2]

    def ysweep(self, shape: pathops.Path) -> pathops.Path:
        """Archivo's outline made monoline: thickened, then back to the cap."""
        if not shape.points:
            return shape
        return moved(thicken_y(shape, self.d), dy=self.d * self.sy, sy=self.sy)

    def y_of(self, y: float) -> float:
        """Where a height in Archivo lands after ysweep."""
        return (y + self.d) * self.sy

    def advance(self, name) -> int:
        return self.hmtx[name][0]

    def sides(self, name):
        """Archivo's side bearings for a glyph, in font units."""
        x0, _, x1, _ = bounds(path_of(self.gs, name))
        return x0, self.advance(name) - x1

    def dot_squares(self, shape: pathops.Path):
        """The square dots in an Archivo outline: (centre x, centre y, side, bottom)."""
        found = []
        for c in contours(shape):
            if any(v not in (pathops.PathVerb.MOVE, pathops.PathVerb.LINE, pathops.PathVerb.CLOSE) for v in c.verbs):
                continue
            uniq = {(round(x), round(y)) for x, y in c.points}
            if len(uniq) != 4:
                continue
            xs = {x for x, _ in uniq}
            ys = {y for _, y in uniq}
            if len(xs) != 2 or len(ys) != 2:
                continue
            w, h = max(xs) - min(xs), max(ys) - min(ys)
            if not (0.7 < w / h < 1.45) or max(w, h) > 40 * U:
                continue
            found.append(((min(xs) + max(xs)) / 2, (min(ys) + max(ys)) / 2, w, min(ys)))
        return found

    def rounded(self, source: pathops.Path) -> pathops.Path:
        """An Archivo outline made monoline, its square dots made round: each
        circle sized as the full stop's change, a dot on the baseline kept
        on it."""
        dots = self.dot_squares(source)
        kept = []
        for c in contours(source):
            x0, y0, x1, y1 = c.bounds
            if any(abs((x0 + x1) / 2 - cx) < 1 and abs((y0 + y1) / 2 - cy) < 1 for cx, cy, _, _ in dots):
                continue
            kept.append(c)
        shape = pathops.Path()
        for c in kept:
            shape.addPath(c)  # as they were: a union would fill the counters
        shape = self.ysweep(shape)
        circles = []
        for cx, cy, side, bottom in dots:
            r = DOT * U * side / self.period_side
            y = r if abs(bottom) < 1 else self.y_of(cy)
            circles.append(disk(cx, y, r))
        return union(shape, *circles) if circles else shape


# ---------------------------------------------------- the wordmark's letters
#
# In wordmark units, y up, ink from x 0; scaled to font units by U.


def wm(shape: pathops.Path) -> pathops.Path:
    return moved(shape, sx=U, sy=U)


def svg_polygon(points: str, x0: float) -> pathops.Path:
    nums = [float(n) for n in re.split(r"[ ,]+", points.strip())]
    pts = [(nums[i] - x0, 100 - nums[i + 1]) for i in range(0, len(nums), 2)]
    return poly(*pts)


def wordmark_shapes():
    """O Y E Z and the full stop, read from the wordmark SVG itself."""
    svg = WORDMARK.read_text()
    circles = re.findall(r'<circle cx="([\d.]+)" cy="([\d.]+)" r="([\d.]+)"([^>]*)>', svg)
    polys = re.findall(r'<polygon points="([^"]+)"', svg)
    (ocx, ocy, orr, ostroke), (dcx, dcy, dr, _) = circles
    sw = float(re.search(r'stroke-width="([\d.]+)"', ostroke).group(1))
    ro, ri = float(orr) + sw / 2, float(orr) - sw / 2
    shapes = {"O": ring(ro, 100 - float(ocy), ro, ri)}
    for name, pts in zip("YEZ", polys):
        x0 = min(float(n) for n in re.split(r"[ ,]+", pts.strip())[0::2])
        shapes[name] = svg_polygon(pts, x0)
    shapes["period"] = disk(float(dr), 100 - float(dcy), float(dr))
    # Ink positions in the wordmark, for the spacing check.
    lefts = {"O": float(ocx) - ro, "period": float(dcx) - float(dr)}
    for name, pts in zip("YEZ", polys):
        lefts[name] = min(float(n) for n in re.split(r"[ ,]+", pts.strip())[0::2])
    return shapes, lefts


# F's middle bar, a little lower than E's (37) to give it a character of
# its own; the gap it leaves under the top bar is C's mouth.
F_MID = 32
F_GAP = (100 - T) - (F_MID + T)  # 16


def letter_C():
    """The O's ring with a slit on the right as tall as F's gap, both ends
    cut level."""
    return minus(ring(R_OUT, 50, R_OUT, R_IN), rect(R_OUT, 50 - F_GAP / 2, 2 * R_OUT + 1, 50 + F_GAP / 2))


def letter_Q():
    """The O, and a tail as Archivo draws it: a diagonal 27 across from
    inside the ring's lower right, cut level on the baseline like every
    other letter (nothing in the font goes under it but the comma)."""
    top, bottom = (66, 24), (88, 0)  # the stroke's centre line
    dx, dy = bottom[0] - top[0], top[1] - bottom[1]
    w = across(TD, dx, dy)
    tail = poly(
        (top[0] - w / 2, top[1]),
        (top[0] + w / 2, top[1]),
        (bottom[0] + w / 2, bottom[1]),
        (bottom[0] - w / 2, bottom[1]),
    )
    return union(ring(R_OUT, 50, R_OUT, R_IN), tail)


def letter_F(e: pathops.Path):
    """The E without its bottom bar, its middle bar at F_MID."""
    _, _, w, _ = bounds(e)
    return union(rect(0, 0, T, 100), rect(0, 100 - T, w, 100), rect(0, F_MID, w - 8, F_MID + T))


def _tangent(cx, cy, r, px, py, side):
    """Where a line from (px, py) touches the circle, on the left (side -1)
    or the right (side 1) as seen from the point."""
    dx, dy = cx - px, cy - py
    dist = math.hypot(dx, dy)
    a = math.atan2(dy, dx) - side * math.asin(r / dist)
    # the touch point is perpendicular to the line from the point
    t = math.sqrt(dist * dist - r * r)
    return px + t * math.cos(a), py + t * math.sin(a)


def letter_comma():
    """The full stop with a tail: two lines tangent to the dot running down
    and to the left, to a level cut under the baseline."""
    r = DOT
    cut_y, cut_x0, cut_x1 = -26, 1, 13
    right = _tangent(r, r, r, cut_x1, cut_y, 1)
    left = _tangent(r, r, r, cut_x0, cut_y, -1)
    hull = poly((cut_x0, cut_y), (cut_x1, cut_y), right, (r, r), left)
    return union(disk(r, r, r), hull)


def letter_Oslash():
    """The O and a slash through it, 27 across, cut level beyond the ring."""
    lo, hi = -6, 106
    run = 100 + 2 * 6
    w = across(TD, run - 0, hi - lo)
    slash = poly((-6, lo), (-6 + w, lo), (106, hi), (106 - w, hi))
    return union(ring(R_OUT, 50, R_OUT, R_IN), slash)


def letter_OE(e: pathops.Path):
    """Œ: the O's left half, and the E standing where its right half was."""
    half = clip(ring(R_OUT, 50, R_OUT, R_IN), rect(-1, -1, R_OUT, 101))
    return union(half, moved(e, dx=R_OUT))


# ------------------------------------------------------------------- the build

# Punctuation set on the capitals' height by default, since the font is
# capitals only: Archivo's case forms take their code points.
CASE_DEFAULTS = ["hyphen", "uni00AD", "uni2011", "endash", "emdash", "exclamdown", "questiondown"]


# The letters drawn from the wordmark's O and E rather than taken from
# Archivo: David's call on the specimen (ss01 shows Archivo's).
DERIVED = ["C", "G", "Q", "F"]

# Letters Archivo draws with a comma below (Latvian, Romanian).
COMMA_BELOW = [0x122, 0x136, 0x13B, 0x145, 0x156]


def new_letters(font: Font):
    """The glyphs drawn from the wordmark, in font units, ink from x 0, with
    the Archivo glyph whose side bearings each takes."""
    shapes, _ = wordmark_shapes()
    e = shapes["E"]
    return {
        "O": (wm(shapes["O"]), "O"),
        "Y": (wm(shapes["Y"]), "Y"),
        "E": (wm(e), "E"),
        "Z": (wm(shapes["Z"]), "Z"),
        "period": (wm(shapes["period"]), "period"),
        **{
            name: shape
            for name, shape in {
                "C": (wm(letter_C()), "C"),
                "G": (letter_G(font), "G"),
                "Q": (wm(letter_Q()), "Q"),
                "F": (wm(letter_F(e)), "F"),
            }.items()
            if name in DERIVED
        },
        "Oslash": (wm(letter_Oslash()), "O"),
        "OE": (wm(letter_OE(e)), "OE"),
        **comma_family(font),
    }


def comma_family(font: Font):
    """The comma, and every mark made from it: the quotes are commas raised
    (and turned for the opening ones), the semicolon a comma under a dot."""
    comma = letter_comma()
    _, _, w, top = bounds(comma)
    pair = 8  # between the two commas of a double quote
    raised = moved(comma, dy=100 - top)
    turned = moved(comma, sx=-1, sy=-1)
    turned = moved(turned, dy=100 - bounds(turned)[3])

    def double(one):
        x0, _, x1, _ = bounds(one)
        return union(one, moved(one, dx=x1 - x0 + pair))

    # the semicolon's dot where the colon's is, over the comma's dot
    upper = max(font.dot_squares(path_of(font.gs, "colon")), key=lambda d: d[1])
    dot_y = font.y_of(upper[1]) / U
    semicolon = union(comma, disk(DOT, dot_y, DOT))
    return {
        "comma": (wm(comma), "comma"),
        "quotesinglbase": (wm(comma), "quotesinglbase"),
        "quoteright": (wm(raised), "quoteright"),
        "quoteleft": (wm(turned), "quoteleft"),
        "quotedblbase": (wm(double(comma)), "quotedblbase"),
        "quotedblright": (wm(double(raised)), "quotedblright"),
        "quotedblleft": (wm(double(turned)), "quotedblleft"),
        "semicolon": (wm(semicolon), "semicolon"),
    }


def ink_runs(shape: pathops.Path, x: float) -> list[tuple[float, float]]:
    """Where a vertical line at x crosses ink: (bottom, top), from the bottom."""
    x0, y0, x1, y1 = bounds(shape)
    hit = clip(shape, rect(x - 0.5, y0 - 1, x + 0.5, y1 + 1))
    return sorted((c.bounds[1], c.bounds[3]) for c in contours(hit))


def archivo_G(font: Font) -> pathops.Path:
    """Archivo's G, made monoline like every other letter, with its slit
    where Archivo has it: thickening the horizontals grows the bar up and
    the terminal down until the slit all but closes, so the slit is cut
    back to Archivo's own, scaled to the cap. In font units, ink from x 0."""
    raw = path_of(font.gs, "G")
    x0, _, x1, _ = bounds(raw)
    bar, terminal = ink_runs(raw, x0 + (x1 - x0) * 0.85)[:2]  # the bar and side, then the terminal
    g = font.rounded(raw)
    # from inside the counter (past the bowl's left stroke) to the right edge
    g = minus(g, rect(x0 + (x1 - x0) * 0.32, font.y_of(bar[1]), x1 + 1, font.y_of(terminal[0])))
    return moved(g, dx=-bounds(g)[0])


# How round G's bowl is: the cubic handle of its quarter curves, from the
# O's circle (KAPPA, 0.55) to about Archivo's own (0.70). A little rounder
# than Archivo's, to recall the O.
G_ROUND = 0.64


def squircle(cx, cy, a, b, h) -> pathops.Path:
    """An oval of half sizes a and b, its four quarters cubic curves whose
    handles are h of the half size: a circle at KAPPA, squarer above."""
    p = pathops.Path()
    pen = p.getPen()
    pen.moveTo((cx + a, cy))
    pen.curveTo((cx + a, cy + h * b), (cx + h * a, cy + b), (cx, cy + b))
    pen.curveTo((cx - h * a, cy + b), (cx - a, cy + h * b), (cx - a, cy))
    pen.curveTo((cx - a, cy - h * b), (cx - h * a, cy - b), (cx, cy - b))
    pen.curveTo((cx + h * a, cy - b), (cx + a, cy - h * b), (cx + a, cy))
    pen.closePath()
    return p


def ink_across(shape: pathops.Path, y: float) -> list[tuple[float, float]]:
    """Where a level line at y crosses ink: (left, right), from the left."""
    x0, _, x1, _ = bounds(shape)
    hit = clip(shape, rect(x0 - 1, y - 0.5, x1 + 1, y + 0.5))
    return sorted((c.bounds[0], c.bounds[2]) for c in contours(hit))


def letter_G(font: Font) -> pathops.Path:
    """Archivo's G with a rounder bowl: its bar, its straight side down to
    the spur, its slit and its width, measured from Archivo's (made
    monoline), around a bowl drawn as an oval G_ROUND round, stroke 26, on
    the cap and baseline like the O. In font units, ink from x 0."""
    g = archivo_G(font)
    _, _, w, _ = bounds(g)
    side, terminal = ink_runs(g, w * 0.85)[:2]
    bar_top, cut = side[1], terminal[0]
    bar_left = ink_across(g, bar_top - U)[1][0]
    bar_bottom = ink_runs(g, bar_left + U)[1][0]
    side_left = ink_across(g, U / 2)[-1][0]
    a, b, t = w / 2, 50 * U, T * U
    bowl = minus(squircle(a, b, a, b, G_ROUND), squircle(a, b, a - t, b - t, G_ROUND))
    bowl = minus(bowl, rect(a, bar_top, w + 1, cut))
    return union(bowl, rect(bar_left, bar_bottom, w, bar_top), rect(side_left, 0, w, bar_top))


def white(shape: pathops.Path, side: int, depth: float = 20 * U, step: float = U) -> float:
    """How much room a side leaves, on average over the cap height: at each
    height, the distance from the glyph's outermost ink on that side (-1
    left, 1 right) in to its outline, up to a depth, so an open side (C, L)
    does not count as a hole."""
    x0, _, x1, _ = bounds(shape)
    total, n = 0.0, 0
    y = step / 2
    while y < CAP_FU:
        band = clip(shape, rect(x0 - 1, y - step / 2, x1 + 1, y + step / 2))
        if band.points:
            bx0, _, bx1, _ = band.bounds
            d = bx0 - x0 if side < 0 else x1 - bx1
        else:
            d = depth
        total += min(d, depth)
        n += 1
        y += step
    return total / n


def optical_sides(font: Font, shape: pathops.Path, like: str):
    """Side bearings that leave the room Archivo's own glyph leaves: its
    side bearing, plus the white it holds inside that side, minus the white
    the new shape holds. A perfect circle holds more than Archivo's squarish
    O at its shoulders, so it sits closer."""
    lsb, rsb = font.sides(like)
    ref = path_of(font.gs, like)
    return (
        lsb + white(ref, -1) - white(shape, -1),
        rsb + white(ref, 1) - white(shape, 1),
    )


def placed(shape: pathops.Path, lsb: float, rsb: float):
    x0, _, x1, _ = bounds(shape)
    return moved(shape, dx=lsb - x0), round(lsb + (x1 - x0) + rsb)


def accented_bases(font: Font, changed: set[str]) -> dict[str, str]:
    """Accented glyphs whose base letter is a changed one: {glyph: base glyph}."""
    out = {}
    for code, name in font.cmap.items():
        dec = unicodedata.decomposition(chr(code)).split()
        if not dec or dec[0].startswith("<"):
            continue
        base = font.cmap.get(int(dec[0], 16))
        while base and base not in changed:
            inner = unicodedata.decomposition(chr(int(dec[0], 16))).split()
            if not inner or inner[0].startswith("<"):
                base = None
                break
            dec = inner
            base = font.cmap.get(int(dec[0], 16))
        if base in changed and name not in changed:
            out[name] = base
    return out


def build_glyphs(font: Font):
    """Every glyph's outline and advance, in font units."""
    out: dict[str, tuple[pathops.Path, int]] = {}
    new = new_letters(font)
    for name, (shape, like) in new.items():
        out[name] = placed(shape, *optical_sides(font, shape, like))

    for name, base in accented_bases(font, set(new)).items():
        old_base = path_of(font.gs, base)
        old = path_of(font.gs, name)
        marks = minus(old, old_base)
        lost = minus(old_base, old)
        if lost.points and abs(lost.area) > 0.01 * abs(old_base.area):
            sys.exit(f"{name}: does not hold {base} where expected")
        new_base, advance = out[base]
        ox0, _, ox1, _ = bounds(old_base)
        nx0, _, nx1, _ = bounds(new_base)
        shift = (nx0 + nx1) / 2 - (ox0 + ox1) / 2
        out[name] = (union(new_base, moved(marks_of(font, marks, name), dx=shift)), advance)

    for name in font.order:
        if name in comma_below_names(font) and name not in out:
            out[name] = (marks_of(font, path_of(font.gs, name), name), font.advance(name))

    for name in font.order:
        if name not in out:
            out[name] = (font.rounded(path_of(font.gs, name)), font.advance(name))

    for name in ("space", "uni00A0"):
        out[name] = (pathops.Path(), round(SPACE * U))

    # The other call on C G Q F, for the specimen: Archivo's own, monoline.
    for name in DERIVED:
        out[f"{name}.ss01"] = (font.rounded(path_of(font.gs, name)), font.advance(name))
    return out


def comma_below_names(font: Font) -> set[str]:
    return {font.cmap[c] for c in COMMA_BELOW}


def marks_of(font: Font, shape: pathops.Path, name: str) -> pathops.Path:
    """Archivo's outline made ours, and for a letter with a comma below
    (Latvian, Romanian), that comma made ours: the same height, its dot
    centred where Archivo's head was."""
    if not shape.points:
        return shape
    if name not in comma_below_names(font):
        return font.rounded(shape)
    above, below = pathops.Path(), pathops.Path()
    for c in contours(shape):
        (above if c.bounds[3] > 1 else below).addPath(c)
    x0, y0, x1, y1 = bounds(font.ysweep(below))
    comma = letter_comma()
    cx0, cy0, cx1, cy1 = bounds(comma)
    k = min((y1 - y0) / (cy1 - cy0), (x1 - x0) / (cx1 - cx0)) / U
    mark = moved(comma, sx=U * k, sy=U * k)
    mark = moved(mark, dx=(x0 + x1) / 2 - DOT * U * k, dy=y1 - cy1 * U * k)
    return union(font.rounded(above), mark) if above.points else mark


def pair_kern(gpos, left: str, right: str) -> int:
    """What Archivo's kern feature already gives a pair (left to right)."""
    table = gpos.table
    lookups = set()
    for fr in table.FeatureList.FeatureRecord:
        if fr.FeatureTag == "kern":
            lookups.update(fr.Feature.LookupListIndex)
    total = 0
    for i in sorted(lookups):
        lookup = table.LookupList.Lookup[i]
        for st in lookup.SubTable:
            if lookup.LookupType == 9:
                st = st.ExtSubTable
            if left not in st.Coverage.glyphs:
                continue
            if st.Format == 1:
                pairs = st.PairSet[st.Coverage.glyphs.index(left)].PairValueRecord
                hit = next((p for p in pairs if p.SecondGlyph == right), None)
                if hit is None:
                    continue
                total += getattr(hit.Value1, "XAdvance", 0) or 0
                break
            c1 = st.ClassDef1.classDefs.get(left, 0)
            c2 = st.ClassDef2.classDefs.get(right, 0)
            total += getattr(st.Class1Record[c1].Class2Record[c2].Value1, "XAdvance", 0) or 0
            break
    return total


def spacing_kerns(font: Font, glyphs) -> dict[tuple[str, str], int]:
    """Pairs that set OYEZ. on the wordmark at the brand's tracking: what to
    add to Archivo's kerning so each gap is the mark's."""
    tracking = TRACKING * font.src["head"].unitsPerEm
    kerns = {}
    for (a, b), gap in WORDMARK_GAPS.items():
        sa, adv_a = glyphs[a]
        sb, _ = glyphs[b]
        rsb = adv_a - bounds(sa)[2]
        lsb = bounds(sb)[0]
        now = rsb + lsb + tracking + pair_kern(font.src["GPOS"], a, b)
        kerns[(a, b)] = round(gap * U - now)
    return kerns


# The least room between two letters set at the brand's tracking: at -4.5%,
# T's bars meet the next T's, A's feet the next A's. Where two edges face
# each other in parallel (the gap steady within PARALLEL over GAP_SPAN of
# height: two bars, two diagonals), at least MIN_GAP; anywhere else (two
# rounds, two feet spreading apart), at least MIN_TOUCH, so the rounds keep
# their optical spacing.
MIN_GAP = 4
GAP_SPAN = 20
PARALLEL = 0.75
MIN_TOUCH = 1


def _profile(shape: pathops.Path, side: int, step: float) -> dict[int, float]:
    """The ink's outermost x on one side (-1 left, 1 right), band by band."""
    out = {}
    if not shape.points:
        return out
    _, y0, _, y1 = bounds(shape)
    for band in range(math.floor(y0 / step), math.ceil(y1 / step)):
        hit = clip(shape, rect(-4000, band * step, 8000, (band + 1) * step))
        if hit.points:
            hx0, _, hx1, _ = hit.bounds
            out[band] = hx1 if side > 0 else hx0
    return out


def collision_kerns(font: Font, glyphs, kerns) -> dict[tuple[str, str], int]:
    """Pairs of capitals and digits that would come closer than MIN_GAP at
    the brand's tracking, and what to add so they do not."""
    tracking = TRACKING * font.src["head"].unitsPerEm
    step = 2 * U
    names = sorted(
        {
            font.cmap[c]
            for c in UNICODES
            if c in font.cmap and (chr(c).isupper() or chr(c).isdigit()) and chr(c).isalnum()
        }
    )
    left = {n: _profile(glyphs[n][0], -1, step) for n in names}
    right = {n: _profile(glyphs[n][0], 1, step) for n in names}
    gpos = font.src["GPOS"]
    out = {}
    for a in names:
        for b in names:
            shared = right[a].keys() & left[b].keys()
            if not shared:
                continue
            offset = glyphs[a][1] + tracking + pair_kern(gpos, a, b) + kerns.get((a, b), 0)
            gaps = {y: left[b][y] + offset - right[a][y] for y in shared}
            need = MIN_TOUCH * U - min(gaps.values())
            span = round(GAP_SPAN * U / step)
            for y in gaps:
                window = [gaps[y + i] for i in range(span) if y + i in gaps]
                if len(window) == span and max(window) - min(window) < PARALLEL * U:
                    need = max(need, MIN_GAP * U - min(window))
            if need > 0:
                if (a, b) in kerns:
                    sys.exit(f"{a} {b}: the wordmark's pair would collide")
                out[(a, b)] = math.ceil(need)
    return out


def add_kerns(font: TTFont, kerns: dict[tuple[str, str], int]):
    """Append a pair lookup to the kern feature: it adds to Archivo's."""
    gpos = font["GPOS"].table
    pairs = {(a, b): (otl.buildValue({"XAdvance": v}), None) for (a, b), v in kerns.items()}
    subtables = otl.buildPairPosGlyphs(pairs, font.getReverseGlyphMap())
    lookup = otl.buildLookup(subtables)
    gpos.LookupList.Lookup.append(lookup)
    gpos.LookupList.LookupCount = len(gpos.LookupList.Lookup)
    index = gpos.LookupList.LookupCount - 1
    for fr in gpos.FeatureList.FeatureRecord:
        if fr.FeatureTag == "kern":
            fr.Feature.LookupListIndex.append(index)
            fr.Feature.LookupCount = len(fr.Feature.LookupListIndex)


def add_feature(font: TTFont, tag: str, mapping: dict[str, str]):
    """A single-substitution feature on every script and language."""
    gsub = font["GSUB"].table
    gsub.LookupList.Lookup.append(otl.buildLookup([otl.buildSingleSubstSubtable(mapping)]))
    gsub.LookupList.LookupCount = len(gsub.LookupList.Lookup)
    feature = otTables.Feature()
    feature.FeatureParams = None
    feature.LookupListIndex = [gsub.LookupList.LookupCount - 1]
    feature.LookupCount = 1
    record = otTables.FeatureRecord()
    record.FeatureTag = tag
    record.Feature = feature
    gsub.FeatureList.FeatureRecord.append(record)
    gsub.FeatureList.FeatureCount = len(gsub.FeatureList.FeatureRecord)
    index = gsub.FeatureList.FeatureCount - 1
    for sr in gsub.ScriptList.ScriptRecord:
        langs = [sr.Script.DefaultLangSys] + [r.LangSys for r in sr.Script.LangSysRecord]
        for ls in langs:
            if ls is not None:
                ls.FeatureIndex.append(index)
                ls.FeatureCount = len(ls.FeatureIndex)


def write_font(font: Font, glyphs, kerns, out_dir: Path):
    src = font.src
    order = font.order + [g for g in glyphs if g not in font.order]
    charstrings, metrics = {}, {}
    for name in order:
        shape, advance = glyphs[name]
        pen = T2CharStringPen(advance, None)
        shape.draw(pen)
        charstrings[name] = pen.getCharString()
        metrics[name] = (advance, round(bounds(shape)[0]) if shape.points else 0)

    cmap = dict(font.cmap)
    for name in CASE_DEFAULTS:
        case = f"{name}.case"
        for code, glyph in font.cmap.items():
            if glyph == name and case in glyphs:
                cmap[code] = case

    archivo_copyright = src["name"].getDebugName(0)
    names = {
        "copyright": f"{archivo_copyright}. {COPYRIGHT}",
        "familyName": "Oyez Display",
        "styleName": "Regular",
        "uniqueFontIdentifier": "OyezDisplay-Regular",
        "fullName": "Oyez Display",
        "psName": "OyezDisplay-Regular",
        "version": "Version 1.000",
        "description": (
            f"Archivo (weight {WGHT}, width {WDTH}) made monoline, with the oyez "
            "wordmark's O Y E Z and round dots."
        ),
        "licenseDescription": (
            "This Font Software is licensed under the SIL Open Font License, Version 1.1. "
            "This license is available with a FAQ at: https://openfontlicense.org"
        ),
        "licenseInfoURL": "https://openfontlicense.org",
    }
    fb = FontBuilder(src["head"].unitsPerEm, isTTF=False)
    fb.setupGlyphOrder(order)
    fb.setupCharacterMap(cmap)
    fb.setupNameTable(names)
    fb.setupCFF(names["psName"], {"FullName": names["fullName"]}, charstrings, {})
    fb.setupHorizontalMetrics(metrics)
    hhea = src["hhea"]
    fb.setupHorizontalHeader(ascent=hhea.ascent, descent=hhea.descent, lineGap=hhea.lineGap)
    os2 = src["OS/2"]
    fb.setupOS2(
        version=4,
        sTypoAscender=os2.sTypoAscender,
        sTypoDescender=os2.sTypoDescender,
        sTypoLineGap=os2.sTypoLineGap,
        usWinAscent=os2.usWinAscent,
        usWinDescent=os2.usWinDescent,
        sCapHeight=CAP_FU,
        sxHeight=CAP_FU,
        usWeightClass=400,
        fsSelection=0x40 | 0x80,
        achVendID="OYEZ",
    )
    fb.setupPost(keepGlyphNames=False)
    for tag in ("GDEF", "GSUB", "GPOS"):
        fb.font[tag] = src[tag]
    add_kerns(fb.font, kerns)
    add_feature(fb.font, "ss01", {g.split(".")[0]: g for g in glyphs if g.endswith(".ss01")})

    opts = subset.Options()
    opts.layout_features = ["kern", "tnum", "pnum", "lnum", "zero", "frac", "ss01"]
    opts.name_IDs = ["*"]
    opts.notdef_outline = True
    opts.glyph_names = True
    opts.drop_tables += ["DSIG"]
    sub = subset.Subsetter(opts)
    sub.populate(unicodes=UNICODES)
    sub.subset(fb.font)

    # Archivo's own dates, so the same source builds the same bytes.
    fb.font.recalcTimestamp = False
    fb.font["head"].created = src["head"].created
    fb.font["head"].modified = src["head"].modified
    otf = out_dir / "OyezDisplay.otf"
    fb.font.save(otf)
    fb.font.flavor = "woff2"
    fb.font.save(out_dir / "OyezDisplay.woff2")
    fb.font.flavor = None
    write_licence(out_dir / "OFL.txt")
    return TTFont(otf)


def write_licence(out: Path):
    """Archivo's OFL with our copyright line under theirs, as the OFL asks of
    a modified version."""
    lines = (CACHE / "OFL.txt").read_text().splitlines(keepends=True)
    out.write_text(lines[0] + COPYRIGHT + "\n" + "".join(lines[1:]))


def check_wordmark(built: TTFont):
    """Set OYEZ. at the brand's tracking and compare it with the wordmark SVG,
    within one wordmark unit: where each letter's ink starts, and its outline
    (the area between the two outlines over the shape's bounding perimeter,
    at least their mean distance apart)."""
    shapes, lefts = wordmark_shapes()
    gs = built.getGlyphSet()
    hmtx = built["hmtx"]
    rows = {}
    gpos = built["GPOS"]
    tracking = TRACKING * built["head"].unitsPerEm
    x = 0.0
    origin = None
    worst = 0.0
    for prev, name in zip([None, "O", "Y", "E", "Z"], ["O", "Y", "E", "Z", "period"]):
        if prev is not None:
            x += hmtx[prev][0] + tracking + pair_kern(gpos, prev, name)
        glyph = path_of(gs, name)
        x0, _, _, _ = bounds(glyph)
        ink = (x + x0) / U
        if origin is None:
            origin = ink - lefts[name]
        where = ink - origin
        drift = abs(where - lefts[name])
        # the outline itself: the glyph against the mark's shape, both from x 0
        ours = moved(glyph, dx=-x0 / U, sx=1 / U, sy=1 / U)
        theirs = shapes[name]
        theirs = moved(theirs, dx=-bounds(theirs)[0])
        diff = union(minus(ours, theirs), minus(theirs, ours))
        off = abs(diff.area) / _perimeter(theirs) if diff.points else 0.0
        worst = max(worst, drift, off)
        rows[name] = (round(where, 2), lefts[name], round(off, 3))
    for name, (got, want, off) in rows.items():
        print(f"  {name:7} ink at {got:7.2f}, wordmark {want:6.1f}, outline off by {off:.3f}")
    if worst > 1:
        sys.exit(f"OYEZ. is {worst:.2f} units off the wordmark (at most 1)")
    print(f"OYEZ. matches the wordmark within {worst:.2f} units")


def _perimeter(shape: pathops.Path) -> float:
    x0, y0, x1, y1 = bounds(shape)
    return 2 * ((x1 - x0) + (y1 - y0))


def main():
    font = Font(fetch())
    print(f"Archivo at wght {WGHT} wdth {WDTH}: horizontals +{2 * font.d / U:.2f} units, scaled {font.sy:.4f}")
    glyphs = build_glyphs(font)
    kerns = spacing_kerns(font, glyphs)
    print("spacing kerns (font units):", {f"{a}{b}": v for (a, b), v in kerns.items()})
    guard = collision_kerns(font, glyphs, kerns)
    print(f"{len(guard)} pairs kept {MIN_GAP} units apart")
    kerns.update(guard)
    built = write_font(font, glyphs, kerns, HERE)
    print(f"OyezDisplay.otf: {len(built.getGlyphOrder())} glyphs")
    check_wordmark(built)


if __name__ == "__main__":
    main()
