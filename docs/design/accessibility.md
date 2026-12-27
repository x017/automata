# Accessibility

M7's third item: *an accessibility pass — subtitles, colourblind-safe UI,
remappable everything.* This is what that means concretely, what exists
already, and the slices that close the rest.

## What exists today

- **Text scale.** `ctx.settings.ui_scale` (0.5 to 3, saved, and on Ctrl+= /
  Ctrl+- / Ctrl+0 in game) scales `ctx.ui` and `ctx.hud`. `ctx.ui` lays out
  in the scaled space, so a panel/label menu grows without overlapping. A
  hand-placed `ctx.hud` HUD scales its glyphs but not its positions.
- **Remapping.** Actions, not keys: `ctx.settings.bind("jump", "space")`
  for defaults, `rebind` for the player's choice (saved in `settings.json`
  beside the volume), `keys`/`bindings`/`reset_keys` to read and reset,
  `ctx.input.any_just_pressed()` for a "press a key" screen,
  `ctx.input.prompt("jump")` for the label to show on the player's device
  (`"Space"`, `"A"`, `"×"`), `ctx.input.device` and `controller` for which
  device and pad family. Gamepad buttons are bindings like any other
  (`pad_south`, `pad_l2`…).
- **Language.** Text, subtitles and UI documents follow
  `ctx.settings.language` at run time (`docs/design/localization.md`), and a
  language carries its own font — which is also how a game supports a script
  the default font can't draw.
- **Outline text.** `ctx.hud.text(..., outline=True)` draws a dark rim, so a
  label stays readable on any background.

## The gap

1. **Subtitles were a cutscene feature.** `ScriptHost._draw_cutscene` drew a
   playing cutscene's subtitle (resolved through `ctx.tr`); a game with voice
   acting and no cutscene had no way to show what was said, and no pacing
   rule — a line was up for exactly as long as its author typed.
2. **Contrast was the author's guess** (slice B fixed this). Nothing
   measured whether a UI document's text reads against what's behind it, and
   WCAG's 4.5:1 / 3:1 floors were advice in nobody's hands.
3. **A rebinding screen had no guard** (slice C fixed this).
   `rebind("jump", "w")` silently stole `w` from `walk`: the classic
   rebinding bug, and the one an accessibility pass is expected to catch.

## Slices

| Slice | What | Touches | Verify |
| --- | --- | --- | --- |
| **A** ✅ | Subtitles for any game: `ctx.subtitles.say(text, seconds=None, speaker=None)` — a key is translated when drawn, lines queue, `clear`/`showing`/`pending`; `subtitle_seconds(text)` reads at 15 characters a second and never under 1.5 s; drawn at the bottom over a band whose alpha and text size the player sets (`ctx.settings.subtitle_background`, `subtitle_size`, both saved); `ctx.hud.measure(text, size)` so anything can size a panel to its text; a cutscene's own subtitle keeps the screen while it plays | `automata-python`, docs | CI |
| **B** ✅ | Contrast that can be checked: `oberon ui check` warns about the pairs it can see — the theme's `text` on `panel`/`button`, `text_dim` on `panel`, `on_accent` on `accent`, and a label's own colour on the panel behind it — under WCAG's floor (4.5:1, or 3:1 from 24 units up), naming the ratio. A translucent panel is judged by its worst case (over black and over white), and text over the game world is left alone: the scene decides. `luminance`, `contrast` and `contrast_floor` are public, so an editor can draw the same verdict | `crates/oberon` | CI |
| **C** ✅ | Controls that can't be broken: `ctx.settings.conflicts()` names the keys two actions share (`{"space": ("crouch", "jump")}`), and `conflicts("jump")` narrows it to the ones that would be taken from it; `rebind` warns once in the Console when it steals a key, so a clash can't be silent; the accessibility page carries the "that's jump too" recipe | `automata-python`, docs | CI |

Then M7 item 4: Steam packaging.

## Rules

1. **Accessible by default, not by option.** Subtitles are on when a game
   says its lines, the band is dark enough to read by default, and the
   reading-speed floor applies even when the author passed a shorter
   `seconds`. The player turns things *up*, not on.
2. **Never colour alone.** A colour may decorate; it must not be the only
   carrier of meaning, so every check and every recipe pairs colour with a
   word, a shape or a lightness difference.
3. **Nothing that a player must do needs a new device.** A rebindable action
   binds to keyboard, mouse and pad, and `prompt` says the right thing on the
   device in hand.
4. **The player's choice wins and is remembered.** Text size, subtitle size,
   band and bindings live in `settings.json` (shared by every save slot, and
   never in a save slot, so a language or a keybinding isn't undone by
   loading an old save).

## Non-goals

Screen-reader and platform accessibility APIs (they need per-platform work
that belongs with the platform packaging, not here), a colour-blind filter
over the renderer (a post-process, and a different feature: it changes the
game's own light), and one-handed or hold-free input modes. Subtitles in an
`at.Game` are drawn by the game — it owns its HUD and has no end-of-frame
hook to draw from, so it uses `ctx.tr` + `subtitle_seconds` and the
[Accessibility](../wiki/oberon/accessibility.md) page says so.

## Done when

A game can be made bigger for a player who needs it, tells them what is said
without being asked, lets them redo every control without breaking another,
and an author can find out — from `oberon ui check` — that their UI text
doesn't read.
