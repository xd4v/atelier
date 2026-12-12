"""proof.html and proof/*.png: Oyez Display proofed against Archivo 900, the
way a type designer proofs a face. Every test sets both at the same cap
height, at the brand's tracking (-4.5%), Oyez Display on the left and
Archivo 900 on the right, on night and on bone.

1. Every title on the site, read from oyez-site's built pages (their
   computed font and size, at the boards' width), at its size and at 16 px.
2. Spacing strings: each capital and digit between straight and round
   controls (HHXHH OOXOO HOXOH), the method of Miguel Sousa and Tal Leming,
   and the white each side holds, measured against Archivo's.
3. Kerning: every pair of capitals between H's, the troublesome pairs, and
   punctuation against capitals; every pair's white, measured.
4. Words: frequent bigrams and trigrams in real words, Hamburgefonstiv,
   pangrams, the brand's own words.
5. Colour: blurred (the squint test), upside down, and measured: each
   glyph's ink over its width, against Archivo's.
6. A waterfall, 156 px to 12 px.
7. Accented capitals, punctuation in titles.
8. fontspector on the OTF, when it is installed, each finding to fix or
   said why it does not apply; the woff2 against the OTF; every curve's
   extremes.

The titles come from oyez-site: given with --site, or found beside this repo
(../oyez-site). They are kept in proof-titles.json, so the sheet reruns
without the site; it says when they were last read.

Run after build.py: uv run proof.py [--site PATH]
"""

from __future__ import annotations

import argparse
import html
import http.server
import json
import re
import shutil
import statistics
import subprocess
import sys
import threading
import unicodedata
from datetime import date
from functools import partial
from pathlib import Path

import pathops
from fontTools.pens.recordingPen import RecordingPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

from build import WDTH, WGHT, pair_kern

HERE = Path(__file__).parent
REPO = HERE.parents[2]
ARCHIVO_VF = HERE / ".cache" / "archivo" / "Archivo-VF.ttf"
ARCHIVO_900 = HERE / ".cache" / "archivo" / "Archivo-900.ttf"
TITLES_JSON = HERE / "proof-titles.json"
PNG_DIR = HERE / "proof"
CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
WIDTH = 2000

TRACKING = -0.045
# A statement in sentence case, as the site sets it (oyez-site, .statement).
STATEMENT_TRACKING = -0.02
CAPITALS = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
LOWERCASE = "abcdefghijklmnopqrstuvwxyz"
DIGITS = "0123456789"

# The window the site is read at: wider than every display size's clamp, so
# each title is at the size the boards set it (display-xl 156 px).
SITE_WIDTH = 1600

# ------------------------------------------------------------------ the words

TROUBLE = "AV AW AY AT LT LY LV PA TA TO VA WA YA FA KO RV".split()
PUNCT_PAIRS = "T. Y, L’ “A F. P. V, W. Y. T, “T” ‘Y’ L” A’ “J F, R. K. X. Z. 7. 1,".split()

# The most frequent English bigrams and trigrams, each in words that set it.
BIGRAMS = (
    "TH HE IN ER AN RE ON AT EN ND TI ES OR TE OF ED IS IT AL AR ST TO NT NG SE "
    "HA AS OU IO LE VE CO ME DE HI RI RO IC NE EA RA CE"
)
COMMON_WORDS = [
    "THE THAT WITH THIS THEY HAVE FROM THEIR WHICH WOULD THERE",
    "ATTENTION STATION NATION RATIO MENTION ENTER INTEREST",
    "AVATAR LAYOUT WAVY TYPOGRAPHY QUARTZ JUXTAPOSE",
    "AFFORD KNOWLEDGE RHYTHM SYZYGY VACUUM WAXY EXPLAIN",
    "LOVELY ALWAYS TOTALLY FATAL WATT YAWN TRAVEL OVAL",
]
HAMBURG = ["HAMBURGEFONSTIV", "HAMBURGEFONSTIV 0123456789"]
PANGRAMS = [
    "THE QUICK BROWN FOX JUMPS OVER THE LAZY DOG.",
    "SPHINX OF BLACK QUARTZ, JUDGE MY VOW.",
    "PACK MY BOX WITH FIVE DOZEN LIQUOR JUGS.",
    "JACKDAWS LOVE MY BIG SPHINX OF QUARTZ.",
    "HOW VEXINGLY QUICK DAFT ZEBRAS JUMP?",
    "THE FIVE BOXING WIZARDS JUMP QUICKLY.",
]
# The brand's words (the oyez repo's positioning.md §7) and the product's names.
BRAND_WORDS = [
    "OYEZ. TASK, BOARD, SPACE, PANE, AGENT.",
    "WORKING. WAITING ON YOU. DONE.",
    "REVIEW. MOVE IT ON. YOUR CALL.",
    "PLAIN FILES, YOUR GIT. NATIVE, FAST, MEASURED.",
    "CLAUDE CODE / CODEX / PI / ANY CLI AGENT",
    "2 AGENTS WORKING · 1 WAITING ON YOU.",
    "TERMINALS HAVE NO IDEA WHAT THEY ARE FOR.",
]
PUNCT_TITLES = [
    "WHAT IT DOESN’T DO. WHO’S WAITING?",
    "“NEVER,” THEY SAID; ‘WAIT’: WHY?",
    "(YES!) [NO] {MAYBE} ¿QUÉ? ¡SÍ!",
    "A–B · 1/2 · 50% · #1 · @OYEZ · *",
    "$9 €9 £9 ¥9 · © ® ™ · ← → · « » ‹ ›",
    "AGENTS… „DONE“ ‚JA‘ • 3 + 4 = 7",
]
# The lowercase, set as a statement is: sentence case, at STATEMENT_TRACKING.
LC_TROUBLE = "Ta Te To Tr Ty Va Ve Vo Wa We Wo Ya Ye Yo Fa Fe Fo Pa Po Ka Ko Lu Av Aw Ay".split()
LC_PAIRS = "av aw ay ov ow oy rv ry yo vo kc rt f. r, y. v, f’ r’".split()
LC_WORDS = [
    "Terminals have no idea what they are for.",
    "Nothing lives in our database, because there isn’t one.",
    "Hamburgefonstiv. Your agents work. You decide.",
    "The quick brown fox jumps over the lazy dog.",
    "Sphinx of black quartz, judge my vow.",
    "Pack my box with five dozen liquor jugs.",
    "a task, a board, a pane: working, waiting on you, done.",
    "office affluent coffee jiffy quixotic rhythm syzygy",
]
WATERFALL = "2 AGENTS WORKING · 1 WAITING ON YOU."
WATERFALL_LC = "Terminals have no idea what they are for."
WATERFALL_SIZES = [156, 128, 108, 96, 80, 68, 56, 48, 40, 32, 28, 24, 20, 18, 16, 14, 13, 12]

