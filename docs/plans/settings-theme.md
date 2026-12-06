# Settings › Theme (M5.5b)

Status: waiting. Dark only for now (David, 6 December 2026): no light theme, so Appearance goes.
What is left (the size pair, the breathing dot, the cursor shape) is not yet worth a tab of its
own; the size pair needs the theme's tokens to become values the app holds, not constants.

## What `atelier-settings-theme` draws, and where each stands

| Control | Stands | Why |
|---|---|---|
| Appearance: Dark / Light / Match system | out for now | Dark only (David, 6 December 2026). |
| Font (JetBrains Mono ▾) | out | One font, so a choice of one: a control that does nothing. |
| Size pair (12/14, 13/15, 14/16) | possible, large | Every size in `theme.rs` is a `const`, many derived (`PREVIEW_MEASURE`, the settings note's measure); a pair you choose means a theme the views read from the app, through every view. |
| Terminal font (same as app ▾) | out | One font, as above. |
| Colours: agent, you, failed | recommend out | They carry the product's meaning (§16: lime only where an agent works, blue only where you can act); editable, a screenshot means nothing to the next person, and the dots stop reading the same everywhere. |
| Breathing dot | small | `dot::agent_dots` already holds still with macOS's reduced motion; a switch is one more reason to. |
| Terminal: use Atelier colours | unclear | The terminal has one palette, Atelier's; off would need a second (the system's 16 colours), not drawn. |
| Cursor: block / bar / underline | small | The terminal draws its cursor; the shape is one setting it reads. |

## Recommendation

1. ~~Build the light palette first, then Appearance~~: dark only for now (David).
2. The size pair, with the theme as a value the views read: worth it for eyes, not cheap.
3. Leave out the font menus and editable colours; add the breathing dot switch and the cursor
   shape when the tab exists for the size pair, not as a tab of their own (a thin tab is worse
   than none).
