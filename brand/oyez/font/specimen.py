"""specimen.html and specimen.png: Oyez Display beside the wordmark and Archivo 900.

Run after build.py: uv run specimen.py
"""

import html
import re
import subprocess
import sys
from pathlib import Path

from fontTools.ttLib import TTFont

HERE = Path(__file__).parent
CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
WIDTH = 1600

# The landing page's titles (oyez-site), in the brand's capitals.
TITLES = [
    "NEVER LEAVE AN AGENT WAITING.",
    "AGENTS GOT FAST. YOUR ATTENTION DIDN’T.",
    "YOUR BOARD IS A FOLDER. YOUR WORKFLOW IS A FILE.",
    "ONE DOT. EVERYWHERE.",
    "EVERY TASK GETS ITS OWN DESK.",
    "BE SURE BEFORE THE PR.",
    "LOOK WHAT YOU SHIPPED.",
    "QUESTIONS PEOPLE ASK.",
    "NATIVE, AND MEASURED.",
    "FREE FOR ONE PERSON.",
    "BRING YOUR OWN AGENT.",
    "WHAT IT DOESN’T DO.",
]

# Words that lean on C G Q F, for the call on them.
CGQF = ["GO FIGURE: CODE, QUEUE, CHECK.", "FOCUS. FIGHT. QUIET. GIFT.", "CLAUDE, CODEX, GEMINI: QUEUED."]

# Glyphs changed from Archivo, shown beside Archivo 900's.
CHANGED = "O Y E Z . , ; : ! ? … ’ “ „ C G Q F Ø Œ Ö É Ż Ÿ Ģ".split()


def wordmark_svg() -> str:
    svg = (HERE.parent / "assets" / "Logos" / "oyez-wordmark-night.svg").read_text()
    svg = re.sub(r"<metadata>.*?</metadata>", "", svg, flags=re.S)
    svg = svg.replace("#0E0F13", "currentColor")
    return re.sub(r'width="\d+" height="\d+"', 'height="104"', svg, count=1)


def typed_svg(o_lsb: float, upm: int) -> str:
    """OYEZ. typed in the font, in the wordmark SVG's own coordinates: cap
    height 100, baseline at y 100, the O's ink at x 16."""
    size = 100 * upm / 688
    x = 16 - o_lsb * size / upm
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="16 -2 424 104" height="104">'
        f'<text x="{x:.3f}" y="100" font-family="Oyez Display" font-size="{size:.3f}" '
        f'letter-spacing="{-0.045 * size:.3f}" fill="currentColor">OYEZ.</text></svg>'
    )


