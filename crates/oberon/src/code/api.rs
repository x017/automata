//! Built-in knowledge of the behaviour-script API.
//!
//! Scripts are plain modules with `start(entity, ctx)` / `update(entity,
//! ctx)` hooks: nothing is imported and nothing is annotated, so a language
//! server can't know what `ctx` or `entity` are. This module can: it
//! resolves expressions such as `ctx.scene["Player"].transform.` from the
//! hook parameters (and simple local assignments) and offers the right
//! members, plus key names inside `ctx.input.pressed("…")`, entity names
//! inside `ctx.scene["…"]` and attribute names inside
//! `entity.attributes["…"]`. It also answers hover for API members.

use super::{Buffer, CompletionItem, Pos};

/// An API type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ty {
    /// `ctx`.
    Context,
    /// `ctx.input`.
    Input,
    /// `ctx.time`.
    Time,
    /// `ctx.physics`.
    Physics,
    /// `ctx.scene`.
    Scene,
    /// A scene entity.
    Entity,
    /// `entity.transform`.
    Transform,
    /// `entity.attributes`.
    Attributes,
    /// `entity.state` (a plain dict).
    Dict,
    /// `entity.camera` / `ctx.camera`.
    Camera,
    /// `ctx.ui`.
    Ui,
    /// `ctx.hud`.
    Hud,
    /// `ctx.ui.theme`.
    UiTheme,
    /// `ctx.ui.screens`.
    Screens,
    /// `ctx.ui.screen(name)`: a screen, and its UI document's widgets.
    UiScreen,
    /// `ctx.tr`: text from the string tables (`lang/*.csv`).
    Strings,
    /// `ctx.steam`: achievements, stats and the overlay.
    Steam,
    /// `ctx.projectiles`: fire, steer and clear shots.
    Projectiles,
    /// `ctx.world`.
    World,
    /// `entity.motor`: a Character Motor.
    Motor,
}

/// What a string argument names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArgKind {
    Key,
    EntityName,
    Attribute,
    /// A string-table key (`ctx.tr("menu.play")`).
    StringKey,
    /// A UI document's name (`ctx.ui.screen("hud")`).
    Screen,
    /// A widget of the screen's UI document (`screen.set("score", …)`).
    Widget,
    /// An animation of the screen's UI document (`screen.play("intro")`).
    Animation,
}

/// One member of an API type.
#[derive(Debug, Clone, Copy)]
pub struct Member {
    /// Member name.
    pub name: &'static str,
    /// Signature or type, e.g. `(key) -> bool`.
    pub sig: &'static str,
    /// One-line documentation.
    pub doc: &'static str,
    /// Whether it's a method.
    pub method: bool,
    /// The type it evaluates to (for properties) or returns (methods).
    pub ty: Option<Ty>,
    /// What a string argument names (key, entity, attribute).
    arg: Option<ArgKind>,
}

const fn prop(name: &'static str, sig: &'static str, doc: &'static str, ty: Option<Ty>) -> Member {
    Member {
        name,
        sig,
        doc,
        method: false,
        ty,
        arg: None,
    }
}

const fn meth(name: &'static str, sig: &'static str, doc: &'static str, ty: Option<Ty>) -> Member {
    Member {
        name,
        sig,
        doc,
        method: true,
        ty,
        arg: None,
    }
}

const fn with_arg(mut m: Member, arg: ArgKind) -> Member {
    m.arg = Some(arg);
    m
}

const CONTEXT: &[Member] = &[
    prop(
        "input",
        "Input",
        "Keyboard state this frame.",
        Some(Ty::Input),
    ),
    prop(
        "time",
        "Time",
        "Frame timing: delta, elapsed, frame.",
        Some(Ty::Time),
    ),
    prop("physics", "Physics", "Physics queries.", Some(Ty::Physics)),
    prop(
        "scene",
        "Scene",
        "The running scene's entities: ctx.scene[\"Name\"].",
        Some(Ty::Scene),
    ),
    prop(
        "camera",
        "Camera | None",
        "The scene camera Play mode renders through (None without one).",
        Some(Ty::Camera),
    ),
    prop(
        "hud",
        "Hud",
        "Shapes over the game for one frame: text, rect, image (centred); size, center.",
        Some(Ty::Hud),
    ),
    prop(
        "ui",
        "Ui",
        "Game UI for this frame: button, toggle, slider, progress, label, panel, image.",
        Some(Ty::Ui),
    ),
    prop(
        "save",
        "SaveData",
        "A dict kept between runs: ctx.save[\"coins\"] = 12. Slots: use(), slots().",
        None,
    ),
    prop(
        "settings",
        "Settings",
        "The player's settings, kept between runs: volume, graphics, ui_scale, language, bind(action, *keys).",
        None,
    ),
    with_arg(
        meth(
            "tr",
            "(key, language=None, **values) -> str",
            "Text in the player's language from lang/*.csv: ctx.tr(\"hud.coins\", count=3). Also languages, name(), font().",
            Some(Ty::Strings),
        ),
        ArgKind::StringKey,
    ),
    prop(
        "steam",
        "Steam",
        "Achievements, stats and the overlay; works offline (and in Play) too.",
        Some(Ty::Steam),
    ),
    prop(
        "projectiles",
        "Projectiles",
        "Bullets, arrows, thrown things: fire(prefab, position, velocity), steer, clear, count, hits.",
        Some(Ty::Projectiles),
    ),
    prop(
        "world",
        "World",
        "The big world streaming in cells: loaded, ready, focus_on(), save(), load(), forget().",
        Some(Ty::World),
    ),
    meth(
        "log",
        "(*parts) -> None",
        "Writes an info line to Oberon's Console.",
        None,
    ),
    meth(
        "warn",
        "(*parts) -> None",
        "Writes a warning to Oberon's Console.",
        None,
    ),
];

const INPUT: &[Member] = &[
    with_arg(
        meth(
            "pressed",
            "(key: str) -> bool",
            "Whether the key is held, e.g. pressed(\"space\").",
            None,
        ),
        ArgKind::Key,
    ),
    with_arg(
        meth(
            "just_pressed",
            "(key: str) -> bool",
            "True only on the frame the key went down.",
            None,
        ),
        ArgKind::Key,
    ),
    with_arg(
        meth(
            "just_released",
            "(key: str) -> bool",
            "True only on the frame the key went up.",
            None,
        ),
        ArgKind::Key,
    ),
    meth(
        "buffered",
        "(action: str, seconds=0.15, use=True) -> bool",
        "Whether it was pressed in the last moment; uses the press up.",
        None,
    ),
    meth(
        "held_for",
        "(action: str) -> float",
        "Seconds it's been held (0 when up), for charge-ups.",
        None,
    ),
    with_arg(
        meth(
            "axis",
            "(negative: str, positive: str) -> float",
            "-1, 0 or 1 from two keys, e.g. axis(\"a\", \"d\").",
            None,
        ),
        ArgKind::Key,
    ),
    meth(
        "any_just_pressed",
        "() -> str | None",
        "The key that went down this frame (for rebinding screens), or None.",
        None,
    ),
    meth(
        "mouse_pressed",
        "(button: str = \"left\") -> bool",
        "Whether a mouse button is held: \"left\", \"right\" or \"middle\".",
        None,
    ),
    meth(
        "mouse_just_pressed",
        "(button: str = \"left\") -> bool",
        "True only on the frame the button went down (not on ctx.ui).",
        None,
    ),
    meth(
        "mouse_just_released",
        "(button: str = \"left\") -> bool",
        "True only on the frame the button went up.",
        None,
    ),
    prop(
        "mouse_delta",
        "(dx, dy)",
        "Mouse movement in pixels since last frame; +y is down.",
        None,
    ),
    prop(
        "mouse_position",
        "(x, y) | None",
        "The cursor in screen pixels from the top-left; None outside the view or captured.",
        None,
    ),
    prop(
        "mouse_over_ui",
        "bool",
        "Whether the cursor is over ctx.ui (whose clicks the game doesn't see).",
        None,
    ),
    meth(
        "lock_mouse",
        "(locked: bool = True) -> None",
        "Hides and captures the cursor for mouse look; False frees it.",
        None,
    ),
    prop(
        "mouse_locked",
        "bool",
        "Whether the cursor is captured.",
        None,
    ),
    with_arg(
        meth(
            "prompt",
            "(name: str, device: str | None = None) -> str",
            "The label to show for an action or key on the device in use: \"Space\", \"A\", \"×\"…",
            None,
        ),
        ArgKind::Key,
    ),
    prop(
        "device",
        "str",
        "What the player used last: \"keyboard\", \"gamepad\" or \"touch\".",
        None,
    ),
    prop(
        "controller",
        "str | None",
        "The gamepad's family: \"xbox\", \"playstation\", \"switch\", \"steam_deck\" or \"generic\".",
        None,
    ),
];

