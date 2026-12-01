//! Editable properties of the 2D components: Sprite (and its clips),
//! Tilemap, Camera 2D, Follow Camera 2D and Collider 2D.
//!
//! They hang off [`crate::fields`] as [`Field::TwoD`] and [`Flag::TwoD`]
//! (and [`Choice::Collider2DShape`]), so the Inspector, scrubbing and typed
//! edits treat them like every other number.
//!
//! [`Field::TwoD`]: crate::fields::Field::TwoD
//! [`Flag::TwoD`]: crate::fields::Flag::TwoD
//! [`Choice::Collider2DShape`]: crate::fields::Choice::Collider2DShape

#![forbid(unsafe_code)]

use automata_core::EntityData;
use automata_physics::Shape2D;

/// One number of a 2D component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field2D {
    /// Sprite width (0) / height (1), world units.
    SpriteSize(u8),
    /// Sprite tint channel 0..4 (RGBA).
    SpriteColor(u8),
    /// Draw order: higher layers draw over lower ones.
    SpriteLayer,
    /// Sprite sheet frames across.
    SpriteColumns,
    /// Sprite sheet frames down.
    SpriteRows,
    /// The frame shown while no clip plays.
    SpriteFrame,
    /// A clip's first frame (clip index).
    ClipFirst(u8),
    /// A clip's last frame (clip index).
    ClipLast(u8),
    /// A clip's frames per second (clip index).
    ClipFps(u8),
    /// Tilemap cells across.
    TileWidth,
    /// Tilemap cells up.
    TileHeight,
    /// A cell's side, world units.
    TileSize,
    /// Tileset tiles across.
    TileColumns,
    /// Tileset tiles down.
    TileRows,
    /// Tilemap draw order.
    TileLayer,
    /// Tilemap tint channel 0..4 (RGBA).
    TileColor(u8),
    /// An auto-tile's first tile (auto-tile index): its 16 tiles follow.
    AutoFirst(u8),
    /// Camera 2D: half the height it sees, world units.
    CameraHalfHeight,
    /// Follow camera: seconds to catch up (0 = locked on).
    FollowSmoothing,
    /// Follow camera: where it looks from the target, X (0) / Y (1).
    FollowOffset(u8),
    /// Follow camera: how far the target moves before it follows, X / Y.
    FollowDeadZone(u8),
    /// Follow camera: what it may show, left, bottom, right, top (all 0 =
    /// anywhere).
    FollowBounds(u8),
    /// Collider 2D box width (0) / height (1).
    ColliderExtents(u8),
    /// Collider 2D circle / capsule radius.
    ColliderRadius,
    /// Collider 2D capsule: half the straight part.
    ColliderHalfHeight,
    /// Collider 2D density.
    ColliderDensity,
    /// Collider 2D friction.
    ColliderFriction,
    /// Collider 2D bounciness.
    ColliderRestitution,
    /// Collider 2D one-way direction, X (0) / Y (1).
    ColliderOneWayDir(u8),
    /// A 2D layer's opacity (by draw layer), on the scene's Layers.
    LayerOpacity(i32),
    /// A 2D layer's parallax across (0) / up (1).
    LayerParallax(i32, u8),
    /// Where a 2D layer's parallax starts, X (0) / Y (1).
    LayerOrigin(i32, u8),
}

/// A checkbox of a 2D component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flag2D {
    /// The sprite is mirrored left to right.
    SpriteFlipX,
    /// The sprite is mirrored top to bottom.
    SpriteFlipY,
    /// The sprite keeps hard pixel edges (pixel art).
    SpritePixelated,
    /// A clip starts over when it ends (clip index).
    ClipLoop(u8),
    /// The tiles keep hard pixel edges.
    TilePixelated,
    /// Painted cells are solid.
    TileCollide,
    /// The 2D collider is a trigger.
    ColliderSensor,
    /// The 2D collider collides.
    ColliderEnabled,
    /// The 2D collider is one-way (solid from one side).
    ColliderOneWay,
    /// Cells holding this value are one-way platforms.
    TileOneWay(i32),
    /// A polyline collider joins its last point to its first.
    ColliderClosed,
    /// A 2D layer is hidden in the editor (by draw layer).
    LayerHidden(i32),
    /// A 2D layer is locked in the editor.
    LayerLocked(i32),
    /// A 2D layer repeats sideways.
    LayerRepeat(i32),
}

/// Whether a field holds a whole number.
#[must_use]
pub fn whole(field: Field2D) -> bool {
    use Field2D as F;
    matches!(
        field,
        F::SpriteLayer
            | F::SpriteColumns
            | F::SpriteRows
            | F::SpriteFrame
            | F::ClipFirst(_)
            | F::ClipLast(_)
            | F::TileWidth
            | F::TileHeight
            | F::TileColumns
            | F::TileRows
            | F::TileLayer
            | F::AutoFirst(_)
    )
}

