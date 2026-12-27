# Accessibility

A game more people can play is a game more people buy. Oberon does the parts
a player shouldn't have to ask a mod for: text that can be made bigger,
subtitles that appear by themselves, and controls the player can remake.

## Text that can be made bigger

Two settings scale everything a player reads, and both are saved:

- `ctx.settings.ui_scale` (0.5 to 3) — how big `ctx.ui` and `ctx.hud` draw.
  The player changes it in game with **Ctrl+=**, **Ctrl+-** and **Ctrl+0**
  ([scaling](scripting.md#scaling-to-any-screen)), and `ctx.ui` lays widgets
  out in the scaled space, so a menu made of panels and labels grows with
  it rather than overlapping itself.
- `ctx.settings.subtitle_size` (0.75 to 2.5) — how big subtitles draw.

Build a menu with `ctx.ui` panels, labels and buttons rather than hand-placed
`ctx.hud` lines, and the first one comes free. Anything drawn with
`ctx.hud.text` at a fixed size grows with the HUD scale too — but its
positions don't, so a HUD that must survive 3× is laid out from
`ctx.hud.size` and `ctx.hud.measure`, not from constants.

## Subtitles

`ctx.subtitles` shows what is spoken:

```python
ctx.subtitles.say("voice.greet")                        # a key: translated
ctx.subtitles.say("The door is locked.", speaker="Mara")
```

The engine draws it over a dark band, at a size the player sets, and leaves
it up for at least as long as it takes to read: about 15 characters a second,
never less than a second and a half. It follows the language
([Localization](localization.md)), and while a cutscene's own subtitle is up
that one wins. A game that draws its own subtitles can pace them with
`subtitle_seconds()`.

**Sound design that doesn't need subtitles** still matters: never make a
game's only warning an audio cue. If the player must know something, show it
— and give the same information a second way (a shape, a word, a colour
change) when it's urgent.

## Controls the player can remake

Name your controls as actions, give them default keys, and never check a key
directly:

```python
def start(entity, ctx):
    ctx.settings.bind("jump", "space")
    ctx.settings.bind("fire", "mouse_left", "f")
    ctx.settings.bind("interact", "e", "pad_south")

def update(entity, ctx):
    if ctx.input.just_pressed("jump"):
        ...
```

Then build a rebinding screen: the player presses a button for an action,
you wait for a key, and you save it.

```python
if ctx.ui.button(f"Jump: {ctx.input.prompt('jump')}", x, y):
    waiting = "jump"                      # show "press a key"
if waiting:
    key = ctx.input.any_just_pressed()    # a key, "mouse_left", "pad_south"
    if key:
        ctx.settings.rebind(waiting, key) # saved, and `prompt` follows it
        waiting = None
```

- `ctx.settings.keys("jump")` is what the action has now, `ctx.settings.bindings()`
  every action's keys, and `ctx.settings.reset_keys()` puts them all back.
- `ctx.settings.conflicts()` is the keys two actions share
  (`{"space": ("crouch", "jump")}`), and `conflicts("jump")` only its own.
  Use it before saving a new key — on-screen "that's jump too" is better
  than a jump that also crouches:

```python
key = ctx.input.any_just_pressed()
if key and ctx.settings.conflicts("jump").get(key):
    ctx.hud.text(f"{key} is taken", x, y)   # or swap them
elif key:
    ctx.settings.rebind("jump", key)
```

`rebind` itself warns once in the Console when it takes a key another action
has, so a clash isn't silent even without a screen of your own.
- `ctx.input.prompt("jump")` is what to show for it on the player's device:
  `"Space"`, `"A"` on an Xbox pad, `"×"` on a PlayStation pad, and it follows
  a rebinding ([controls](scripting.md#player-settings)).
- Bind a gamepad button as well as a key (`"pad_south"`, `"pad_l2"`…) so a
  player on a controller isn't left out, and check the device with
  `ctx.input.device` to switch prompts' wording.

## Colour that says something on its own

Colour can be decoration; it can't be the only signal. A red enemy and a
green ally are one setting in a graphics menu away from being the same
enemy. Say it twice:

- Add a shape or a word: an icon on the ally, a label on the danger.
- Pick colours that differ in **lightness** as well as hue (a deuteranope
  distinguishes dark red from light red), so the pair survives being turned
  grey.
- WCAG's floor is **4.5:1** contrast for body text and **3:1** for large
  text (24 px and up, or 19 px bold). In a UI document `oberon ui check`
  measures it — the theme's text on its panels, buttons and accent, and a
  label's own colour on the panel behind it — and names the ratio, so it's a
  fix in the editor rather than in the players' eyes. On the HUD,
  `ctx.hud.text(..., outline=True)` or a panel behind the text
  (`ctx.hud.measure` gives its size) keeps text readable over a bright or
  busy scene.

## What's not here

Screen-reader and OS accessibility APIs, a colour-blind filter over the
renderer, and one-handed or hold-free modes. The pieces above are what a game
needs before those matter.