const STEAM: &[Member] = &[
    prop(
        "available",
        "bool",
        "Whether Steam is running and the game is connected to it.",
        None,
    ),
    prop(
        "status",
        "str",
        "Why Steam is or isn't available, in words.",
        None,
    ),
    meth(
        "unlock",
        "(name: str) -> bool",
        "Unlocks an achievement (its API name in Steamworks): steam.unlock(\"ACH_WIN\").",
        None,
    ),
    meth(
        "unlocked",
        "(name: str) -> bool",
        "Whether an achievement is unlocked.",
        None,
    ),
    meth(
        "progress",
        "(name: str, current: int, maximum: int) -> bool",
        "Shows progress towards an achievement (Steam's pop-up).",
        None,
    ),
    meth(
        "stat",
        "(name: str, default=0) -> int | float",
        "A stat's value.",
        None,
    ),
    meth(
        "set_stat",
        "(name: str, value: int | float) -> bool",
        "Sets a stat (stored within a minute, and when the game quits).",
        None,
    ),
    meth(
        "add_stat",
        "(name: str, amount=1) -> int | float",
        "Adds to a stat and returns the new value.",
        None,
    ),
    meth(
        "open_overlay",
        "(dialog: str = \"achievements\") -> bool",
        "Opens the Steam overlay: \"achievements\", \"friends\", \"stats\", \"community\"…",
        None,
    ),
    meth(
        "open_store",
        "(app_id: int | None = None, add_to_cart: bool = False) -> bool",
        "Opens the game's (or another app's) store page in the overlay.",
        None,
    ),
    meth(
        "open_url",
        "(url: str, modal: bool = False) -> bool",
        "Opens a web page in the overlay.",
        None,
    ),
    prop(
        "overlay_open",
        "bool",
        "Whether the overlay is showing (pause the game while it is).",
        None,
    ),
    meth(
        "on_overlay",
        "(fn) -> None",
        "Calls fn(open) whenever the overlay opens or closes.",
        None,
    ),
    prop(
        "steam_deck",
        "bool",
        "Whether the game runs on a Steam Deck.",
        None,
    ),
    prop(
        "cloud",
        "bool",
        "Whether Steam Cloud keeps this player's saves (Auto-Cloud on, and on in Steam).",
        None,
    ),
    prop(
        "user_name",
        "str | None",
        "The player's Steam name (None offline).",
        None,
    ),
    prop(
        "language",
        "str | None",
        "The game language chosen in Steam, e.g. \"english\" (None offline).",
        None,
    ),
];

const STRINGS: &[Member] = &[
    prop(
        "language",
        "str",
        "The language texts come in (ctx.settings.language).",
        None,
    ),
    prop(
        "languages",
        "tuple[str, ...]",
        "The tables' language codes in column order; the first is the default.",
        None,
    ),
    meth(
        "name",
        "(language=None) -> str",
        "A language's name for a picker (the @name row), else its code.",
        None,
    ),
    meth(
        "font",
        "(language=None) -> str | None",
        "A language's font (the @font row): draws characters other fonts lack.",
        None,
    ),
    with_arg(
        meth("has", "(key) -> bool", "Whether a table has the key.", None),
        ArgKind::StringKey,
    ),
    meth(
        "keys",
        "(prefix=\"\") -> list[str]",
        "Every key (starting with prefix), sorted.",
        None,
    ),
];

const HUD: &[Member] = &[
    meth(
        "text",
        "(text, x, y, size=24, color=(1, 1, 1, 1), align=\"left\", shadow=None, outline=None, font=None) -> None",
        "Text this frame, its lines centred on y. font: a .ttf/.otf path relative to the scene folder, like \"fonts/Pixel.ttf\".",
        None,
    ),
    meth(
        "rect",
        "(x, y, width, height, color) -> None",
        "A filled rectangle this frame, centred on (x, y).",
        None,
    ),
    meth(
        "image",
        "(path, x, y, size=None, color=(1, 1, 1, 1), rotation=0, *, region=None, fit=\"stretch\", slice=None) -> None",
        "An image this frame, centred on (x, y). region: (x, y, w, h) of the file (a sheet's cell); fit: stretch, contain, cover, slice or tile; slice: a nine-slice border in the file's pixels.",
        None,
    ),
    meth(
        "line",
        "(x1, y1, x2, y2, color=(1, 1, 1, 1), width=2) -> None",
        "A straight line this frame.",
        None,
    ),
    meth(
        "polyline",
        "(points, color=(1, 1, 1, 1), width=2, closed=False) -> None",
        "Lines through [(x, y), ...] with joined corners.",
        None,
    ),
    meth(
        "circle",
        "(x, y, radius, color=(1, 1, 1, 1), width=None) -> None",
        "A filled circle centred on (x, y), or its ring width thick.",
        None,
    ),
    meth(
        "arc",
        "(x, y, radius, start, end, color=(1, 1, 1, 1), width=None) -> None",
        "Part of a circle: degrees clockwise from the top. Filled: a pie slice; with width: a band (gauges, cooldowns).",
        None,
    ),
    meth(
        "polygon",
        "(points, color=(1, 1, 1, 1)) -> None",
        "A filled shape through [(x, y), ...] (any shape that doesn't cross itself).",
        None,
    ),
    meth(
        "rounded_rect",
        "(x, y, width, height, radius, color=(1, 1, 1, 1), border=None) -> None",
        "A rectangle with round corners, centred on (x, y): filled, or its edge border thick.",
        None,
    ),
    meth(
        "clip",
        "(x, y, width, height) -> context manager",
        "with ctx.hud.clip(...): only what's drawn inside the box (top-left x, y) shows.",
        None,
    ),
    prop("size", "tuple[int, int]", "The game view's size in pixels.", None),
    prop("center", "tuple[float, float]", "The middle of the game view.", None),
];

const UI_THEME: &[Member] = &[
    prop(
        "font",
        "str | None",
        "Widgets' font: a .ttf/.otf path relative to the scene folder (None: built-in).",
        None,
    ),
    prop(
        "text_size",
        "float",
        "Widgets' default text size in pixels.",
        None,
    ),
    prop("text", "Color", "Text colour.", None),
    prop("text_dim", "Color", "Disabled and secondary text.", None),
    prop("panel", "Color", "Panel background.", None),
    prop("button", "Color", "Button fill.", None),
    prop("hover", "Color", "Button fill under the mouse.", None),
    prop("press", "Color", "Button fill while pressed.", None),
    prop(
        "accent",
        "Color",
        "Fills: sliders, progress bars, toggles.",
        None,
    ),
    prop(
        "on_accent",
        "Color",
        "Text and marks drawn on the accent.",
        None,
    ),
    prop("track", "Color", "Empty slider and progress tracks.", None),
    prop("border", "Color", "Outlines.", None),
    prop(
        "focus",
        "Color",
        "The ring around the widget keys and gamepads focus.",
        None,
    ),
];