/// The range a field is kept in.
#[must_use]
pub fn range(field: Field2D) -> (f32, f32) {
    use Field2D as F;
    match field {
        F::SpriteColor(_) | F::TileColor(_) | F::ColliderRestitution | F::LayerOpacity(_) => {
            (0.0, 1.0)
        }
        F::SpriteSize(_) | F::ColliderExtents(_) => (0.01, 10_000.0),
        F::SpriteLayer | F::TileLayer => (-1_000.0, 1_000.0),
        F::SpriteColumns | F::SpriteRows | F::TileColumns | F::TileRows => (1.0, 256.0),
        F::SpriteFrame | F::ClipFirst(_) | F::ClipLast(_) | F::AutoFirst(_) => (0.0, 65_535.0),
        F::ClipFps(_) => (0.1, 120.0),
        F::TileWidth | F::TileHeight => (1.0, 1_024.0),
        F::TileSize => (0.01, 100.0),
        F::CameraHalfHeight => (0.1, 10_000.0),
        F::FollowSmoothing => (0.0, 5.0),
        F::FollowDeadZone(_) => (0.0, 1_000.0),
        F::ColliderRadius => (0.005, 10_000.0),
        F::ColliderHalfHeight | F::ColliderDensity | F::ColliderFriction => (0.0, 10_000.0),
        F::FollowOffset(_) | F::FollowBounds(_) | F::LayerOrigin(..) => (-1_000_000.0, 1_000_000.0),
        F::ColliderOneWayDir(_) => (-1.0, 1.0),
        F::LayerParallax(..) => (-4.0, 4.0),
    }
}

/// Value change per pixel when scrubbing.
#[must_use]
pub fn scrub_step(field: Field2D) -> f32 {
    use Field2D as F;
    if whole(field) {
        return 0.1;
    }
    match field {
        F::SpriteColor(_)
        | F::TileColor(_)
        | F::ColliderRestitution
        | F::FollowSmoothing
        | F::LayerOpacity(_)
        | F::LayerParallax(..) => 0.005,
        F::ClipFps(_) => 0.05,
        _ => 0.01,
    }
}

fn slot(i: u8, n: usize) -> usize {
    usize::from(i).min(n - 1)
}

/// Reads a field, or `None` if the entity lacks it.
#[must_use]
#[allow(clippy::cast_precision_loss)] // counts and frames well inside f32
pub fn get(data: &EntityData, field: Field2D) -> Option<f32> {
    use Field2D as F;
    Some(match field {
        F::SpriteSize(i) => data.sprite.as_ref()?.size[slot(i, 2)],
        F::SpriteColor(i) => data.sprite.as_ref()?.color[slot(i, 4)],
        F::SpriteLayer => data.sprite.as_ref()?.layer as f32,
        F::SpriteColumns => data.sprite.as_ref()?.columns as f32,
        F::SpriteRows => data.sprite.as_ref()?.rows as f32,
        F::SpriteFrame => data.sprite.as_ref()?.frame as f32,
        F::ClipFirst(i) => data.sprite.as_ref()?.clips.get(usize::from(i))?.first as f32,
        F::ClipLast(i) => data.sprite.as_ref()?.clips.get(usize::from(i))?.last as f32,
        F::ClipFps(i) => data.sprite.as_ref()?.clips.get(usize::from(i))?.fps,
        F::TileWidth => data.tilemap.as_ref()?.width as f32,
        F::TileHeight => data.tilemap.as_ref()?.height as f32,
        F::TileSize => data.tilemap.as_ref()?.tile_size,
        F::TileColumns => data.tilemap.as_ref()?.columns as f32,
        F::TileRows => data.tilemap.as_ref()?.rows as f32,
        F::TileLayer => data.tilemap.as_ref()?.layer as f32,
        F::TileColor(i) => data.tilemap.as_ref()?.color[slot(i, 4)],
        F::AutoFirst(i) => data.tilemap.as_ref()?.autotiles.get(usize::from(i))?.first as f32,
        F::CameraHalfHeight => data.camera_2d?.half_height,
        F::FollowSmoothing => data.camera_follow_2d.as_ref()?.smoothing,
        F::FollowOffset(i) => data.camera_follow_2d.as_ref()?.offset[slot(i, 2)],
        F::FollowDeadZone(i) => data.camera_follow_2d.as_ref()?.dead_zone[slot(i, 2)],
        F::FollowBounds(i) => data.camera_follow_2d.as_ref()?.bounds[slot(i, 4)],
        F::ColliderExtents(i) => match data.collider_2d.as_ref()?.shape {
            Shape2D::Cuboid { extents } => extents[slot(i, 2)],
            _ => return None,
        },
        F::ColliderRadius => match data.collider_2d.as_ref()?.shape {
            Shape2D::Ball { radius } | Shape2D::Capsule { radius, .. } => radius,
            _ => return None,
        },
        F::ColliderHalfHeight => match data.collider_2d.as_ref()?.shape {
            Shape2D::Capsule { half_height, .. } => half_height,
            _ => return None,
        },
        F::ColliderDensity => data.collider_2d.as_ref()?.density,
        F::ColliderFriction => data.collider_2d.as_ref()?.friction,
        F::ColliderRestitution => data.collider_2d.as_ref()?.restitution,
        F::ColliderOneWayDir(i) => data.collider_2d.as_ref()?.one_way?[slot(i, 2)],
        F::LayerOpacity(o) => data.layers_2d.as_ref()?.get(o)?.opacity,
        F::LayerParallax(o, i) => data.layers_2d.as_ref()?.get(o)?.parallax[slot(i, 2)],
        F::LayerOrigin(o, i) => data.layers_2d.as_ref()?.get(o)?.origin[slot(i, 2)],
    })
}

/// The scene's entry for draw layer `order`, made if it has none.
fn layer_entry(data: &mut EntityData, order: i32) -> Option<&mut automata_scene::Layer2D> {
    let layers = data.layers_2d.as_mut()?;
    if layers.get(order).is_none() {
        layers.layers.push(automata_scene::Layer2D::new(
            &format!("Layer {order}"),
            order,
        ));
    }
    layers.get_mut(order)
}