# A glyph's measured colour is flagged when it is this much darker or lighter
# than Archivo's own, each against its face's median capital.
COLOUR_FLAG = 0.08


# --------------------------------------------------------------- the fonts


def archivo_900() -> TTFont:
    """Archivo at weight 900, width 100: the titles' face until now, as the
    site still sets its statements."""
    if not ARCHIVO_900.exists():
        if not ARCHIVO_VF.exists():
            sys.exit("Archivo is not in .cache: run build.py first")
        instantiateVariableFont(TTFont(ARCHIVO_VF), {"wght": 900, "wdth": 100}).save(ARCHIVO_900)
    return TTFont(ARCHIVO_900)


def archivo_source() -> TTFont:
    """Archivo where Oyez Display starts from (build.py's WGHT, WDTH): the
    measure of what the build changed."""
    path = ARCHIVO_VF.with_name(f"Archivo-{WGHT}-{WDTH}.ttf")
    if not path.exists():
        instantiateVariableFont(TTFont(ARCHIVO_VF), {"wght": WGHT, "wdth": WDTH}).save(path)
    return TTFont(path)


def cap_height(font: TTFont) -> float:
    gs = font.getGlyphSet()
    return path_of(gs, font.getBestCmap()[ord("H")]).bounds[3]


def path_of(gs, name) -> pathops.Path:
    p = pathops.Path()
    gs[name].draw(pathops.PathPen(p, glyphSet=gs))
    return p


def rect(x0, y0, x1, y1) -> pathops.Path:
    p = pathops.Path()
    pen = p.getPen()
    pen.moveTo((x0, y0))
    for pt in ((x1, y0), (x1, y1), (x0, y1)):
        pen.lineTo(pt)
    pen.closePath()
    return p


def ink(gs, name) -> float:
    shape = path_of(gs, name)
    if not shape.points:
        return 0.0
    return abs(pathops.op(shape, pathops.Path(), pathops.PathOp.UNION, fix_winding=True).area)


def colour(font: TTFont, chars: str):
    """Each glyph's ink over the room it takes at the brand's tracking (its
    advance plus the tracking, times the cap height), and that against the
    face's median capital."""
    gs = font.getGlyphSet()
    cmap = font.getBestCmap()
    upm = font["head"].unitsPerEm
    cap = cap_height(font)
    out = {}
    for c in chars:
        name = cmap[ord(c)]
        width = font["hmtx"][name][0] + TRACKING * upm
        out[c] = ink(gs, name) / (width * cap)
    median = statistics.median(out[c] for c in CAPITALS)
    return {c: (v, v / median) for c, v in out.items()}


# How much white a pair holds, as the eye takes it: the mean gap between the
# two glyphs' facing edges, line by line over the cap height, each line's
# gap counted at most DEPTH of the cap deep (an open side, C's or L's, is not
# a hole). Against the H-H pair's, so faces of any width compare.
DEPTH = 0.15
BANDS = 60
# A glyph's or a pair's white flagged when it is this far (of H-H's) from
# what Archivo, as the build starts from it, gives the same.
RHYTHM_FLAG = 0.07


class Rhythm:
    """The white between pairs of letters and digits in one face, at a
    tracking (the brand's for capitals, a statement's for the lowercase),
    with its kerning, against a control pair's (H-H, n-n)."""

    def __init__(self, font: TTFont, tracking: float = TRACKING, control: str = "HH"):
        self.font = font
        self.cap = cap_height(font)
        self.tracking = tracking * font["head"].unitsPerEm
        gs, cmap = font.getGlyphSet(), font.getBestCmap()
        self.glyphs = {}
        for c in CAPITALS + DIGITS + LOWERCASE:
            name = cmap[ord(c)]
            shape = path_of(gs, name)
            left, right = [], []
            for i in range(BANDS):
                band = rect(-4000, self.cap * i / BANDS, 8000, self.cap * (i + 1) / BANDS)
                hit = pathops.op(shape, band, pathops.PathOp.INTERSECTION, fix_winding=True)
                left.append(hit.bounds[0] if hit.points else None)
                right.append(hit.bounds[2] if hit.points else None)
            self.glyphs[c] = (name, font["hmtx"][name][0], left, right)
        self.hh = self.white(*control)

    def offset(self, a: str, b: str) -> float:
        name_a, advance, _, _ = self.glyphs[a]
        return advance + self.tracking + pair_kern(self.font["GPOS"], name_a, self.glyphs[b][0])

    def touches(self, a: str, b: str) -> bool:
        """Whether the pair's ink meets (or crosses) on some line."""
        right, left, offset = self.glyphs[a][3], self.glyphs[b][2], self.offset(a, b)
        return any(r is not None and l is not None and l + offset - r <= 0 for r, l in zip(right, left))

    def white(self, a: str, b: str) -> float:
        right, left, offset = self.glyphs[a][3], self.glyphs[b][2], self.offset(a, b)
        depth = DEPTH * self.cap
        gaps = [
            depth if r is None or l is None else min(depth, l + offset - r) for r, l in zip(right, left)
        ]
        return sum(gaps) / len(gaps)

    def rel(self, a: str, b: str) -> float:
        return self.white(a, b) / self.hh