const UI_SCREEN: &[Member] = &[
    with_arg(meth(
        "set",
        "(widget, value) -> None",
        "Sets a widget of its ui/<name>.ui.ron (or .ui.json) by name: a label's text, a progress bar's or slider's value, a toggle's state.",
        None,
    ), ArgKind::Widget),
    with_arg(meth(
        "get",
        "(widget) -> Any",
        "A widget's value now: what set() gave it or what the player chose.",
        None,
    ), ArgKind::Widget),
    with_arg(meth(
        "clicked",
        "(widget) -> bool",
        "The button was clicked (or the toggle / slider used) the last time the document was drawn.",
        None,
    ), ArgKind::Widget),
    with_arg(meth(
        "changed",
        "(widget) -> bool",
        "The player changed this slider or toggle the last time the document was drawn.",
        None,
    ), ArgKind::Widget),
    with_arg(meth(
        "set_visible",
        "(widget, visible=True) -> None",
        "Shows or hides a widget, or a whole column, row or stack.",
        None,
    ), ArgKind::Widget),
    with_arg(meth(
        "set_enabled",
        "(widget, enabled=True) -> None",
        "Enables or disables (dims) a widget.",
        None,
    ), ArgKind::Widget),
    with_arg(meth(
        "on_draw",
        "(widget, fn) -> None",
        "Draws a Custom widget: fn(canvas) is called each frame it shows (canvas.rect / circle / arc / image / text, canvas.value). Works as a decorator; None stops it.",
        None,
    ), ArgKind::Widget),
    with_arg(meth(
        "animate",
        "(widget, property, to, duration=0.3, ease=\"out_cubic\", *, delay=0, start=None) -> None",
        "Tweens one property of a widget (x, y, scale, rotation, opacity, value, color) from where it is to `to`.",
        None,
    ), ArgKind::Widget),
    with_arg(meth(
        "play",
        "(animation, speed=1.0) -> None",
        "Plays one of the document's animations (made in the UI editor) from the start.",
        None,
    ), ArgKind::Animation),
    with_arg(meth(
        "stop",
        "(animation=None) -> None",
        "Stops an animation (None: every one), putting what it moved back.",
        None,
    ), ArgKind::Animation),
    with_arg(meth(
        "playing",
        "(animation=None) -> bool",
        "Whether that animation (None: any) is still moving.",
        None,
    ), ArgKind::Animation),
    prop("animations", "list[str]", "The names of the document's animations.", None),
    prop("widgets", "list[str]", "The names of the document's widgets.", None),
    prop(
        "visible",
        "bool",
        "Whether the screen shows. Set a HUD document's to False to hide it.",
        None,
    ),
    prop(
        "document",
        "UiDocument | None",
        "Its ui/<name>.ui.ron (or .ui.json) from Oberon's UI editor, if there is one.",
        None,
    ),
    prop("name", "str", "The screen's name.", None),
];

const SCREENS: &[Member] = &[
    with_arg(meth(
        "show",
        "(name, *, modal=None, pause=None, escape=None) -> None",
        "Shows a screen on top (its show animation plays). Modal screens take the UI's input; Escape closes them. Options left out come from its ui/<name>.ui.ron (or .ui.json), else modal, not paused, closed by Escape.",
        None,
    ), ArgKind::Screen),
    with_arg(meth("hide", "(name) -> None", "Hides a screen (after its hide animation).", None), ArgKind::Screen),
    with_arg(meth(
        "toggle",
        "(name, **options) -> bool",
        "Hides the screen if shown, else shows it. Returns whether it's shown.",
        None,
    ), ArgKind::Screen),
    meth(
        "back",
        "() -> str | None",
        "Hides the top screen and returns its name.",
        None,
    ),
    meth("clear", "() -> None", "Hides every screen.", None),
    meth(
        "shown",
        "(name) -> bool",
        "Whether a screen is shown.",
        None,
    ),
    prop("top", "str | None", "The newest shown screen.", None),
    prop(
        "names",
        "list[str]",
        "The shown screens, bottom first.",
        None,
    ),
    prop(
        "paused",
        "bool",
        "A screen shown with pause=True is up: game scripts should hold still.",
        None,
    ),
    prop(
        "modal",
        "str | None",
        "The top modal screen: the one taking input.",
        None,
    ),
];

const UI: &[Member] = &[
    meth(
        "button",
        "(text, x=None, y=None, width=160, height=44, *, id=None, enabled=True, size=None) -> bool",
        "A button at top-left (x, y), or placed by a layout: True on the frame it's clicked.",
        None,
    ),
    meth(
        "toggle",
        "(text, value, x=None, y=None, *, id=None, enabled=True, size=None) -> bool",
        "A check box with a label: returns the value, flipped when clicked.",
        None,
    ),
    meth(
        "slider",
        "(value, x=None, y=None, width=200, height=24, *, min=0, max=1, step=None, id=None, enabled=True) -> float",
        "A horizontal slider: returns the value after dragging.",
        None,
    ),
    meth(
        "progress",
        "(value, x=None, y=None, width=200, height=18, *, max=1, color=None, text=None) -> None",
        "A bar filled to value / max; text=True shows the percentage.",
        None,
    ),
    meth(
        "label",
        "(text, x=None, y=None, size=None, color=None, align=\"left\", shadow=None, font=None) -> None",
        "Text with its top at y. font: a .ttf/.otf path (None: theme.font).",
        None,
    ),
    meth(
        "panel",
        "(x, y, width, height, *, color=None, title=None) -> None",
        "A background box; clicks on it belong to the UI.",
        None,
    ),
    meth(
        "image",
        "(path, x=None, y=None, width=64, height=64, color=(1, 1, 1, 1), *, fit=\"stretch\", region=None, slice=None) -> None",
        "An image over the box: fit stretch, contain, cover, slice (with slice=border) or tile; region picks a sheet's cell.",
        None,
    ),
    meth(
        "canvas",
        "(width=100, height=100, x=None, y=None, *, id=None, enabled=True, clip=True) -> UiCanvas",
        "A widget you draw yourself: rect, circle, arc, line, polygon, image and text from its top-left; .clicked / .hovered like a button.",
        None,
    ),
    prop(
        "theme",
        "UiTheme",
        "Colours, text size and font: text, panel, button, accent, text_size, font…",
        Some(Ty::UiTheme),
    ),
    prop(
        "mouse_over",
        "bool",
        "Whether the cursor is over a widget or panel.",
        None,
    ),
    meth(
        "column",
        "(x=None, y=None, width=None, height=None, *, gap=10, padding=0, anchor=None, margin=0, panel=False, title=None, id=None)",
        "with ctx.ui.column(...): widgets inside go one under another, filling its width.",
        None,
    ),
    meth(
        "row",
        "(x=None, y=None, width=None, height=None, *, gap=10, padding=0, columns=None, anchor=None, margin=0, panel=False, title=None, id=None)",
        "with ctx.ui.row(...): widgets inside go side by side; columns=n shares the width.",
        None,
    ),
    meth(
        "stack",
        "(x=None, y=None, width=None, height=None, *, padding=0, anchor=None, margin=0, panel=False, id=None)",
        "with ctx.ui.stack(...): widgets inside go on top of each other.",
        None,
    ),
    meth(
        "place",
        "(anchor, width, height, margin=0) -> tuple[float, float]",
        "Top-left of a box at an anchor: top_left, top, top_right, left, center, right, bottom_left, bottom, bottom_right.",
        None,
    ),
    with_arg(meth(
        "screen",
        "(name) -> UiScreen",
        "A screen: truthy while it's shown (widgets drawn after it belong to it); set() / clicked() reach its ui/<name>.ui.ron (or .ui.json) widgets by name.",
        Some(Ty::UiScreen),
    ), ArgKind::Screen),
    meth(
        "space",
        "(width=None, height=None) -> None",
        "Leaves room in the current column or row.",
        None,
    ),
    prop(
        "screens",
        "Screens",
        "Shown screens: show, hide, toggle, back, top, paused.",
        Some(Ty::Screens),
    ),
    prop(
        "design_size",
        "tuple[float, float] | None",
        "The screen size the UI is laid out for, e.g. (1280, 720): scaled to fit any screen.",
        None,
    ),
    prop("scale", "float", "Screen pixels per UI unit.", None),
    prop("size", "tuple[float, float]", "The screen in UI units.", None),
    prop(
        "mouse_position",
        "tuple[float, float] | None",
        "The cursor in UI units.",
        None,
    ),
    prop(
        "focused",
        "bool",
        "A widget has keyboard / gamepad focus.",
        None,
    ),
    prop(
        "keyboard_navigation",
        "bool",
        "Arrow keys and gamepads move focus even without a modal screen.",
        None,
    ),
];

