//! Collision layers: which colliders touch which.
//!
//! A scene names up to [`MAX_LAYERS`] layers in its
//! [`PhysicsSettings`](crate::PhysicsSettings) (layer 0 is always
//! [`DEFAULT_LAYER`], "Default"), and lists the pairs of layers that pass
//! through each other (`ignore`). Every collider sits on one layer (its
//! `layer`, by name; empty means Default) and touches every layer the
//! table lets its layer touch. A collider can narrow that further with
//! `collides_with`, a list of layer names. Two colliders touch only when
//! **both** allow it, so the table always works both ways.
//!
//! Rays, shape casts and overlaps can take a set of layers too, and then
//! only see colliders on those layers.
//!
//! In Rapier terms a layer is one bit of a collider's
//! [`InteractionGroups`](rapier3d::geometry::InteractionGroups): its
//! membership is its layer's bit, its filter the layers it may touch. The
//! bits above the 16 layers stay set in every filter, so engine-made bodies
//! with their own groups (ragdolls) still touch everything.

/// The most layers a scene can have, Default included.
pub const MAX_LAYERS: usize = 16;

/// The name of layer 0, which every collider without a layer is on.
pub const DEFAULT_LAYER: &str = "Default";

/// The filter bits that aren't layers (always set; see the module docs).
const OTHER_BITS: u32 = !0xFFFF;

/// Every layer's bit.
pub const ALL_LAYERS: u16 = u16::MAX;

/// A scene's layers resolved for physics: names to bits and which layers
/// touch which. Built from a [`PhysicsSettings`](crate::PhysicsSettings)
/// with [`from_names`](Self::from_names).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollisionLayers {
    /// Layer 1 onward (layer 0 is Default).
    names: Vec<String>,
    /// Per layer, the layers it touches (bit `i` = layer `i`).
    touches: [u16; MAX_LAYERS],
}

impl Default for CollisionLayers {
    fn default() -> Self {
        Self {
            names: Vec::new(),
            touches: [ALL_LAYERS; MAX_LAYERS],
        }
    }
}

impl CollisionLayers {
    /// The table for these layer names (layer 1 onward; a "Default" or
    /// empty name, a repeated one, or more than 15 are left out) and the
    /// pairs that don't touch (unknown names are skipped).
    #[must_use]
    pub fn from_names(names: &[String], ignore: &[(String, String)]) -> Self {
        let mut table = Self::default();
        for name in names {
            let name = name.trim();
            if table.names.len() + 1 >= MAX_LAYERS || name.is_empty() || table.index(name).is_some()
            {
                continue;
            }
            table.names.push(name.to_string());
        }
        for (a, b) in ignore {
            if let (Some(a), Some(b)) = (table.index(a), table.index(b)) {
                table.touches[a] &= !(1 << b);
                table.touches[b] &= !(1 << a);
            }
        }
        table
    }

    /// The layer's number: 0 for Default (or an empty name), 1 onward for
    /// the scene's names, `None` for a name the scene doesn't have.
    #[must_use]
    pub fn index(&self, name: &str) -> Option<usize> {
        let name = name.trim();
        if name.is_empty() || name.eq_ignore_ascii_case(DEFAULT_LAYER) {
            return Some(0);
        }
        self.names.iter().position(|n| n == name).map(|i| i + 1)
    }

    /// Every layer's name, Default first.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        std::iter::once(DEFAULT_LAYER)
            .chain(self.names.iter().map(String::as_str))
            .collect()
    }

    /// The number of layers, Default included.
    #[must_use]
    pub fn len(&self) -> usize {
        self.names.len() + 1
    }

    /// Always false: Default is always there.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        false
    }

    /// The bits of these layers (names the scene doesn't have add none).
    #[must_use]
    pub fn mask<S: AsRef<str>>(&self, names: &[S]) -> u16 {
        names
            .iter()
            .filter_map(|n| self.index(n.as_ref()))
            .fold(0, |m, i| m | (1 << i))
    }

    /// Whether colliders on layers `a` and `b` (numbers) touch.
    #[must_use]
    pub fn touches(&self, a: usize, b: usize) -> bool {
        a < MAX_LAYERS && b < MAX_LAYERS && self.touches[a] & (1 << b) != 0
    }

    /// `(memberships, filter)` bits for a collider on `layer` that
    /// narrows what it touches to `collides_with` (`None`: whatever its
    /// layer touches). An unknown layer name counts as Default.
    #[must_use]
    pub fn bits<S: AsRef<str>>(&self, layer: &str, collides_with: Option<&[S]>) -> (u32, u32) {
        let i = self.index(layer).unwrap_or(0);
        let mut filter = self.touches[i];
        if let Some(names) = collides_with {
            filter &= self.mask(names);
        }
        (1 << i, u32::from(filter) | OTHER_BITS)
    }

    /// The filter bits of a query limited to `layers` (`None`: all).
    #[must_use]
    pub fn query_bits<S: AsRef<str>>(&self, layers: Option<&[S]>) -> u32 {
        layers.map_or(u32::MAX, |names| u32::from(self.mask(names)))
    }
}

