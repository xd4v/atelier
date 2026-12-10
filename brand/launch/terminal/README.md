# The brand in a terminal

Two lines at the top of `atl --help` and `atl --version`. Nothing else in the CLI is branded.

```
⠁ atelier 0.9.0
A workspace for running coding agents. Every task is a markdown file in git.
```

- `⠁` is U+2801, braille dot 1: the letter a, the raised dot of the mark. Print it in bone (`#ECE8DF`) where the terminal has true colour, in the default foreground where it does not. Never lime: nothing is working at the top of a help page.
- The version and the description are in the dim tone (`#8B8D98`).
- Lines never pass 80 columns.
- If the terminal cannot draw braille (rare: some Windows consoles), fall back to `atelier 0.9.0` with no mark.

## Spinners and states

While `atl` waits on something, use the braille spinner `⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏` at 80 ms a frame, in lime (`#C9FF3B`), because something is working.
When it finishes, print `⠁` in the default foreground: the cell has come to rest on dot 1.

A waiting agent is `●` in blue (`#7C9CFF`), followed by `waiting on you`. Failure is coral (`#FF7A6B`) and says what failed.

`banner.ansi` is the true-colour version, `banner.txt` the plain one.
