//! The window: winit events in, a CPU-drawn frame out through the
//! engine's wgpu surface (as Oberon does), and requests to the OS.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use automata_renderer::{GraphicsQuality, Renderer};
use oberon::canvas::Canvas;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorIcon, Window, WindowId};

use crate::app::App;
use crate::input::{Input, Key};
use crate::model::Request;

/// Runs the app on the project at `root` until its window closes.
pub fn run(root: &Path) -> Result<(), String> {
    let event_loop = EventLoop::new().map_err(|e| format!("can't open a window: {e}"))?;
    let interface = crate::prefs::load().interface_size;
    let mut app = App::open(root);
    app.m.ui_scale = interface;
    let mut shell = Shell {
        app,
        saved_ui_scale: interface,
        window: None,
        renderer: None,
        canvas: None,
        input: Input::default(),
        last_frame: Instant::now(),
        last_press: None,
        fatal: None,
        dirty: true,
    };
    event_loop.run_app(&mut shell).map_err(|e| e.to_string())?;
    match shell.fatal {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Draws one frame of the app on `root` at `size` into a PNG (tests,
/// documentation, and checking an install without a display).
pub fn screenshot(root: &Path, out: &Path, size: (u32, u32)) -> Result<(), String> {
    let mut app = App::open(root);
    let mut canvas = Canvas::new(size.0, size.1);
    let input = Input::default();
    // Two frames: the first lays out panels the second draws against.
    app.frame(&mut canvas, &input, 0.0);
    app.frame(&mut canvas, &input, 0.0);
    // The model must not save anything just for being looked at.
    let rgba = unpremultiply(canvas.pixels());
    image::save_buffer(out, &rgba, size.0, size.1, image::ColorType::Rgba8)
        .map_err(|e| format!("can't write {}: {e}", out.display()))
}

/// Logical to physical pixels for a screen scale and an interface size,
/// within what the canvas draws at.
fn canvas_scale(screen: f64, interface: f32) -> f32 {
    (screen as f32 * interface).clamp(0.5, 4.0)
}

/// tiny-skia's premultiplied pixels as straight RGBA.
fn unpremultiply(px: &[u8]) -> Vec<u8> {
    let mut out = px.to_vec();
    for p in out.chunks_exact_mut(4) {
        let a = u32::from(p[3]);
        if a > 0 && a < 255 {
            for c in &mut p[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    out
}

struct Shell {
    app: App,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    canvas: Option<Canvas>,
    input: Input,
    last_frame: Instant,
    /// The last left press: when and where (double clicks).
    last_press: Option<(Instant, (f32, f32))>,
    fatal: Option<String>,
    /// Something happened since the last frame.
    dirty: bool,
    /// The interface size last written to Studio's settings.
    saved_ui_scale: f32,
}

impl Shell {
    /// Logical to physical pixels: the screen's scale times the
    /// interface size (as far as the canvas goes).
    fn scale(&self) -> f32 {
        let screen = match &self.window {
            Some(w) => w.scale_factor(),
            None => 1.0,
        };
        canvas_scale(screen, self.app.m.ui_scale)
    }

    fn draw(&mut self, event_loop: &ActiveEventLoop) {
        let (Some(canvas), Some(window)) = (self.canvas.as_mut(), self.window.clone()) else {
            return;
        };
        let scale = canvas_scale(window.scale_factor(), self.app.m.ui_scale);
        if (canvas.scale() - scale).abs() > 1e-4 {
            canvas.set_scale(scale);
        }
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.25);
        self.last_frame = now;
        self.app.frame(canvas, &self.input, dt);
        self.input.end_frame();
        if (self.app.m.ui_scale - self.saved_ui_scale).abs() > 1e-4 {
            self.saved_ui_scale = self.app.m.ui_scale;
            crate::prefs::save(&crate::prefs::Prefs {
                interface_size: self.saved_ui_scale,
            });
            // Drawn at the new size from the next frame.
            window.request_redraw();
        }
        if let Some(r) = self.renderer.as_mut() {
            r.blit_rgba_to_surface(canvas.pixels(), canvas.size());
        }
        // Window title and cursor.
        let dirty = if self.app.m.ws.dirty() { " •" } else { "" };
        let page = &self.app.m.ws.pages[self.app.m.page].name;
        let project = self
            .app
            .m
            .ws
            .root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        window.set_title(&format!("{project} — {page}{dirty} — Oberon Studio"));
        window.set_cursor(cursor(&self.app, &self.input));
        for req in std::mem::take(&mut self.app.m.requests) {
            match req {
                Request::Quit => event_loop.exit(),
                Request::Spawn(args, dir) => {
                    if let Some((exe, rest)) = args.split_first() {
                        let started = std::process::Command::new(exe)
                            .args(rest)
                            .current_dir(&dir)
                            .spawn();
                        if let Err(e) = started {
                            self.app.m.say(format!("Couldn't start {exe}: {e}"));
                        }
                    }
                }
            }
        }
        self.dirty = false;
    }
}

/// The mouse cursor for what's going on.
fn cursor(app: &App, input: &Input) -> CursorIcon {
    use crate::app::Drag;
    match &app.drag {
        Some(Drag::Pan { .. }) => return CursorIcon::Grabbing,
        Some(Drag::Move(_) | Drag::Layer { .. } | Drag::Asset { .. }) => {
            return CursorIcon::Default
        }
        _ => {}
    }
    if !app.view.contains(input.mouse) {
        return CursorIcon::Default;
    }
    if input.space || app.m.tool == crate::model::Tool::Hand {
        return CursorIcon::Grab;
    }
    match app.m.tool {
        crate::model::Tool::Text => CursorIcon::Text,
        crate::model::Tool::Move => CursorIcon::Default,
        _ => CursorIcon::Crosshair,
    }
}

/// A key winit reports as one Studio reacts to.
fn key_of(code: KeyCode) -> Option<Key> {
    Some(match code {
        KeyCode::Enter | KeyCode::NumpadEnter => Key::Enter,
        KeyCode::Escape => Key::Escape,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Delete => Key::Delete,
        KeyCode::Tab => Key::Tab,
        KeyCode::ArrowLeft => Key::Left,
        KeyCode::ArrowRight => Key::Right,
        KeyCode::ArrowUp => Key::Up,
        KeyCode::ArrowDown => Key::Down,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::Space => Key::Space,
        KeyCode::F2 => Key::F2,
        KeyCode::Digit0 | KeyCode::Numpad0 => Key::Char('0'),
        KeyCode::Digit1 | KeyCode::Numpad1 => Key::Char('1'),
        KeyCode::Digit2 | KeyCode::Numpad2 => Key::Char('2'),
        KeyCode::Digit3 => Key::Char('3'),
        KeyCode::Digit4 => Key::Char('4'),
        KeyCode::Digit5 => Key::Char('5'),
        KeyCode::Digit6 => Key::Char('6'),
        KeyCode::Digit7 => Key::Char('7'),
        KeyCode::Digit8 => Key::Char('8'),
        KeyCode::Digit9 => Key::Char('9'),
        KeyCode::Equal | KeyCode::NumpadAdd => Key::Char('='),
        KeyCode::Minus | KeyCode::NumpadSubtract => Key::Char('-'),
        KeyCode::Period => Key::Char('.'),
        KeyCode::Comma => Key::Char(','),
        KeyCode::BracketLeft => Key::Char('['),
        KeyCode::BracketRight => Key::Char(']'),
        KeyCode::Backslash => Key::Char('\\'),
        c => {
            let name = format!("{c:?}");
            let letter = name.strip_prefix("Key")?;
            let ch = letter.chars().next()?;
            if letter.len() != 1 || !ch.is_ascii_alphabetic() {
                return None;
            }
            Key::Char(ch.to_ascii_lowercase())
        }
    })
}

impl ApplicationHandler for Shell {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Oberon Studio")
            .with_inner_size(LogicalSize::new(1440.0, 900.0))
            .with_min_inner_size(LogicalSize::new(900.0, 560.0));
        let made = (|| -> Result<(Arc<Window>, Renderer), String> {
            let window = Arc::new(
                event_loop
                    .create_window(attrs)
                    .map_err(|e| format!("create window: {e}"))?,
            );
            let size = window.inner_size();
            let renderer = pollster::block_on(Renderer::new(
                window.clone(),
                (size.width.max(1), size.height.max(1)),
                true,
                GraphicsQuality::default(),
            ))
            .map_err(|e| format!("create renderer: {e}"))?;
            Ok((window, renderer))
        })();
        match made {
            Ok((window, renderer)) => {
                let size = window.inner_size();
                let mut canvas = Canvas::new(size.width.max(1), size.height.max(1));
                canvas.set_scale(canvas_scale(window.scale_factor(), self.app.m.ui_scale));
                canvas.use_system_fonts();
                self.canvas = Some(canvas);
                self.renderer = Some(renderer);
                window.request_redraw();
                self.window = Some(window);
            }
            Err(e) => {
                self.fatal = Some(e);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let scale = self.scale().max(0.1);
        match event {
            WindowEvent::CloseRequested => {
                self.app.m.save();
                event_loop.exit();
                return;
            }
            WindowEvent::Resized(size) => {
                if let Some(c) = self.canvas.as_mut() {
                    c.resize(size.width.max(1), size.height.max(1));
                }
                if let Some(r) = self.renderer.as_mut() {
                    r.resize(size.width.max(1), size.height.max(1));
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let scale = canvas_scale(scale_factor, self.app.m.ui_scale);
                if let Some(c) = self.canvas.as_mut() {
                    c.set_scale(scale);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.input.mouse = (position.x as f32 / scale, position.y as f32 / scale);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let i = match button {
                    MouseButton::Left => 0,
                    MouseButton::Right => 1,
                    MouseButton::Middle => 2,
                    _ => return,
                };
                let down = state == ElementState::Pressed;
                self.input.down[i] = down;
                if down {
                    self.input.pressed[i] = true;
                    if i == 0 {
                        let now = Instant::now();
                        let m = self.input.mouse;
                        self.input.double = self.last_press.is_some_and(|(t, p)| {
                            now.duration_since(t) < Duration::from_millis(450)
                                && (p.0 - m.0).abs() < 5.0
                                && (p.1 - m.1).abs() < 5.0
                        });
                        self.last_press = if self.input.double {
                            None
                        } else {
                            Some((now, m))
                        };
                    }
                } else {
                    self.input.released[i] = true;
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x * 40.0, y * 40.0),
                    MouseScrollDelta::PixelDelta(p) => (p.x as f32 / scale, p.y as f32 / scale),
                };
                self.input.scroll.0 += x;
                self.input.scroll.1 += y;
            }
            WindowEvent::PinchGesture { delta, .. } => {
                self.input.pinch += delta as f32;
            }
            WindowEvent::ModifiersChanged(mods) => {
                let s = mods.state();
                self.input.mods.ctrl =
                    s.control_key() || (cfg!(target_os = "macos") && s.super_key());
                self.input.mods.shift = s.shift_key();
                self.input.mods.alt = s.alt_key();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    if code == KeyCode::Space {
                        self.input.space =
                            event.state == ElementState::Pressed && !self.app.w.typing();
                    }
                    if event.state == ElementState::Pressed {
                        if let Some(k) = key_of(code) {
                            self.input.keys.push(k);
                        }
                    }
                }
                if event.state == ElementState::Pressed && !self.input.mods.ctrl {
                    if let Some(t) = &event.text {
                        self.input.text.push_str(t);
                    }
                }
            }
            WindowEvent::Focused(false) => {
                // Keys let go while away would stay "held".
                self.input.space = false;
                self.input.mods = crate::input::Mods::default();
                self.input.down = [false; 3];
            }
            WindowEvent::RedrawRequested => {
                self.draw(event_loop);
                return;
            }
            _ => {}
        }
        self.dirty = true;
        // The redraw is asked for in `about_to_wait`, once per frame at
        // most: an event storm (a mouse moving over the canvas) shouldn't
        // paint more often than the screen can show.
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // Idle: a few frames a second keep autosave, reloading and
        // messages going; anything happening redraws at once.
        let busy = self.app.drag.is_some()
            || self.app.m.toast.is_some()
            || self.input.down.iter().any(|d| *d);
        let interval = if busy || self.dirty {
            Duration::from_millis(16)
        } else {
            Duration::from_millis(200)
        };
        let next = self.last_frame + interval;
        if Instant::now() >= next {
            if let Some(w) = &self.window {
                w.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + interval));
        } else {
            event_loop.set_control_flow(ControlFlow::WaitUntil(next));
        }
    }
}