def page(chars: str, typed: str) -> str:
    esc = html.escape
    titles = "\n".join(
        f'<p class="t">{esc(t)}</p><p class="t ref">{esc(t)}</p>' for t in TITLES
    )
    bone = "\n".join(f'<p class="t s">{esc(t)}</p>' for t in TITLES[:4])
    cgqf = "\n".join(
        f'<div class="pair"><p class="m">{esc(t)}</p><p class="m alt">{esc(t)}</p></div>' for t in CGQF
    )
    changed = "\n".join(
        f'<div class="g"><span class="big">{esc(c)}</span><span class="big ref">{esc(c)}</span></div>'
        for c in CHANGED
    )
    grid = "".join(f"<span>{esc(c)}</span>" for c in chars)
    return f"""<!doctype html>
<html lang="en"><meta charset="utf-8"><title>Oyez Display: specimen</title>
<style>
@font-face {{ font-family: "Oyez Display"; src: url("OyezDisplay.woff2") format("woff2"); }}
@font-face {{ font-family: "Archivo 900"; src: url(".cache/archivo/Archivo-VF.ttf"); font-weight: 100 900; font-stretch: 62% 125%; }}
:root {{ --night: #0e0f13; --bone: #ece8df; --muted: #8b8d98; --hair: #1d1e24; }}
* {{ margin: 0; }}
body {{ background: var(--night); color: var(--bone); padding: 48px 30px 64px; width: {WIDTH - 60}px;
  font: 400 15px/1.6 "JetBrains Mono", ui-monospace, Menlo, monospace; }}
section {{ border-top: 2px solid var(--bone); padding: 14px 0 48px; }}
h2 {{ font: 700 13px/1.4 "JetBrains Mono", ui-monospace, Menlo, monospace; margin-bottom: 4px; }}
.note {{ color: var(--muted); font-size: 13px; margin-bottom: 24px; max-width: 900px; }}
.d, .t, .m, .big, .grid {{ font-family: "Oyez Display"; letter-spacing: -0.045em; line-height: 0.88; }}
.d, .t, .m, .small p {{ font-feature-settings: "case"; }}
.ref {{ font-family: "Archivo 900"; font-weight: 900; font-stretch: 100%; color: var(--muted); }}
.mark {{ color: var(--bone); display: block; }}
.d {{ font-size: {100 / 0.688:.3f}px; line-height: 104px; height: 104px; }}
.overlay {{ position: relative; height: 104px; }}
.overlay > * {{ position: absolute; left: 0; top: 0; mix-blend-mode: difference; }}
.row {{ display: flex; gap: 48px; align-items: flex-start; margin-bottom: 24px; }}
.label {{ color: var(--muted); font-size: 13px; width: 170px; flex: none; padding-top: 4px; }}
.t {{ font-size: 72px; margin-top: 18px; }}
.t.ref {{ font-size: 30px; margin-top: 8px; letter-spacing: -0.045em; }}
.boned {{ background: var(--bone); color: var(--night); padding: 30px; margin-top: 8px; }}
.t.s {{ font-size: 92px; }}
.pair {{ display: flex; gap: 48px; margin-top: 18px; }}
.m {{ font-size: 56px; flex: 1; }}
.m.alt {{ font-feature-settings: "ss01", "case"; color: var(--muted); }}
.gs {{ display: flex; flex-wrap: wrap; gap: 8px 28px; }}
.g {{ display: flex; align-items: baseline; gap: 10px; }}
.big {{ font-size: 140px; }}
.big.ref {{ font-size: 140px; color: #4a4c55; }}
.grid {{ display: flex; flex-wrap: wrap; font-size: 64px; }}
.grid span {{ width: 92px; height: 96px; display: flex; align-items: center; justify-content: center; border: 1px solid var(--hair); margin: 0 -1px -1px 0; }}
.small p {{ font-family: "Oyez Display"; letter-spacing: -0.045em; line-height: 0.92; margin-top: 12px; }}
</style>
<body>
<section>
  <h2>Oyez Display</h2>
  <p class="note">Archivo at weight 810 and width 92, made monoline like the wordmark (every stroke 26 on a cap of 100),
  with the wordmark's O Y E Z, its round full stop, and every dot made round. Grey: Archivo 900, the titles' font until now.</p>
</section>
<section>
  <h2>The mark, retyped</h2>
  <p class="note">The wordmark SVG, then OYEZ. typed in Oyez Display at the brand's tracking (-4.5%), then both at once
  with a difference blend: where they match, night.</p>
  <div class="row"><span class="label">wordmark.svg</span><span class="mark">{wordmark_svg()}</span></div>
  <div class="row"><span class="label">typed</span><span class="mark">{typed}</span></div>
  <div class="row"><span class="label">both, difference</span><div class="overlay"><span class="mark">{wordmark_svg()}</span><span class="mark">{typed}</span></div></div>
</section>
<section>
  <h2>Titles from the landing page</h2>
  <p class="note">Oyez Display at 72px; under each, Archivo 900 as the site sets titles now.</p>
  {titles}
</section>
<section>
  <h2>On bone</h2>
  <div class="boned">{bone}</div>
</section>
<section>
  <h2>The call on C G Q F</h2>
  <p class="note">Left: drawn from the O's ring and the E's bars (the default). Right, grey: Archivo's own, made monoline (ss01).</p>
  {cgqf}
</section>
<section>
  <h2>Changed from Archivo</h2>
  <p class="note">Each glyph in Oyez Display, then Archivo 900's at the same size.</p>
  <div class="gs">{changed}</div>
</section>
<section>
  <h2>Small</h2>
  <div class="small">
    <p style="font-size:40px">NEVER LEAVE AN AGENT WAITING. ONE DOT. EVERYWHERE.</p>
    <p style="font-size:24px">YOUR BOARD IS A FOLDER. YOUR WORKFLOW IS A FILE. QUESTIONS PEOPLE ASK?</p>
    <p style="font-size:16px">EVERY TASK GETS ITS OWN DESK. BE SURE BEFORE THE PR. FREE FOR ONE PERSON. 0123456789</p>
  </div>
</section>
<section>
  <h2>Every glyph</h2>
  <div class="grid">{grid}</div>
</section>
<script>
document.fonts.ready.then(() => {{ document.body.dataset.height = Math.ceil(document.documentElement.scrollHeight); }});
</script>
</body></html>
"""


def chrome(*args: str) -> str:
    run = subprocess.run(
        [CHROME, "--headless=new", "--disable-gpu", "--hide-scrollbars", "--allow-file-access-from-files",
         "--virtual-time-budget=5000", *args],
        capture_output=True, text=True, timeout=120,
    )
    if run.returncode != 0:
        sys.exit(f"Chrome failed ({run.returncode}): {run.stderr.strip()[-400:]}")
    return run.stdout


def main():
    font = TTFont(HERE / "OyezDisplay.otf")
    chars = "".join(chr(c) for c in sorted(font.getBestCmap()) if c > 0x20 and chr(c).isprintable() and c != 0xA0 and c != 0xAD)
    out = HERE / "specimen.html"
    o_lsb = font["hmtx"]["O"][1]
    out.write_text(page(chars, typed_svg(o_lsb, font["head"].unitsPerEm)))
    uri = out.resolve().as_uri()
    dom = chrome(f"--window-size={WIDTH},1000", "--dump-dom", uri)
    found = re.search(r'data-height="(\d+)"', dom)
    if not found:
        sys.exit("specimen.html never reported its height: did its fonts load?")
    height = int(found.group(1))
    chrome(f"--window-size={WIDTH},{height}", f"--screenshot={HERE / 'specimen.png'}", uri)
    print(f"specimen.png: {WIDTH} x {height}")


if __name__ == "__main__":
    main()