const TIME: &[Member] = &[
    prop(
        "delta",
        "float",
        "Game seconds since the previous frame (slowed by the time scale).",
        None,
    ),
    prop(
        "real_delta",
        "float",
        "Real seconds since the previous frame (for menus and buffering).",
        None,
    ),
    prop("elapsed", "float", "Seconds since Play started.", None),
    prop("frame", "int", "Frame number (starts at 1).", None),
    prop(
        "scale",
        "float",
        "How fast the game runs: 1 normal, 0.2 slow motion, 0 stopped.",
        None,
    ),
    meth(
        "freeze",
        "(seconds: float) -> None",
        "Stops game time briefly, e.g. freeze(0.05) on a big hit.",
        None,
    ),
    meth("unfreeze", "() -> None", "Ends a freeze early.", None),
    prop("frozen", "bool", "Whether a freeze is running.", None),
    prop("frozen_for", "float", "Real seconds of freeze left.", None),
];

const PROJECTILES: &[Member] = &[
    meth(
        "fire",
        "(prefab, position, velocity=None, direction=None, owner=None, target=None, rotation=None) -> None",
        "Fires a shot of a prefab with a Projectile; hits go to on_hit on the owner.",
        None,
    ),
    meth(
        "steer",
        "(shot, velocity=None, target=None, vanish=False, stop_homing=False) -> None",
        "Changes a shot in flight (e.g. hit.projectile), or ends it.",
        None,
    ),
    meth(
        "clear",
        "(prefab=None) -> None",
        "Ends every shot, or only one prefab's.",
        None,
    ),
    meth(
        "count",
        "(prefab=None) -> int",
        "How many shots are out (of a prefab, or all).",
        None,
    ),
    prop(
        "hits",
        "list[ShotHit]",
        "What shots struck since the last frame.",
        None,
    ),
];

const WORLD: &[Member] = &[
    prop(
        "active",
        "bool",
        "Whether a world is streaming (a World Streamer).",
        None,
    ),
    prop("file", "str", "The world file streaming.", None),
    prop("cell_size", "float", "The side of a cell, in metres.", None),
    prop(
        "loaded",
        "list[(x, z)]",
        "The cells in the world now.",
        None,
    ),
    prop(
        "ready",
        "bool",
        "Whether every cell near the focus is in.",
        None,
    ),
    prop("pending", "int", "Cells being read or placed.", None),
    prop(
        "just_loaded",
        "list[(x, z)]",
        "Cells that came in since the last frame.",
        None,
    ),
    prop(
        "just_unloaded",
        "list[(x, z)]",
        "Cells that went since the last frame.",
        None,
    ),
    prop("focus", "(x, y, z)", "Where cells load around.", None),
    prop(
        "stand_ins",
        "int",
        "Far cells showing their baked stand-ins.",
        None,
    ),
    meth(
        "cell_at",
        "(point) -> (x, z)",
        "The cell a point is in.",
        None,
    ),
    meth(
        "is_loaded",
        "(cell) -> bool",
        "Whether a cell is in the world now.",
        None,
    ),
    meth(
        "focus_on",
        "(target=None) -> None",
        "Loads cells around an entity or a point (None: the camera again).",
        None,
    ),
    meth(
        "save",
        "(key=\"world\") -> None",
        "Keeps what the player changed in every world in ctx.save[key] (next frame).",
        None,
    ),
    meth(
        "load",
        "(key=\"world\") -> bool",
        "Puts back what save() kept; False when the save has none.",
        None,
    ),
    meth(
        "forget",
        "() -> None",
        "Forgets every change in every world (a new game).",
        None,
    ),
];

const PHYSICS: &[Member] = &[meth(
    "grounded",
    "(entity) -> bool",
    "Whether a character-controlled entity stands on something.",
    None,
)];

const SCENE: &[Member] = &[
    with_arg(
        meth(
            "find",
            "(name: str) -> Entity | None",
            "The entity with this name, or None.",
            Some(Ty::Entity),
        ),
        ArgKind::EntityName,
    ),
    meth("names", "() -> list[str]", "Every entity's name.", None),
    prop(
        "entity_count",
        "int",
        "Number of entities in the scene.",
        None,
    ),
];

const ENTITY: &[Member] = &[
    prop("name", "str", "The entity's name.", None),
    prop(
        "time_scale",
        "float | None",
        "Its own pace, kept through slow motion (1 = real time), or None.",
        None,
    ),
    prop("id", "int", "Stable id for this Play session.", None),
    prop(
        "transform",
        "Transform",
        "Position, rotation and scale.",
        Some(Ty::Transform),
    ),
    prop(
        "attributes",
        "Attributes",
        "Custom values from the Inspector: entity.attributes[\"health\"].",
        Some(Ty::Attributes),
    ),
    prop(
        "state",
        "dict",
        "Per-entity storage that persists between frames.",
        Some(Ty::Dict),
    ),
    prop(
        "character_velocity",
        "(x, y, z) | None",
        "Set to move a Character Controller (units per second).",
        None,
    ),
    prop(
        "grounded",
        "bool",
        "Whether the character stands on something.",
        None,
    ),
    prop("script", "str | None", "Path of the attached script.", None),
    prop(
        "camera",
        "Camera | None",
        "This entity's Camera component, or None.",
        Some(Ty::Camera),
    ),
    prop(
        "joint",
        "Joint | None",
        "This entity's Joint while it runs: angle, value, force, broken; motor_target, enabled.",
        None,
    ),
    prop(
        "motor",
        "Motor | None",
        "This entity's Character Motor: move(x, z), jump(), stop(); grounded, velocity; speed, jump_speed ... (settable).",
        Some(Ty::Motor),
    ),
    prop(
        "zone",
        "ForceZone | None",
        "This entity's Force Zone: enabled, strength, direction (settable); kind, falloff.",
        None,
    ),
    prop(
        "hit_volume",
        "HitVolume | None",
        "This entity's Hit Volume: active (settable), restart(); name, shape, activations, hits. Hits go to on_hit(entity, ctx, hit).",
        None,
    ),
    prop(
        "vehicle",
        "Vehicle | None",
        "This entity's Vehicle: throttle, steer, brake, controls (settable), drive(t, s, b); speed, grounded, steering, wheels.",
        None,
    ),
    prop(
        "zone_force",
        "(x, y, z)",
        "The push (m/s²) Force Zones give this character now; add zone_force * dt to its velocity.",
        None,
    ),
    prop(
        "launched",
        "(x, y, z) | None",
        "The take-off velocity a jump pad gave this character this frame, or None.",
        None,
    ),
    prop(
        "ground",
        "Entity | None",
        "What the character stands on (a lift, a conveyor ...), or None in the air.",
        Some(Ty::Entity),
    ),
];

const MOTOR: &[Member] = &[
    meth(
        "move",
        "(x, z=0.0) -> None",
        "Walk along x (+X) and z (+Z; forward is -Z), each -1..1, until asked otherwise. Side-on: x only.",
        None,
    ),
    meth(
        "jump",
        "() -> None",
        "Jump now when standing (or just off a ledge), else on landing within jump_buffer seconds.",
        None,
    ),
    meth(
        "stop",
        "() -> None",
        "Stop walking (it slows as its deceleration says).",
        None,
    ),
    prop(
        "grounded",
        "bool",
        "Whether it stood on something at its last physics step.",
        None,
    ),
    prop(
        "velocity",
        "(x, y, z)",
        "Its velocity (m/s); set it for a knockback, dash or launch.",
        None,
    ),
    prop(
        "moving",
        "(x, z)",
        "Where it's asked to walk.",
        None,
    ),
    prop("speed", "float", "Top walking speed (m/s).", None),
    prop(
        "acceleration",
        "float",
        "How quickly it gets up to speed (m/s²).",
        None,
    ),
    prop(
        "deceleration",
        "float",
        "How quickly it stops when no longer asked to walk (m/s²).",
        None,
    ),
    prop(
        "air_control",
        "float",
        "How much steering it keeps in the air (0..1).",
        None,
    ),
    prop(
        "turn_speed",
        "float",
        "How quickly it turns to face where it walks (0: never; 3D only).",
        None,
    ),
    prop("jump_speed", "float", "Take-off speed of a jump (m/s).", None),
    prop("gravity", "float", "How quickly it falls (m/s²).", None),
    prop("max_fall_speed", "float", "The fastest it falls (m/s).", None),
    prop(
        "coyote_time",
        "float",
        "Seconds after walking off a ledge it can still jump.",
        None,
    ),
    prop(
        "jump_buffer",
        "float",
        "Seconds a jump asked for just before landing still counts.",
        None,
    ),
];

