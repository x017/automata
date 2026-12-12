//! Rigidbody motion in the Inspector (H1c): locked axes, Fast (continuous
//! collision) and Max Speed. One-way rows live with the colliders.

use super::{color, layout, CursorHint, Intent, PlayState, Rect, Ui};
use crate::canvas::Canvas;
use crate::doc::EntityEntry;
use crate::fields::{self, Field, Flag};

/// Whether the entity lives in the 2D world (moves in X and Y, turns
/// around Z only).
pub(super) fn is_2d(e: &EntityEntry) -> bool {
    let d = &e.data;
    d.collider_2d.is_some() || d.sprite.is_some() || d.tilemap.is_some()
}

impl Ui {
    /// Lock Move / Lock Turn, Fast and Max Speed for a Rigidbody.
    pub(super) fn motion_rows(
        &mut self,
        canvas: &mut Canvas,
        x: f32,
        mut y: f32,
        w: f32,
        e: &EntityEntry,
    ) -> f32 {
        if e.data.rigid_body.is_none() {
            return y;
        }
        if is_2d(e) {
            y = self.axes_row(
                canvas,
                x,
                y,
                w,
                e,
                "Lock Move",
                &[(Flag::BodyLockMove(0), "X"), (Flag::BodyLockMove(1), "Y")],
            );
            y = self.flag_row(canvas, x, y, w, e, "Lock Rotation", Flag::BodyLockTurn(2));
        } else {
            y = self.axes_row(
                canvas,
                x,
                y,
                w,
                e,
                "Lock Move",
                &[
                    (Flag::BodyLockMove(0), "X"),
                    (Flag::BodyLockMove(1), "Y"),
                    (Flag::BodyLockMove(2), "Z"),
                ],
            );
            y = self.axes_row(
                canvas,
                x,
                y,
                w,
                e,
                "Lock Turn",
                &[
                    (Flag::BodyLockTurn(0), "X"),
                    (Flag::BodyLockTurn(1), "Y"),
                    (Flag::BodyLockTurn(2), "Z"),
                ],
            );
        }
        let fast = Rect::new(x, y, w, layout::FIELD_H);
        self.tip(
            fast,
            "Checked along its whole path every step, so bullets and other \
             quick things don't pass through thin or moving things",
        );
        y = self.flag_row(canvas, x, y, w, e, "Fast", Flag::BodyFast);
        let speed = Rect::new(x, y, w, layout::FIELD_H);
        self.tip(speed, "The most units per second it can move (0: no limit)");
        self.float_row(canvas, x, y, w, e, "Max Speed", Field::BodyMaxSpeed)
    }

    /// A row of small X / Y / Z toggles, one per axis flag.
    #[allow(clippy::too_many_arguments)] // the Inspector's row signature
    fn axes_row(
        &mut self,
        canvas: &mut Canvas,
        x: f32,
        y: f32,
        w: f32,
        e: &EntityEntry,
        label: &str,
        axes: &[(Flag, &str)],
    ) -> f32 {
        let r = Rect::new(x, y, w, layout::FIELD_H);
        if self.row_visible(r) {
            self.row_label(canvas, x, y, label);
            let mut bx = x + layout::LABEL_W;
            for &(flag, name) in axes {
                let on = fields::get_flag(&e.data, flag).unwrap_or(false);
                let b = Rect::new(bx, y + 1.0, 26.0, 18.0);
                let hot = self.hot(b);
                let fill = if on {
                    color::accent()
                } else if hot {
                    color::hover()
                } else {
                    color::field()
                };
                canvas.fill_rounded(b.x, b.y, b.w, b.h, 3.0, fill);
                if !on {
                    canvas.stroke_rounded(b.x, b.y, b.w, b.h, 3.0, color::border(), 1.0);
                }
                let ink = if on {
                    color::on_accent()
                } else {
                    color::text()
                };
                canvas.text(b.x + 9.0, b.y + 2.0, layout::SMALL_SIZE, name, ink);
                if hot {
                    self.cursor = CursorHint::Pointer;
                    if self.p.pressed && self.play == PlayState::Editing {
                        self.out.push(Intent::Toggle { id: e.id, flag });
                    }
                }
                bx += 30.0;
            }
        }
        y + layout::ROW_STEP
    }
}

#[cfg(test)]
mod tests {
    use crate::fields::{get, get_flag, set, toggle, Field, Flag};
    use automata_core::EntityData;
    use automata_physics::{Collider3D, RigidBody};

    #[test]
    fn locks_fast_max_speed_and_one_way_edit_the_components() {
        let mut d = EntityData {
            rigid_body: Some(RigidBody::dynamic()),
            collider_3d: Some(Collider3D::cuboid(1.0, 1.0, 1.0)),
            ..EntityData::default()
        };
        assert_eq!(get_flag(&d, Flag::BodyLockMove(2)), Some(false));
        assert!(toggle(&mut d, Flag::BodyLockMove(2)));
        assert!(toggle(&mut d, Flag::BodyLockTurn(0)));
        assert!(toggle(&mut d, Flag::BodyFast));
        assert!(set(&mut d, Field::BodyMaxSpeed, 12.0));
        let b = d.rigid_body.as_ref().unwrap();
        assert_eq!(b.lock_position, [false, false, true]);
        assert_eq!(b.lock_rotation, [true, false, false]);
        assert!(b.fast);
        assert!((b.max_speed - 12.0).abs() < 1e-6);

        // One-way: off has no direction to edit; on points up.
        assert_eq!(get(&d, Field::ColliderOneWayDir(1)), None);
        assert!(toggle(&mut d, Flag::ColliderOneWay));
        assert_eq!(get(&d, Field::ColliderOneWayDir(1)), Some(1.0));
        assert!(set(&mut d, Field::ColliderOneWayDir(0), -1.0));
        assert_eq!(
            d.collider_3d.as_ref().unwrap().one_way,
            Some([-1.0, 1.0, 0.0])
        );
        assert!(toggle(&mut d, Flag::ColliderOneWay));
        assert_eq!(d.collider_3d.as_ref().unwrap().one_way, None);
    }

    #[test]
    fn one_way_tiles_and_2d_colliders_toggle() {
        use crate::fields2d::{Field2D, Flag2D};
        use automata_physics::Collider2D;
        use automata_scene::Tilemap;
        let mut d = EntityData {
            tilemap: Some(Tilemap::new(4, 4)),
            collider_2d: Some(Collider2D::cuboid(1.0, 1.0)),
            ..EntityData::default()
        };
        for v in [3, -1, 3] {
            assert!(toggle(&mut d, Flag::TwoD(Flag2D::TileOneWay(v))));
        }
        assert_eq!(d.tilemap.as_ref().unwrap().one_way, vec![-1]);
        assert!(
            !toggle(&mut d, Flag::TwoD(Flag2D::TileOneWay(0))),
            "empty isn't a tile"
        );
        assert_eq!(get_flag(&d, Flag::TwoD(Flag2D::TileOneWay(-1))), Some(true));

        assert!(toggle(&mut d, Flag::TwoD(Flag2D::ColliderOneWay)));
        assert_eq!(
            get(&d, Field::TwoD(Field2D::ColliderOneWayDir(1))),
            Some(1.0)
        );
        assert!(set(
            &mut d,
            Field::TwoD(Field2D::ColliderOneWayDir(1)),
            -1.0
        ));
        assert_eq!(
            d.collider_2d.as_ref().unwrap().one_way,
            Some([0.0, -1.0, 0.0])
        );
    }
}
