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
import io
import math
import re
import sys
import unicodedata
import urllib.request
from pathlib import Path

import pathops
from fontTools import subset
from fontTools.fontBuilder import FontBuilder
from fontTools.misc.bezierTools import splitCubicAtT
from fontTools.otlLib import builder as otl
from fontTools.pens.basePen import BasePen
from fontTools.pens.recordingPen import RecordingPen
from fontTools.pens.roundingPen import RoundingPen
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

# The least white thickening may leave where Archivo leaves some: a 6's
# terminal over its bowl, the plus over the bar of ±.
KEEP_WHITE = 5

# The brand sets titles at -4.5% tracking: at that tracking, OYEZ. set in the
# font lands on the wordmark's positions. A statement in sentence case is
# set at -2% (oyez-site, .statement).
TRACKING = -0.045
STATEMENT_TRACKING = -0.02
UPM = 1000  # Archivo's units per em

# A word space: a third of the O. Archivo's (25 units) lets words run
# together at the brand's tracking.
SPACE = 100 / 3

# The wordmark's gaps between ink, measured from its SVG.
WORDMARK_GAPS = {("O", "Y"): -4, ("Y", "E"): 12, ("E", "Z"): 12, ("Z", "period"): 12}

KAPPA = 4 * (math.sqrt(2) - 1) / 3