const CAMERA: &[Member] = &[
    prop(
        "position",
        "(x, y, z)",
        "The eye position; assign a tuple to move the camera.",
        None,
    ),
    prop(
        "target",
        "(x, y, z)",
        "The point the camera looks at.",
        None,
    ),
    prop("fov", "float", "Vertical field of view in degrees.", None),
    meth(
        "look_at",
        "(point_or_entity, smooth=0.0) -> None",
        "Aims the camera at a point or an entity; smooth above 0 turns there over a few frames.",
        None,
    ),
    meth(
        "follow",
        "(entity, offset=(0, 3, 8), smooth=8.0, look_height=0.6) -> None",
        "Eases toward entity + offset and looks at it; call every update.",
        None,
    ),
    meth(
        "frame",
        "(targets, direction=None, padding=1.2, min_distance=3, max_distance=60, smooth=6.0) -> None",
        "Keeps a group in frame (two players, a player and a target); (target, weight) pulls the centre more.",
        None,
    ),
    meth(
        "pick",
        "(candidates, current=None, step=None, max_distance=None, max_angle=None, in_sight=True, ignore=()) -> Any",
        "The candidate nearest the middle of the screen and in sight; step=\"left\"/\"right\" takes the next one.",
        None,
    ),
    meth(
        "can_see",
        "(target, ignore=()) -> bool",
        "Whether an entity or point is on screen with nothing in the way.",
        None,
    ),
    meth(
        "to_screen",
        "(point_or_entity) -> (x, y) | None",
        "Where it shows on screen in HUD pixels (None behind the camera), for markers.",
        None,
    ),
];

const TRANSFORM: &[Member] = &[
    prop(
        "position",
        "(x, y, z)",
        "Local position; assign a tuple to move.",
        None,
    ),
    prop(
        "rotation_euler",
        "(x, y, z)",
        "Euler rotation in radians.",
        None,
    ),
    prop("scale", "(x, y, z)", "Local scale.", None),
    meth(
        "translate",
        "(delta: (x, y, z)) -> None",
        "Moves by delta.",
        None,
    ),
    meth(
        "rotate",
        "(delta: (x, y, z)) -> None",
        "Rotates by delta radians (Euler).",
        None,
    ),
];

const ATTRIBUTES: &[Member] = &[
    with_arg(
        meth(
            "get",
            "(name: str, default=None)",
            "The attribute's value, or default.",
            None,
        ),
        ArgKind::Attribute,
    ),
    meth("keys", "() -> keys", "Attribute names.", None),
    meth("values", "() -> values", "Attribute values.", None),
    meth("items", "() -> items", "(name, value) pairs.", None),
    with_arg(
        meth(
            "pop",
            "(name: str, default=...)",
            "Removes an attribute and returns its value.",
            None,
        ),
        ArgKind::Attribute,
    ),
    with_arg(
        meth(
            "setdefault",
            "(name: str, default=None)",
            "Gets an attribute, creating it if missing.",
            None,
        ),
        ArgKind::Attribute,
    ),
    meth(
        "update",
        "(other) -> None",
        "Sets several attributes.",
        None,
    ),
];

const DICT: &[Member] = &[
    meth(
        "get",
        "(key, default=None)",
        "The value for key, or default.",
        None,
    ),
    meth("keys", "() -> keys", "The keys.", None),
    meth("values", "() -> values", "The values.", None),
    meth("items", "() -> items", "(key, value) pairs.", None),
    meth(
        "pop",
        "(key, default=...)",
        "Removes a key and returns its value.",
        None,
    ),
    meth(
        "setdefault",
        "(key, default=None)",
        "Gets a key, inserting default if missing.",
        None,
    ),
    meth(
        "update",
        "(other) -> None",
        "Merges other into the dict.",
        None,
    ),
];

/// Key names `ctx.input` understands, most common first.
pub const KEY_NAMES: &[&str] = &[
    "w",
    "a",
    "s",
    "d",
    "space",
    "shift",
    "ctrl",
    "alt",
    "arrow_left",
    "arrow_right",
    "arrow_up",
    "arrow_down",
    "enter",
    "escape",
    "tab",
    "backspace",
    "q",
    "e",
    "r",
    "f",
    "b",
    "c",
    "g",
    "h",
    "i",
    "j",
    "k",
    "l",
    "m",
    "n",
    "o",
    "p",
    "t",
    "u",
    "v",
    "x",
    "y",
    "z",
    "0",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "shift_left",
    "shift_right",
    "ctrl_left",
    "ctrl_right",
    "alt_left",
    "alt_right",
    "f1",
    "f2",
    "f3",
    "f4",
    "f5",
    "f6",
    "f7",
    "f8",
    "f9",
    "f10",
    "f11",
    "pad_south",
    "pad_east",
    "pad_west",
    "pad_north",
    "pad_up",
    "pad_down",
    "pad_left",
    "pad_right",
    "pad_start",
    "pad_select",
    "pad_lb",
    "pad_rb",
    "pad_lt",
    "pad_rt",
    "pad_l3",
    "pad_r3",
    "f12",
];

impl Ty {
    /// The type's members.
    #[must_use]
    pub fn members(self) -> &'static [Member] {
        match self {
            Self::Context => CONTEXT,
            Self::Input => INPUT,
            Self::Time => TIME,
            Self::Physics => PHYSICS,
            Self::Scene => SCENE,
            Self::Entity => ENTITY,
            Self::Transform => TRANSFORM,
            Self::Attributes => ATTRIBUTES,
            Self::Dict => DICT,
            Self::Camera => CAMERA,
            Self::Ui => UI,
            Self::Hud => HUD,
            Self::UiTheme => UI_THEME,
            Self::Screens => SCREENS,
            Self::UiScreen => UI_SCREEN,
            Self::Strings => STRINGS,
            Self::Steam => STEAM,
            Self::Projectiles => PROJECTILES,
            Self::World => WORLD,
            Self::Motor => MOTOR,
        }
    }

    /// The type's display name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Context => "Context",
            Self::Input => "Input",
            Self::Time => "Time",
            Self::Physics => "Physics",
            Self::Scene => "Scene",
            Self::Entity => "Entity",
            Self::Transform => "Transform",
            Self::Attributes => "Attributes",
            Self::Dict => "dict",
            Self::Camera => "Camera",
            Self::Ui => "Ui",
            Self::Hud => "Hud",
            Self::UiTheme => "UiTheme",
            Self::Screens => "Screens",
            Self::UiScreen => "UiScreen",
            Self::Strings => "Strings",
            Self::Steam => "Steam",
            Self::Projectiles => "Projectiles",
            Self::World => "World",
            Self::Motor => "Motor",
        }
    }

    fn doc(self) -> &'static str {
        match self {
            Self::Context => {
                "The per-frame context passed to start(entity, ctx) / update(entity, ctx)."
            }
            Self::Entity => "The entity this script is attached to (or another scene entity).",
            Self::Input => "Keyboard state this frame.",
            Self::Time => "Frame timing.",
            Self::Physics => "Physics queries.",
            Self::Scene => "The running scene's entities.",
            Self::Transform => "An entity's position, rotation and scale.",
            Self::Attributes => "Custom values set in the Inspector.",
            Self::Dict => "Per-entity storage that persists between frames.",
            Self::Camera => "A perspective camera: position, target, fov.",
            Self::Ui => "Game UI widgets, drawn by calling them every frame.",
            Self::Hud => "Text, rectangles and images over the game for one frame.",
            Self::UiTheme => "The colours, text size and font ctx.ui draws with.",
            Self::Screens => "Which game UI screens are shown, newest on top.",
            Self::UiScreen => "A game UI screen and the widgets of its UI document, by name.",
            Self::Strings => "Text in the player's language from the string tables (lang/*.csv).",
            Self::Steam => "Steam achievements, stats and overlay (offline-safe).",
            Self::Projectiles => "Bullets, arrows and thrown things the engine simulates.",
            Self::World => "A big world streamed in cells around the camera.",
            Self::Motor => "Walks and jumps a character: say where to go, the engine moves it.",
        }
    }

    fn index(self) -> Option<Ty> {
        match self {
            Self::Scene => Some(Self::Entity),
            _ => None,
        }
    }

    fn index_arg(self) -> Option<ArgKind> {
        match self {
            Self::Scene => Some(ArgKind::EntityName),
            Self::Attributes => Some(ArgKind::Attribute),
            _ => None,
        }
    }

    fn iter_item(self) -> Option<Ty> {
        match self {
            Self::Scene => Some(Self::Entity),
            _ => None,
        }
    }
}

