//! Editable properties of a Block: its size and shape settings, how its
//! textures tile, and each side's texture offset and scale.
//!
//! They hang off [`crate::fields`] as [`Field::Block`], [`Flag::Block`] and
//! [`Choice::BlockKind`], so the Inspector, scrubbing and typed edits treat
//! them like every other number.
//!
//! [`Field::Block`]: crate::fields::Field::Block
//! [`Flag::Block`]: crate::fields::Flag::Block
//! [`Choice::BlockKind`]: crate::fields::Choice::BlockKind

#![forbid(unsafe_code)]

use automata_core::EntityData;
use automata_scene::blocks::{MAX_BLOCK_SIDES, MAX_BLOCK_STEPS, MIN_BLOCK_SIZE};
use automata_scene::{Block, BlockKind, BlockSide};

/// One number of a Block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockField {
    /// Width, height or depth in metres, axis 0..3.
    Size(u8),
    /// Metres per texture repeat.
    Tile,
    /// A staircase's steps.
    Steps,
    /// A cylinder's or arch's sides.
    Sides,
    /// An arch's wall thickness in metres.
    Thickness,
    /// A side's texture offset (side index, axis 0..2).
    FaceOffset(u8, u8),
    /// A side's texture scale (side index).
    FaceScale(u8),
}

/// A Block's checkbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockFlag {
    /// Cuts instead of adding.
    Subtract,
    /// Collides as static scenery.
    Collider,
    /// Textures placed in the world rather than on the block.
    WorldUv,
}

fn side(i: u8) -> usize {
    usize::from(i).min(5)
}

/// The field's allowed range.
#[must_use]
pub fn range(field: BlockField) -> (f32, f32) {
    match field {
        BlockField::Size(_) => (MIN_BLOCK_SIZE, 1000.0),
        BlockField::Tile | BlockField::Thickness | BlockField::FaceScale(_) => (0.01, 100.0),
        #[allow(clippy::cast_precision_loss)] // small counts
        BlockField::Steps => (1.0, MAX_BLOCK_STEPS as f32),
        #[allow(clippy::cast_precision_loss)]
        BlockField::Sides => (3.0, MAX_BLOCK_SIDES as f32),
        BlockField::FaceOffset(..) => (-100.0, 100.0),
    }
}

/// How much one pixel of scrubbing changes the field.
#[must_use]
pub fn scrub_step(field: BlockField) -> f32 {
    match field {
        BlockField::Size(_) => 0.05,
        BlockField::Tile | BlockField::Thickness | BlockField::FaceOffset(..) => 0.01,
        BlockField::FaceScale(_) => 0.005,
        BlockField::Steps | BlockField::Sides => 0.1,
    }
}

/// The field's value, or `None` when the entity has no Block (or the
/// shape has no such setting).
#[must_use]
pub fn get(data: &EntityData, field: BlockField) -> Option<f32> {
    let block = data.block.as_ref()?;
    #[allow(clippy::cast_precision_loss)] // small counts
    Some(match (field, block.kind) {
        (BlockField::Size(i), _) => block.size[usize::from(i.min(2))],
        (BlockField::Tile, _) => block.tile,
        (BlockField::Steps, BlockKind::Stairs { steps }) => steps as f32,
        (BlockField::Sides, BlockKind::Cylinder { sides } | BlockKind::Arch { sides, .. }) => {
            sides as f32
        }
        (BlockField::Thickness, BlockKind::Arch { thickness, .. }) => thickness,
        (BlockField::FaceOffset(s, a), _) => block.faces[side(s)].uv_offset[usize::from(a.min(1))],
        (BlockField::FaceScale(s), _) => block.faces[side(s)].uv_scale,
        _ => return None,
    })
}

