//! One-way colliders (H1c): platforms you jump up through and land on.
//!
//! A collider with [`Collider::one_way`](crate::Collider::one_way) set is
//! solid only to things on the side its direction points to. Both worlds
//! use the pieces here:
//!
//! - **Bodies:** a rapier contact hook keeps a contact only when its normal
//!   points within [`ALLOWED_COS`] of the platform's direction, and keeps
//!   forbidding it until the pair has separated ([`contact_state`]), so a
//!   body halfway through carries on through instead of being shoved out.
//! - **Characters:** the character controller casts its shape instead of
//!   making contacts, so a one-way collider is left out of a move unless
//!   the character starts entirely on its solid side ([`character_meets`]).
//! - **Dropping through:** [`DropThrough`] lets an entity fall through every
//!   one-way collider for a moment (`entity.drop_through()` in scripts).

/// Component (a request): pass through one-way colliders for `seconds`.
/// The physics world takes it off the entity and counts it down itself;
/// a second request while one runs keeps the longer of the two.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DropThrough {
    /// How long, in seconds.
    pub seconds: f32,
}

impl Default for DropThrough {
    fn default() -> Self {
        Self {
            seconds: DEFAULT_DROP_SECONDS,
        }
    }
}

/// A collider's stored one-way direction as a unit vector, or `None` when
/// it's zero or broken (then the collider is solid).
#[must_use]
pub fn direction(d: [f32; 3]) -> Option<glam::Vec3> {
    glam::Vec3::from_array(d).try_normalize()
}

/// How long a drop lasts when a script doesn't say: long enough for a
/// character to fall clear of a platform.
pub const DEFAULT_DROP_SECONDS: f32 = 0.3;

/// A contact counts as coming from the solid side when its normal is
/// within 60° of the platform's direction.
pub const ALLOWED_COS: f32 = 0.5;

/// How far (m) a character may already be into a one-way collider and
/// still stand on it (rounding, the controller's skin).
pub const CHARACTER_TOLERANCE: f32 = 0.02;

const UNKNOWN: u32 = 0;
const ALLOWED: u32 = 1;
const FORBIDDEN: u32 = 2;

/// One step of a one-way contact's life (rapier keeps `state` per contact
/// pair). `from_solid_side`: the normal agrees with the platform;
/// `separated`: every contact point has a gap; `has_normal`: the normal
/// is meaningful (not a single touching point); `empty`: no contact
/// points; `dropping`: the other one is dropping through. Returns whether
/// to keep the contacts.
#[must_use]
#[allow(clippy::fn_params_excessive_bools)] // a truth table, tested as one
pub fn contact_state(
    state: &mut u32,
    from_solid_side: bool,
    separated: bool,
    has_normal: bool,
    empty: bool,
    dropping: bool,
) -> bool {
    if dropping {
        *state = FORBIDDEN;
        return false;
    }
    match *state {
        ALLOWED => {
            if empty {
                *state = UNKNOWN;
            }
            true
        }
        FORBIDDEN => {
            if from_solid_side && separated {
                *state = ALLOWED;
                true
            } else {
                false
            }
        }
        _ => {
            if from_solid_side {
                *state = ALLOWED;
                true
            } else {
                if has_normal {
                    *state = FORBIDDEN;
                }
                false
            }
        }
    }
}

/// Whether a character's move should collide with a one-way collider.
/// `character_low` is how far along the platform's direction the
/// character's lowest point is, `platform_high` the platform's highest
/// (both projected on the direction): it only stands on the platform if
/// it starts above it.
#[must_use]
pub fn character_meets(character_low: f32, platform_high: f32, dropping: bool) -> bool {
    !dropping && character_low >= platform_high - CHARACTER_TOLERANCE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contacts_from_below_are_dropped_until_the_pair_separates() {
        let mut s = UNKNOWN;
        // Coming up from below: dropped, and remembered.
        assert!(!contact_state(&mut s, false, false, true, false, false));
        assert_eq!(s, FORBIDDEN);
        // Halfway through, the normal flips to "from above": still
        // dropped, since it's still overlapping.
        assert!(!contact_state(&mut s, true, false, true, false, false));
        // Clear of it and above: lands.
        assert!(contact_state(&mut s, true, true, true, false, false));
        assert_eq!(s, ALLOWED);
        // Standing: kept; once apart the pair forgets.
        assert!(contact_state(&mut s, true, true, true, true, false));
        assert_eq!(s, UNKNOWN);
        // Landing from above straight away.
        assert!(contact_state(&mut s, true, true, true, false, false));
        // Dropping through while standing.
        assert!(!contact_state(&mut s, true, false, true, false, true));
        assert_eq!(s, FORBIDDEN);
    }

    #[test]
    fn characters_stand_only_when_they_start_above() {
        assert!(character_meets(1.0, 1.0, false));
        assert!(character_meets(0.99, 1.0, false));
        assert!(!character_meets(0.9, 1.0, false));
        assert!(!character_meets(1.5, 1.0, true));
    }
}