/// Writes a field (already clamped to its range; whole fields are
/// rounded). Returns whether the entity has it.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped first
pub fn set(data: &mut EntityData, field: Field2D, v: f32) -> bool {
    use Field2D as F;
    let v = if whole(field) { v.round() } else { v };
    let n = v as i64;
    let u = n.max(0) as u32;
    match field {
        F::LayerOpacity(o) | F::LayerParallax(o, _) | F::LayerOrigin(o, _) => {
            let Some(l) = layer_entry(data, o) else {
                return false;
            };
            match field {
                F::LayerOpacity(_) => l.opacity = v,
                F::LayerParallax(_, i) => l.parallax[slot(i, 2)] = v,
                F::LayerOrigin(_, i) => l.origin[slot(i, 2)] = v,
                _ => return false,
            }
        }
        F::SpriteSize(_)
        | F::SpriteColor(_)
        | F::SpriteLayer
        | F::SpriteColumns
        | F::SpriteRows
        | F::SpriteFrame => {
            let Some(s) = &mut data.sprite else {
                return false;
            };
            match field {
                F::SpriteSize(i) => s.size[slot(i, 2)] = v,
                F::SpriteColor(i) => s.color[slot(i, 4)] = v,
                F::SpriteLayer => s.layer = n as i32,
                F::SpriteColumns => s.columns = u,
                F::SpriteRows => s.rows = u,
                _ => s.frame = u,
            }
        }
        F::ClipFirst(i) | F::ClipLast(i) | F::ClipFps(i) => {
            let Some(clip) = data
                .sprite
                .as_mut()
                .and_then(|s| s.clips.get_mut(usize::from(i)))
            else {
                return false;
            };
            match field {
                F::ClipFirst(_) => clip.first = u,
                F::ClipLast(_) => clip.last = u,
                _ => clip.fps = v,
            }
        }
        F::TileWidth
        | F::TileHeight
        | F::TileSize
        | F::TileColumns
        | F::TileRows
        | F::TileLayer
        | F::TileColor(_) => {
            let Some(m) = &mut data.tilemap else {
                return false;
            };
            match field {
                // Resizing keeps what's painted, anchored bottom-left.
                F::TileWidth => m.resize(u, m.height),
                F::TileHeight => m.resize(m.width, u),
                F::TileSize => m.tile_size = v,
                F::TileColumns => m.columns = u,
                F::TileRows => m.rows = u,
                F::TileLayer => m.layer = n as i32,
                F::TileColor(i) => m.color[slot(i, 4)] = v,
                _ => {}
            }
        }
        F::AutoFirst(i) => {
            let Some(a) = data
                .tilemap
                .as_mut()
                .and_then(|m| m.autotiles.get_mut(usize::from(i)))
            else {
                return false;
            };
            a.first = u;
        }
        F::CameraHalfHeight => match &mut data.camera_2d {
            Some(c) => c.half_height = v,
            None => return false,
        },
        F::FollowSmoothing | F::FollowOffset(_) | F::FollowDeadZone(_) | F::FollowBounds(_) => {
            let Some(f) = &mut data.camera_follow_2d else {
                return false;
            };
            match field {
                F::FollowSmoothing => f.smoothing = v,
                F::FollowOffset(i) => f.offset[slot(i, 2)] = v,
                F::FollowDeadZone(i) => f.dead_zone[slot(i, 2)] = v,
                F::FollowBounds(i) => f.bounds[slot(i, 4)] = v,
                _ => {}
            }
        }
        F::ColliderExtents(_)
        | F::ColliderRadius
        | F::ColliderHalfHeight
        | F::ColliderDensity
        | F::ColliderFriction
        | F::ColliderRestitution
        | F::ColliderOneWayDir(_) => {
            let Some(c) = &mut data.collider_2d else {
                return false;
            };
            match (field, &mut c.shape) {
                (F::ColliderExtents(i), Shape2D::Cuboid { extents }) => {
                    extents[slot(i, 2)] = v;
                }
                (F::ColliderRadius, Shape2D::Ball { radius } | Shape2D::Capsule { radius, .. }) => {
                    *radius = v;
                }
                (F::ColliderHalfHeight, Shape2D::Capsule { half_height, .. }) => *half_height = v,
                (F::ColliderDensity, _) => c.density = v,
                (F::ColliderFriction, _) => c.friction = v,
                (F::ColliderRestitution, _) => c.restitution = v,
                (F::ColliderOneWayDir(i), _) => match &mut c.one_way {
                    Some(d) => d[slot(i, 2)] = v,
                    None => return false,
                },
                _ => return false,
            }
        }
    }
    true
}

