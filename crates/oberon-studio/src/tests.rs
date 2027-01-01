//! Studio driven like a user would: synthetic mouse and keys through
//! whole frames, checking the files the game reads.

use std::path::{Path, PathBuf};

use oberon::canvas::Canvas;
use oberon::uidoc::{NodeKind, UiDoc};

use crate::app::App;
use crate::canvas::{to_screen, to_world};
use crate::input::{Input, Key};
use crate::model::{Sel, Tool};

/// A fresh project folder with `ui/` holding `docs` (file name, JSON).
fn project(tag: &str, docs: &[(&str, &str)]) -> PathBuf {
    let root =
        std::env::temp_dir().join(format!("oberon-studio-test-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("ui")).unwrap();
    std::fs::write(root.join("level.ron"), "()").unwrap();
    for (name, text) in docs {
        std::fs::write(root.join("ui").join(name), text).unwrap();
    }
    root
}

const MENU: &str = r#"{"format": "automata-ui", "version": 1, "design_size": [1280, 720],
 "nodes": [{"kind": "column", "name": "menu", "anchor": "center", "gap": 10,
   "children": [{"kind": "button", "name": "play", "text": "Play"},
                {"kind": "button", "name": "quit", "text": "Quit"}]}]}"#;

struct Rig {
    app: App,
    canvas: Canvas,
    input: Input,
}

impl Rig {
    fn new(root: &Path) -> Self {
        let mut r = Self {
            app: App::open(root),
            canvas: Canvas::new(1440, 900),
            input: Input::default(),
        };
        r.frame();
        r
    }

    fn frame(&mut self) {
        self.app.frame(&mut self.canvas, &self.input, 1.0 / 60.0);
        self.input.end_frame();
    }

    fn move_to(&mut self, p: (f32, f32)) {
        self.input.mouse = p;
        self.frame();
    }

    fn press(&mut self, p: (f32, f32)) {
        self.input.mouse = p;
        self.input.down[0] = true;
        self.input.pressed[0] = true;
        self.frame();
    }

    fn release(&mut self, p: (f32, f32)) {
        self.input.mouse = p;
        self.input.down[0] = false;
        self.input.released[0] = true;
        self.frame();
    }

    fn click(&mut self, p: (f32, f32)) {
        self.press(p);
        self.release(p);
    }

    fn drag(&mut self, a: (f32, f32), b: (f32, f32)) {
        self.press(a);
        for k in 1..=4 {
            let t = k as f32 / 4.0;
            self.move_to((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
        }
        self.release(b);
    }

    fn key(&mut self, k: Key) {
        self.input.keys.push(k);
        self.frame();
    }

    fn ctrl(&mut self, k: Key) {
        self.input.mods.ctrl = true;
        self.key(k);
        self.input.mods.ctrl = false;
    }

    fn typed(&mut self, t: &str) {
        self.input.text.push_str(t);
        self.frame();
    }

    /// A world point on screen.
    fn at(&self, w: (f32, f32)) -> (f32, f32) {
        to_screen(self.app.m.cam(), self.app.view, w)
    }

    /// The document called `name` on the current page.
    fn doc(&self, name: &str) -> (usize, UiDoc) {
        let (i, e) = self
            .app
            .m
            .docs()
            .iter()
            .enumerate()
            .find(|(_, e)| e.title() == name)
            .expect("no such screen");
        (i, e.doc.clone())
    }

    /// Lets autosave run.
    fn settle(&mut self) {
        for _ in 0..50 {
            self.frame();
        }
    }
}

fn read(root: &Path, file: &str) -> UiDoc {
    UiDoc::load(&root.join("ui").join(file)).unwrap()
}

#[test]
fn it_opens_a_project_and_shows_every_screen_as_a_frame() {
    let root = project("open", &[("menu.ui.json", MENU)]);
    let rig = Rig::new(&root);
    let (i, doc) = rig.doc("menu");
    assert_eq!(doc.design_size, (1280.0, 720.0));
    // Zoomed to fit: the frame is on screen.
    let e = &rig.app.m.docs()[i];
    let [x, y, w, h] = e.frame();
    let a = rig.at((x, y));
    let b = rig.at((x + w, y + h));
    assert!(
        rig.app.view.contains(a) && rig.app.view.contains(b),
        "{a:?} {b:?} in {:?}",
        rig.app.view
    );
    // Being looked at changes nothing on disk.
    assert!(!rig.app.m.ws.dirty());
}

#[test]
fn drawing_a_rectangle_in_a_frame_saves_it_into_that_screen() {
    let root = project("rect", &[("menu.ui.json", MENU)]);
    let mut rig = Rig::new(&root);
    let (i, _) = rig.doc("menu");
    let [x, y, ..] = rig.app.m.docs()[i].frame();
    rig.key(Key::Char('r'));
    assert_eq!(rig.app.m.tool, Tool::Rect);
    let a = rig.at((x + 100.0, y + 100.0));
    let b = rig.at((x + 300.0, y + 200.0));
    rig.drag(a, b);
    assert_eq!(rig.app.m.tool, Tool::Move, "back to Move after drawing");
    let (_, doc) = rig.doc("menu");
    let rect = doc.nodes.last().unwrap();
    assert_eq!(rect.kind, NodeKind::Rect);
    let (w, h) = (rect.width.unwrap(), rect.height.unwrap());
    assert!(
        (w - 200.0).abs() <= 3.0 && (h - 100.0).abs() <= 3.0,
        "{w} × {h}"
    );
    assert!((rect.x - 100.0).abs() <= 3.0 && (rect.y - 100.0).abs() <= 3.0);
    rig.settle();
    let saved = read(&root, "menu.ui.json");
    assert_eq!(saved.nodes.len(), 2);
    // The game's existing widgets are untouched.
    assert_eq!(saved.nodes[0].children[0].name, "play");
    // Undo takes it away again (and saves that).
    rig.ctrl(Key::Char('z'));
    rig.settle();
    assert_eq!(read(&root, "menu.ui.json").nodes.len(), 1);
    rig.ctrl(Key::Char('z'));
    rig.ctrl(Key::Char('y'));
}

#[test]
fn a_frame_drawn_on_the_empty_canvas_is_a_new_screen_file() {
    let root = project("frame", &[("menu.ui.json", MENU)]);
    let mut rig = Rig::new(&root);
    let (i, _) = rig.doc("menu");
    let [x, y, w, h] = rig.app.m.docs()[i].frame();
    rig.key(Key::Char('f'));
    let a = rig.at((x, y + h + 200.0));
    let b = rig.at((x + w / 2.0, y + h + 200.0 + h / 2.0));
    rig.drag(a, b);
    rig.settle();
    let file = root.join("ui/frame.ui.json");
    assert!(file.is_file(), "a new screen file");
    let doc = UiDoc::load(&file).unwrap();
    assert!((doc.design_size.0 - w / 2.0).abs() < 4.0);
    // Its place on the canvas is kept for next time.
    assert!(crate::file::studio_pos(&doc).is_some());
}

#[test]
fn clicking_selects_the_top_layer_and_double_click_goes_deeper() {
    let root = project("select", &[("menu.ui.json", MENU)]);
    let mut rig = Rig::new(&root);
    let (i, _) = rig.doc("menu");
    let laid = rig.app.m.laid();
    let play = laid
        .iter()
        .find(|l| l.doc == i)
        .unwrap()
        .rect(&[0, 0])
        .unwrap();
    let p = rig.at((play[0] + play[2] / 2.0, play[1] + play[3] / 2.0));
    rig.click(p);
    assert_eq!(
        rig.app.m.sel,
        vec![Sel::node(i, vec![0])],
        "the column first"
    );
    rig.input.double = true;
    rig.click(p);
    rig.input.double = false;
    assert_eq!(
        rig.app.m.sel,
        vec![Sel::node(i, vec![0, 0])],
        "then the button"
    );
    // Now siblings are a click away.
    let quit = laid
        .iter()
        .find(|l| l.doc == i)
        .unwrap()
        .rect(&[0, 1])
        .unwrap();
    rig.click(rig.at((quit[0] + 4.0, quit[1] + 4.0)));
    assert_eq!(rig.app.m.sel, vec![Sel::node(i, vec![0, 1])]);
    // Escape goes back up.
    rig.key(Key::Escape);
    assert_eq!(rig.app.m.sel, vec![Sel::node(i, vec![0])]);
}

#[test]
fn moving_a_layer_keeps_its_anchor_and_snaps() {
    let root = project("move", &[("menu.ui.json", MENU)]);
    let mut rig = Rig::new(&root);
    let (i, _) = rig.doc("menu");
    let col = rig
        .app
        .m
        .laid()
        .iter()
        .find(|l| l.doc == i)
        .unwrap()
        .rect(&[0])
        .unwrap();
    let a = rig.at((col[0] + 5.0, col[1] + 5.0));
    let b = rig.at((col[0] + 5.0 - 300.0, col[1] + 5.0));
    rig.drag(a, b);
    let (_, doc) = rig.doc("menu");
    let n = &doc.nodes[0];
    // Moved off the middle across: anchored to the left now, still
    // centred down.
    assert_eq!(n.anchor, "left");
    let after = rig
        .app
        .m
        .laid()
        .iter()
        .find(|l| l.doc == i)
        .unwrap()
        .rect(&[0])
        .unwrap();
    assert!(
        (after[0] - (col[0] - 300.0)).abs() < 8.0,
        "{after:?} vs {col:?}"
    );
    assert!((after[1] - col[1]).abs() < 0.5);
}

#[test]
fn text_is_typed_on_the_canvas() {
    let root = project("text", &[("menu.ui.json", MENU)]);
    let mut rig = Rig::new(&root);
    let (i, _) = rig.doc("menu");
    let [x, y, ..] = rig.app.m.docs()[i].frame();
    rig.key(Key::Char('t'));
    rig.click(rig.at((x + 40.0, y + 40.0)));
    assert!(rig.app.m.canvas_text.is_some());
    rig.ctrl(Key::Char('a'));
    rig.typed("SCORE 0");
    rig.key(Key::Enter);
    assert!(rig.app.m.canvas_text.is_none());
    let (_, doc) = rig.doc("menu");
    let label = doc.nodes.last().unwrap();
    assert_eq!(label.kind, NodeKind::Label);
    assert_eq!(label.text, "SCORE 0");
}

#[test]
fn the_font_size_is_picked_typed_in_steps_or_the_themes() {
    let root = project("font-size", &[("menu.ui.json", MENU)]);
    let mut rig = Rig::new(&root);
    let (i, _) = rig.doc("menu");
    let play = Sel::node(i, vec![0, 0]);
    let size = |rig: &Rig| rig.app.m.node(&play).and_then(|n| n.size);
    rig.app.m.sel = vec![play.clone()];
    rig.frame();
    assert_eq!(size(&rig), None, "the theme's size to start with");
    // From the list beside the field.
    rig.app
        .act(crate::menu::Action::Choose("font-size".into(), "32".into()));
    assert_eq!(size(&rig), Some(32.0));
    // Ctrl+Shift+. and Ctrl+Shift+, step it, as in Figma.
    rig.input.mods.shift = true;
    rig.ctrl(Key::Char('.'));
    rig.ctrl(Key::Char('.'));
    rig.ctrl(Key::Char(','));
    rig.input.mods.shift = false;
    assert_eq!(size(&rig), Some(33.0));
    // Back to the theme's size, and a step from there starts at it.
    rig.app.act(crate::menu::Action::Choose(
        "font-size".into(),
        String::new(),
    ));
    assert_eq!(size(&rig), None);
    rig.app.act(crate::menu::Action::FontSizeBy(-1));
    assert_eq!(size(&rig), Some(19.0), "the theme's 20, one smaller");
    // A layout has no text: stepping leaves it alone.
    rig.app.m.sel = vec![Sel::node(i, vec![0])];
    rig.app.act(crate::menu::Action::FontSizeBy(4));
    assert_eq!(rig.app.m.node(&Sel::node(i, vec![0])).unwrap().size, None);
    rig.settle();
    let saved = read(&root, "menu.ui.json");
    assert_eq!(
        saved.nodes[0].children[0].size,
        Some(19.0),
        "the game reads it"
    );
    // The field and its list draw for the selected text.
    rig.app.m.sel = vec![play];
    rig.frame();
    rig.frame();
}

#[test]
fn the_interface_grows_and_shrinks_in_steps() {
    use crate::menu::{Action, Item};
    use crate::prefs::{clamp_size, step_size, INTERFACE_SIZES};
    let root = project("interface", &[("menu.ui.json", MENU)]);
    let mut rig = Rig::new(&root);
    assert!((rig.app.m.ui_scale - 1.0).abs() < 1e-6);
    rig.input.mods.alt = true;
    rig.ctrl(Key::Char('='));
    rig.ctrl(Key::Char('='));
    rig.input.mods.alt = false;
    assert!(
        (rig.app.m.ui_scale - 1.25).abs() < 1e-6,
        "{}",
        rig.app.m.ui_scale
    );
    assert!(rig
        .app
        .m
        .toast
        .as_ref()
        .is_some_and(|t| t.0.contains("125%")));
    // The main menu offers it, and the way back.
    let labels: Vec<String> = App::main_menu(&rig.app.m)
        .into_iter()
        .filter_map(|i| match i {
            Item::Cmd { label, enabled, .. } => Some(format!("{label}:{enabled}")),
            Item::Sep => None,
        })
        .collect();
    assert!(
        labels.iter().any(|l| l == "Bigger interface:true"),
        "{labels:?}"
    );
    assert!(
        labels
            .iter()
            .any(|l| l == "Interface at 100% (now 125%):true"),
        "{labels:?}"
    );
    rig.app.act(Action::InterfaceSize(0));
    assert!((rig.app.m.ui_scale - 1.0).abs() < 1e-6);
    rig.app.act(Action::InterfaceSize(-1));
    assert!((rig.app.m.ui_scale - 0.9).abs() < 1e-6);
    // The ends hold, and odd saved values come back in range.
    assert!((step_size(2.5, 1) - 2.5).abs() < 1e-6);
    assert!((step_size(0.75, -1) - 0.75).abs() < 1e-6);
    assert!(
        (step_size(1.2, 1) - 1.25).abs() < 1e-6,
        "from between two steps"
    );
    assert!((clamp_size(9.0) - INTERFACE_SIZES[INTERFACE_SIZES.len() - 1]).abs() < 1e-6);
    assert!((clamp_size(f32::NAN) - 1.0).abs() < 1e-6);
}

#[test]
fn group_auto_layout_and_components() {
    let root = project("group", &[("menu.ui.json", MENU)]);
    let mut rig = Rig::new(&root);
    let (i, _) = rig.doc("menu");
    rig.app.m.sel = vec![Sel::node(i, vec![0, 0]), Sel::node(i, vec![0, 1])];
    // Ctrl+G inside a column: a frame holding both.
    rig.ctrl(Key::Char('g'));
    let (_, doc) = rig.doc("menu");
    assert_eq!(doc.nodes[0].children.len(), 1);
    assert_eq!(doc.nodes[0].children[0].kind, NodeKind::Frame);
    assert_eq!(doc.nodes[0].children[0].children.len(), 2);
    // Shift+A: the frame becomes a column.
    rig.input.mods.shift = true;
    rig.key(Key::Char('a'));
    rig.input.mods.shift = false;
    let (_, doc) = rig.doc("menu");
    assert_eq!(doc.nodes[0].children[0].kind, NodeKind::Column);
    // A component from it, with an instance in its place.
    rig.input.mods.alt = true;
    rig.ctrl(Key::Char('k'));
    rig.input.mods.alt = false;
    let (_, doc) = rig.doc("menu");
    assert_eq!(doc.components.len(), 1);
    assert_eq!(doc.nodes[0].children[0].kind, NodeKind::Instance);
    // Detach turns it back into layers.
    rig.input.mods.alt = true;
    rig.ctrl(Key::Char('b'));
    rig.input.mods.alt = false;
    let (_, doc) = rig.doc("menu");
    assert_eq!(doc.nodes[0].children[0].kind, NodeKind::Column);
    rig.settle();
    // What's saved is a document the game reads.
    let saved = read(&root, "menu.ui.json");
    assert_eq!(saved.nodes[0].children[0].children[1].name, "quit");
}

#[test]
fn copy_paste_and_delete() {
    let root = project("copy", &[("menu.ui.json", MENU)]);
    let mut rig = Rig::new(&root);
    let (i, _) = rig.doc("menu");
    rig.app.m.sel = vec![Sel::node(i, vec![0])];
    let json = rig.app.m.copy_selected().unwrap();
    assert!(json.contains("\"play\""));
    rig.app.m.sel = vec![Sel::frame(i)];
    rig.app.m.paste(Some(&json), None);
    assert_eq!(rig.doc("menu").1.nodes.len(), 2);
    rig.key(Key::Delete);
    assert_eq!(rig.doc("menu").1.nodes.len(), 1);
    // Deleting a frame deletes its screen's file, once saved.
    rig.app.m.sel = vec![Sel::frame(i)];
    rig.key(Key::Delete);
    rig.settle();
    assert!(!root.join("ui/menu.ui.json").exists());
    assert!(
        root.join(".oberon/studio/trash/menu.ui.json").exists(),
        "kept aside"
    );
}

#[test]
fn files_changed_elsewhere_are_picked_up() {
    let root = project("reload", &[("menu.ui.json", MENU)]);
    let mut rig = Rig::new(&root);
    std::thread::sleep(std::time::Duration::from_millis(20));
    let text = MENU.replace("\"Play\"", "\"Start\"");
    std::fs::write(root.join("ui/menu.ui.json"), text).unwrap();
    // A second and a bit of frames.
    for _ in 0..70 {
        rig.frame();
    }
    let (_, doc) = rig.doc("menu");
    assert_eq!(doc.nodes[0].children[0].text, "Start");
}

#[test]
fn the_screenshot_mode_draws_without_a_window() {
    let root = project("shot", &[("menu.ui.json", MENU)]);
    let out = root.join("shot.png");
    crate::shell::screenshot(&root, &out, (800, 500)).unwrap();
    assert!(std::fs::metadata(&out).unwrap().len() > 1000);
    let _ = to_world;
}

/// Writes pictures of Studio in a few states to `$STUDIO_SHOTS`
/// (`cargo test -p oberon-studio visual_tour -- --ignored`).
#[test]
fn a_selection_that_no_longer_exists_is_dropped() {
    let root = project("stale", &[("menu.ui.json", MENU)]);
    let mut rig = Rig::new(&root);
    let (i, _) = rig.doc("menu");
    rig.app.m.sel = vec![Sel::node(i, vec![0, 1]), Sel::node(i, vec![0, 7, 3])];
    rig.frame();
    assert_eq!(rig.app.m.sel, vec![Sel::node(i, vec![0, 1])]);
}

#[test]
fn right_click_on_the_canvas_opens_the_context_menu() {
    let root = project("ctx", &[("menu.ui.json", MENU)]);
    let mut rig = Rig::new(&root);
    let p = (700.0, 300.0);
    rig.input.mouse = p;
    rig.input.down[1] = true;
    rig.input.pressed[1] = true;
    rig.frame();
    rig.input.down[1] = false;
    rig.input.released[1] = true;
    rig.frame();
    assert!(rig.app.m.popup.is_some(), "no context menu");
    rig.key(Key::Escape);
    assert!(rig.app.m.popup.is_none(), "Escape closes it");
}

#[test]
fn play_game_runs_the_project_and_open_in_oberon_opens_it() {
    use crate::menu::Action;
    use crate::model::Request;
    let root = project("play", &[("menu.ui.json", MENU)]);
    let mut rig = Rig::new(&root);
    rig.app.act(Action::PlayGame);
    rig.app.act(Action::OpenInOberon);
    let got: Vec<_> = rig.app.m.requests.clone();
    let [Request::Spawn(play, dir), Request::Spawn(open, _)] = got.as_slice() else {
        panic!("{got:?}");
    };
    assert!(play[0].ends_with(crate::model::oberon_exe().as_str()) || play[0].contains("oberon"));
    assert_eq!(
        &play[1..],
        ["run"],
        "oberon run plays the folder it runs in"
    );
    assert_eq!(dir, &rig.app.m.ws.root);
    assert_eq!(open[1], "open");
}

#[test]
#[ignore = "writes pictures for a person to look at"]
fn visual_tour() {
    let Some(dir) = std::env::var_os("STUDIO_SHOTS").map(PathBuf::from) else {
        return;
    };
    let src = std::env::var_os("STUDIO_PROJECT")
        .map(PathBuf::from)
        .expect("STUDIO_PROJECT");
    let mut rig = Rig::new(&src);
    let save = |rig: &Rig, name: &str| {
        let px = rig.canvas.pixels().to_vec();
        let (w, h) = rig.canvas.size();
        image::save_buffer(dir.join(name), &px, w, h, image::ColorType::Rgba8).unwrap();
    };
    let (i, _) = rig.doc("title");
    rig.app.m.sel = vec![Sel::frame(i)];
    rig.app.zoom_selection();
    rig.frame();
    save(&rig, "v2-1-frame.png");
    rig.app.m.sel = vec![Sel::node(i, vec![0])];
    rig.frame();
    save(&rig, "v2-2-node.png");
    rig.app.m.right_tab = crate::model::RightTab::Game;
    rig.app.m.sel = vec![Sel::node(i, vec![1, 2, 0])];
    assert!(rig.app.m.node(&rig.app.m.sel[0]).is_some());
    rig.frame();
    save(&rig, "v2-3-game.png");
    rig.app.m.right_tab = crate::model::RightTab::Design;
    let p = (700.0, 300.0);
    rig.input.mouse = p;
    rig.input.pressed[1] = true;
    rig.frame();
    rig.frame();
    save(&rig, "v2-4-menu.png");
    rig.key(Key::Escape);
    rig.app.m.left_tab = crate::model::LeftTab::Assets;
    rig.frame();
    save(&rig, "v2-5-assets.png");
}