# ---------------------------------------------------------- the site's titles


# Injected into a copy of each built page: every element set in Oyez Display
# whose parent is not, its words as drawn (text-transform applied, <br> as a
# line break, a ::before or ::after in the face included, words in another
# face left out), and its computed size.
EXTRACT_JS = r"""
document.fonts.ready.then(() => {
  const oyez = (el, pseudo) => getComputedStyle(el, pseudo).fontFamily.includes("Oyez Display");
  const pseudo = (el, which) => {
    const c = getComputedStyle(el, which).content;
    return c && c.startsWith('"') && oyez(el, which) ? JSON.parse(c) : "";
  };
  const words = (el) => {
    const upper = getComputedStyle(el).textTransform === "uppercase";
    let out = pseudo(el, "::before");
    for (const n of el.childNodes) {
      if (n.nodeType === 3) {
        const t = n.textContent.replace(/\s+/g, " ");
        out += upper ? t.toUpperCase() : t;
      } else if (n.nodeType === 1) {
        if (n.tagName === "BR") out += "\n";
        else if (oyez(n) && n.getClientRects().length) out += words(n);
      }
    }
    return out + pseudo(el, "::after");
  };
  const where = (el) => {
    const s = el.closest("section, .sheet");
    const name = (e) => e.id || [...e.classList].find((c) => !c.startsWith("astro-")) || "";
    const own = [...el.classList].find((c) => !c.startsWith("astro-"));
    return [s ? name(s) : "", el.tagName.toLowerCase() + (own ? "." + own : "")].join(" ");
  };
  const found = [];
  for (const root of document.querySelectorAll(window.PROOF_ROOT)) {
    for (const el of [root, ...root.querySelectorAll("*")]) {
      if (!oyez(el) || (el.parentElement && oyez(el.parentElement)) || !el.getClientRects().length) continue;
      const text = words(el).split("\n").map((l) => l.trim()).filter(Boolean).join("\n");
      const cs = getComputedStyle(el), size = parseFloat(cs.fontSize);
      const tracking = Math.round((parseFloat(cs.letterSpacing) || 0) / size * 1000) / 1000;
      if (text) found.push({ text, size, tracking, where: where(el) });
    }
  }
  const pre = document.createElement("pre");
  pre.id = "proof-out";
  pre.textContent = JSON.stringify(found);
  document.body.append(pre);
});
"""

# The pages read, and where in each: the landing page whole, and from the
# review sheet only the stickers, when it draws them (its own captions are
# not the site's).
PAGES = [("index.html", "body"), ("frame/index.html", ".sheet")]

# Components kept for later, drawn on no page: read from their source, each
# element a display rule of their own <style> sets.
UNDRAWN = ["src/components/Stickers.astro"]


def find_site(given: str | None) -> Path | None:
    if given:
        return Path(given).expanduser().resolve()
    beside = REPO.parent / "oyez-site"
    return beside if (beside / "package.json").exists() else None


def read_titles(site: Path) -> list[dict]:
    """Build the site, serve it, and read every title from the pages."""
    print(f"building {site}")
    run = subprocess.run(["pnpm", "build"], cwd=site, capture_output=True, text=True)
    if run.returncode != 0:
        sys.exit(f"oyez-site did not build: {run.stderr.strip()[-600:]}")
    dist = site / "dist"
    handler = partial(QuietHandler, directory=str(dist))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    port = server.server_address[1]
    found, seen = [], set()
    try:
        for page, root in PAGES:
            src = dist / page
            probe = src.with_name("__proof.html")
            text = src.read_text()
            # The page's policy forbids an inline script: the copy goes without it.
            text = re.sub(r'<meta http-equiv="content-security-policy"[^>]*>', "", text, flags=re.I)
            script = f"<script>window.PROOF_ROOT = {json.dumps(root)};{EXTRACT_JS}</script>"
            probe.write_text(text.replace("</body>", script + "</body>"))
            try:
                url = f"http://127.0.0.1:{port}/{probe.relative_to(dist).as_posix()}"
                dom = chrome(f"--window-size={SITE_WIDTH},1000", "--dump-dom", url)
            finally:
                probe.unlink()
            out = re.search(r'<pre id="proof-out">(.*?)</pre>', dom, re.S)
            if not out:
                sys.exit(f"{page}: the titles were never read: did the page load?")
            for t in json.loads(html.unescape(out.group(1))):
                key = (t["text"], t["size"])
                if key not in seen:
                    seen.add(key)
                    found.append({**t, "page": page.removesuffix("index.html") or "/"})
    finally:
        server.shutdown()
    for rel in UNDRAWN:
        for t in component_titles(site / rel):
            if (t["text"], t["size"]) not in seen:
                seen.add((t["text"], t["size"]))
                found.append(t)
    return found


def component_titles(path: Path) -> list[dict]:
    """The titles of a component no page draws: each element whose class a
    rule of its <style> sets in the display face, at that rule's size."""
    if not path.exists():
        return []
    src = path.read_text()
    markup, _, style = src.partition("<style>")
    if any(f"<{path.stem}" in p.read_text() for p in path.parents[1].rglob("*.astro")):
        return []  # drawn on a page: read there
    out = []
    for selectors, body in re.findall(r"([^{}]+)\{([^}]*)\}", style):
        rule = re.search(r"font:\s*\d+\s+(\d+)px\S*\s+var\(--font-display\)", body)
        if not rule:
            continue
        for sel in selectors.split(","):
            cls = sel.strip().lstrip(".")
            for el in re.finditer(rf'<div class="[^"]*\b{re.escape(cls)}\b[^"]*">(.*?)</div>', markup, re.S):
                text = re.sub(r"<br\s*/?>", "\n", el.group(1))
                text = re.sub(r"<[^>]+>", "", text)
                lines = [" ".join(line.split()).upper() for line in text.split("\n")]
                out.append(
                    {
                        "text": "\n".join(line for line in lines if line),
                        "size": float(rule.group(1)),
                        "where": f"{path.stem} div.{cls}",
                        "page": "(on no page)",
                    }
                )
    return out


class QuietHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


def titles(site: Path | None) -> tuple[list[dict], str]:
    """The site's titles, read now if the site is here, else as last read."""
    if site:
        found = read_titles(site)
        sha = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=site, capture_output=True, text=True)
        record = {"read": date.today().isoformat(), "commit": sha.stdout.strip(), "titles": found}
        TITLES_JSON.write_text(json.dumps(record, indent=2, ensure_ascii=False) + "\n")
        print(f"{len(found)} titles read from oyez-site at {record['commit']}")
    elif TITLES_JSON.exists():
        record = json.loads(TITLES_JSON.read_text())
        print(f"oyez-site not found: the titles as read on {record['read']}")
    else:
        sys.exit("oyez-site not found and no proof-titles.json: give --site")
    return record["titles"], f"oyez-site at {record['commit']}, read {record['read']}"


# ------------------------------------------------------------------ the sheet

esc = html.escape


def pair(text: str, size: float, cls: str = "", tracking: float | None = None) -> str:
    """One line in both faces, side by side, at the same cap height."""
    t = esc(text)
    ls = f";--ls:{tracking}em" if tracking is not None else ""
    return (
        f'<div class="pr" style="--s:{size}{ls}"><p class="o {cls}">{t}</p><p class="a {cls}">{t}</p></div>'
    )


def caption(text: str) -> str:
    return f'<p class="cap">{esc(text)}</p>'


def grounds(inner: str) -> str:
    """The same rows on night, then on bone."""
    head = '<div class="pr heads"><p>Oyez Display</p><p>Archivo 900</p></div>'
    return f'<div class="ground night">{head}{inner}</div><div class="ground bone">{head}{inner}</div>'


def section(id_: str, title: str, note: str, body: str) -> str:
    return (
        f'<section id="{id_}"><h2>{esc(title)}</h2><p class="note">{note}</p>{body}</section>'
    )


def titles_section(found: list[dict], source: str, oyez: TTFont) -> str:
    cmap = oyez.getBestCmap()
    missing = sorted({c for t in found for c in t["text"] if not c.isspace() and ord(c) not in cmap})
    lacks = (
        " The font lacks "
        + ", ".join(f"{c} (U+{ord(c):04X})" for c in missing)
        + ", which a title uses: the browser takes it from another face."
        if missing
        else ""
    )
    rows = "".join(
        caption(f"{t['page']} {t['where']} · {t['size']:g} px")
        + pair(t["text"], t["size"], "lc" if any(c.islower() for c in t["text"]) else "", t.get("tracking"))
        for t in found
    )
    small = "".join(
        pair(t["text"].replace("\n", " "), 16, "lc" if any(c.islower() for c in t["text"]) else "", t.get("tracking"))
        for t in found
    )
    return section(
        "titles",
        "1. Every title on the site",
        f"Each element the site sets in Oyez Display, read from its built pages ({esc(source)}) at "
        f"{SITE_WIDTH} px wide, at the size it is set there; then all of them at 16 px, where small "
        "type shows its faults first." + esc(lacks),
        grounds(rows) + grounds(caption("16 px") + small),
    )


def spacing_section(rhythm: dict[str, Rhythm]) -> str:
    rows = "".join(pair(f"HH{c}HH OO{c}OO HO{c}OH", 44, "sp") for c in CAPITALS)
    rows += "".join(pair(f"HH{c}HH OO{c}OO 00{c}00 11{c}11", 44, "sp") for c in DIGITS)
    lc_rows = "".join(pair(f"nn{c}nn oo{c}oo no{c}on", 44, "sp lc") for c in LOWERCASE)
    caps = side_table(rhythm["oyez"], rhythm["source"], rhythm["900"], CAPITALS + DIGITS, "H", "O")
    lower = side_table(rhythm["oyez lc"], rhythm["source lc"], rhythm["900 lc"], LOWERCASE, "n", "o")
    return section(
        "spacing",
        "2. Spacing strings",
        "Each capital between straight and round controls (Miguel Sousa's and Tal Leming's method). The "
        "controls are spaced well by definition: a letter whose white differs from theirs on one side "
        "shows as a gap or a clot in an otherwise even rhythm. Then the same measured: the white each side "
        "leaves against H and against O (the mean gap line by line over the cap height, at most "
        f"{DEPTH:.0%} of it deep, at the brand's tracking), against H-H's, in bold for Oyez Display, then "
        f"Archivo as the build starts from it (weight {WGHT}, width {WDTH}), then Archivo 900. Outlined: "
        f"{RHYTHM_FLAG:.2f} or more off Archivo's own. Then the lowercase the same way, between n and o, "
        f"at a statement's tracking ({STATEMENT_TRACKING:.0%}), against n-n's.",
        grounds(rows) + caps + grounds(lc_rows) + lower,
    )