/// Reads a checkbox, or `None` if the entity lacks it.
#[must_use]
pub fn get_flag(data: &EntityData, flag: Flag2D) -> Option<bool> {
    Some(match flag {
        Flag2D::SpriteFlipX => data.sprite.as_ref()?.flip_x,
        Flag2D::SpriteFlipY => data.sprite.as_ref()?.flip_y,
        Flag2D::SpritePixelated => data.sprite.as_ref()?.pixelated,
        Flag2D::ClipLoop(i) => data.sprite.as_ref()?.clips.get(usize::from(i))?.looping,
        Flag2D::TilePixelated => data.tilemap.as_ref()?.pixelated,
        Flag2D::TileCollide => data.tilemap.as_ref()?.collide,
        Flag2D::ColliderSensor => data.collider_2d.as_ref()?.sensor,
        Flag2D::ColliderEnabled => data.collider_2d.as_ref()?.enabled,
        Flag2D::ColliderOneWay => data.collider_2d.as_ref()?.one_way.is_some(),
        Flag2D::TileOneWay(v) => data.tilemap.as_ref()?.one_way.contains(&v),
        Flag2D::ColliderClosed => match data.collider_2d.as_ref()?.shape {
            Shape2D::Polyline { closed, .. } => closed,
            _ => return None,
        },
        Flag2D::LayerHidden(o) => data.layers_2d.as_ref()?.get(o)?.hidden,
        Flag2D::LayerLocked(o) => data.layers_2d.as_ref()?.get(o)?.locked,
        Flag2D::LayerRepeat(o) => data.layers_2d.as_ref()?.get(o)?.repeat_x,
    })
}

/// Flips a checkbox. Returns whether the entity has it.
pub fn toggle(data: &mut EntityData, flag: Flag2D) -> bool {
    match flag {
        Flag2D::LayerHidden(o) | Flag2D::LayerLocked(o) | Flag2D::LayerRepeat(o) => {
            let Some(l) = layer_entry(data, o) else {
                return false;
            };
            let v = match flag {
                Flag2D::LayerHidden(_) => &mut l.hidden,
                Flag2D::LayerLocked(_) => &mut l.locked,
                _ => &mut l.repeat_x,
            };
            *v = !*v;
            return true;
        }
        Flag2D::ColliderOneWay => {
            let Some(c) = &mut data.collider_2d else {
                return false;
            };
            c.one_way = crate::fields::toggled_one_way(c.one_way);
            return true;
        }
        Flag2D::TileOneWay(v) => {
            let Some(m) = &mut data.tilemap else {
                return false;
            };
            if v == 0 {
                return false;
            }
            if let Some(i) = m.one_way.iter().position(|&c| c == v) {
                m.one_way.remove(i);
            } else {
                m.one_way.push(v);
                m.one_way.sort_unstable();
            }
            return true;
        }
        _ => {}
    }
    let slot: Option<&mut bool> = match flag {
        Flag2D::SpriteFlipX => data.sprite.as_mut().map(|s| &mut s.flip_x),
        Flag2D::SpriteFlipY => data.sprite.as_mut().map(|s| &mut s.flip_y),
        Flag2D::SpritePixelated => data.sprite.as_mut().map(|s| &mut s.pixelated),
        Flag2D::ClipLoop(i) => data
            .sprite
            .as_mut()
            .and_then(|s| s.clips.get_mut(usize::from(i)))
            .map(|c| &mut c.looping),
        Flag2D::TilePixelated => data.tilemap.as_mut().map(|m| &mut m.pixelated),
        Flag2D::TileCollide => data.tilemap.as_mut().map(|m| &mut m.collide),
        Flag2D::ColliderSensor => data.collider_2d.as_mut().map(|c| &mut c.sensor),
        Flag2D::ColliderEnabled => data.collider_2d.as_mut().map(|c| &mut c.enabled),
        Flag2D::ColliderClosed => match data.collider_2d.as_mut().map(|c| &mut c.shape) {
            Some(Shape2D::Polyline { closed, .. }) => Some(closed),
            _ => None,
        },
        Flag2D::ColliderOneWay
        | Flag2D::TileOneWay(_)
        | Flag2D::LayerHidden(_)
        | Flag2D::LayerLocked(_)
        | Flag2D::LayerRepeat(_) => None,
    };
    match slot {
        Some(b) => {
            *b = !*b;
            true
        }
        None => false,
    }
}

/// The 2D collider's shape name.
#[must_use]
pub fn shape_label(data: &EntityData) -> Option<&'static str> {
    Some(data.collider_2d.as_ref()?.shape.label())
}

/// Box → Circle → Capsule → Polygon → Segment → Polyline → Box, keeping
/// about the same size. A polygon starts as the box around the shape, a
/// segment across its middle, a polyline as that segment bent upward.
pub fn cycle_shape(data: &mut EntityData) -> bool {
    use glam::Vec2;
    let Some(c) = &mut data.collider_2d else {
        return false;
    };
    let (lo, hi) = c.shape.bounds();
    let size = (hi - lo).max(Vec2::splat(0.1));
    let half = size * 0.5;
    c.shape = match &c.shape {
        Shape2D::Cuboid { extents } => Shape2D::Ball {
            radius: extents.max_element() * 0.5,
        },
        Shape2D::Ball { radius } => Shape2D::Capsule {
            half_height: radius * 0.5,
            radius: radius * 0.5,
        },
        Shape2D::Capsule { .. } => Shape2D::Polygon {
            points: vec![
                Vec2::new(-half.x, -half.y),
                Vec2::new(half.x, -half.y),
                Vec2::new(half.x, half.y),
                Vec2::new(-half.x, half.y),
            ],
        },
        Shape2D::Polygon { .. } => Shape2D::Segment {
            a: Vec2::new(-half.x, 0.0),
            b: Vec2::new(half.x, 0.0),
        },
        Shape2D::Segment { a, b } => Shape2D::Polyline {
            points: vec![
                *a,
                (*a + *b) * 0.5 + Vec2::new(0.0, a.distance(*b) * 0.25),
                *b,
            ],
            closed: false,
        },
        // A line's bounds are thin; the box keeps at least half a unit.
        Shape2D::Polyline { .. } => Shape2D::Cuboid {
            extents: size.max(Vec2::splat(0.5)),
        },
    };
    true
}

