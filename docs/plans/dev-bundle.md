# A development bundle: plan

- **Status:** building. Asked by David, 4 December 2026, to unblock notifications (M5.6) before
  shipping (M6.1).
- **Why:** macOS ties notifications (permission, banners, their actions) to an app's bundle
  identifier, so `cargo run`'s bare binary gets none. M5.6 needs Atelier as an `Atelier.app`, not
  signed for anyone else: that is M6.1's (a Developer ID, notarization, a DMG, Homebrew).

## What it is

- `cargo xtask bundle [--release]` (`crates/xtask`, our own, no dependencies) builds `atelier` and
  `atl`, then makes `target/<profile>/Atelier.app`:
  - `Contents/MacOS/atelier` and `Contents/MacOS/atl`, side by side: the app finds `atl` beside
    itself, and the hooks Settings connects run that one.
  - `Contents/Resources/AppIcon.icns`, the icon (M1.9).
  - `Contents/Info.plist`: name Atelier, identifier `local.atelier.dev` (development only; the
    release's comes with the domain, M6.3, in M6.1, so the two can sit side by side), version
    from the workspace, macOS 10.15.7 at least (GPUI's floor).
- Signed ad hoc (`codesign --sign -`), `atl` first then the app, and verified
  (`codesign --verify --strict`). Built beside the old bundle and swapped in, so a failed build
  never leaves half an app.
- Open it with `open target/debug/Atelier.app`, not its binary: launched by Launch Services it is
  the bundle macOS gives notifications to. Its environment is a launched app's, not a terminal's
  (panes start your login shell as before).

## To know

- Settings' connected profiles point at the `atl` of the build that connected them; run from the
  bundle, Settings asks to reconnect once (they read "out of date") so its hooks run the bundle's
  `atl`. Keep to one bundle (debug or release) so that stays put.
- An ad-hoc signed bundle gets banners: checked on David's Mac (macOS 26, 4 December 2026).
- **`cargo xtask install`** (David, 7 December 2026): the release bundle, made and copied into
  `/Applications` with `ditto` (its signature kept), beside the one there then swapped in, so a
  failure leaves the old one whole. Run it again after each change; reconnect agents once from the
  installed app so their hooks call its `atl`.