/// Writes a field (already clamped to [`range`]). Returns false without a
/// Block or the setting.
pub fn set(data: &mut EntityData, field: BlockField, v: f32) -> bool {
    let Some(block) = data.block.as_mut() else {
        return false;
    };
    if !v.is_finite() {
        return false;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped counts
    let count = v.round().max(1.0) as u32;
    match (field, &mut block.kind) {
        (BlockField::Size(i), _) => block.size[usize::from(i.min(2))] = v.max(MIN_BLOCK_SIZE),
        (BlockField::Tile, _) => block.tile = v.max(0.01),
        (BlockField::Steps, BlockKind::Stairs { steps }) => *steps = count.min(MAX_BLOCK_STEPS),
        (BlockField::Sides, BlockKind::Cylinder { sides }) => {
            *sides = count.clamp(3, MAX_BLOCK_SIDES);
        }
        (BlockField::Sides, BlockKind::Arch { sides, .. }) => {
            *sides = count.clamp(4, MAX_BLOCK_SIDES);
        }
        (BlockField::Thickness, BlockKind::Arch { thickness, .. }) => *thickness = v.max(0.01),
        (BlockField::FaceOffset(s, a), _) => {
            block.faces[side(s)].uv_offset[usize::from(a.min(1))] = v;
        }
        (BlockField::FaceScale(s), _) => block.faces[side(s)].uv_scale = v.max(0.01),
        _ => return false,
    }
    true
}

/// A checkbox's state, or `None` without a Block.
#[must_use]
pub fn get_flag(data: &EntityData, flag: BlockFlag) -> Option<bool> {
    let block = data.block.as_ref()?;
    Some(match flag {
        BlockFlag::Subtract => block.subtract,
        BlockFlag::Collider => block.collider,
        BlockFlag::WorldUv => block.world_uv,
    })
}

/// Flips a checkbox. Turning Subtract on drops the mesh look (cutters
/// don't draw); turning it off gives the block one again. Returns false
/// without a Block.
pub fn toggle(data: &mut EntityData, flag: BlockFlag) -> bool {
    let Some(block) = data.block.as_mut() else {
        return false;
    };
    match flag {
        BlockFlag::Subtract => {
            block.subtract = !block.subtract;
            if block.subtract {
                if data
                    .mesh_visual
                    .as_ref()
                    .is_some_and(crate::doc::is_block_look)
                {
                    data.mesh_visual = None;
                }
            } else if data.mesh_visual.is_none() {
                data.mesh_visual = Some(crate::doc::block_look());
            }
        }
        BlockFlag::Collider => block.collider = !block.collider,
        BlockFlag::WorldUv => block.world_uv = !block.world_uv,
    }
    true
}

/// The block's shape name.
#[must_use]
pub fn kind_label(data: &EntityData) -> Option<&'static str> {
    Some(data.block.as_ref()?.kind.label())
}

/// Moves the block to the next shape (with that shape's default
/// settings), keeping its size. Returns false without a Block.
pub fn cycle_kind(data: &mut EntityData) -> bool {
    let Some(block) = data.block.as_mut() else {
        return false;
    };
    let all = BlockKind::ALL;
    let i = all
        .iter()
        .position(|k| k.label() == block.kind.label())
        .map_or(0, |i| i + 1);
    block.kind = all[i % all.len()];
    true
}

/// A line under the block's rows saying what it does.
#[must_use]
pub fn hint(data: &EntityData) -> Option<&'static str> {
    let block = data.block.as_ref()?;
    Some(if block.subtract {
        "Cuts its shape out of the blocks it overlaps."
    } else if data.collider_3d.is_some() {
        "Collides with its own Collider instead of its shape."
    } else if block.collider {
        "Collides with its exact shape, cuts included."
    } else {
        "Drawn only: nothing collides with it."
    })
}