/// The polygon for **Outline From Sprite**: entity `id`'s sprite frame
/// traced round its opaque pixels, sized as the sprite is drawn (its size
/// times the entity's scale, since colliders don't scale) and placed
/// round the collider's offset.
///
/// # Errors
/// A short reason: no sprite or image, the file can't be read, or the
/// frame has no opaque pixels.
pub fn sprite_outline(doc: &crate::doc::Document, id: u64) -> Result<Vec<glam::Vec2>, String> {
    use glam::Vec2;
    let e = doc
        .index_of(id)
        .map(|i| &doc.entities[i])
        .ok_or("no such entity")?;
    let sprite = e.data.sprite.as_ref().ok_or("it has no Sprite")?;
    if sprite.image.is_empty() {
        return Err("the sprite has no image".into());
    }
    let file = doc.resolve(&sprite.image);
    let image = automata_assets::load_image_file(&file.to_string_lossy())?;
    let scale = e.data.transform.map_or([1.0; 3], |t| t.scale);
    let opts = automata_physics::shapes2d::ImageOutline {
        columns: sprite.columns,
        rows: sprite.rows,
        frame: sprite.frame,
        size: Vec2::new(
            sprite.size[0] * scale[0].abs(),
            sprite.size[1] * scale[1].abs(),
        ),
        flip_x: sprite.flip_x != (scale[0] < 0.0),
        flip_y: sprite.flip_y != (scale[1] < 0.0),
        ..Default::default()
    };
    let points = automata_physics::shapes2d::outline_from_image(&image, &opts)
        .ok_or("the sprite's frame has no opaque pixels")?;
    let offset = e
        .data
        .collider_2d
        .as_ref()
        .map_or(Vec2::ZERO, |c| Vec2::new(c.offset[0], c.offset[1]));
    Ok(points.into_iter().map(|p| p - offset).collect())
}

/// A change to the points of a 2D collider's polygon, segment or polyline
/// (dragged and double-clicked in the 2D view). Points are in the
/// collider's own axes.
#[derive(Debug, Clone, PartialEq)]
pub enum ShapeEdit {
    /// Point `n` moves here.
    Move(usize, glam::Vec2),
    /// A new point goes in at index `n` (a segment becomes a polyline).
    Insert(usize, glam::Vec2),
    /// Point `n` goes (a polygon keeps at least 3, a polyline 2).
    Remove(usize),
    /// Every point, at once (Outline From Sprite): the shape becomes a
    /// polygon through them.
    Polygon(Vec<glam::Vec2>),
}

impl ShapeEdit {
    /// Applies the edit; returns whether anything changed.
    pub fn apply(&self, data: &mut EntityData) -> bool {
        let Some(c) = &mut data.collider_2d else {
            return false;
        };
        if let Self::Polygon(points) = self {
            if points.len() < 3 {
                return false;
            }
            c.shape = Shape2D::Polygon {
                points: points.clone(),
            };
            return true;
        }
        if let (Self::Insert(n, p), Shape2D::Segment { a, b }) = (self, &c.shape) {
            let mut points = vec![*a, *b];
            points.insert((*n).min(2), *p);
            c.shape = Shape2D::Polyline {
                points,
                closed: false,
            };
            return true;
        }
        let max = automata_physics::shapes2d::MAX_POINTS;
        match (&mut c.shape, self) {
            (Shape2D::Segment { a, b }, Self::Move(n, p)) => {
                match n {
                    0 => *a = *p,
                    1 => *b = *p,
                    _ => return false,
                }
                true
            }
            (Shape2D::Polygon { points } | Shape2D::Polyline { points, .. }, Self::Move(n, p)) => {
                match points.get_mut(*n) {
                    Some(q) => {
                        *q = *p;
                        true
                    }
                    None => false,
                }
            }
            (
                Shape2D::Polygon { points } | Shape2D::Polyline { points, .. },
                Self::Insert(n, p),
            ) => {
                if *n > points.len() || points.len() >= max {
                    return false;
                }
                points.insert(*n, *p);
                true
            }
            (Shape2D::Polygon { points }, Self::Remove(n))
                if points.len() > 3 && *n < points.len() =>
            {
                points.remove(*n);
                true
            }
            (Shape2D::Polyline { points, .. }, Self::Remove(n))
                if points.len() > 2 && *n < points.len() =>
            {
                points.remove(*n);
                true
            }
            _ => false,
        }
    }
}

/// A 2D component edit that isn't a number or a checkbox: pictures,
/// names, and adding or removing clips and auto-tiles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit2D {
    /// The sprite's image (a path from the scene folder; "" = a plain
    /// rectangle).
    SpriteImage(String),
    /// The clip the sprite starts playing ("" = none: it shows its frame).
    SpritePlay(String),
    /// Adds a clip ("idle", "run" …: the next free name) over every frame.
    AddClip,
    /// Removes clip `n`.
    RemoveClip(usize),
    /// Renames clip `n` (the starting clip follows).
    RenameClip(usize, String),
    /// The tilemap's tileset image ("" = plain squares).
    Tileset(String),
    /// Adds an auto-tile after the plain tiles.
    AddAutoTile,
    /// Removes auto-tile `n`; its cells are emptied, later ones renumbered.
    RemoveAutoTile(usize),
    /// Adds a rule tile reading the rule file at this path.
    AddRuleTile(String),
    /// Auto-tile `n`'s rule file (\"\" makes it a 16-tile auto-tile again).
    AutoRules(usize, String),
    /// Empties every cell.
    ClearTiles,
    /// The entity the 2D camera follows, by name.
    FollowTarget(String),
}