def side_table(oyez: Rhythm, source: Rhythm, black: Rhythm, chars: str, straight: str, round_: str) -> str:
    """Each glyph's white against a straight and a round control, both sides,
    Oyez Display against Archivo's."""
    sides = [(f"{straight}|x", straight, None), (f"x|{straight}", None, straight)]
    sides += [(f"{round_}|x", round_, None), (f"x|{round_}", None, round_)]
    head = "".join(f"<th>{esc(label)}</th>" for label, _, _ in sides)
    body, flagged = [], []
    for c in chars:
        cells = []
        for label, a, b in sides:
            pr = (a or c, b or c)
            o, src, blk = oyez.rel(*pr), source.rel(*pr), black.rel(*pr)
            off = abs(o - src) > RHYTHM_FLAG
            if off:
                flagged.append(f"{label.replace('x', c)} {o - src:+.2f}")
            cells.append(f'<td class="{"flag" if off else ""}"><b>{o:.2f}</b> {src:.2f} {blk:.2f}</td>')
        body.append(f'<tr><td class="o g">{esc(c)}</td>{"".join(cells)}</tr>')
    r, s_ = round_, straight
    oo = (
        f"{r}-{r} against {s_}-{s_}: Oyez Display {oyez.rel(r, r):.2f}, Archivo {WGHT}/{WDTH} "
        f"{source.rel(r, r):.2f}, Archivo 900 {black.rel(r, r):.2f}."
    )
    summary = f"{oo} Off by {RHYTHM_FLAG:.2f} or more: " + (", ".join(flagged) if flagged else "none") + "."
    return f'<p class="note">{esc(summary)}</p><table class="rh"><tr><th></th>{head}</tr>{"".join(body)}</table>'


def kerning_section(rhythm: dict[str, Rhythm]) -> str:
    every = "".join(pair(" ".join(f"H{a}{b}H" for b in CAPITALS), 30, "kn") for a in CAPITALS)
    trouble = pair(" ".join(TROUBLE), 84) + pair(" ".join(f"H{p}H" for p in TROUBLE), 56)
    punct = pair(" ".join(PUNCT_PAIRS), 84)
    lc_trouble = pair(" ".join(LC_TROUBLE), 72, "lc") + pair(" ".join(LC_PAIRS), 72, "lc")
    lc_every = "".join(pair(" ".join(f"n{a}{b}n" for b in LOWERCASE), 30, "kn lc") for a in LOWERCASE)
    caps = measured_pairs(rhythm["oyez"], rhythm["source"], CAPITALS, "H")
    lower = measured_pairs(rhythm["oyez lc"], rhythm["source lc"], LOWERCASE, "n")
    return section(
        "kerning",
        "3. Kerning strings",
        "The pairs that need kerning most often, then punctuation against capitals, then every pair of "
        "capitals between H's (a row for each first letter): a pair that clots or gapes stands out of "
        "its row. Then every pair measured. Then the lowercase the same way, as a statement sets it: "
        "capitals against lowercase, the lowercase pairs that need kerning, every pair between n's.",
        grounds(trouble + punct) + grounds(every) + caps + grounds(lc_trouble) + grounds(lc_every) + lower,
    )


def measured_pairs(oyez: Rhythm, source: Rhythm, chars: str, control: str) -> str:
    """Every pair's white against Archivo's: the tightest and the loosest."""
    every_pair = [a + b for a in chars for b in chars]
    # Where Archivo's own letters meet at this tracking (A's feet, L under
    # X), its white is no measure: Oyez Display keeps them apart.
    meet = [p for p in every_pair if source.touches(*p)]
    pairs = sorted((oyez.rel(*p) - source.rel(*p), p) for p in every_pair if p not in meet)
    off = [p for p in pairs if abs(p[0]) > RHYTHM_FLAG]
    c = control

    def strip(found):
        cls = "o lc" if chars == LOWERCASE else "o"
        return "".join(
            f'<span class="pk"><span class="{cls}">{c}{esc(p)}{c}</span><small>{d:+.2f}</small></span>'
            for d, p in found
        )

    left_out = (
        f" Left out: the {len(meet)} pairs whose letters meet in Archivo at this tracking ({' '.join(meet)}), "
        "which Oyez Display keeps apart."
        if meet
        else ""
    )
    return (
        f'<p class="note">{len(off)} of {len(pairs)} pairs hold {RHYTHM_FLAG:.2f} or more of {c}-{c}\'s white '
        f"more or less than Archivo {WGHT}/{WDTH} gives them (the same measure as the spacing table). The "
        f"tightest against it, then the loosest.{left_out}</p>"
        f'<div class="pks">{strip(pairs[:24])}</div><div class="pks">{strip(pairs[::-1][:24])}</div>'
    )


def words_section() -> str:
    body = caption("frequent bigrams") + pair(BIGRAMS, 52)
    body += caption("in words") + "".join(pair(w, 64) for w in COMMON_WORDS)
    body += caption("Hamburgefonstiv") + "".join(pair(w, 84) for w in HAMBURG)
    body += caption("pangrams") + "".join(pair(w, 56) for w in PANGRAMS)
    body += caption("the brand's words") + "".join(pair(w, 56) for w in BRAND_WORDS)
    lower = caption("in sentence case, as a statement") + "".join(pair(w, 56, "lc") for w in LC_WORDS)
    lower += "".join(pair(w, 28, "lc") for w in LC_WORDS[:3])
    return section(
        "words",
        "4. Words",
        "The most frequent English bigrams and trigrams set in real words, Hamburgefonstiv (a string "
        "of the letters that show a face's shapes and spacing), pangrams, and the brand's own words. Then "
        "the same in sentence case, at a statement's tracking.",
        grounds(body) + grounds(lower),
    )