/// [`CollisionLayers::bits`] as 3D groups.
pub(crate) fn groups3d(bits: (u32, u32)) -> rapier3d::geometry::InteractionGroups {
    use rapier3d::geometry::{Group, InteractionGroups, InteractionTestMode};
    InteractionGroups::new(
        Group::from_bits_retain(bits.0),
        Group::from_bits_retain(bits.1),
        InteractionTestMode::And,
    )
}

/// [`CollisionLayers::bits`] as 2D groups.
pub(crate) fn groups2d(bits: (u32, u32)) -> rapier2d::geometry::InteractionGroups {
    use rapier2d::geometry::{Group, InteractionGroups, InteractionTestMode};
    InteractionGroups::new(
        Group::from_bits_retain(bits.0),
        Group::from_bits_retain(bits.1),
        InteractionTestMode::And,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(n: &[&str]) -> Vec<String> {
        n.iter().map(ToString::to_string).collect()
    }

    fn pair(a: &str, b: &str) -> (String, String) {
        (a.to_string(), b.to_string())
    }

    #[test]
    fn names_resolve_to_numbers() {
        let t = CollisionLayers::from_names(&names(&["Player", "Enemies", "Player", ""]), &[]);
        assert_eq!(t.names(), ["Default", "Player", "Enemies"]);
        assert_eq!(t.index(""), Some(0));
        assert_eq!(t.index("default"), Some(0));
        assert_eq!(t.index("Enemies"), Some(2));
        assert_eq!(t.index("Ghosts"), None);
        assert_eq!(t.mask(&["Player", "Ghosts", "Enemies"]), 0b110);
    }

    #[test]
    fn at_most_sixteen_layers() {
        let many: Vec<String> = (1..=20).map(|i| format!("L{i}")).collect();
        let t = CollisionLayers::from_names(&many, &[]);
        assert_eq!(t.len(), MAX_LAYERS);
        assert_eq!(t.index("L15"), Some(15));
        assert_eq!(t.index("L16"), None);
    }

    #[test]
    fn ignored_pairs_work_both_ways() {
        let t = CollisionLayers::from_names(
            &names(&["Player", "Bullets"]),
            &[
                pair("Bullets", "Bullets"),
                pair("Player", "Bullets"),
                pair("Nope", "Player"),
            ],
        );
        assert!(!t.touches(2, 2));
        assert!(!t.touches(1, 2) && !t.touches(2, 1));
        assert!(t.touches(1, 1) && t.touches(0, 2));
        let (m, f) = t.bits("Bullets", None::<&[&str]>);
        assert_eq!(m, 0b100);
        assert_eq!(f & 0xFFFF, 0xFFFF & !0b110);
        assert_eq!(f & OTHER_BITS, OTHER_BITS);
    }

    #[test]
    fn collides_with_narrows_the_layer() {
        let t = CollisionLayers::from_names(&names(&["Player", "Coins"]), &[]);
        let (m, f) = t.bits("Coins", Some(&["Player"]));
        assert_eq!((m, f & 0xFFFF), (0b100, 0b010));
        // An unknown layer is Default.
        assert_eq!(t.bits("Ghosts", None::<&[&str]>).0, 1);
        assert_eq!(t.query_bits(Some(&["Coins"])), 0b100);
        assert_eq!(t.query_bits(None::<&[&str]>), u32::MAX);
    }
}