/// Names from the open scene for string-argument completion.
#[derive(Debug, Clone, Default)]
pub struct SceneNames {
    /// Entity names.
    pub entities: Vec<String>,
    /// Custom attribute names (all entities).
    pub attributes: Vec<String>,
    /// String-table keys (`lang/*.csv`) and their first language's text.
    pub strings: Vec<(String, String)>,
    /// The project's UI documents (`ui/*.ui.ron`).
    pub screens: Vec<ScreenNames>,
}

/// One UI document's names, for `screen("…")`, `set("…")` and
/// `play("…")`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScreenNames {
    /// What scripts call it (`menus/pause` for `ui/menus/pause.ui.ron`).
    pub name: String,
    /// Its named widgets and their kinds.
    pub widgets: Vec<(String, String)>,
    /// Its animations.
    pub animations: Vec<String>,
}

/// The screen a call's receiver is (`ctx.ui.screen("hud")`, or a name
/// given one a few lines up: `hud = ctx.ui.screen("hud")`).
fn screen_of(buf: &Buffer, line: usize, receiver: &str) -> Option<String> {
    fn quoted_after_screen(text: &str) -> Option<String> {
        let at = text.rfind("screen(")? + "screen(".len();
        let rest = text[at..].trim_start();
        let q = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let body = &rest[1..];
        Some(body[..body.find(q)?].to_string())
    }
    if let Some(name) = quoted_after_screen(receiver) {
        return Some(name);
    }
    let ident = receiver.trim();
    if ident.is_empty() || !ident.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    for l in (0..=line).rev().take(200) {
        let text = buf.line(l);
        let t = text.trim_start();
        if let Some(rest) = t.strip_prefix(ident) {
            if let Some(rhs) = rest.trim_start().strip_prefix('=') {
                if !rhs.starts_with('=') {
                    return quoted_after_screen(rhs);
                }
            }
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq)]
enum Seg {
    Name(String),
    Attr(String),
    Index,
    Call,
}

/// Completions for the caret at `pos`, or `None` when the expression isn't
/// part of the script API (the language server handles it).
#[must_use]
pub fn complete(buf: &Buffer, pos: Pos, names: &SceneNames) -> Option<Vec<CompletionItem>> {
    let line = buf.line(pos.line);
    let before: String = line.chars().take(pos.col).collect();

    // Inside a string argument: key / entity / attribute names.
    let (quote, comment) = scan_line(&before);
    if comment {
        return None;
    }
    if let Some(quote_at) = quote {
        let head = before[..quote_at].trim_end();
        let kind = string_arg_kind(buf, pos.line, head)?;
        let plain = |list: &[String], detail: &str| -> Vec<(String, String)> {
            list.iter()
                .map(|n| (n.clone(), detail.to_string()))
                .collect()
        };
        let (list, kind_char) = match kind {
            ArgKind::Key => (
                KEY_NAMES
                    .iter()
                    .map(|k| ((*k).to_string(), "key".to_string()))
                    .collect(),
                super::CompletionKind::Key,
            ),
            ArgKind::EntityName => (
                plain(&names.entities, "entity"),
                super::CompletionKind::Entity,
            ),
            ArgKind::Attribute => (
                plain(&names.attributes, "attribute"),
                super::CompletionKind::Property,
            ),
            ArgKind::StringKey => (names.strings.clone(), super::CompletionKind::Text),
            ArgKind::Screen => (
                names
                    .screens
                    .iter()
                    .map(|s| (s.name.clone(), "UI document".to_string()))
                    .collect(),
                super::CompletionKind::Text,
            ),
            ArgKind::Widget | ArgKind::Animation => {
                let receiver = call_receiver(head).unwrap_or_default();
                let which = screen_of(buf, pos.line, &receiver);
                let mut list = Vec::new();
                for s in &names.screens {
                    if which.as_ref().is_some_and(|w| *w != s.name) {
                        continue;
                    }
                    let tag = |what: &str| {
                        if which.is_some() {
                            what.to_string()
                        } else {
                            format!("{what} · {}", s.name)
                        }
                    };
                    if kind == ArgKind::Widget {
                        list.extend(s.widgets.iter().map(|(n, k)| (n.clone(), tag(k))));
                    } else {
                        list.extend(s.animations.iter().map(|a| (a.clone(), tag("animation"))));
                    }
                }
                (list, super::CompletionKind::Property)
            }
        };
        return Some(
            list.into_iter()
                .map(|(n, detail)| CompletionItem {
                    label: n.clone(),
                    detail,
                    insert: n,
                    kind: kind_char,
                })
                .collect(),
        );
    }

    // `expr.partial`
    let trimmed = before.trim_end_matches(|c: char| c.is_alphanumeric() || c == '_');
    let receiver = trimmed.strip_suffix('.')?;
    let chain = parse_chain(receiver)?;
    let ty = resolve(buf, pos.line, &chain, 0)?;
    Some(
        ty.members()
            .iter()
            .map(|m| CompletionItem {
                label: m.name.to_string(),
                detail: m.sig.to_string(),
                insert: m.name.to_string(),
                kind: if m.method {
                    super::CompletionKind::Method
                } else {
                    super::CompletionKind::Property
                },
            })
            .collect(),
    )
}

/// Hover text for the API name under `pos`.
#[must_use]
pub fn hover(buf: &Buffer, pos: Pos) -> Option<String> {
    let line = buf.line(pos.line);
    let chars: Vec<char> = line.chars().collect();
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    if !chars.get(pos.col).copied().is_some_and(is_ident) {
        return None;
    }
    let mut end = pos.col;
    while end < chars.len() && is_ident(chars[end]) {
        end += 1;
    }
    let upto: String = chars[..end].iter().collect();
    let chain = parse_chain(&upto)?;
    if chain.len() == 1 {
        let ty = resolve(buf, pos.line, &chain, 0)?;
        let Seg::Name(n) = &chain[0] else { return None };
        return Some(format!("{n}: {}\n{}", ty.name(), ty.doc()));
    }
    let (last, head) = chain.split_last()?;
    let Seg::Attr(name) = last else { return None };
    let ty = resolve(buf, pos.line, head, 0)?;
    let m = ty.members().iter().find(|m| m.name == name)?;
    let sep = if m.method { "" } else { ": " };
    Some(format!("{}.{}{sep}{}\n{}", ty.name(), m.name, m.sig, m.doc))
}

/// Where `before` ends: inside a string (the opening quote's byte index)
/// and / or inside a comment.
fn scan_line(before: &str) -> (Option<usize>, bool) {
    let mut open: Option<(usize, char)> = None;
    let mut escaped = false;
    for (i, c) in before.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match (open, c) {
            (Some(_), '\\') => escaped = true,
            (Some((_, q)), c) if c == q => open = None,
            (None, '"' | '\'') => open = Some((i, c)),
            (None, '#') => return (None, true),
            _ => {}
        }
    }
    (open.map(|(i, _)| i), false)
}