def colour_section(found: list[dict], oyez: TTFont, archivo: TTFont) -> str:
    lines = [t["text"].replace("\n", " ") for t in found if t["page"] == "/"][:8] + PANGRAMS[:3]
    blur = "".join(pair(t, 48, "squint") for t in lines) + "".join(pair(t, 48, "squint lc") for t in LC_WORDS[:3])
    flip = "".join(pair(t, 48, "flip") for t in lines) + "".join(pair(t, 48, "flip lc") for t in LC_WORDS[:3])
    chars = CAPITALS + DIGITS + LOWERCASE
    co, ca = colour(oyez, chars), colour(archivo, chars)
    cells = []
    flagged = []
    for c in chars:
        (_, ro), (_, ra) = co[c], ca[c]
        diff = ro - ra
        flag = abs(diff) > COLOUR_FLAG
        if flag:
            flagged.append(f"{c} {'darker' if diff > 0 else 'lighter'} by {abs(diff):.2f}")
        cells.append(
            f'<div class="cc{" flag" if flag else ""}"><p class="g"><span class="o">{esc(c)}</span>'
            f'<span class="a">{esc(c)}</span></p>'
            f'<div class="bar o" style="--v:{ro:.3f}"></div><div class="bar a" style="--v:{ra:.3f}"></div>'
            f'<p class="num">{ro:.2f} · {ra:.2f}<br>{diff:+.2f}</p></div>'
        )
    mean_o = statistics.mean(v for v, _ in co.values())
    mean_a = statistics.mean(v for v, _ in ca.values())
    summary = (
        f"Mean ink over room: Oyez Display {mean_o:.3f}, Archivo 900 {mean_a:.3f} "
        f"({mean_o / mean_a:.0%} of its darkness). "
        + (f"Flagged ({COLOUR_FLAG:.2f} or more off Archivo's own): {', '.join(flagged)}." if flagged else "None.")
    )
    measured = f'<p class="note">{esc(summary)}</p><div class="cgrid">{"".join(cells)}</div>'
    return section(
        "colour",
        "5. Colour",
        "The squint test: each line blurred, so a letter too dark or too light, or a gap too big, shows "
        "as a blotch in the grey. The upside-down test: the same lines turned, so shapes are judged as "
        "shapes, not read. Then the colour measured: each glyph's ink over the room it takes at the "
        "brand's tracking, against its face's median capital (1.00), Oyez Display's bar in bone, "
        f"Archivo's in grey; a glyph {COLOUR_FLAG:.2f} or more off Archivo's own is outlined.",
        grounds(caption("squint") + blur) + grounds(caption("upside down") + flip) + measured,
    )


def waterfall_section() -> str:
    rows = "".join(caption(f"{s} px") + pair(WATERFALL, s, "wf") for s in WATERFALL_SIZES)
    rows += "".join(caption(f"{s} px") + pair(WATERFALL_LC, s, "wf lc") for s in WATERFALL_SIZES)
    return section(
        "waterfall",
        "6. Waterfall",
        "One line from the hero's 156 px down to 12 px: where the monoline face and the round dots stop "
        "holding.",
        grounds(rows),
    )


def accents_section(oyez: TTFont) -> str:
    accented = "".join(
        chr(c)
        for c in sorted(oyez.getBestCmap())
        if chr(c).isupper() and len(unicodedata.normalize("NFD", chr(c))) > 1
    )
    lower = "".join(
        chr(c)
        for c in sorted(oyez.getBestCmap())
        if chr(c).islower() and len(unicodedata.normalize("NFD", chr(c))) > 1
    )
    body = caption("every accented capital") + pair(accented, 64, "acc") + pair(accented, 28, "acc")
    body += caption("every accented lowercase letter") + pair(lower, 64, "acc lc") + pair(lower, 28, "acc lc")
    body += caption("punctuation in titles") + "".join(pair(t, 64) for t in PUNCT_TITLES)
    return section(
        "accents",
        "7. Accents and punctuation",
        "Every accented letter the font holds, then the punctuation as titles set it.",
        grounds(body),
    )


def checks_section(checks: list[tuple[str, str, str, str | None]], notes: list[str]) -> str:
    """The font checks: each one that does not pass, and what it means here."""
    rows = "".join(
        f'<tr class="{"bad" if why is None else ""}"><td>{esc(status)}</td><td>{esc(check)}</td>'
        f'<td>{esc(why) if why is not None else "<b>to fix</b>"}</td><td>{esc(message)}</td></tr>'
        for status, check, message, why in checks
    )
    head = "<tr><th></th><th>check</th><th>here</th><th>what it says</th></tr>"
    table = f'<table class="checks">{head}{rows}</table>'
    body = "".join(f'<p class="note">{esc(n)}</p>' for n in notes) + (table if checks else "")
    return section(
        "checks",
        "8. Font checks",
        "fontspector (the Rust port of Font Bakery), its Google Fonts profile with the network off: outlines "
        "(direction, overlaps, jaggy and colinear segments), metrics, names and licence fields. Each check "
        "that does not pass, and whether it is ours to fix or why it does not apply to a self-hosted face. "
        "Then the woff2 against the OTF, and every curve's extremes.",
        body,
    )


