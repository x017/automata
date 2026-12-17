//! The Inspector's Vehicle section: how the car pulls, brakes, steers
//! (and, top-down, grips), whether the default controls drive it, and
//! each wheel's place, size, spring and grip, with buttons to add and
//! remove wheels.

use super::{ButtonStyle, Intent, Rect, Ui};
use crate::canvas::Canvas;
use crate::doc::EntityEntry;
use crate::fields::{Field, Flag};
use crate::fields_vehicle::{self, VehicleField as V, VehicleFlag};
use crate::theme::{color, layout};

impl Ui {
    /// The Vehicle's rows.
    pub(super) fn vehicle_rows(
        &mut self,
        canvas: &mut Canvas,
        x: f32,
        mut y: f32,
        w: f32,
        e: &EntityEntry,
    ) -> f32 {
        let Some(vehicle) = e.data.vehicle.as_ref() else {
            return y;
        };
        let wheels = vehicle.wheels.clone();
        let flat = crate::doc::is_2d(&e.data);
        for (label, f) in [
            ("Acceleration", V::Acceleration),
            ("Braking", V::Braking),
            ("Top Speed", V::TopSpeed),
            ("Reverse Speed", V::ReverseSpeed),
            ("Steer Angle", V::SteerAngle),
        ] {
            y = self.float_row(canvas, x, y, w, e, label, Field::Vehicle(f));
        }
        if flat {
            y = self.float_row(canvas, x, y, w, e, "Grip", Field::Vehicle(V::Grip));
            y = self.float_row(
                canvas,
                x,
                y,
                w,
                e,
                "Wheelbase",
                Field::Vehicle(V::Wheelbase),
            );
        }
        y = self.flag_row(
            canvas,
            x,
            y,
            w,
            e,
            "Default Controls",
            Flag::Vehicle(VehicleFlag::Controls),
        );
        if let Some(hint) = fields_vehicle::hint(&e.data) {
            if self.row_visible(Rect::new(x, y, w, 16.0)) {
                canvas.text(x, y, layout::SMALL_SIZE, hint, color::text_dim());
            }
            y += 16.0;
        }
        if flat {
            return y;
        }
        for (i, wheel) in wheels.iter().enumerate() {
            let Ok(n) = u8::try_from(i) else {
                break;
            };
            y += 4.0;
            let title = if wheel.node.is_empty() {
                format!("Wheel {}", i + 1)
            } else {
                format!("Wheel {} · {}", i + 1, wheel.node)
            };
            if self.row_visible(Rect::new(x, y, w, 16.0)) {
                canvas.text(x, y, layout::SMALL_SIZE, &title, color::text());
            }
            y += 16.0;
            y = self.fields_row(
                canvas,
                x,
                y,
                w,
                e,
                "Position",
                &[
                    Field::Vehicle(V::WheelPosition(n, 0)),
                    Field::Vehicle(V::WheelPosition(n, 1)),
                    Field::Vehicle(V::WheelPosition(n, 2)),
                ],
            );
            for (label, f) in [
                ("Radius", V::WheelRadius(n)),
                ("Suspension", V::WheelSuspension(n)),
                ("Travel", V::WheelTravel(n)),
                ("Stiffness", V::WheelStiffness(n)),
                ("Damping", V::WheelDamping(n)),
                ("Grip", V::WheelGrip(n)),
            ] {
                y = self.float_row(canvas, x, y, w, e, label, Field::Vehicle(f));
            }
            y = self.flag_row(
                canvas,
                x,
                y,
                w,
                e,
                "Steers",
                Flag::Vehicle(VehicleFlag::WheelSteers(n)),
            );
            y = self.flag_row(
                canvas,
                x,
                y,
                w,
                e,
                "Drives",
                Flag::Vehicle(VehicleFlag::WheelDrives(n)),
            );
        }
        y += 4.0;
        let half = (w - 6.0) * 0.5;
        let add = Rect::new(x, y, half, 24.0);
        let remove = Rect::new(x + half + 6.0, y, half, 24.0);
        if self.row_visible(add) {
            self.tip(add, "Add a wheel, mirrored from the last one");
            let style = if wheels.len() < 16 {
                ButtonStyle::Normal
            } else {
                ButtonStyle::Disabled
            };
            if self.button(canvas, add, "Add Wheel", style) && style != ButtonStyle::Disabled {
                self.out.push(Intent::EditWheels {
                    id: e.id,
                    add: true,
                });
            }
            let style = if wheels.is_empty() {
                ButtonStyle::Disabled
            } else {
                ButtonStyle::Normal
            };
            if self.button(canvas, remove, "Remove Wheel", style) && style != ButtonStyle::Disabled
            {
                self.out.push(Intent::EditWheels {
                    id: e.id,
                    add: false,
                });
            }
        }
        y + 28.0
    }
}
