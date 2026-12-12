//! 2D layers: names and looks for the draw layers that sprites and
//! tilemaps already have (their `layer` number).
//!
//! A scene keeps its layers in one [`Layers2D`] component, usually on an
//! entity called "Layers". Each [`Layer2D`] names a draw layer and sets how
//! everything on it is drawn: its opacity, its **parallax** (how much of
//! the camera's movement it follows, for backgrounds that seem far away or
//! foregrounds that seem close) and whether it **repeats** sideways to
//! fill the view. Show and lock are for the editor: the game draws hidden
//! layers, and nothing in the game is locked.
//!
//! Parallax only moves what's drawn. Colliders and positions stay where
//! they are, so parallax layers are for scenery.

use glam::Vec2;
use serde::{Deserialize, Serialize};

/// One draw layer's name and look.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layer2D {
    /// Shown in the editor's Layers panel.
    pub name: String,
    /// The draw layer: sprites and tilemaps with this `layer` are on it.
    /// Higher layers draw over lower ones.
    pub order: i32,
    /// Multiplied with the alpha of everything on the layer (0..1).
    pub opacity: f32,
    /// How much of the camera's movement the layer follows, across and
    /// up: 1 moves with the level, 0 stays put on screen (a far sky),
    /// above 1 passes faster (a near foreground).
    pub parallax: [f32; 2],
    /// Where the camera sees the layer exactly as placed (parallax moves
    /// it by the camera's distance from here).
    pub origin: [f32; 2],
    /// Each sprite and tilemap on the layer repeats side by side to fill
    /// the view (endless backgrounds).
    pub repeat_x: bool,
    /// Hidden in the editor (the game still draws it).
    pub hidden: bool,
    /// Locked in the editor: what's on it can't be picked or painted.
    pub locked: bool,
}

impl Default for Layer2D {
    fn default() -> Self {
        Self {
            name: "Layer".into(),
            order: 0,
            opacity: 1.0,
            parallax: [1.0, 1.0],
            origin: [0.0, 0.0],
            repeat_x: false,
            hidden: false,
            locked: false,
        }
    }
}

impl Layer2D {
    /// A plain layer `name` on draw layer `order`.
    #[must_use]
    pub fn new(name: &str, order: i32) -> Self {
        Self {
            name: name.into(),
            order,
            ..Self::default()
        }
    }

    /// How far parallax moves what's drawn on the layer when the camera
    /// looks at `camera`.
    #[must_use]
    pub fn offset(&self, camera: Vec2) -> Vec2 {
        let (p, o) = (Vec2::from(self.parallax), Vec2::from(self.origin));
        (camera - o) * (Vec2::ONE - p)
    }

    /// Whether parallax moves it at all.
    #[must_use]
    pub fn has_parallax(&self) -> bool {
        (Vec2::from(self.parallax) - Vec2::ONE).abs().max_element() > 1e-6
    }
}

/// A scene's 2D layers (see the module docs).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Layers2D {
    /// The layers, in any order (each names a different draw layer).
    pub layers: Vec<Layer2D>,
    /// Drawn for the editor: hidden layers are left out, and parallax and
    /// repeats are off so everything shows where it is. Not saved.
    #[serde(skip)]
    pub editing: bool,
}

impl Layers2D {
    /// From a list of layers.
    #[must_use]
    pub fn new(layers: Vec<Layer2D>) -> Self {
        Self {
            layers,
            editing: false,
        }
    }

    /// The layer for draw layer `order`.
    #[must_use]
    pub fn get(&self, order: i32) -> Option<&Layer2D> {
        self.layers.iter().find(|l| l.order == order)
    }

    /// The layer for draw layer `order`, to change.
    pub fn get_mut(&mut self, order: i32) -> Option<&mut Layer2D> {
        self.layers.iter_mut().find(|l| l.order == order)
    }

    /// The layer called `name`.
    #[must_use]
    pub fn named(&self, name: &str) -> Option<&Layer2D> {
        self.layers.iter().find(|l| l.name == name)
    }

    /// Whether draw layer `order` is locked in the editor.
    #[must_use]
    pub fn locked(&self, order: i32) -> bool {
        self.get(order).is_some_and(|l| l.locked)
    }

    /// Whether draw layer `order` is hidden in the editor.
    #[must_use]
    pub fn hidden(&self, order: i32) -> bool {
        self.get(order).is_some_and(|l| l.hidden)
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;

    #[test]
    fn parallax_moves_by_the_cameras_distance_from_the_origin() {
        let mut sky = Layer2D::new("Sky", -10);
        assert_eq!(sky.offset(Vec2::new(30.0, 4.0)), Vec2::ZERO, "no parallax");
        sky.parallax = [0.25, 0.0];
        sky.origin = [10.0, 0.0];
        // 20 across from the origin, the sky follows 75 % of it; it keeps
        // all the camera's movement up and down.
        assert_eq!(sky.offset(Vec2::new(30.0, 4.0)), Vec2::new(15.0, 4.0));
        assert!(sky.has_parallax());
        let layers = Layers2D::new(vec![
            sky,
            Layer2D {
                locked: true,
                ..Layer2D::new("Ground", 0)
            },
        ]);
        assert_eq!(layers.get(-10).unwrap().name, "Sky");
        assert!(layers.locked(0) && !layers.locked(-10) && !layers.hidden(0));
        assert_eq!(layers.named("Ground").unwrap().order, 0);
        let text = ron::to_string(&layers).unwrap();
        assert!(!text.contains("editing"), "{text}");
        let back: Layers2D = ron::from_str("(layers: [(name: \"Sky\", order: -10)])").unwrap();
        assert_eq!(back.layers[0].opacity, 1.0, "defaults fill in");
    }
}