def page(sections: list[str], k: float) -> str:
    return f"""<!doctype html>
<html lang="en"><meta charset="utf-8"><title>Oyez Display: proof</title>
<style>
@font-face {{ font-family: "Oyez Display"; src: url("OyezDisplay.woff2") format("woff2"); }}
@font-face {{ font-family: "Archivo 900"; src: url(".cache/archivo/Archivo-900.ttf"); }}
:root {{ --night: #0e0f13; --bone: #ece8df; --muted: #8b8d98; --coral: #ff7a6b; --k: {k:.4f}; }}
* {{ margin: 0; }}
body {{ background: var(--night); color: var(--bone); padding: 40px 30px 64px; width: {WIDTH - 60}px;
  font: 400 14px/1.6 "JetBrains Mono", ui-monospace, Menlo, monospace; }}
body:has(section:target) > section:not(:target) {{ display: none; }}
section {{ border-top: 2px solid var(--bone); padding: 14px 0 48px; }}
h1, h2 {{ font: 700 14px/1.4 "JetBrains Mono", ui-monospace, Menlo, monospace; margin-bottom: 4px; }}
.note {{ color: var(--muted); font-size: 13px; margin-bottom: 20px; max-width: 1100px; }}
.ground {{ padding: 20px 24px 28px; margin-bottom: 16px; }}
.night {{ background: var(--night); color: var(--bone); outline: 1px solid #2a2c33; }}
.bone {{ background: var(--bone); color: var(--night); }}
.pr {{ display: grid; grid-template-columns: 1fr 1fr; gap: 48px; align-items: start; }}
.heads p {{ font-size: 12px; color: var(--muted); padding-bottom: 6px; }}
.cap {{ font-size: 11px; color: var(--muted); margin-top: 18px; }}
.o, .a {{ letter-spacing: var(--ls, {TRACKING}em); line-height: 0.92; white-space: pre-line; margin-top: 6px; overflow-wrap: anywhere; }}
.o {{ font-family: "Oyez Display"; font-size: calc(var(--s) * 1px); }}
.a {{ font-family: "Archivo 900"; font-size: calc(var(--s) * var(--k) * 1px); }}
.sp {{ white-space: nowrap; }}
.o, .a {{ font-feature-settings: "case"; }}
.o.lc, .a.lc {{ letter-spacing: {STATEMENT_TRACKING}em; line-height: 1.1; font-feature-settings: normal; }}
.kn, .acc, .o.kn, .a.kn, .o.acc, .a.acc {{ line-height: 1.3; }}
.wf {{ white-space: nowrap; overflow: hidden; }}
.squint {{ filter: blur(calc(var(--s) * 0.688 * 0.26 * 0.5px)); }}
.flip {{ transform: rotate(180deg); }}
.cgrid {{ display: grid; grid-template-columns: repeat(12, 1fr); gap: 10px; }}
.cc {{ border: 1px solid #2a2c33; padding: 8px; }}
.cc.flag {{ border-color: var(--coral); }}
.cc .g {{ font-size: 44px; line-height: 1; display: flex; gap: 10px; }}
.cc .g .o, .cc .g .a {{ margin: 0; font-size: 44px; }}
.cc .g .a {{ font-size: calc(44px * var(--k)); color: var(--muted); }}
.bar {{ height: 6px; margin-top: 6px; width: calc(var(--v) * 50%); }}
.bar.o {{ background: var(--bone); }}
.bar.a {{ background: var(--muted); }}
.num {{ font-size: 11px; color: var(--muted); margin-top: 6px; }}
.rh {{ border-collapse: collapse; font-size: 12px; margin-top: 8px; }}
.rh td, .rh th {{ border-top: 1px solid #2a2c33; padding: 3px 18px 3px 0; text-align: left; color: var(--muted); }}
.rh td b {{ color: var(--bone); font-weight: 400; }}
.rh td.g {{ font-size: 22px; color: var(--bone); margin: 0; }}
.rh td.flag {{ outline: 1px solid var(--coral); }}
.pks {{ display: flex; flex-wrap: wrap; gap: 6px 26px; margin: 10px 0 18px; }}
.pk {{ display: flex; align-items: baseline; gap: 8px; }}
.pk .o {{ font-size: 40px; margin: 0; }}
.pk small {{ color: var(--muted); font-size: 11px; }}
.checks {{ border-collapse: collapse; font-size: 12px; line-height: 1.5; width: 100%; }}
.checks td, .checks th {{ border-top: 1px solid #2a2c33; padding: 6px 12px 6px 0; text-align: left; vertical-align: top; }}
.checks th {{ color: var(--muted); font-weight: 400; }}
.checks td:nth-child(3) {{ width: 34%; color: var(--muted); }}
.checks tr.bad td {{ color: var(--coral); }}
</style>
<body>
<section id="top">
  <h1>Oyez Display: proof</h1>
  <p class="note">Oyez Display (left) and Archivo 900 (right), at the same cap height and the brand's tracking (-4.5%),
  on night and on bone. Generated by proof.py from the font as built: rerun it after every change. Each section is
  also a PNG in proof/; open this file with #titles, #spacing, #kerning, #words, #colour, #waterfall, #accents or
  #checks to see one alone.</p>
</section>
{"".join(sections)}
<script>
document.fonts.ready.then(() => {{ document.body.dataset.height = Math.ceil(document.documentElement.scrollHeight); }});
</script>
</body></html>
"""


# ------------------------------------------------------------------- the run


def chrome(*args: str, makes: Path | None = None) -> str:
    """Headless Chrome; a run that wrote what it makes counts, even if Chrome
    then fails to quit cleanly (its teardown watchdog, after a tall shot)."""
    if makes:
        makes.unlink(missing_ok=True)
    run = subprocess.run(
        [CHROME, "--headless=new", "--disable-gpu", "--hide-scrollbars", "--allow-file-access-from-files",
         "--virtual-time-budget=10000", *args],
        capture_output=True, text=True, timeout=180,
    )
    if run.returncode != 0 and not (makes and makes.exists()):
        sys.exit(f"Chrome failed ({run.returncode}): {run.stderr.strip()[-400:]}")
    return run.stdout


# What fontspector's Google Fonts profile asks that a self-hosted face in
# capitals does not owe, and why.
NOT_OURS = {
    "googlefonts/glyph_coverage": (
        "Only Latin Core's combining accents are missing: they need mark positioning the font does not "
        "carry, and every accented letter is in it whole."
    ),
    "googlefonts/glyphsets/shape_languages": (
        "Its language tests type accents as combining marks, which the font leaves out (see glyph coverage)."
    ),
    "googlefonts/canonical_filename": "Google Fonts' file names; the site and the brand load OyezDisplay.*.",
    "googlefonts/metadata/unreachable_subsetting": "Google Fonts' METADATA.pb, which a self-hosted face has none of.",
    "googlefonts/meta/script_lang_tags": "Google Fonts' language tags, for its catalogue.",
    "googlefonts/vendor_id": "OYEZ is not registered with Microsoft; registering is optional.",
    "googlefonts/vertical_metrics": (
        "Google Fonts' rule for a body face's line spacing (1.2 em). Titles set their own line height; "
        "Archivo's metrics keep every title where it sits on the site."
    ),
    "rupee": "No currency beyond Latin-1's and the euro.",
    "googlefonts/separator_glyphs": "The line and paragraph separators: no title carries one.",
    "opentype/STAT/ital_axis": "One upright style.",
}


