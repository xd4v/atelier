# Ideas

Liked, not decided, not planned. An idea moves to `decisions.md` when it gets a call, and into the
execution plan when it gets a milestone.

## A braille logotype for the terminal

The logotype (`decisions.md` §2) set in braille dots, for places that are only text: `atl` with no
arguments or `--help`, and the top of the README. Not in the app window, where the logotype stays
the plain word.

```
⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⣤⣤⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⣶⣶⣶⣶⡆⠀⠀⠀⠀⠀⠀⠀⢸⣿⡷⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀
⠀⠀⣀⣀⣀⣀⠀⠀⢀⣀⣀⣿⣿⣀⣀⣀⡀⠀⠀⢀⣀⣀⣀⡀⠀⠀⠉⠉⠉⣿⡇⠀⠀⠀⠀⠀⣀⣀⣀⣀⡀⠀⠀⠀⠀⠀⢀⣀⣀⣀⡀⠀⠀⣀⣀⢀⣀⣀⣀⠀
⢰⣿⠟⠛⠛⢿⣷⠀⠘⠛⠛⣿⣿⠛⠛⠛⠃⠀⣼⣿⠛⠛⠻⣿⣆⠀⠀⠀⠀⣿⡇⠀⠀⠀⠀⠀⠛⠛⠻⣿⡇⠀⠀⠀⠀⣼⣿⠛⠛⠻⣿⣆⠀⣿⣿⡿⠛⠻⣿⣷
⢀⣠⣤⣤⣤⣼⣿⡇⠀⠀⠀⣿⣿⠀⠀⠀⠀⢰⣿⣧⣤⣤⣤⣿⣿⠀⠀⠀⠀⣿⡇⠀⠀⠀⠀⠀⠀⠀⠀⣿⡇⠀⠀⠀⢰⣿⣧⣤⣤⣤⣿⣿⠀⣿⣿⠀⠀⠀⠸⠿
⣾⣿⠉⠉⠉⢹⣿⡇⠀⠀⠀⣿⣿⠀⠀⠀⠀⠸⣿⡏⠉⠉⠉⠉⠉⠀⠀⠀⠀⣿⣇⠀⠀⠀⠀⠀⠀⠀⠀⣿⡇⠀⠀⠀⠸⣿⡏⠉⠉⠉⠉⠉⠀⣿⣿⠀⠀⠀⠀⠀
⢻⣿⣦⣤⣴⣿⣿⡇⠀⠀⠀⠻⣿⣶⣶⣶⡆⠀⠻⣿⣦⣤⣶⣿⠏⠀⠀⠀⠀⢻⣿⣶⣶⣶⡆⢠⣶⣶⣶⣿⣷⣶⣶⡆⠀⠻⣿⣦⣤⣶⣿⠏⠀⣿⣿⠀⠀⠀⠀⠀
⠀⠈⠉⠉⠁⠈⠉⠁⠀⠀⠀⠀⠈⠉⠉⠉⠁⠀⠀⠈⠉⠉⠉⠀⠀⠀⠀⠀⠀⠀⠈⠉⠉⠉⠁⠀⠉⠉⠉⠉⠉⠉⠉⠁⠀⠀⠈⠉⠉⠉⠀⠀⠀⠉⠉⠀⠀⠀⠀⠀
```

- **How it is made:** the bundled JetBrains Mono SemiBold at 32 px, drawn by Core Text, each letter
  cropped to its ink and set 2 px from the next (optical spacing, not the font's monospace
  advance). A pixel is a dot from 70% coverage, which drops the one-pixel overshoot of round
  letters. Every 2 × 4 pixels become one braille character: 7 lines by 60 columns.
- **Generated, not pasted:** if it ships, a small script in the repo makes it from the bundled font,
  so it stays exact if the font changes. 1 px spacing makes `e` and `r` touch; going narrower than
  2 px means redrawing `t`, `l` and `i`, and then it is no longer the logotype's font.
- **The lit lens:** the dot of the `i` in lime, as the app icon's one lit hole is the agent.
- **To check first:** JetBrains Mono has no braille, so a terminal borrows the dots from another
  font. iTerm, Ghostty and Terminal keep borrowed characters on the grid; GitHub's code blocks may
  not (browsers can draw the blank braille cell narrower), so the README needs a look on GitHub
  itself.

## The Dock icon following agents

The Grille's lens unlit when no agent runs, lime while one works, blue while one waits on you,
like the status bar. The three images exist (`crates/app/icon/states/`, see its README). Not now:
the icon stays as it is (decisions.md §2, David, 4 December 2026).