/// The new size and position (in the parent's space) after dragging
/// `side`'s face of `block` so the block measures `extent` metres along
/// that axis: the opposite face stays where it was.
#[must_use]
pub fn resized(
    block: &Block,
    t: &automata_core::scene_file::TransformData,
    side: BlockSide,
    extent: f32,
) -> (glam::Vec3, [f32; 3]) {
    let axis = side.axis();
    let mut size = block.safe_size();
    let extent = if extent.is_finite() {
        extent.max(MIN_BLOCK_SIZE)
    } else {
        size[axis]
    };
    let grow = extent - size[axis];
    size[axis] = extent;
    let rotation = crate::view::rotation_of(t);
    let scale = glam::Vec3::from(t.scale);
    // Half the growth moves the centre out through the dragged face.
    let shift = rotation * (side.normal() * grow * 0.5 * scale);
    let p = glam::Vec3::from(t.position) + shift;
    (size, p.to_array())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::ComponentKind;
    use crate::fields::{self, Choice, Field, Flag};
    use automata_core::scene_file::TransformData;

    #[test]
    fn adding_a_block_gives_it_a_look_and_removing_it_takes_that_away() {
        let mut d = EntityData::default();
        ComponentKind::Block.add_to(&mut d);
        assert!(d.block.is_some());
        assert!(d
            .mesh_visual
            .as_ref()
            .is_some_and(crate::doc::is_block_look));
        assert_eq!(
            crate::doc::mesh_bounds(&d),
            Some((glam::Vec3::ZERO, glam::Vec3::ONE))
        );
        ComponentKind::Block.remove_from(&mut d);
        assert!(d.block.is_none() && d.mesh_visual.is_none());
        // A mesh of its own stays.
        let mut cube = EntityData::default();
        ComponentKind::Mesh.add_to(&mut cube);
        ComponentKind::Block.add_to(&mut cube);
        ComponentKind::Block.remove_from(&mut cube);
        assert!(cube.mesh_visual.is_some());
    }

    #[test]
    fn numbers_clamp_and_only_apply_to_shapes_that_have_them() {
        let mut d = EntityData::default();
        ComponentKind::Block.add_to(&mut d);
        assert_eq!(fields::get(&d, Field::Block(BlockField::Steps)), None);
        assert!(fields::set(&mut d, Field::Block(BlockField::Size(1)), 3.0));
        assert_eq!(d.block.as_ref().unwrap().size.y, 3.0);
        assert!(fields::set(&mut d, Field::Block(BlockField::Size(0)), -5.0));
        assert_eq!(d.block.as_ref().unwrap().size.x, MIN_BLOCK_SIZE);
        // Box → Wedge → Stairs.
        assert!(fields::cycle(&mut d, Choice::BlockKind));
        assert!(fields::cycle(&mut d, Choice::BlockKind));
        assert_eq!(fields::choice_label(&d, Choice::BlockKind), Some("Stairs"));
        assert_eq!(d.block.as_ref().unwrap().size.y, 3.0, "keeps its size");
        assert!(fields::set(&mut d, Field::Block(BlockField::Steps), 9.4));
        assert_eq!(fields::get(&d, Field::Block(BlockField::Steps)), Some(9.0));
        assert!(fields::set(&mut d, Field::Block(BlockField::Steps), 500.0));
        assert_eq!(
            d.block.as_ref().unwrap().kind,
            BlockKind::Stairs {
                steps: MAX_BLOCK_STEPS
            }
        );
        assert!(fields::set_choice(&mut d, Choice::BlockKind, "Arch"));
        assert!(fields::set(&mut d, Field::Block(BlockField::Sides), 3.0));
        assert_eq!(fields::get(&d, Field::Block(BlockField::Sides)), Some(4.0));
        let options = fields::choice_options(&d, Choice::BlockKind);
        assert_eq!(options, ["Arch", "Box", "Wedge", "Stairs", "Cylinder"]);
        // Faces.
        let top = u8::try_from(BlockSide::Top.index()).unwrap();
        assert!(fields::set(
            &mut d,
            Field::Block(BlockField::FaceOffset(top, 1)),
            0.5
        ));
        assert!(fields::set(
            &mut d,
            Field::Block(BlockField::FaceScale(top)),
            2.0
        ));
        let face = &d.block.as_ref().unwrap().faces[BlockSide::Top.index()];
        assert_eq!((face.uv_offset, face.uv_scale), ([0.0, 0.5], 2.0));
    }

    #[test]
    fn subtract_drops_the_look_and_the_hint_says_what_it_does() {
        let mut d = EntityData::default();
        ComponentKind::Block.add_to(&mut d);
        assert_eq!(
            hint(&d),
            Some("Collides with its exact shape, cuts included.")
        );
        assert!(fields::toggle(&mut d, Flag::Block(BlockFlag::Subtract)));
        assert!(d.mesh_visual.is_none());
        assert_eq!(
            hint(&d),
            Some("Cuts its shape out of the blocks it overlaps.")
        );
        assert!(fields::toggle(&mut d, Flag::Block(BlockFlag::Subtract)));
        assert!(d.mesh_visual.is_some());
        assert!(fields::toggle(&mut d, Flag::Block(BlockFlag::Collider)));
        assert_eq!(
            fields::get_flag(&d, Flag::Block(BlockFlag::Collider)),
            Some(false)
        );
        assert_eq!(hint(&d), Some("Drawn only: nothing collides with it."));
    }

    #[test]
    fn dragging_a_face_keeps_the_opposite_face_still() {
        let block = Block::cube(glam::Vec3::new(2.0, 1.0, 1.0));
        let t = TransformData {
            position: [0.0, 0.5, 0.0],
            ..TransformData::default()
        };
        // The right face out to 3 m: the left face stays at x = -1.
        let (size, p) = resized(&block, &t, BlockSide::Right, 3.0);
        assert_eq!(size.x, 3.0);
        assert!((p[0] - 0.5).abs() < 1e-6 && p[0] - size.x / 2.0 + 1.0 < 1e-6);
        // Turned a quarter around Y, the front face (+Z) points along +X.
        let turned = TransformData {
            rotation_euler: [0.0, std::f32::consts::FRAC_PI_2, 0.0],
            scale: [2.0, 1.0, 1.0],
            ..t
        };
        let (size, p) = resized(&block, &turned, BlockSide::Front, 3.0);
        assert_eq!(size.z, 3.0);
        assert!((p[0] - 1.0).abs() < 1e-5 && p[2].abs() < 1e-5, "{p:?}");
        // Never thinner than the minimum.
        let (size, _) = resized(&block, &t, BlockSide::Top, -4.0);
        assert_eq!(size.y, MIN_BLOCK_SIZE);
    }
}