def fontspector() -> list[tuple[str, str, str, str | None]] | None:
    """fontspector on the OTF: (status, check, message, why it does not
    apply, or None if it is ours to fix) for each check that does not pass."""
    exe = shutil.which("fontspector")
    if not exe:
        print("fontspector not installed: cargo install fontspector")
        return None
    report = PNG_DIR.parent / ".cache" / "fontspector.json"
    subprocess.run(
        [exe, "--profile", "googlefonts", "--skip-network", "--quiet", "--json", str(report), "OyezDisplay.otf"],
        cwd=HERE, capture_output=True, text=True,
    )
    found = []

    def walk(node):
        if isinstance(node, dict):
            if "check_id" in node and node.get("worst_status") in ("FAIL", "WARN", "ERROR", "FATAL"):
                messages = [
                    r.get("message", "")
                    for r in node.get("subresults", [])
                    if r.get("severity") in ("FAIL", "WARN", "ERROR", "FATAL")
                ]
                text = " ".join(" ".join(messages).split())
                found.append((node["worst_status"], node["check_id"], text[:400], NOT_OURS.get(node["check_id"])))
            for v in node.values():
                walk(v)
        elif isinstance(node, list):
            for v in node:
                walk(v)

    walk(json.loads(report.read_text()))
    found.sort(key=lambda f: (f[3] is not None, f[1]))
    ours = [f for f in found if f[3] is None]
    print(f"fontspector: {len(ours)} to fix, {len(found) - len(ours)} that do not apply")
    return found


def woff2_matches() -> str:
    """The woff2 holds the OTF's tables, byte for byte once decompressed
    (but for what woff2 itself sets in head: its checksum, and the flag
    saying the font went through a compressor)."""
    otf, woff2 = TTFont(HERE / "OyezDisplay.otf"), TTFont(HERE / "OyezDisplay.woff2")
    for font in (otf, woff2):
        font["head"].checkSumAdjustment = 0
        font["head"].flags &= ~(1 << 11)
    tags = [tag for tag in otf.keys() if tag != "GlyphOrder"]
    differ = [tag for tag in tags if tag not in woff2 or otf.getTableData(tag) != woff2.getTableData(tag)]
    differ += [tag for tag in woff2.keys() if tag not in otf]
    if differ:
        return f"The woff2 differs from the OTF in {', '.join(differ)}: to fix."
    return f"The woff2 holds the OTF's {len(tags)} tables, byte for byte: every check on the OTF holds for it."


def missing_extremes(font: TTFont) -> list[str]:
    """Glyphs with a curve that reaches past its ends, level or upright,
    without a point there: what type designers call a missing extreme."""
    gs = font.getGlyphSet()
    found = []
    for name in font.getGlyphOrder():
        rec = RecordingPen()
        gs[name].draw(rec)
        last, start = None, None
        for op, args in rec.value:
            if op == "moveTo":
                last = start = args[0]
            elif op == "curveTo":
                seg = (last, *args)
                for axis in (0, 1):
                    ends = (seg[0][axis], seg[3][axis])
                    reach = [_cubic(seg, t / 64)[axis] for t in range(1, 64)]
                    if min(reach) < min(ends) - 1 or max(reach) > max(ends) + 1:
                        found.append(name)
                        break
                last = args[-1]
            elif op == "lineTo":
                last = args[-1]
            elif op == "closePath":
                last = start
    return sorted(set(found))


def _cubic(seg, t):
    a, b, c, d = seg
    mt = 1 - t
    return tuple(mt**3 * a[i] + 3 * mt * mt * t * b[i] + 3 * mt * t * t * c[i] + t**3 * d[i] for i in (0, 1))


def font_checks(oyez: TTFont):
    checks = fontspector()
    notes = [] if checks is not None else ["fontspector is not installed (cargo install fontspector): no checks ran."]
    notes.append(woff2_matches())
    extremes = missing_extremes(oyez)
    notes.append(
        f"Curves without a point at their extremes: {', '.join(extremes)}: to fix." if extremes
        else "Every curve has a point at its extremes (within a unit)."
    )
    return checks or [], notes


def main():
    args = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    args.add_argument("--site", help="oyez-site's folder (default: beside this repo)")
    args.add_argument("--no-png", action="store_true", help="write proof.html only")
    opts = args.parse_args()

    oyez = TTFont(HERE / "OyezDisplay.otf")
    archivo = archivo_900()
    k = cap_height(oyez) / cap_height(archivo)
    found, source = titles(find_site(opts.site))
    base = archivo_source()
    rhythm = {"oyez": Rhythm(oyez), "source": Rhythm(base), "900": Rhythm(archivo)}
    for key, font in (("oyez", oyez), ("source", base), ("900", archivo)):
        rhythm[f"{key} lc"] = Rhythm(font, STATEMENT_TRACKING, "nn")
    sections = [
        titles_section(found, source, oyez),
        spacing_section(rhythm),
        kerning_section(rhythm),
        words_section(),
        colour_section(found, oyez, archivo),
        waterfall_section(),
        accents_section(oyez),
        checks_section(*font_checks(oyez)),
    ]
    out = HERE / "proof.html"
    out.write_text(page(sections, k))
    print(f"proof.html: {len(sections)} tests")
    if opts.no_png:
        return
    PNG_DIR.mkdir(exist_ok=True)
    uri = out.resolve().as_uri()
    for i, id_ in enumerate(re.findall(r'<section id="(\w+)"', "".join(sections)), 1):
        dom = chrome(f"--window-size={WIDTH},1000", "--dump-dom", f"{uri}#{id_}")
        found_h = re.search(r'data-height="(\d+)"', dom)
        if not found_h:
            sys.exit(f"proof.html#{id_} never reported its height: did its fonts load?")
        png = PNG_DIR / f"{i}-{id_}.png"
        chrome(f"--window-size={WIDTH},{found_h.group(1)}", f"--screenshot={png}", f"{uri}#{id_}", makes=png)
        print(f"{png.relative_to(HERE)}: {WIDTH} x {found_h.group(1)}")


if __name__ == "__main__":
    main()
