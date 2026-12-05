//! Modular snapping in the editor: the Snap Point Inspector section, the
//! snap point diamonds in the scene view, and snapping a dragged piece
//! (its snap points onto other pieces' points; with V held, its corners
//! onto other corners).

use automata_core::TransformData;
use automata_scene::SnapMatch;
use glam::Vec3;

use super::{CursorHint, EditTarget, PlayState, Rect, TextEdit, Ui};
use crate::canvas::Canvas;
use crate::doc::{Document, EntityEntry};
use crate::theme::{color, layout};
use crate::view::Projector;

/// How close (pixels) the cursor must be to a corner for vertex snapping.
pub const VERTEX_REACH: f32 = 24.0;

impl Ui {
    /// Snaps a move of piece `id` to `world`: its snap points onto
    /// compatible points within half a metre (unless Shift is held), or
    /// with V held, its nearest corner onto the corner under the cursor.
    /// Remembers the match so the scene view can show it.
    pub(super) fn snap_piece(
        &mut self,
        doc: &Document,
        id: u64,
        world: TransformData,
        proj: &Projector,
    ) -> TransformData {
        let raw = self.raw;
        let found = if raw.vertex_snap {
            let screen = |v: Vec3| proj.project(v);
            doc.snap_to_vertex(id, &world, (raw.x, raw.y), VERTEX_REACH, &screen)
        } else if raw.shift {
            None
        } else {
            doc.snap_to_points(id, &world)
        };
        self.snapped = found;
        let Some(m) = found else {
            return world;
        };
        let mut out = world;
        let d = m.offset();
        for (p, d) in out.position.iter_mut().zip(d.to_array()) {
            *p += d;
        }
        out
    }

    /// The snap points in the scene view: a small diamond each, and a ring
    /// where a dragged piece has just snapped.
    pub(super) fn draw_snap_points(&self, canvas: &mut Canvas, doc: &Document, proj: &Projector) {
        for e in &doc.entities {
            if e.data.snap_point.is_none() {
                continue;
            }
            let Some(m) = doc.world_matrix(e) else {
                continue;
            };
            let Some((x, y)) = proj.project(m.w_axis.truncate()) else {
                continue;
            };
            let selected = doc.is_selected(e.id);
            let c = if selected {
                color::accent()
            } else {
                color::snap_point()
            };
            let r = if selected { 6.0 } else { 4.5 };
            canvas.polyline(
                &[(x, y - r), (x + r, y), (x, y + r), (x - r, y), (x, y - r)],
                c,
                1.5,
            );
        }
        if let Some(SnapMatch { to, .. }) = self.snapped {
            if let Some((x, y)) = proj.project(to) {
                canvas.stroke_circle(x, y, 9.0, color::accent(), 2.0);
            }
        }
    }

    /// The Snap Point section: its kind (what joins here), typed in.
    pub(super) fn snap_point_rows(
        &mut self,
        canvas: &mut Canvas,
        (x, y, w): (f32, f32, f32),
        e: &EntityEntry,
    ) -> f32 {
        let Some(point) = &e.data.snap_point else {
            return y;
        };
        let r = Rect::new(x + layout::LABEL_W, y, w - layout::LABEL_W, layout::FIELD_H);
        if self.row_visible(r) {
            self.row_label(canvas, x, y, "Kind");
            self.snap_kind_field(canvas, r, e.id, &point.kind);
            self.tip(
                r,
                "What joins here, like door or wall: points snap when their kinds match or \
                 either is empty",
            );
        }
        let mut y = y + layout::ROW_STEP;
        let joins = if point.kind.is_empty() {
            String::from("Joins any snap point")
        } else {
            format!("Joins {:?} points and open ones", point.kind)
        };
        y = self.gfx_note(canvas, x, y, w, &joins);
        let rides = e
            .data
            .attach
            .as_ref()
            .filter(|a| a.bone.is_empty())
            .map_or_else(
                || String::from("Attach it to a piece so it moves with it"),
                |a| format!("Rides on {} · Shift while dragging: no snapping", a.to),
            );
        self.gfx_note(canvas, x, y, w, &rides) + 6.0
    }

    /// The Kind text field (commits on Enter; empty joins anything).
    fn snap_kind_field(&mut self, canvas: &mut Canvas, r: Rect, id: u64, text: &str) {
        let target = EditTarget::SnapKind;
        if self.is_editing(id, target) {
            canvas.fill_rounded(r.x, r.y, r.w, r.h, 3.0, color::viewport_bg());
            canvas.stroke_rounded(r.x, r.y, r.w, r.h, 3.0, color::accent(), 1.0);
            self.draw_edit_text(canvas, r, r.x + 6.0);
            self.cursor = CursorHint::Text;
            return;
        }
        let hot = self.hot(r);
        let bg = if hot { color::hover() } else { color::field() };
        canvas.fill_rounded(r.x, r.y, r.w, r.h, 3.0, bg);
        let (shown, ink) = if text.is_empty() {
            ("any", color::text_faint())
        } else {
            (text, color::text())
        };
        canvas.text_clipped(
            r.x + 6.0,
            r.y + (r.h - layout::FONT_SIZE) / 2.0 - 1.0,
            layout::FONT_SIZE,
            shown,
            ink,
            r.w - 10.0,
        );
        if hot && self.play == PlayState::Editing {
            self.cursor = CursorHint::Text;
            if self.p.pressed {
                self.edit = Some(TextEdit {
                    id,
                    target,
                    buffer: text.to_string(),
                    rect: r,
                    fresh: true,
                    attr: None,
                });
            }
        }
    }
}