/// What the string being typed after `head` names (`head` ends with the
/// opening `(` / `[`, possibly followed by earlier arguments).
fn string_arg_kind(buf: &Buffer, line: usize, head: &str) -> Option<ArgKind> {
    // Find the unmatched opener.
    let bytes = head.as_bytes();
    let mut depth = 0i32;
    let mut at = None;
    for i in (0..bytes.len()).rev() {
        match bytes[i] {
            b')' | b']' => depth += 1,
            b'(' | b'[' if depth > 0 => depth -= 1,
            b'(' | b'[' => {
                at = Some(i);
                break;
            }
            _ => {}
        }
    }
    let at = at?;
    let opener = bytes[at];
    let chain = parse_chain(head[..at].trim_end())?;
    if opener == b'[' {
        return resolve(buf, line, &chain, 0)?.index_arg();
    }
    let (last, recv) = chain.split_last()?;
    let Seg::Attr(name) = last else { return None };
    let ty = resolve(buf, line, recv, 0)?;
    ty.members().iter().find(|m| m.name == name)?.arg
}

/// What a call is made on: `ctx.ui.screen("hud")` for
/// `ctx.ui.screen("hud").set(` (the text up to the unmatched opener,
/// without its last `.member`).
fn call_receiver(head: &str) -> Option<String> {
    let bytes = head.as_bytes();
    let mut depth = 0i32;
    let mut at = None;
    for i in (0..bytes.len()).rev() {
        match bytes[i] {
            b')' | b']' => depth += 1,
            b'(' | b'[' if depth > 0 => depth -= 1,
            b'(' | b'[' => {
                at = Some(i);
                break;
            }
            _ => {}
        }
    }
    let callee = head[..at?].trim_end();
    let dot = callee.rfind('.')?;
    // The receiver starts after whatever came before the expression.
    let recv = &callee[..dot];
    let start = recv
        .char_indices()
        .rev()
        .scan(0i32, |depth, (i, c)| {
            match c {
                ')' | ']' => *depth += 1,
                '(' | '[' => *depth -= 1,
                _ => {}
            }
            Some((i, c, *depth))
        })
        .find(|&(_, c, d)| d < 0 || (d == 0 && (c.is_whitespace() || c == '=' || c == ',')))
        .map_or(0, |(i, c, _)| i + c.len_utf8());
    Some(recv[start..].to_string())
}

