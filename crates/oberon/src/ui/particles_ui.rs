//! The Particle Emitter section's Particles 2.0 rows: forces, collisions,
//! trails, lights and where (and how far away) it simulates (curves, gradients and sub-emitters are set in scene
//! files, scripts and `.particles` effects).

use automata_scene::{ParticleCollision, ParticleEmitter};

use super::{Choice, Field, Flag, Ui};
use crate::canvas::Canvas;
use crate::doc::EntityEntry;

impl Ui {
    /// Rows under the emitter's basics: what pushes the particles, what
    /// they hit, their trails and their light, and a line on what the
    /// emitter has that the Inspector doesn't show.
    pub(super) fn particle_more_rows(
        &mut self,
        canvas: &mut Canvas,
        (x, y, w): (f32, f32, f32),
        e: &EntityEntry,
        emitter: &ParticleEmitter,
    ) -> f32 {
        let mut y = y;
        y = self.float_row(canvas, x, y, w, e, "Wind", Field::ParticleWind);
        y = self.float_row(canvas, x, y, w, e, "Turbulence", Field::ParticleTurbulence);
        if emitter.turbulence > 0.0 {
            y = self.float_row(
                canvas,
                x,
                y,
                w,
                e,
                "Swirl Size",
                Field::ParticleTurbulenceScale,
            );
        }
        y = self.float_row(canvas, x, y, w, e, "Vortex", Field::ParticleVortex);
        y = self.float_row(canvas, x, y, w, e, "Attract", Field::ParticleAttract);
        y = self.choice_row(canvas, x, y, w, e, "Collision", Choice::ParticleCollision);
        if emitter.collision == ParticleCollision::Bounce {
            y = self.float_row(canvas, x, y, w, e, "Bounce", Field::ParticleBounce);
            y = self.float_row(canvas, x, y, w, e, "Friction", Field::ParticleFriction);
        }
        y = self.float_row(canvas, x, y, w, e, "Trail", Field::ParticleTrail);
        y = self.flag_row(canvas, x, y, w, e, "Ribbon", Flag::ParticleRibbon);
        if emitter.trail > 0.0 || emitter.ribbon {
            y = self.float_row(canvas, x, y, w, e, "Trail Width", Field::ParticleTrailWidth);
        }
        y = self.float_row(canvas, x, y, w, e, "Lights", Field::ParticleLights);
        if emitter.lights > 0 {
            y = self.float_row(
                canvas,
                x,
                y,
                w,
                e,
                "Light Power",
                Field::ParticleLightIntensity,
            );
            y = self.float_row(canvas, x, y, w, e, "Light Range", Field::ParticleLightRange);
        }
        if !emitter.texture.is_empty() && emitter.sheet[0] * emitter.sheet[1] > 1 {
            y = self.float_row(canvas, x, y, w, e, "Sheet FPS", Field::ParticleSheetFps);
            y = self.flag_row(
                canvas,
                x,
                y,
                w,
                e,
                "Random Frame",
                Flag::ParticleSheetRandom,
            );
        }
        y = self.choice_row(canvas, x, y, w, e, "Simulation", Choice::ParticleSimulation);
        y = self.float_row(
            canvas,
            x,
            y,
            w,
            e,
            "LOD Distance",
            Field::ParticleLodDistance,
        );
        y = self.float_row(
            canvas,
            x,
            y,
            w,
            e,
            "Cull Distance",
            Field::ParticleCullDistance,
        );
        match extras(emitter) {
            Some(text) => self.gfx_note(canvas, x, y, w, &text),
            None => y,
        }
    }
}

/// What the emitter has beyond the Inspector's rows, in a line ("size
/// curve · 2 sub-emitters · mesh cube"), or None.
fn extras(e: &ParticleEmitter) -> Option<String> {
    let mut parts = Vec::new();
    for (keys, name) in [
        (e.size_curve.len(), "size curve"),
        (e.gradient.len(), "gradient"),
        (e.opacity_curve.len(), "opacity curve"),
        (e.speed_curve.len(), "speed curve"),
    ] {
        if keys > 0 {
            parts.push(name.to_string());
        }
    }
    match e.sub_emitters.len() {
        0 => {}
        1 => parts.push(format!("sub-emitter {}", e.sub_emitters[0].effect)),
        n => parts.push(format!("{n} sub-emitters")),
    }
    if !e.mesh.is_empty() {
        parts.push(format!("mesh {}", e.mesh));
    }
    if let Some(floor) = e.floor {
        parts.push(format!("floor at {floor}"));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extras_name_what_the_inspector_does_not_show() {
        assert_eq!(extras(&ParticleEmitter::default()), None);
        let fireworks = ParticleEmitter::preset("fireworks").unwrap();
        let line = extras(&fireworks).unwrap();
        assert!(line.contains("sub-emitter starburst"), "{line}");
        let debris = ParticleEmitter::preset("debris").unwrap();
        assert!(extras(&debris).unwrap().contains("mesh cube"));
    }
}