# What the font holds: capitals and lowercase (Latin-1 and Latin Extended-A),
# digits and punctuation. Titles are set in capitals; the lowercase is for a
# statement in sentence case (David, 12 December 2026).
UNICODES = (
    [*range(0x20, 0x7F)]
    + [c for c in range(0xA0, 0x100) if c not in (0xAD,)]
    + [*range(0x100, 0x17F), 0x237]
    # Google Fonts' Latin Core besides: Romanian's comma below, Welsh's W and
    # Y, the capital sharp s, the minus, and the accents on their own. Not
    # its combining accents: they need mark positioning the font does not
    # carry, and every accented letter is there whole.
    + [0x218, 0x219, 0x21A, 0x21B, 0x1E80, 0x1E81, 0x1E82, 0x1E83, 0x1E84, 0x1E85, 0x1E9E, 0x1EF2, 0x1EF3]
    + [0x2212, 0x2C6, 0x2C7, 0x2C9, *range(0x2D8, 0x2DE)]
    + [0x2013, 0x2014, 0x2018, 0x2019, 0x201A, 0x201C, 0x201D, 0x201E]
    + [0x2022, 0x2026, 0x2039, 0x203A, 0x20AC, 0x2122, 0x2190, 0x2192]
    + [0x2318]  # ⌘, which Archivo has not: "⌘-click everything"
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


def clean(shape: pathops.Path) -> pathops.Path:
    """An outline as the font stores it: overlaps merged, each contour wound
    as PostScript wants, a point at every curve's extremes, on whole units,
    and nothing the rounding leaves behind: a sliver, a segment of no
    length, a point on a straight line, a step back and forth."""
    rounded = pathops.Path()
    shape.draw(_Explicit(RoundingPen(rounded.getPen())))
    out = pathops.Path()
    pen = out.getPen()
    for c in contours(union(rounded)):
        if abs(c.area) < 4:
            continue
        rec = _Explicit()
        c.draw(rec)
        start = rec.value[0][1][0]
        segs, last = [], start
        for op, args in rec.value[1:]:
            if op == "closePath":
                break
            seg = (last, *args)
            if op == "qCurveTo":  # as a cubic
                p0, q, p1 = seg
                seg = (p0, _lerp(p0, q, 2 / 3), _lerp(p1, q, 2 / 3), p1)
            segs.extend(_at_extremes(seg))
            last = args[-1]
        if last != start:
            segs.append((last, start))
        _draw_clean(pen, _tidy([tuple((round(x), round(y)) for x, y in seg) for seg in segs]))
    return out


def _lerp(a, b, t):
    return (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t)


def _at_extremes(seg):
    """A cubic split where it turns level or upright between its ends and
    reaches past them by more than half a unit."""
    if len(seg) != 4:
        return [seg]
    ts = []
    for axis in (0, 1):
        a, b, c, d = (p[axis] for p in seg)
        # the derivative's roots: 3(-a+3b-3c+d) t^2 + 6(a-2b+c) t + 3(b-a)
        qa, qb, qc = -a + 3 * b - 3 * c + d, 2 * (a - 2 * b + c), b - a
        if abs(qa) < 1e-9:
            roots = [-qc / qb] if abs(qb) > 1e-9 else []
        else:
            disc = qb * qb - 4 * qa * qc
            roots = [(-qb + sign * math.sqrt(disc)) / (2 * qa) for sign in (1, -1)] if disc >= 0 else []
        for t in roots:
            if 0.01 < t < 0.99:
                v = _bezier(seg, t)[0][axis]
                if v < min(a, d) - 0.5 or v > max(a, d) + 0.5:
                    ts.append(t)
    if not ts:
        return [seg]
    return list(splitCubicAtT(*seg, *sorted(ts)))


def _tidy(segs):
    """Segments on whole units without the rounding's debris: no segment of
    no length, no curve too small to curve (under 5 units), no line under three units (the
    next segment starts where it started), no point off a straight line by
    half a unit or less (a unit, beside a short step), no short step back
    on itself."""
    out = []
    for seg in segs:
        if all(pt == seg[0] for pt in seg[1:]):
            continue
        if len(seg) == 4 and max(math.dist(seg[0], pt) for pt in seg[1:]) < 5:
            seg = (seg[0], seg[-1])
        out.append(seg)
    i = 0
    while len(out) > 2 and i < len(out):
        a, b = out[i - 1], out[i]
        if len(b) == 2 and math.dist(*b) < 3:
            nxt = (i + 1) % len(out)
            out[nxt] = (b[0], *out[nxt][1:])
            del out[i]
            i = max(i - 1, 0)
            continue
        if len(a) == 2 and len(b) == 2:
            u = (a[1][0] - a[0][0], a[1][1] - a[0][1])
            v = (b[1][0] - b[0][0], b[1][1] - b[0][1])
            lu, lv = math.hypot(*u), math.hypot(*v)
            cos = (u[0] * v[0] + u[1] * v[1]) / (lu * lv)
            chord = math.dist(a[0], b[1])
            off = abs(u[0] * v[1] - u[1] * v[0]) / chord if chord else 0.0
            # a level or upright line (longer than a step) stays so: it does
            # not absorb a slanted one
            square = ((0 in u and lu >= 12) or (0 in v and lv >= 12)) and 0 not in (
                b[1][0] - a[0][0],
                b[1][1] - a[0][1],
            )
            # a short step a unit off the line (a mitred corner's), or any point half a unit off it
            on_line = cos > 0 and off <= (1.0 if min(lu, lv) < 12 else 0.5) and not square
            step_back = cos < -0.85 and min(lu, lv) < 12
            if step_back and square:
                # the short step goes; the level or upright line ends (or
                # starts) square with where the step went
                if 0 in u and lu >= 12:
                    end = (a[0][0], b[1][1]) if u[0] == 0 else (b[1][0], a[0][1])
                    out[i - 1] = (a[0], end)
                    nxt = (i + 1) % len(out)
                    out[nxt] = (end, *out[nxt][1:])
                else:
                    start = (b[1][0], a[0][1]) if v[0] == 0 else (a[0][0], b[1][1])
                    out[i] = (start, b[1])
                    prev = (i - 2) % len(out)
                    out[prev] = (*out[prev][:-1], start)
                    del out[i - 1]
                    i = max(i - 1, 0)
                    continue
                del out[i]
                i = max(i - 1, 0)
                continue
            if on_line or step_back:
                out[i - 1] = (a[0], b[1])
                del out[i]
                i = max(i - 1, 0)
                continue
        i += 1
    return [seg for seg in out if seg[0] != seg[-1]]


def _draw_clean(pen, segs):
    if len(segs) < 2:
        return
    pen.moveTo(segs[0][0])
    for seg in segs:
        if len(seg) == 2:
            pen.lineTo(seg[1])
        else:
            pen.curveTo(*seg[1:])
    pen.closePath()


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


def offset_grown(shape: pathops.Path, delta: float) -> pathops.Path:
    """An outline grown by delta every way (its edges moved out along their
    normals, its corners mitred), then scaled back into the box it had."""
    x0, y0, x1, y1 = bounds(shape)
    edge = pathops.Path()
    union(shape).draw(edge.getPen())
    edge.stroke(2 * delta, pathops.LineCap.BUTT_CAP, pathops.LineJoin.MITER_JOIN, 4)
    edge.convertConicsToQuads()
    grown = union(shape, union(edge))
    gx0, gy0, gx1, gy1 = bounds(grown)
    sx, sy = (x1 - x0) / (gx1 - gx0), (y1 - y0) / (gy1 - gy0)
    return moved(grown, dx=x0 - gx0 * sx, dy=y0 - gy0 * sy, sx=sx, sy=sy)


def letter_dollar(font: "Font") -> pathops.Path:
    """$: Archivo's S of it grown as S is, and its bar only above and below
    the S, not across it, as Archivo draws it (David, 12 December 2026):
    the bar as wide as the S's strokes grew, reaching into its top and
    bottom strokes to join them."""
    grow = OFFSET["dollar"]
    bar, *rest = sorted(contours(path_of(font.gs, "dollar")), key=lambda c: c.bounds[2] - c.bounds[0])
    s = pathops.Path()
    for c in rest:
        s.addPath(c)
    s = offset_grown(s, grow)
    bx0, by0, bx1, by1 = bar.bounds
    cx, half = (bx0 + bx1) / 2, (bx1 - bx0) / 2 + grow
    _, sy0, _, sy1 = bounds(s)
    into = 40  # font units into the S's bottom and top strokes
    return union(s, rect(cx - half, by0, cx + half, sy0 + into), rect(cx - half, sy1 - into, cx + half, by1))


def filled(shape: pathops.Path, n: int) -> pathops.Path:
    """An outline with up to n of its smallest counters filled, if they are
    pinholes (under KEEP_WHITE square): what thickening leaves where a mark
    meets its letter at a sharp angle."""
    found = solid(shape)
    biggest = max(found, key=lambda c: abs(c.area))
    holes = sorted((c for c in found if c.clockwise != biggest.clockwise), key=lambda c: abs(c.area))[:n]
    holes = [c for c in holes if abs(c.area) < (KEEP_WHITE * U) ** 2]
    out = pathops.Path()
    for c in found:
        if not any(c is h for h in holes):
            out.addPath(c)
    return out


def solid(shape: pathops.Path) -> list[pathops.Path]:
    """The contours of an outline, overlaps merged, slivers dropped: what
    shows, the counters included."""
    return [c for c in contours(union(shape)) if abs(c.area) > 2]


def across(thickness, dx, dy) -> float:
    """The level-cut width of a stroke `thickness` thick running dx across dy up."""
    return thickness * math.hypot(dx, dy) / dy


# ------------------------------------------------ the monoline transformation


def thicken_y(shape: pathops.Path, d: float, keep: float | None = None) -> pathops.Path:
    """Every edge of the outline moved d up or down, away from the ink, and
    every point to where its two moved edges meet: a level stroke grows by
    2d, a vertical one not at all, a diagonal keeps its corners on the
    baseline and the cap (A's feet, V's tops), and a round grows smoothly,
    its counters too. FreeType's emboldening, vertical only. Control points
    move with their edges, so the outline keeps its points and its curves.

    With `keep`, an edge facing white narrower than 2d + keep grows less,
    so that white stays at least `keep` tall: a terminal near a bowl (6, 9),
    two parts of a symbol (the plus and the bar of ±)."""
    rec = _Explicit()
    shape.draw(rec)
    # The ink's side of each edge: the biggest contour's direction says.
    biggest = max(contours(shape), key=lambda c: abs(c.area), default=None)
    ink_left = biggest is not None and not biggest.clockwise
    found: list[list[tuple[str, tuple]]] = []
    for op, args in rec.value:
        if op == "moveTo":
            found.append([(op, args)])
        elif op not in ("closePath", "endPath"):
            found[-1].append((op, args))
    growths = _growths(found, d, ink_left, keep) if keep is not None else [None] * len(found)
    out = pathops.Path()
    pen = out.getPen()
    for contour, growth in zip(found, growths):
        _draw_thickened(pen, contour, d, ink_left, growth)
    return union(out)


# How far along its own contour a ray's hit may be and still be the same
# counter's other side (its tip, where the white narrows to nothing), in
# multiples of the white's height: a terminal and the bowl it nears are far
# apart along the outline.
TIP_ARC = 2.5


def _segments(contour):
    """A contour's segments as Bezier point lists, the closing line included."""
    start = contour[0][1][0]
    segs, last = [], start
    for _, args in contour[1:]:
        segs.append((last, *args))
        last = args[-1]
    if last != start:
        segs.append((last, start))
    return segs


def _bezier(seg, t):
    """A segment's point and tangent at t."""
    pts = list(seg)
    while len(pts) > 2:
        pts = [(a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t) for a, b in zip(pts, pts[1:])]
    a, b = pts
    return (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t), (b[0] - a[0], b[1] - a[1])


def _growths(found, d, ink_left, keep, samples=8):
    """For each contour, each segment's growth: d, or less where a vertical
    ray from it, away from the ink, meets the outline within 2d + keep, so
    the white between keeps at least `keep`. A hit on the same contour close
    along it is the counter's own tip, and does not count."""
    # Every contour flattened, each edge with where it starts along its contour.
    flat, perimeters, sampled = [], [], []
    for ci, contour in enumerate(found):
        arc, prev = 0.0, None
        pts = []
        for si, seg in enumerate(_segments(contour)):
            for k in range(samples + 1):
                if si and not k:
                    continue
                p, tangent = _bezier(seg, k / samples)
                if prev is not None:
                    arc += math.dist(prev, p)
                    flat.append((prev, p, ci, arc - math.dist(prev, p)))
                pts.append((si, p, tangent, arc))
                prev = p
        if pts:
            first = pts[0][1]
            flat.append((prev, first, ci, arc))
            arc += math.dist(prev, first)
        perimeters.append(arc)
        sampled.append(pts)

    def ray(x, y, up, ci, arc):
        best = None
        for a, b, cj, start in flat:
            if (a[0] - x) * (b[0] - x) > 0 or a[0] == b[0]:
                continue
            t = (x - a[0]) / (b[0] - a[0])
            hy = a[1] + (b[1] - a[1]) * t
            dist = (hy - y) if up else (y - hy)
            if dist <= 0.5 or (best is not None and dist >= best[0]):
                continue
            best = (dist, cj, start + math.dist(a, b) * t)
        if best is None:
            return math.inf
        dist, cj, hit = best
        if cj == ci:
            along = abs(hit - arc)
            if min(along, perimeters[ci] - along) < TIP_ARC * dist:
                return math.inf
        return dist

    out = []
    for ci, contour in enumerate(found):
        growth = [d] * (len(_segments(contour)) + 1)
        for si, p, tangent, arc in sampled[ci]:
            length = math.hypot(*tangent) or 1.0
            ny = (-tangent[0] if ink_left else tangent[0]) / length  # away from the ink
            if abs(ny) < 0.3:
                continue  # a steep edge barely grows
            dist = ray(p[0], p[1], ny > 0, ci, arc)
            growth[si] = min(growth[si], max(0.0, min(d, (dist - keep) / 2)))
        out.append(growth)
    return out


class _Explicit(BasePen, RecordingPen):
    """The outline recorded as single segments: TrueType's implied on-curve
    points (and its contours of only off-curve points) made explicit. Given
    a pen, it draws them into it as well."""

    def __init__(self, out=None):
        BasePen.__init__(self, None)
        RecordingPen.__init__(self)
        self.out = out

    def _add(self, op, args):
        self.value.append((op, args))
        if self.out is not None:
            getattr(self.out, op)(*args)

    def _moveTo(self, pt):
        self._add("moveTo", (pt,))

    def _lineTo(self, pt):
        self._add("lineTo", (pt,))

    def _qCurveToOne(self, p1, p2):
        self._add("qCurveTo", (p1, p2))

    def _curveToOne(self, p1, p2, p3):
        self._add("curveTo", (p1, p2, p3))

    def _closePath(self):
        self._add("closePath", ())

    _endPath = _closePath


def _draw_thickened(pen, contour, d, ink_left, growth=None):
    pts = [pt for _, args in contour for pt in args]
    on = [i == len(args) - 1 for _, args in contour for i in range(len(args))]
    # Each point's segment (the moveTo is 0): an edge grows as the segment
    # its far end belongs to, the closing edge as the closing segment.
    seg_of = [k for k, (_, args) in enumerate(contour) for _ in args]
    closing = len(pts) > 1 and pts[-1] == pts[0]  # a last segment back onto the start
    ring_ = pts[:-1] if closing else pts
    n = len(ring_)

    def grows(j):
        """How much the edge into ring point j grows."""
        if growth is None:
            return d
        seg = (seg_of[-1] if closing else len(contour)) if j == 0 else seg_of[j]
        return growth[seg - 1]

    new, around = [], []
    for i, p in enumerate(ring_):
        prev = next((j for j in ((i - k) % n for k in range(1, n)) if ring_[j] != p), i)
        nxt = next((j for j in ((i + k) % n for k in range(1, n)) if ring_[j] != p), i)
        around.append((prev, nxt))
        new.append(_offset_point(ring_[prev], p, ring_[nxt], grows(i), grows(nxt), ink_left))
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


def _offset_point(prev, p, nxt, d_in, d_out, ink_left):
    """Where p goes when the edges prev-p and p-nxt move d_in and d_out up or
    down, away from the ink."""

    def normal(a, b):
        dx, dy = b[0] - a[0], b[1] - a[1]
        length = math.hypot(dx, dy) or 1.0
        return (dy / length, -dx / length) if ink_left else (-dy / length, dx / length)

    n1, n2 = normal(prev, p), normal(p, nxt)
    t1, t2 = d_in * abs(n1[1]), d_out * abs(n2[1])  # a line moved d up or down moves d |ny| across
    d = max(d_in, d_out)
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


# `case` raises hyphens, dashes and ¡ ¿ to the capitals' height: titles turn
# it on (oyez-site sets it on every title); a statement in sentence case
# keeps them where the lowercase wants them.
LAYOUT_FEATURES = ["kern", "case", "tnum", "pnum", "lnum", "zero", "frac", "ss01"]


def kept_glyphs(src: TTFont) -> set[str]:
    """The glyphs of Archivo the font keeps: those of its characters, what
    its features reach from them, and the case forms it maps."""
    buf = io.BytesIO()
    src.save(buf)
    buf.seek(0)
    copy = TTFont(buf)
    opts = subset.Options()
    opts.layout_features = LAYOUT_FEATURES
    opts.notdef_outline = True
    opts.glyph_names = True
    sub = subset.Subsetter(opts)
    sub.populate(unicodes=UNICODES)
    sub.subset(copy)
    return set(copy.getGlyphOrder())


class Font:
    """Archivo instanced, and the new outlines as they are made."""

    def __init__(self, vf_path: Path):
        vf = TTFont(vf_path)
        self.src = instantiateVariableFont(vf, {"wght": WGHT, "wdth": WDTH})
        self.gs = self.src.getGlyphSet()
        self.hmtx = self.src["hmtx"]
        self.cmap = self.src.getBestCmap()
        kept = kept_glyphs(self.src)
        self.order = [g for g in self.src.getGlyphOrder() if g in kept]
        self.lowercase = {name for code, name in self.cmap.items() if chr(code).islower()}
        bare = {self.cmap[c] for c in ACCENTS if c in self.cmap}
        self.accents = {g for g in self.order if g.split(".")[0] in bare}
        # How far each horizontal grows before scaling back: (b + 2d) / (100 + 2d)
        # = T / 100 for Archivo's bar b, in font units.
        b = self.bar_thickness()
        self.d = (T * CAP_FU - 100 * b) / (2 * (100 - T)) if b < T * U else 0.0
        self.sy = CAP_FU / (CAP_FU + 2 * self.d)
        self.period_side = self.dot_squares(path_of(self.gs, "period"))[0][2]
        # A small form's size against a figure's.
        _, z0, _, z1 = bounds(path_of(self.gs, "zero.numr"))
        _, f0, _, f1 = bounds(path_of(self.gs, "zero"))
        self.small = (z1 - z0) / (f1 - f0)

    def bar_thickness(self) -> float:
        """Archivo's E: its top bar's thickness, where its stem ends."""
        ys = sorted({round(p[1], 2) for p in path_of(self.gs, "E").points})
        return CAP_FU - ys[-2]

    def ysweep(self, shape: pathops.Path, growth: float = 1.0) -> pathops.Path:
        """Archivo's outline made monoline: thickened, then back to the cap.
        Where thickening would close white Archivo leaves open (a 6's
        terminal meeting its bowl), the edges facing it grow less, so it
        keeps KEEP_WHITE. `growth` thickens it that much of the way."""
        if not shape.points:
            return shape
        d = self.d * growth
        sy = CAP_FU / (CAP_FU + 2 * d)
        swept = thicken_y(shape, d, keep=KEEP_WHITE * U)
        if len(solid(swept)) > len(solid(shape)):
            swept = filled(swept, len(solid(swept)) - len(solid(shape)))
        return moved(swept, dy=d * sy, sy=sy)

    def fitted(self, shape: pathops.Path) -> pathops.Path:
        """A small form made monoline: Archivo draws its strokes thinner, in
        proportion to its size, so it grows as much less, then is scaled
        back into the height it had."""
        if not shape.points:
            return shape
        _, y0, _, y1 = bounds(shape)
        swept = thicken_y(shape, self.d * self.small, keep=KEEP_WHITE * U * self.small)
        _, s0, _, s1 = bounds(swept)
        k = (y1 - y0) / (s1 - s0)
        return moved(swept, dy=y0 - s0 * k, sy=k)

    def growth(self, name: str) -> float:
        """How much of the capitals' growth a glyph takes: the figures and
        the lowercase less (FIGURE_GROWTH, LOWERCASE_GROWTH)."""
        base = name.split(".")[0]
        if base in FIGURES:
            return FIGURE_GROWTH
        return LOWERCASE_GROWTH if name in self.lowercase else 1.0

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

    def rounded(
        self,
        source: pathops.Path,
        sweep: bool = True,
        small: bool = False,
        growth: float = 1.0,
        dot_size: float | None = None,
    ) -> pathops.Path:
        """An Archivo outline made monoline, its square dots made round: each
        circle sized as the full stop's change, a dot on the baseline kept
        on it. Without `sweep` (an accent), only its dots change; `small`
        (a superior, a fraction's figure), it is made monoline as `fitted`
        does. With `dot_size`, a circle is that many times Archivo's square
        across (the lowercase's, LOWERCASE_DOT)."""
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
        shape = self.fitted(shape) if small else self.ysweep(shape, growth) if sweep else shape
        circles = []
        for cx, cy, side, bottom in dots:
            r = DOT * U * side / self.period_side if dot_size is None else dot_size * side / 2
            y = r if abs(bottom) < 1 else self.y_of(cy) if sweep else cy
            under = [c.bounds[3] for c in kept if c.bounds[3] < bottom and c.bounds[0] < cx < c.bounds[2]]
            if sweep and under and abs(bottom) >= 1:
                # a dot over a stem (i, j, ¡) keeps Archivo's gap to it: the
                # stem grows up, and the dot would sit on it
                top = bounds(clip(shape, rect(cx - 1, -1000, cx + 1, bottom)))[3]
                y = top + (bottom - max(under)) + r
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


# Where Q's tail meets the baseline, its centre line running from the O's
# centre: the tail points at the middle of the ring, and stops at the
# counter's edge, so nothing of it shows inside (David, 12 December 2026,
# round 6: a tail drawn at its own angle broke into the counter). Further
# out, Q sits loose before U, W and S.
Q_FOOT = 84


def letter_Q():
    """The O, and a tail 27 across on a line from the ring's centre, from
    the counter's edge out to a level cut on the baseline (nothing in the
    font goes under it but the comma)."""
    dx, dy = Q_FOOT - R_OUT, 50
    w = across(TD, dx, dy)
    band = poly((R_OUT - w / 2, 50), (R_OUT + w / 2, 50), (Q_FOOT + w / 2, 0), (Q_FOOT - w / 2, 0))
    tail = minus(band, disk(R_OUT, 50, R_IN))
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


# ⌘'s stroke: the letters' 26 would fill its loops at the cap's height, so
# it is drawn lighter, as every face draws it, its loops' and its square's
# counters alike.
COMMAND_T = 16


def letter_command():
    """⌘, as tall as a capital: a square whose sides run on past its corners
    and curl into four loops, three quarters of a circle each, tangent to
    the sides they continue. One stroke, COMMAND_T, its centre line inside
    the cap: the loops' and the square's counters as wide."""
    t = COMMAND_T
    # centre line: half the square's side a, the loops' radius r;
    # a + 4r + t = 100, and the loops' counter (2r - t) is the square's (2a - t)
    r = (100 - t) / 6
    a = r
    c = a + r  # a loop's centre, from the middle
    parts = []
    for sx in (-1, 1):
        for sy in (-1, 1):
            cx, cy = 50 + sx * c, 50 + sy * c
            loop = ring(cx, cy, r + t / 2, r - t / 2)
            # the quarter facing the middle is where the sides cross instead
            fx, fy = cx - sx * (r + t), cy - sy * (r + t)
            facing = rect(min(cx, fx), min(cy, fy), max(cx, fx), max(cy, fy))
            parts.append(minus(loop, facing))
    for s in (-1, 1):
        x = 50 + s * a
        parts.append(rect(x - t / 2, 50 - c, x + t / 2, 50 + c))
        parts.append(rect(50 - c, x - t / 2, 50 + c, x + t / 2))
    return moved(union(*parts), dx=-(50 - c - r - t / 2))


# ------------------------------------------------------------------- the build

# The letters drawn from the wordmark's O and E rather than taken from
# Archivo: David's call on the specimen (ss01 shows Archivo's).
DERIVED = ["C", "G", "Q", "F"]

# Small forms, besides the fractions' figures (.numr, .dnom): drawn lighter
# by Archivo, in proportion to their size, and made monoline in proportion.
SMALL_FORMS = [
    *("ordfeminine", "ordmasculine", "uni00B9", "uni00B2", "uni00B3"),
    *("onequarter", "onehalf", "threequarters", "trademark"),
]

# Letters Archivo draws with a comma below (Latvian, Romanian).
COMMA_BELOW = [0x122, 0x136, 0x137, 0x13B, 0x13C, 0x145, 0x146, 0x156, 0x157, 0x218, 0x219, 0x21A, 0x21B]

# The accents on their own: Archivo's, unthickened,
# as they are over the letters.
ACCENTS = [0x60, 0xA8, 0xAF, 0xB4, 0xB8, 0x2C6, 0x2C7, 0x2C9, *range(0x2D8, 0x2DE)]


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
        **lowercase_rounds(font),
    }