/// Parses the dotted expression at the end of `text` (identifiers, `.attr`,
/// `[...]`, `(...)`), e.g. `x = ctx.scene["a"].transform` →
/// `[ctx, scene, [], transform]`.
fn parse_chain(text: &str) -> Option<Vec<Seg>> {
    let chars: Vec<char> = text.chars().collect();
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    let mut i = chars.len();
    let mut segs = Vec::new();
    loop {
        // A trailing call / index.
        while i > 0 && matches!(chars[i - 1], ')' | ']') {
            let close = chars[i - 1];
            let open = if close == ')' { '(' } else { '[' };
            let mut depth = 0;
            let mut j = i;
            loop {
                if j == 0 {
                    return None;
                }
                j -= 1;
                if chars[j] == close {
                    depth += 1;
                } else if chars[j] == open {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            segs.push(if close == ')' { Seg::Call } else { Seg::Index });
            i = j;
        }
        let end = i;
        while i > 0 && is_ident(chars[i - 1]) {
            i -= 1;
        }
        if i == end {
            return None;
        }
        let name: String = chars[i..end].iter().collect();
        if name.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        if i > 0 && chars[i - 1] == '.' {
            segs.push(Seg::Attr(name));
            i -= 1;
        } else {
            segs.push(Seg::Name(name));
            break;
        }
    }
    segs.reverse();
    Some(segs)
}

/// The type of `chain` at `line` (hook parameters, then local assignments).
fn resolve(buf: &Buffer, line: usize, chain: &[Seg], depth: u8) -> Option<Ty> {
    let (Seg::Name(root), rest) = chain.split_first()? else {
        return None;
    };
    let mut ty = root_type(buf, line, root, depth)?;
    for seg in rest {
        ty = match seg {
            Seg::Attr(name) => ty.members().iter().find(|m| m.name == name)?.ty?,
            Seg::Index => ty.index()?,
            // A method's `ty` is already its return type.
            Seg::Call => ty,
            Seg::Name(_) => return None,
        };
    }
    Some(ty)
}

/// The type of a bare name at `line`.
fn root_type(buf: &Buffer, line: usize, name: &str, depth: u8) -> Option<Ty> {
    if depth > 4 {
        return None;
    }
    let (def_line, params, fn_name) = enclosing_def(buf, line)?;
    // Local assignments / loops between the def and `line`, last one wins.
    for l in (def_line + 1..=line).rev() {
        let text = buf.line(l);
        let t = text.trim();
        if let Some(rest) = t.strip_prefix("for ") {
            if let Some((var, iter)) = rest.split_once(" in ") {
                if var.trim() == name {
                    let iter = iter.trim_end_matches(':').trim();
                    let chain = parse_chain(iter)?;
                    return resolve(buf, l, &chain, depth + 1)?.iter_item();
                }
            }
        }
        if l == line {
            continue;
        }
        if let Some((lhs, rhs)) = t.split_once('=') {
            let lhs = lhs.trim();
            let op = rhs.starts_with('=') || lhs.ends_with(['!', '<', '>', '+', '-', '*', '/']);
            if lhs == name && !op {
                let rhs = rhs.split('#').next().unwrap_or("").trim();
                let rhs = rhs.strip_suffix(" or None").unwrap_or(rhs);
                return resolve(buf, l, &parse_chain(rhs)?, depth + 1);
            }
        }
    }
    let idx = params.iter().position(|p| p == name)?;
    let hook = matches!(
        fn_name.as_str(),
        "start"
            | "update"
            | "on_start"
            | "on_update"
            | "stop"
            | "on_stop"
            | "fixed_update"
            | "late_update"
    );
    match name {
        "ctx" | "context" => return Some(Ty::Context),
        "entity" => return Some(Ty::Entity),
        _ => {}
    }
    if (hook || params.get(1).is_some_and(|p| p == "ctx")) && params.len() >= 2 {
        return match idx {
            0 => Some(Ty::Entity),
            1 => Some(Ty::Context),
            _ => None,
        };
    }
    None
}

/// The nearest enclosing `def` above `line`: its line, parameter names and
/// function name.
fn enclosing_def(buf: &Buffer, line: usize) -> Option<(usize, Vec<String>, String)> {
    let cur_indent = indent_width(buf, line);
    for l in (0..=line).rev() {
        let text = buf.line(l);
        let t = text.trim_start();
        let indent = text.len() - t.len();
        let Some(rest) = t
            .strip_prefix("def ")
            .or_else(|| t.strip_prefix("async def "))
        else {
            continue;
        };
        if l != line && indent >= cur_indent && !text.trim().is_empty() {
            continue;
        }
        let (fname, rest) = rest.split_once('(')?;
        let params_text = rest.split(')').next().unwrap_or("");
        let params = params_text
            .split(',')
            .map(|p| {
                p.split([':', '='])
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_start_matches('*')
                    .to_string()
            })
            .filter(|p| !p.is_empty() && p != "self")
            .collect();
        return Some((l, params, fname.trim().to_string()));
    }
    None
}

/// Indentation of `line`, or of the next non-blank line when it's blank.
fn indent_width(buf: &Buffer, line: usize) -> usize {
    (line..buf.line_count())
        .map(|l| buf.line(l))
        .find(|t| !t.trim().is_empty())
        .map_or(usize::MAX, |t| t.len() - t.trim_start().len())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &str = "SPEED = 5.0\n\ndef update(entity, ctx):\n    player = ctx.scene[\"Player\"]\n    hero = ctx.scene.find(\"Hero\")\n    for e in ctx.scene:\n        e.\n    x = 1\n";

    fn labels(items: &[CompletionItem]) -> Vec<&str> {
        items.iter().map(|i| i.label.as_str()).collect()
    }

    fn at(src: &str, line: usize, extra: &str) -> (Buffer, Pos) {
        let mut text: Vec<String> = src.lines().map(str::to_string).collect();
        text[line].push_str(extra);
        let col = text[line].chars().count();
        (Buffer::from_text(&text.join("\n")), Pos::new(line, col))
    }

    #[test]
    fn completes_ctx_members_without_imports() {
        let names = SceneNames::default();
        let (b, p) = at(SCRIPT, 7, "  # ctx.");
        assert!(complete(&b, p, &names).is_none(), "comments aren't code");
        for (expr, expect) in [
            ("ctx.", "input"),
            ("ctx.input.", "pressed"),
            ("ctx.time.", "delta"),
            ("entity.", "transform"),
            ("entity.transform.", "position"),
            ("entity.attributes.", "get"),
            ("player.", "character_velocity"),
            ("hero.", "name"),
            ("ctx.scene[\"x\"].transform.", "rotation_euler"),
            ("ctx.scene.fi", "find"),
            ("ctx.ui.", "button"),
            ("ctx.ui.sl", "slider"),
            ("ctx.hud.", "text"),
            ("ctx.ui.theme.", "font"),
            ("ctx.ui.", "column"),
            ("ctx.ui.screens.", "show"),
            ("ctx.input.", "mouse_over_ui"),
            ("entity.", "joint"),
            ("entity.", "zone_force"),
            ("entity.motor.", "jump"),
            ("entity.", "vehicle"),
            ("ctx.steam.", "unlock"),
            ("ctx.steam.", "open_overlay"),
            ("ctx.input.", "prompt"),
            ("ctx.input.", "controller"),
        ] {
            let (b, p) = at(SCRIPT, 7, &format!("; {expr}"));
            let items = complete(&b, p, &names).unwrap_or_else(|| panic!("{expr}: no items"));
            assert!(
                labels(&items).contains(&expect),
                "{expr}: {:?}",
                labels(&items)
            );
        }
        // A loop variable over the scene is an Entity.
        let b = Buffer::from_text(SCRIPT);
        let items = complete(&b, Pos::new(6, 10), &names).unwrap();
        assert!(labels(&items).contains(&"transform"));
        // Unknown names fall through to the language server.
        let (b, p) = at(SCRIPT, 7, "; SPEED.");
        assert!(complete(&b, p, &names).is_none());
    }

    #[test]
    fn completes_string_arguments() {
        let names = SceneNames {
            entities: vec!["Player".into(), "Crate 1".into()],
            attributes: vec!["health".into()],
            strings: vec![("menu.play".into(), "Play".into())],
            screens: Vec::new(),
        };
        let (b, p) = at(SCRIPT, 7, "; ctx.input.pressed(\"sp");
        assert!(labels(&complete(&b, p, &names).unwrap()).contains(&"space"));
        let (b, p) = at(SCRIPT, 7, "; ctx.input.axis(\"a\", \"");
        assert!(labels(&complete(&b, p, &names).unwrap()).contains(&"d"));
        let (b, p) = at(SCRIPT, 7, "; ctx.scene[\"");
        assert_eq!(
            labels(&complete(&b, p, &names).unwrap()),
            vec!["Player", "Crate 1"]
        );
        let (b, p) = at(SCRIPT, 7, "; entity.attributes[\"h");
        assert_eq!(labels(&complete(&b, p, &names).unwrap()), vec!["health"]);
        let (b, p) = at(SCRIPT, 7, "; entity.attributes.get('");
        assert_eq!(labels(&complete(&b, p, &names).unwrap()), vec!["health"]);
        let (b, p) = at(SCRIPT, 7, "; print(\"he");
        assert!(complete(&b, p, &names).is_none());
        // String-table keys, with their text as the detail.
        let (b, p) = at(SCRIPT, 7, "; ctx.tr(\"me");
        let items = complete(&b, p, &names).unwrap();
        assert_eq!(labels(&items), vec!["menu.play"]);
        assert_eq!(items[0].detail, "Play");
        let (b, p) = at(SCRIPT, 7, "; ctx.tr.");
        assert!(labels(&complete(&b, p, &names).unwrap()).contains(&"languages"));
    }

    #[test]
    fn ui_screen_completes_its_document_methods() {
        let src = "def update(entity, ctx):\n    hud = ctx.ui.screen(\"hud\")\n    hud.\n    ctx.ui.screen(\"menu\").cl\n";
        let b = Buffer::from_text(src);
        let names = SceneNames::default();
        let items = complete(&b, Pos::new(2, 8), &names).unwrap();
        let got = labels(&items);
        for m in [
            "set",
            "get",
            "clicked",
            "changed",
            "set_visible",
            "set_enabled",
            "widgets",
        ] {
            assert!(got.contains(&m), "{m} missing from {got:?}");
        }
        let items = complete(&b, Pos::new(3, 29), &names).unwrap();
        let got = labels(&items);
        assert!(got.contains(&"clicked"), "{got:?}");
    }

    #[test]
    fn ui_documents_complete_screens_widgets_and_animations() {
        let names = SceneNames {
            screens: vec![
                ScreenNames {
                    name: "hud".into(),
                    widgets: vec![
                        ("score".into(), "label".into()),
                        ("dial".into(), "custom".into()),
                    ],
                    animations: vec!["intro".into()],
                },
                ScreenNames {
                    name: "menu".into(),
                    widgets: vec![("play".into(), "button".into())],
                    animations: vec!["fade".into()],
                },
            ],
            ..SceneNames::default()
        };
        let src = "def update(entity, ctx):\n    hud = ctx.ui.screen(\"hud\")\n    x\n";
        let with = |line: &str| {
            let text = src.replace("    x\n", &format!("    {line}\n"));
            let b = Buffer::from_text(&text);
            let p = Pos::new(2, 4 + line.chars().count());
            complete(&b, p, &names).map(|items| {
                items
                    .into_iter()
                    .map(|i| (i.label, i.detail))
                    .collect::<Vec<_>>()
            })
        };
        let labels = |line: &str| -> Vec<String> {
            with(line)
                .unwrap_or_default()
                .into_iter()
                .map(|(l, _)| l)
                .collect()
        };
        assert_eq!(labels("ctx.ui.screen(\""), ["hud", "menu"]);
        assert_eq!(labels("ctx.ui.screens.show('"), ["hud", "menu"]);
        // The screen comes from the call…
        assert_eq!(labels("ctx.ui.screen(\"menu\").clicked(\""), ["play"]);
        // …or from a name given it above.
        assert_eq!(labels("hud.set(\""), ["score", "dial"]);
        assert_eq!(with("hud.set(\"").unwrap()[0].1, "label");
        assert_eq!(labels("hud.on_draw(\""), ["score", "dial"]);
        assert_eq!(labels("hud.play(\""), ["intro"]);
        assert_eq!(labels("if ctx.ui.screen('menu').playing(\""), ["fade"]);
        // Unknown screens: everything, saying where it's from.
        let all = with("ctx.ui.screen(name).set(\"").unwrap();
        assert!(
            all.iter().any(|(l, d)| l == "play" && d == "button · menu"),
            "{all:?}"
        );
        // New HUD and canvas members.
        let b = Buffer::from_text("def update(entity, ctx):\n    ctx.hud.\n    ctx.ui.\n");
        let hud = complete(&b, Pos::new(1, 12), &names).unwrap();
        for m in ["circle", "arc", "polygon", "rounded_rect", "clip", "line"] {
            assert!(hud.iter().any(|i| i.label == m), "{m}");
        }
        let ui = complete(&b, Pos::new(2, 11), &names).unwrap();
        assert!(ui.iter().any(|i| i.label == "canvas"));
    }

    #[test]
    fn call_receivers_are_the_expression_before_the_method() {
        assert_eq!(
            call_receiver("ctx.ui.screen(\"hud\").set(").as_deref(),
            Some("ctx.ui.screen(\"hud\")")
        );
        assert_eq!(call_receiver("x = hud.set(").as_deref(), Some("hud"));
        assert_eq!(call_receiver("print(a.b.get(").as_deref(), Some("a.b"));
        assert_eq!(call_receiver("foo(").as_deref(), None);
    }

    #[test]
    fn hovers_api_members() {
        let b = Buffer::from_text(
            "def update(entity, ctx):\n    if ctx.input.pressed(\"w\"):\n        pass\n",
        );
        let h = hover(&b, Pos::new(1, 18)).unwrap();
        assert!(h.starts_with("Input.pressed(key: str) -> bool"), "{h}");
        let h = hover(&b, Pos::new(1, 8)).unwrap();
        assert!(h.starts_with("ctx: Context"), "{h}");
        assert!(hover(&b, Pos::new(2, 9)).is_none());
    }
}
