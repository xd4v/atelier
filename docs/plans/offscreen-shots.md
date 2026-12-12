# The app drawn offscreen to a PNG: spike

- **Status:** spike done (12 December 2026, task `mockup-studio`): it works. Kept as one ignored
  test; growing it into a tool is David's call (below).
- **Question:** can GPUI draw a real oyez window offscreen through Metal and hand back its pixels,
  so an agent compares a built screen with its mockup (`cargo xtask shot <mockup>`) without
  launching the app?

## What was found

- **It works, with what GPUI ships.** `gpui::HeadlessAppContext::with_platform` takes the real
  macOS text system (`gpui_apple::AppleTextSystem`), the app's assets and
  `gpui_platform::current_headless_renderer` (a `MetalHeadlessRenderer`). A window opened on it
  draws its scene into a Metal texture and `capture_screenshot` reads it back as an `RgbaImage`,
  saved as a PNG. No window is shown and nothing reaches the screen: no `NSWindow` at all, so no
  Screen Recording permission, nothing in the way of what David is doing.
- **The whole window, as the app builds it.** The test opens `window::board_window` on a fixture
  vault (the board of `oyez-board`, its tasks' titles), the same function the app opens a window
  with: title bar, vault switcher, sidebar, the four columns, status bar, in JetBrains Mono at
  the theme's colours. Set beside `cargo xtask shot oyez-board`, the two read as the same screen.
- **Fast.** The test takes 0.15 to 0.36 s; with the app already built for tests, 10 s from
  `cargo test` to the PNG.
- **At 2x.** The test window's scale is 2: a 1440 × 900 window is a 2880 × 1800 PNG, as the
  mockups' shots are.
- **What it costs.** One dev-dependency line: `gpui_platform` with `test-support`, the crate the
  app already builds, for its headless renderer. `gpui_apple` was already there.

## What it does not draw, or not yet

- **The traffic lights:** macOS draws them, not GPUI, so the title bar's first 76 px are empty.
- **Motion:** a frame is an instant. A breathing dot is drawn at whatever point of its breath
  the frame falls on.
- **Not the same bytes run to run:** at least because the fixture's folder name (with the test's
  pid) shows in the vault switcher, and ages say `now`. A golden image would need fixed names and
  a fixed clock; nothing here needs one.
- **Not tried:** a space (its panes run real processes: a shell, an agent), a sheet or a menu
  open (an action dispatched first), a window not on a board. Each wants its own fixture, as the
  layout tests already build them.
- **CI:** it needs a Metal device. GitHub's macOS runners are virtual machines, where one is not
  promised, so the test is `#[ignore]`d, as the budgets are, and run by name:

  ```sh
  cargo test -p oyez-app --bins a_window_draws_offscreen -- --ignored
  ```

  It writes `target/app-shots/board.png`.

## If it is adopted

Small, and only when a screen is being built against its mockup:

1. A screen's own layout test (they already open it on a fixture) also writes its PNG to
   `target/app-shots/<mockup>.png`, named after the mockup it is built from, so an agent reads
   `target/mockups/<mockup>.png` and `target/app-shots/<mockup>.png` side by side.
2. No pixel comparison: a mockup is loyal-to, not pixel-for-pixel (execution plan), and the two
   render text through different engines (Chrome's, Core Text through GPUI). The agent looks;
   David judges by feel, as now.

Not a `cargo xtask` command: which state a screen is in (a menu open, a task selected) is set up
in code, which a test already does and a command line could not say.
