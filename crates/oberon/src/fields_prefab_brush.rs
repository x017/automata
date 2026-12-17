//! Editable properties of a Prefab Brush: its placement rules, each
//! palette entry's weight, and adding or removing palette entries.
//!
//! The numbers hang off [`crate::fields`] as [`Field::PrefabBrush`], so the
//! Inspector, scrubbing and typed edits treat them like every other
//! number.
//!
//! [`Field::PrefabBrush`]: crate::fields::Field::PrefabBrush

#![forbid(unsafe_code)]

use automata_core::EntityData;
use automata_scene::{BrushPrefab, PrefabBrush};

/// One number of a Prefab Brush.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BrushField {
    /// Copies per square metre at full strength.
    Density,
    /// The least distance between copies (metres).
    Spacing,
    /// The random turn about up (degrees).
    Turn,
    /// The smallest (0) or largest (1) random size.
    Scale(u8),
    /// How much copies lean with the surface, 0..1.
    Align,
    /// How far copies sit above the surface (metres).
    Offset,
    /// The steepest ground copies land on (degrees).
    MaxSlope,
    /// A palette entry's weight (entry index).
    Weight(u8),
}

/// An edit to a brush's palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteEdit {
    /// Adds a prefab file (relative to the scene's folder); a file already
    /// in the palette isn't added twice.
    Add(String),
    /// Removes the entry at this index.
    Remove(usize),
}

/// The field's allowed range.
#[must_use]
pub fn range(field: BrushField) -> (f32, f32) {
    match field {
        BrushField::Density => (0.0, 100.0),
        BrushField::Spacing => (0.0, 1000.0),
        BrushField::Turn => (0.0, 360.0),
        BrushField::Scale(_) | BrushField::Weight(_) => (0.01, 100.0),
        BrushField::Align => (0.0, 1.0),
        BrushField::Offset => (-100.0, 100.0),
        BrushField::MaxSlope => (0.0, 90.0),
    }
}

/// How much one pixel of scrubbing changes the field.
#[must_use]
pub fn scrub_step(field: BrushField) -> f32 {
    match field {
        BrushField::Density | BrushField::Align | BrushField::Scale(_) => 0.005,
        BrushField::Spacing | BrushField::Offset | BrushField::Weight(_) => 0.01,
        BrushField::Turn | BrushField::MaxSlope => 0.5,
    }
}

/// The field's value, or `None` without a brush (or palette entry).
#[must_use]
pub fn get(data: &EntityData, field: BrushField) -> Option<f32> {
    let b = data.prefab_brush.as_ref()?;
    Some(match field {
        BrushField::Density => b.density,
        BrushField::Spacing => b.spacing,
        BrushField::Turn => b.turn,
        BrushField::Scale(i) => b.scale[usize::from(i.min(1))],
        BrushField::Align => b.align,
        BrushField::Offset => b.offset,
        BrushField::MaxSlope => b.max_slope,
        BrushField::Weight(i) => b.palette.get(usize::from(i))?.weight,
    })
}

/// Writes a field (already clamped to [`range`]). Moving one end of the
/// size range past the other pushes the other along. Returns false
/// without a brush (or palette entry).
pub fn set(data: &mut EntityData, field: BrushField, v: f32) -> bool {
    let Some(b) = data.prefab_brush.as_mut() else {
        return false;
    };
    if !v.is_finite() {
        return false;
    }
    let (lo, hi) = range(field);
    let v = v.clamp(lo, hi);
    match field {
        BrushField::Density => b.density = v,
        BrushField::Spacing => b.spacing = v,
        BrushField::Turn => b.turn = v,
        BrushField::Scale(0) => {
            b.scale[0] = v;
            b.scale[1] = b.scale[1].max(v);
        }
        BrushField::Scale(_) => {
            b.scale[1] = v;
            b.scale[0] = b.scale[0].min(v);
        }
        BrushField::Align => b.align = v,
        BrushField::Offset => b.offset = v,
        BrushField::MaxSlope => b.max_slope = v,
        BrushField::Weight(i) => match b.palette.get_mut(usize::from(i)) {
            Some(p) => p.weight = v,
            None => return false,
        },
    }
    true
}

/// Applies a palette edit to `brush`. Returns whether it changed.
pub fn edit_palette(brush: &mut PrefabBrush, edit: &PaletteEdit) -> bool {
    match edit {
        PaletteEdit::Add(path) => {
            let path = path.replace('\\', "/");
            if path.is_empty() || brush.palette.iter().any(|p| p.prefab == path) {
                return false;
            }
            brush.palette.push(BrushPrefab::new(path));
            true
        }
        PaletteEdit::Remove(i) => {
            if *i >= brush.palette.len() {
                return false;
            }
            brush.palette.remove(*i);
            true
        }
    }
}

/// A palette entry's short name: its file name without `.prefab`.
#[must_use]
pub fn entry_label(path: &str) -> &str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.strip_suffix(".prefab").unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_brush() -> EntityData {
        EntityData {
            prefab_brush: Some(PrefabBrush::new(["prefabs/rock.prefab"])),
            ..EntityData::default()
        }
    }

    #[test]
    fn numbers_clamp_and_the_size_range_stays_in_order() {
        let mut d = with_brush();
        assert!(set(&mut d, BrushField::Align, 3.0));
        assert_eq!(get(&d, BrushField::Align), Some(1.0));
        assert!(set(&mut d, BrushField::Scale(0), 2.0));
        assert_eq!(get(&d, BrushField::Scale(1)), Some(2.0), "max pushed up");
        assert!(set(&mut d, BrushField::Scale(1), 0.5));
        assert_eq!(get(&d, BrushField::Scale(0)), Some(0.5), "min pushed down");
        assert!(set(&mut d, BrushField::Weight(0), 4.0));
        assert_eq!(get(&d, BrushField::Weight(0)), Some(4.0));
        assert!(!set(&mut d, BrushField::Weight(3), 1.0));
        assert_eq!(get(&d, BrushField::Weight(3)), None);
        assert_eq!(get(&EntityData::default(), BrushField::Density), None);
    }

    #[test]
    fn palette_entries_add_once_and_remove() {
        let mut b = PrefabBrush::default();
        assert!(edit_palette(
            &mut b,
            &PaletteEdit::Add("p\\tree.prefab".into())
        ));
        assert!(!edit_palette(
            &mut b,
            &PaletteEdit::Add("p/tree.prefab".into())
        ));
        assert!(!edit_palette(&mut b, &PaletteEdit::Add(String::new())));
        assert_eq!(b.palette[0].prefab, "p/tree.prefab");
        assert_eq!(entry_label(&b.palette[0].prefab), "tree");
        assert!(!edit_palette(&mut b, &PaletteEdit::Remove(5)));
        assert!(edit_palette(&mut b, &PaletteEdit::Remove(0)));
        assert_eq!(b.palette.len(), 0);
    }
}