/// Clip names offered in turn by [`Edit2D::AddClip`].
const CLIP_NAMES: [&str; 6] = ["idle", "run", "jump", "fall", "attack", "hurt"];

impl Edit2D {
    /// Applies the edit; returns whether the entity has what it edits.
    pub fn apply(&self, data: &mut EntityData) -> bool {
        match self {
            Self::SpriteImage(_)
            | Self::SpritePlay(_)
            | Self::AddClip
            | Self::RemoveClip(_)
            | Self::RenameClip(..) => {
                let Some(s) = &mut data.sprite else {
                    return false;
                };
                match self {
                    Self::SpriteImage(path) => s.image = path.replace('\\', "/"),
                    Self::SpritePlay(name) => s.play.clone_from(name),
                    Self::AddClip => {
                        let taken = |n: &str| s.clips.iter().any(|c| c.name == n);
                        let name = CLIP_NAMES
                            .iter()
                            .map(|n| (*n).to_string())
                            .chain((1..=s.clips.len() + 1).map(|i| format!("clip{i}")))
                            .find(|n| !taken(n))
                            .unwrap_or_default();
                        let last = (s.columns.max(1) * s.rows.max(1)).saturating_sub(1);
                        s.clips
                            .push(automata_scene::SpriteClip::new(&name, 0, last, 10.0));
                        if s.play.is_empty() && s.clips.len() == 1 {
                            s.play = name;
                        }
                    }
                    Self::RemoveClip(n) => {
                        if *n >= s.clips.len() {
                            return false;
                        }
                        let gone = s.clips.remove(*n);
                        if s.play == gone.name {
                            s.play.clear();
                        }
                    }
                    Self::RenameClip(n, name) => {
                        let name = name.trim();
                        if name.is_empty() || s.clips.iter().any(|c| c.name == name) {
                            return false;
                        }
                        let Some(clip) = s.clips.get_mut(*n) else {
                            return false;
                        };
                        if s.play == clip.name {
                            s.play = name.to_string();
                        }
                        clip.name = name.to_string();
                    }
                    _ => {}
                }
            }
            Self::Tileset(_)
            | Self::AddAutoTile
            | Self::RemoveAutoTile(_)
            | Self::ClearTiles
            | Self::AddRuleTile(_)
            | Self::AutoRules(..) => {
                let Some(m) = &mut data.tilemap else {
                    return false;
                };
                match self {
                    Self::Tileset(path) => m.tileset = path.replace('\\', "/"),
                    Self::AddAutoTile => {
                        let n = m.autotiles.len() + 1;
                        m.autotiles
                            .push(automata_scene::AutoTile::new(&format!("auto{n}"), 0));
                    }
                    Self::RemoveAutoTile(n) => {
                        if *n >= m.autotiles.len() {
                            return false;
                        }
                        m.autotiles.remove(*n);
                        // Cell -k-1 is auto-tile k: empty the removed
                        // one's cells and move later ones down.
                        let gone = -(i32::try_from(*n).unwrap_or(i32::MAX)) - 1;
                        for c in &mut m.cells {
                            if *c == gone {
                                *c = 0;
                            } else if *c < gone {
                                *c += 1;
                            }
                        }
                    }
                    Self::ClearTiles => m.clear(),
                    Self::AddRuleTile(path) => {
                        let path = path.replace('\\', "/");
                        let file = path.rsplit('/').next().unwrap_or_default().to_string();
                        let stem = file
                            .strip_suffix(automata_scene::RULES_EXT)
                            .unwrap_or(&file)
                            .to_string();
                        let name = if stem.is_empty() {
                            "rules".to_string()
                        } else {
                            stem
                        };
                        m.autotiles
                            .push(automata_scene::AutoTile::with_rules(&name, &path));
                    }
                    Self::AutoRules(n, path) => {
                        let Some(a) = m.autotiles.get_mut(*n) else {
                            return false;
                        };
                        a.rules = path.replace('\\', "/");
                    }
                    _ => {}
                }
            }
            Self::FollowTarget(name) => match &mut data.camera_follow_2d {
                Some(f) => f.target.clone_from(name),
                None => return false,
            },
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::ComponentKind;

    #[test]
    fn sprite_and_tilemap_numbers_round_and_resize() {
        let mut d = EntityData::default();
        assert_eq!(get(&d, Field2D::SpriteColumns), None);
        ComponentKind::Sprite.add_to(&mut d);
        ComponentKind::Tilemap.add_to(&mut d);
        assert!(set(&mut d, Field2D::SpriteColumns, 3.6));
        assert_eq!(d.sprite.as_ref().unwrap().columns, 4);
        assert!(set(&mut d, Field2D::SpriteSize(1), 2.5));
        assert_eq!(d.sprite.as_ref().unwrap().size, [1.0, 2.5]);
        assert!(!set(&mut d, Field2D::ClipFps(0), 8.0), "no clip yet");
        d.sprite
            .as_mut()
            .unwrap()
            .clips
            .push(automata_scene::SpriteClip::new("run", 0, 3, 10.0));
        assert!(set(&mut d, Field2D::ClipLast(0), 5.0));
        assert_eq!(get(&d, Field2D::ClipLast(0)), Some(5.0));
        assert!(toggle(&mut d, Flag2D::ClipLoop(0)));
        assert_eq!(get_flag(&d, Flag2D::ClipLoop(0)), Some(false));

        d.tilemap.as_mut().unwrap().set(0, 0, 2);
        assert!(set(&mut d, Field2D::TileWidth, 4.0));
        let m = d.tilemap.as_ref().unwrap();
        assert_eq!(
            (m.width, m.height, m.get(0, 0)),
            (4, 9, 2),
            "kept what's painted"
        );
    }

    #[test]
    fn collider_shapes_cycle_at_about_the_same_size() {
        let mut d = EntityData::default();
        ComponentKind::Collider2D.add_to(&mut d);
        assert_eq!(shape_label(&d), Some("Box"));
        assert_eq!(get(&d, Field2D::ColliderRadius), None);
        cycle_shape(&mut d);
        assert_eq!(shape_label(&d), Some("Circle"));
        assert_eq!(get(&d, Field2D::ColliderRadius), Some(0.5));
        cycle_shape(&mut d);
        assert_eq!(shape_label(&d), Some("Capsule"));
        cycle_shape(&mut d);
        assert_eq!(shape_label(&d), Some("Polygon"));
        let square = d.collider_2d.as_ref().unwrap().shape.points().unwrap();
        assert_eq!(square.len(), 4);
        assert_eq!(get(&d, Field2D::ColliderRadius), None);
        cycle_shape(&mut d);
        assert_eq!(shape_label(&d), Some("Segment"));
        assert_eq!(get_flag(&d, Flag2D::ColliderClosed), None);
        cycle_shape(&mut d);
        assert_eq!(shape_label(&d), Some("Polyline"));
        assert_eq!(get_flag(&d, Flag2D::ColliderClosed), Some(false));
        assert!(toggle(&mut d, Flag2D::ColliderClosed));
        assert_eq!(get_flag(&d, Flag2D::ColliderClosed), Some(true));
        cycle_shape(&mut d);
        assert_eq!(shape_label(&d), Some("Box"));
        assert_eq!(
            get(&d, Field2D::ColliderExtents(0)),
            Some(0.5),
            "as wide as the line"
        );
        assert_eq!(
            get(&d, Field2D::ColliderExtents(1)),
            Some(0.5),
            "not a sliver"
        );
    }

    #[test]
    fn shape_points_move_insert_and_remove_within_limits() {
        use glam::Vec2;
        let mut d = EntityData::default();
        ComponentKind::Collider2D.add_to(&mut d);
        assert!(
            !ShapeEdit::Move(0, Vec2::ONE).apply(&mut d),
            "a box has no points"
        );
        d.collider_2d.as_mut().unwrap().shape = Shape2D::Segment {
            a: Vec2::ZERO,
            b: Vec2::X,
        };
        assert!(ShapeEdit::Move(1, Vec2::new(2.0, 0.0)).apply(&mut d));
        assert!(!ShapeEdit::Move(2, Vec2::ZERO).apply(&mut d));
        assert!(
            !ShapeEdit::Remove(0).apply(&mut d),
            "a segment keeps both ends"
        );
        // A point added to a segment bends it into a polyline.
        assert!(ShapeEdit::Insert(1, Vec2::new(1.0, 1.0)).apply(&mut d));
        let shape = &d.collider_2d.as_ref().unwrap().shape;
        assert_eq!(shape.label(), "Polyline");
        assert_eq!(
            shape.points().unwrap(),
            [Vec2::ZERO, Vec2::new(1.0, 1.0), Vec2::new(2.0, 0.0)]
        );
        assert!(ShapeEdit::Remove(1).apply(&mut d));
        assert!(!ShapeEdit::Remove(0).apply(&mut d), "a polyline keeps two");
        assert!(!ShapeEdit::Polygon(vec![Vec2::ZERO, Vec2::X]).apply(&mut d));
        let tri = vec![Vec2::ZERO, Vec2::X, Vec2::Y];
        assert!(ShapeEdit::Polygon(tri).apply(&mut d));
        assert!(!ShapeEdit::Remove(0).apply(&mut d), "a polygon keeps three");
        assert!(ShapeEdit::Insert(3, Vec2::ONE).apply(&mut d));
        assert!(
            !ShapeEdit::Insert(9, Vec2::ONE).apply(&mut d),
            "past the end"
        );
        assert!(ShapeEdit::Remove(0).apply(&mut d));
        assert_eq!(
            d.collider_2d
                .as_ref()
                .unwrap()
                .shape
                .points()
                .unwrap()
                .len(),
            3
        );
    }

    #[test]
    fn outline_from_sprite_traces_the_opaque_pixels() {
        use crate::doc::Document;
        let root = std::env::temp_dir().join(format!("oberon-outline-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("art")).unwrap();
        // A 16×16 picture with an opaque triangle: the bottom row full,
        // narrowing to a point at the top (image rows run downward).
        let img = image::RgbaImage::from_fn(16, 16, |x, y| {
            let half = y.div_ceil(2);
            let inside = x + half >= 8 && x < 8 + half;
            image::Rgba([255, 255, 255, if inside { 255 } else { 0 }])
        });
        img.save(root.join("art/hill.png")).unwrap();
        let mut doc = Document::new();
        doc.path = Some(root.join("level.ron"));
        let i = doc.add_entity_named("Hill");
        let id = doc.entities[i].id;
        assert!(sprite_outline(&doc, id).unwrap_err().contains("Sprite"));
        doc.modify(id, false, |d| {
            ComponentKind::Sprite.add_to(d);
            ComponentKind::Collider2D.add_to(d);
            d.transform.as_mut().unwrap().scale = [2.0, 2.0, 1.0];
        });
        assert!(sprite_outline(&doc, id).unwrap_err().contains("no image"));
        doc.modify(id, false, |d| {
            d.sprite.as_mut().unwrap().image = "art/hill.png".into();
        });
        let points = sprite_outline(&doc, id).unwrap();
        assert!((3..=8).contains(&points.len()), "{points:?}");
        // Sprite size 1 × scale 2: it spans about -1..1 across the bottom
        // and comes to a point at the top.
        let (lo, hi) = points
            .iter()
            .fold((glam::Vec2::MAX, glam::Vec2::MIN), |(lo, hi), p| {
                (lo.min(*p), hi.max(*p))
            });
        assert!(
            (lo.x + 1.0).abs() < 0.15 && (hi.x - 1.0).abs() < 0.15,
            "{lo} {hi}"
        );
        assert!(
            (lo.y + 1.0).abs() < 0.15 && (hi.y - 1.0).abs() < 0.15,
            "{lo} {hi}"
        );
        let top = points.iter().max_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
        assert!(top.x.abs() < 0.3, "the point is at the top: {top}");
        let mut d = doc.entities[i].data.clone();
        assert!(ShapeEdit::Polygon(points).apply(&mut d));
        assert_eq!(shape_label(&d), Some("Polygon"));
        assert!(d.collider_2d.as_ref().unwrap().shape.problem().is_none());
        doc.modify(id, false, |d| {
            d.sprite.as_mut().unwrap().image = "art/missing.png".into();
        });
        assert!(sprite_outline(&doc, id).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn clips_are_added_named_renamed_and_removed() {
        let mut d = EntityData::default();
        ComponentKind::Sprite.add_to(&mut d);
        set(&mut d, Field2D::SpriteColumns, 4.0);
        assert!(Edit2D::AddClip.apply(&mut d));
        assert!(Edit2D::AddClip.apply(&mut d));
        let s = d.sprite.as_ref().unwrap();
        let names: Vec<_> = s.clips.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["idle", "run"]);
        assert_eq!(s.play, "idle", "the first clip plays from the start");
        assert_eq!(
            (s.clips[0].first, s.clips[0].last),
            (0, 3),
            "over every frame"
        );
        assert!(!Edit2D::RenameClip(1, "idle".into()).apply(&mut d), "taken");
        assert!(Edit2D::RenameClip(0, "stand".into()).apply(&mut d));
        assert_eq!(d.sprite.as_ref().unwrap().play, "stand");
        assert!(Edit2D::RemoveClip(0).apply(&mut d));
        let s = d.sprite.as_ref().unwrap();
        assert_eq!((s.clips.len(), s.play.as_str()), (1, ""));
    }

    #[test]
    fn removing_an_auto_tile_renumbers_the_cells() {
        let mut d = EntityData::default();
        ComponentKind::Tilemap.add_to(&mut d);
        Edit2D::AddAutoTile.apply(&mut d);
        Edit2D::AddAutoTile.apply(&mut d);
        let m = d.tilemap.as_mut().unwrap();
        m.set(0, 0, -1);
        m.set(1, 0, -2);
        m.set(2, 0, 3);
        assert!(Edit2D::RemoveAutoTile(0).apply(&mut d));
        let m = d.tilemap.as_ref().unwrap();
        assert_eq!((m.get(0, 0), m.get(1, 0), m.get(2, 0)), (0, -1, 3));
        assert_eq!(m.autotiles.len(), 1);
    }

    #[test]
    fn rule_tiles_are_added_by_file_and_switch_back_to_16_tiles() {
        let mut d = EntityData::default();
        ComponentKind::Tilemap.add_to(&mut d);
        assert!(Edit2D::AddRuleTile("sprites\\grass.rules.ron".into()).apply(&mut d));
        let a = d.tilemap.as_ref().unwrap().autotiles[0].clone();
        assert_eq!(
            (a.name.as_str(), a.rules.as_str()),
            ("grass", "sprites/grass.rules.ron")
        );
        assert!(Edit2D::AutoRules(0, String::new()).apply(&mut d));
        assert_eq!(d.tilemap.as_ref().unwrap().autotiles[0].rules, "");
        assert!(!Edit2D::AutoRules(3, "x.rules.ron".into()).apply(&mut d));
    }

    #[test]
    fn layer_fields_make_an_entry_for_a_layer_in_use() {
        let mut d = EntityData {
            layers_2d: Some(automata_scene::Layers2D::default()),
            ..EntityData::default()
        };
        assert_eq!(get(&d, Field2D::LayerOpacity(2)), None);
        assert!(set(&mut d, Field2D::LayerParallax(2, 0), 0.25));
        assert_eq!(get(&d, Field2D::LayerParallax(2, 0)), Some(0.25));
        assert_eq!(get(&d, Field2D::LayerOpacity(2)), Some(1.0));
        assert!(toggle(&mut d, Flag2D::LayerRepeat(2)));
        assert_eq!(get_flag(&d, Flag2D::LayerRepeat(2)), Some(true));
        assert_eq!(d.layers_2d.as_ref().unwrap().layers[0].name, "Layer 2");
        assert!(!set(
            &mut EntityData::default(),
            Field2D::LayerOpacity(0),
            0.5
        ));
    }
}