SLASH_LC = 0.55  # ø's slash, across, against the lowercase stem


def lowercase_rounds(font: Font):
    """o drawn as the wordmark's O is, a true ring on the baseline and the
    x-height, its stroke the lowercase stem's; c that ring opened by a level
    slit, as C is; ø and œ from it, as Ø and Œ. In font units."""
    h = bounds(font.ysweep(path_of(font.gs, "x"), LOWERCASE_GROWTH))[3]
    n = path_of(font.gs, "n")
    left, _ = ink_across(n, bounds(n)[3] / 3)[:2]
    t = left[1] - left[0]  # a lowercase stem
    o = ring(h / 2, h / 2, h / 2, h / 2 - t)
    gap = F_GAP / 100 * h
    c = minus(o, rect(h / 2, h / 2 - gap / 2, h + 1, h / 2 + gap / 2))
    # ø: a slash as Ø's, its ends cut level beyond the ring, lighter: the
    # stem's would leave the counter two slivers
    over = 6 * U * h / CAP_FU
    w = across(SLASH_LC * t, h + 2 * over, h + 2 * over)
    slash = poly((-over, -over), (-over + w, -over), (h + over, h + over), (h + over - w, h + over))
    # œ: the ring, and the e sharing its right stroke
    e = font.rounded(path_of(font.gs, "e"), growth=LOWERCASE_GROWTH)
    e = moved(e, dx=h - t - bounds(e)[0])
    return {
        "o": (o, "o"),
        "c": (c, "c"),
        "oslash": (union(o, slash), "o"),
        "oe": (union(o, e), "oe"),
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


# How deep into a side its white counts, in wordmark units: deeper, a
# round's shoulders count for more and it sits closer (20 left two O's 11
# units apart at the brand's tracking; David, 12 December 2026: 15).
WHITE_DEPTH = 15


def white(shape: pathops.Path, side: int, depth: float = WHITE_DEPTH * U, step: float = U) -> float:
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


def accented_bases(font: Font) -> dict[str, str]:
    """The accented letters the font holds: {glyph: base glyph}. An accent
    over i or j sits on the dotless one."""
    dotless = {"i": font.cmap[0x131], "j": font.cmap[0x237]}
    out = {}
    for code in UNICODES:
        name = font.cmap.get(code)
        decomposed = unicodedata.normalize("NFD", chr(code))
        if name and len(decomposed) > 1 and ord(decomposed[0]) in font.cmap:
            base = font.cmap[ord(decomposed[0])]
            out[name] = dotless.get(base, base) if code != 0x130 else base
    return out


def accented(
    font: Font, name: str, base: str, new_base: pathops.Path, drawn: bool, spaced: float
) -> pathops.Path:
    """An accented capital: its base as built, and Archivo's marks made ours,
    each where Archivo has it. A mark over the cap or under the baseline is
    Archivo's own, its dots made round: swept with its letter, it would grow
    down onto it, be pulled lower by the scaling back to the cap, and its
    light strokes (a ring's, a breve's) turn heavy and squashed. A mark
    that touches the base (an ogonek, a cedilla, Ľ's caron) is swept with
    it. A base drawn here (`drawn`: O, E, C...) carries Archivo's marks
    centred over it; Archivo's own base carries them as far as its spacing
    moved it (`spaced`)."""
    old_base = path_of(font.gs, base)
    old = path_of(font.gs, name)
    lost = minus(old_base, old)
    if lost.points and abs(lost.area) > 0.01 * abs(old_base.area):
        sys.exit(f"{name}: does not hold {base} where expected")
    above, below, touching = pathops.Path(), pathops.Path(), pathops.Path()
    for c in contours(minus(old, old_base)):
        _, y0, _, y1 = c.bounds
        if abs(c.area) < 2:
            continue
        near = union(*(moved(c, dx=dx, dy=dy) for dx, dy in ((-1, 0), (1, 0), (0, -1), (0, 1))))
        if clip(near, old_base).points:
            touching.addPath(c)
        else:
            (above if y0 > CAP_FU / 2 else below).addPath(c)
    shift = spaced
    if drawn:
        ox0, _, ox1, _ = bounds(old_base)
        nx0, _, nx1, _ = bounds(new_base)
        shift = (nx0 + nx1) / 2 - (ox0 + ox1) / 2
        if touching.points:
            touching = marks_of(font, touching, name, growth=font.growth(base))
    elif touching.points:  # Archivo's own base: thickened with its mark, as one
        if base in OFFSET:
            swept = offset_grown(union(old_base, touching), OFFSET[base])
        else:
            swept = marks_of(font, union(old_base, touching), name, growth=font.growth(base))
        new_base = moved(swept, dx=shift)
        touching = pathops.Path()
    parts = [new_base, moved(touching, dx=shift)] if touching.points else [new_base]
    if above.points:
        parts.append(moved(marks_of(font, above, name, sweep=False), dx=shift))
    if below.points:
        mark = marks_of(font, below, name, sweep=False)
        parts.append(moved(mark, dx=shift, dy=bounds(below)[3] - bounds(mark)[3]))
    return union(*parts)


def build_glyphs(font: Font):
    """Every glyph's outline and advance, in font units."""
    out: dict[str, tuple[pathops.Path, int]] = {}
    new = new_letters(font)
    for name, (shape, like) in new.items():
        out[name] = placed(shape, *optical_sides(font, shape, like))
    # ⌘, round on both sides, keeps the O's room
    o, advance = out["O"]
    out["uni2318"] = placed(wm(letter_command()), bounds(o)[0], advance - bounds(o)[2])

    # Archivo's own glyphs, made monoline, each keeping the room Archivo's
    # leaves (as the new letters do): thickening fills a round's shoulders
    # and spreads a diagonal's feet, so it would sit closer than Archivo's.
    # Tabular figures and the fractions' keep Archivo's widths.
    marked = {name: base for name, base in accented_bases(font).items() if name not in out}
    shifts: dict[str, float] = {}
    for name in font.order:
        if name in out or name in marked:
            continue
        if name in font.accents:
            out[name] = (font.rounded(path_of(font.gs, name), sweep=False), font.advance(name))
            continue
        small = name.endswith((".numr", ".dnom")) or name in SMALL_FORMS
        dot_size = LOWERCASE_DOT if name in font.lowercase else None
        if name == "dollar":
            shape = letter_dollar(font)
        elif name in OFFSET:
            shape = offset_grown(path_of(font.gs, name), OFFSET[name])
        else:
            shape = font.rounded(path_of(font.gs, name), small=small, growth=font.growth(name), dot_size=dot_size)
        if not shape.points or name.endswith(KEEP_WIDTH) or name in MATH:
            out[name] = (shape, font.advance(name))
            continue
        out[name] = placed(shape, *optical_sides(font, shape, name))
        shifts[name] = bounds(out[name][0])[0] - bounds(shape)[0]

    for name, base in marked.items():
        shape = accented(font, name, base, out[base][0], base in new, shifts.get(base, 0.0))
        out[name] = (shape, out[base][1])

    for name in ("space", "uni00A0"):
        out[name] = (pathops.Path(), round(SPACE * U))

    # The other call on C G Q F, for the specimen: Archivo's own, monoline.
    for name in DERIVED:
        shape = font.rounded(path_of(font.gs, name))
        out[f"{name}.ss01"] = placed(shape, *optical_sides(font, shape, name))
    return out


# The figures (and their tabular forms) thicken half the way: narrow and
# mostly horizontals (2 3 5 6 8 9 have three), at full growth they were 6%
# darker than the capitals, where Archivo's are 1% lighter. At half, their
# horizontals are about 23 against the stems' 26, read as monoline, and
# they are 2% darker (David, 12 December 2026, the proof's round 3).
FIGURES = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"]
FIGURE_GROWTH = 0.5

# The dots of i and j: as wide as the stem (Archivo's square), where the
# full stop's ratio made them wider than it, lollipops, 10% darker than
# Archivo's i and j (David, 12 December 2026, round 5).
LOWERCASE_DOT = 1.0

# Glyphs made heavier by growing every way at once, rather than only up and
# down, then scaled back into Archivo's box: S, s, $ and §, whose diagonal
# spine and narrow bays the vertical sweep turned into flat slots, lumps
# and points (David, 12 December 2026, round 7: "it looks nasty"). An
# offset keeps a bay's round end round and every curve Archivo's; the
# corners stay square (mitred). Their growth, in font units: 8, David's
# pick of 8, 12 and 16. Then the glyphs whose small counters it squeezed
# into lenses the same way: & % ° @ ¤, 3 6 8 9, a e g, ß ẞ (round 8).
OFFSET = {
    name: 8
    for name in (
        *("S", "s", "dollar", "section"),
        *("ampersand", "percent", "degree", "at", "currency"),
        *("three", "six", "eight", "nine", "a", "e", "g", "germandbls", "uni1E9E"),
    )
}

# The lowercase grows half the capitals' way: its counters are small, and
# thickening only up and down pinches them into lenses first (e's eye all
# but shut at full growth). At half, its horizontals are about 21 against
# its stems' 23, and it sits against the capitals as Archivo's does.
LOWERCASE_GROWTH = 0.5

# Glyphs that keep Archivo's advance: the tabular figures, the fractions'
# figures, which Archivo spaces around its fraction slash, and the math
# signs, which share one width.
KEEP_WIDTH = (".tf", ".tf.zero", ".numr", ".dnom")
MATH = ["plus", "minus", "equal", "less", "greater", "multiply", "divide", "plusminus", "logicalnot"]


def comma_below_names(font: Font) -> set[str]:
    return {font.cmap[c] for c in COMMA_BELOW}


def marks_of(font: Font, shape: pathops.Path, name: str, sweep: bool = True, growth: float = 1.0) -> pathops.Path:
    """Archivo's outline made ours (monoline unless not `sweep`), and for a
    letter with a comma below (Latvian, Romanian), that comma made ours:
    the same height, its dot centred where Archivo's head was."""
    if not shape.points:
        return shape
    if name not in comma_below_names(font):
        return font.rounded(shape, sweep, growth=growth)
    above, below = pathops.Path(), pathops.Path()
    for c in contours(shape):
        (above if c.bounds[3] > 1 else below).addPath(c)
    x0, y0, x1, y1 = bounds(font.ysweep(below) if sweep else below)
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
    """Pairs of letters and digits that would come closer than MIN_GAP at
    the tracking they are set at (the brand's for capitals and digits, a
    statement's once a lowercase letter is in the pair), and what to add so
    they do not."""
    step = 2 * U
    names = sorted(
        {
            font.cmap[c]
            for c in UNICODES
            if c in font.cmap and chr(c).isalnum()
        }
    )
    lower = font.lowercase
    left = {n: _profile(glyphs[n][0], -1, step) for n in names}
    right = {n: _profile(glyphs[n][0], 1, step) for n in names}
    gpos = font.src["GPOS"]
    out = {}
    for a in names:
        for b in names:
            shared = right[a].keys() & left[b].keys()
            if not shared:
                continue
            tracking = STATEMENT_TRACKING if a in lower or b in lower else TRACKING
            offset = glyphs[a][1] + tracking * UPM + pair_kern(gpos, a, b) + kerns.get((a, b), 0)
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


def add_feature(font: TTFont, tag: str, mapping: dict[str, str], label: str):
    """A single-substitution feature on every script and language, named
    `label` where an app lists stylistic sets."""
    gsub = font["GSUB"].table
    gsub.LookupList.Lookup.append(otl.buildLookup([otl.buildSingleSubstSubtable(mapping)]))
    gsub.LookupList.LookupCount = len(gsub.LookupList.Lookup)
    feature = otTables.Feature()
    feature.FeatureParams = otTables.FeatureParamsStylisticSet()
    feature.FeatureParams.Version = 0
    feature.FeatureParams.UINameID = font["name"].addMultilingualName({"en": label}, mac=False)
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
        shape = clean(shape)
        pen = T2CharStringPen(advance, None)
        shape.draw(pen)
        charstrings[name] = pen.getCharString()
        metrics[name] = (advance, round(bounds(shape)[0]) if shape.points else 0)

    cmap = {code: name for code, name in font.cmap.items() if name in glyphs}
    cmap[0x2318] = "uni2318"

    archivo_copyright = src["name"].getDebugName(0)
    names = {
        "copyright": f"{archivo_copyright}. {COPYRIGHT}",
        "familyName": "Oyez Display",
        "styleName": "Regular",
        "uniqueFontIdentifier": "OyezDisplay-Regular",
        "fullName": "Oyez Display Regular",
        "designer": "Omnibus-Type (Archivo); the oyez Authors",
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
    # Archivo's ascender, or À's top if higher (by a unit): an accented
    # capital inside the line, the measure font checks use. Å's ring goes
    # above it, as Archivo's does.
    ascent = max(hhea.ascent, math.ceil(bounds(glyphs["Agrave"][0])[3]))
    fb.setupHorizontalHeader(ascent=ascent, descent=hhea.descent, lineGap=hhea.lineGap)
    os2 = src["OS/2"]
    fb.setupOS2(
        version=4,
        sTypoAscender=ascent,
        sTypoDescender=os2.sTypoDescender,
        sTypoLineGap=os2.sTypoLineGap,
        usWinAscent=os2.usWinAscent,
        usWinDescent=os2.usWinDescent,
        sCapHeight=CAP_FU,
        sxHeight=round(bounds(glyphs["x"][0])[3]),
        usWeightClass=400,
        fsSelection=0x40 | 0x80 | 0x100,  # regular, typo metrics, WWS names
        fsType=0,  # installable: the OFL allows any embedding
        achVendID="OYEZ",
    )
    fb.setupPost(keepGlyphNames=False)
    for tag in ("GDEF", "GSUB", "GPOS"):
        fb.font[tag] = src[tag]
    add_kerns(fb.font, kerns)
    add_feature(fb.font, "ss01", {g.split(".")[0]: g for g in glyphs if g.endswith(".ss01")}, "Archivo's C G Q F")
    fb.setupStat([{"tag": "wght", "name": "Weight", "values": [{"value": 400, "name": "Regular", "flags": 0x2}]}])

    opts = subset.Options()
    opts.layout_features = LAYOUT_FEATURES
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


def check_shapes(font: Font, built: TTFont):
    """Every glyph shows as many pieces and counters as Archivo's: thickening
    never closes a counter or joins a mark to its letter. But $, whose bar
    no longer crosses its S's bays (where Archivo's, overlapping the S, makes
    two counters of them)."""
    gs = built.getGlyphSet()
    wrong = []
    for code in UNICODES:
        name = built.getBestCmap().get(code)
        if name and code in font.cmap and name != "dollar":
            ours, theirs = len(solid(path_of(gs, name))), len(solid(path_of(font.gs, font.cmap[code])))
            if ours != theirs:
                wrong.append(f"{chr(code)} {ours} against {theirs}")
    if wrong:
        sys.exit("pieces and counters unlike Archivo's: " + ", ".join(wrong))
    print("every glyph has Archivo's pieces and counters")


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
    check_shapes(font, built)
    check_wordmark(built)


if __name__ == "__main__":
    main()
