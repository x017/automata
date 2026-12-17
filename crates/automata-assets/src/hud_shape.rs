//! A HUD vector shape as scripts send it (`ctx.hud.shape`, and the styled
//! widgets of UI documents): the JSON object both runners read, Oberon's
//! Play from its runner's pipe and `run_scene` from the script API, so the
//! two draw the same thing.
//!
//! ```json
//! {"x": 10, "y": 20, "w": 200, "h": 60, "shape": "rect", "r": [12, 12, 12, 12],
//!  "fill": [0.1, 0.1, 0.1, 1], "grad": {"kind": "linear", "angle": 180,
//!  "stops": [[0, 1, 0, 0, 1], [1, 0, 0, 1, 1]]}, "bw": 2, "bc": [1, 1, 1, 0.3],
//!  "sh": [0, 6, 16, 0, 0, 0, 0, 0.4], "blur": 0, "o": 1, "srgb": true}
//! ```
//!
//! `x, y` is the box's top-left; `pts` (`x, y` pairs relative to it) are a
//! `path`'s or a `line`'s points; `grad` wins over `fill`; `sh` is offset
//! x, y, blur, spread and a colour; `srgb` says the colours are sRGB (UI
//! documents), blended as such and turned linear for drawing.

use automata_renderer::vector::{
    tessellate, tris_to_linear, ColorTri, Outline, Paint, Shadow, VectorStyle,
};

use crate::json::Json;

/// A parsed shape: its box, outline and style.
#[derive(Debug, Clone, PartialEq)]
pub struct HudShape {
    /// `x, y, w, h` in pixels (top-left origin).
    pub rect: [f32; 4],
    /// Its outline.
    pub outline: Outline,
    /// How it's painted.
    pub style: VectorStyle,
    /// The colours are sRGB.
    pub srgb: bool,
}

#[allow(clippy::cast_possible_truncation)]
fn num(v: &Json) -> Option<f32> {
    v.as_f64().map(|f| f as f32).filter(|f| f.is_finite())
}

fn color(v: Option<&Json>) -> Option<[f32; 4]> {
    let arr = v?.as_arr()?;
    let c: Vec<f32> = arr.iter().map(num).collect::<Option<_>>()?;
    match c.len() {
        3 => Some([c[0], c[1], c[2], 1.0]),
        4 => Some([c[0], c[1], c[2], c[3]]),
        _ => None,
    }
}

fn points(v: Option<&Json>) -> Vec<[f32; 2]> {
    let Some(arr) = v.and_then(Json::as_arr) else {
        return Vec::new();
    };
    let flat: Vec<f32> = arr.iter().filter_map(num).collect();
    flat.chunks_exact(2).map(|p| [p[0], p[1]]).collect()
}

/// A gradient: `{"kind": "linear" | "radial", "angle": degrees,
/// "stops": [[position, r, g, b, a], ...]}`.
#[must_use]
pub fn gradient(v: &Json) -> Option<Paint> {
    let stops: Vec<(f32, [f32; 4])> = v
        .get("stops")?
        .as_arr()?
        .iter()
        .filter_map(|s| {
            let s: Vec<f32> = s.as_arr()?.iter().map(num).collect::<Option<_>>()?;
            match s.len() {
                4 => Some((s[0], [s[1], s[2], s[3], 1.0])),
                5 => Some((s[0], [s[1], s[2], s[3], s[4]])),
                _ => None,
            }
        })
        .collect();
    if stops.is_empty() {
        return None;
    }
    Some(
        match v.get("kind").and_then(Json::as_str).unwrap_or("linear") {
            "radial" => Paint::Radial { stops },
            _ => Paint::Linear {
                angle: v.get("angle").and_then(num).unwrap_or(180.0),
                stops,
            },
        },
    )
}

impl HudShape {
    /// Reads a shape (`None`: not one).
    #[must_use]
    pub fn from_json(v: &Json) -> Option<Self> {
        let field = |k: &str| v.get(k).and_then(num);
        let rect = [
            field("x")?,
            field("y")?,
            field("w").unwrap_or(0.0).max(0.0),
            field("h").unwrap_or(0.0).max(0.0),
        ];
        let outline = match v.get("shape").and_then(Json::as_str).unwrap_or("rect") {
            "ellipse" => Outline::Ellipse,
            "path" => Outline::Polygon(points(v.get("pts"))),
            "line" => Outline::Polyline(points(v.get("pts"))),
            _ => {
                let radii = match v.get("r") {
                    Some(r) if r.as_arr().is_some() => r.as_floats::<4>().unwrap_or([0.0; 4]),
                    Some(r) => [num(r).unwrap_or(0.0); 4],
                    None => [0.0; 4],
                };
                Outline::Rect { radii }
            }
        };
        let fill = v
            .get("grad")
            .and_then(gradient)
            .or_else(|| color(v.get("fill")).map(Paint::Solid));
        let border = field("bw")
            .filter(|w| *w > 0.0)
            .map(|w| (w, color(v.get("bc")).unwrap_or([1.0; 4])));
        let shadow = v.get("sh").and_then(Json::as_floats::<8>).map(|s| Shadow {
            offset: [s[0], s[1]],
            blur: s[2].max(0.0),
            spread: s[3],
            color: [s[4], s[5], s[6], s[7]],
        });
        Some(Self {
            rect,
            outline,
            style: VectorStyle {
                fill,
                border,
                shadow,
                blur: field("blur").unwrap_or(0.0).max(0.0),
                opacity: field("o").unwrap_or(1.0),
            },
            srgb: v.get("srgb").and_then(Json::as_bool).unwrap_or(false),
        })
    }

    /// Its triangles, with linear colours.
    #[must_use]
    pub fn triangles(&self) -> Vec<ColorTri> {
        let mut tris = tessellate(self.rect, &self.outline, &self.style);
        if self.srgb {
            tris_to_linear(&mut tris);
        }
        tris
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_read_from_json() {
        let v = Json::parse(
            r#"{"x": 1, "y": 2, "w": 30, "h": 40, "shape": "rect", "r": 6,
                "grad": {"kind": "radial", "stops": [[0, 1, 1, 1], [1, 0, 0, 0, 0.5]]},
                "fill": [1, 0, 0, 1], "bw": 2, "sh": [0, 3, 8, 1, 0, 0, 0, 0.4], "o": 0.5}"#,
        )
        .unwrap();
        let s = HudShape::from_json(&v).unwrap();
        assert_eq!(s.rect, [1.0, 2.0, 30.0, 40.0]);
        assert_eq!(s.outline, Outline::Rect { radii: [6.0; 4] });
        assert!(matches!(s.style.fill, Some(Paint::Radial { ref stops }) if stops.len() == 2));
        assert_eq!(s.style.border, Some((2.0, [1.0; 4])));
        assert_eq!(s.style.shadow.unwrap().offset, [0.0, 3.0]);
        assert!((s.style.opacity - 0.5).abs() < 1e-6);
        assert_ne!(s.triangles().len(), 0);
        let line =
            Json::parse(r#"{"x": 0, "y": 0, "shape": "line", "pts": [0, 0, 10, 0, 10, 10]}"#)
                .unwrap();
        let s = HudShape::from_json(&line).unwrap();
        assert_eq!(
            s.outline,
            Outline::Polyline(vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]])
        );
        assert!(HudShape::from_json(&Json::parse("{}").unwrap()).is_none());
    }

    #[test]
    fn srgb_colours_are_drawn_linear() {
        let v = Json::parse(
            r#"{"x": 0, "y": 0, "w": 4, "h": 4, "fill": [0.5, 0.5, 0.5, 1], "srgb": true}"#,
        )
        .unwrap();
        let tris = HudShape::from_json(&v).unwrap().triangles();
        assert!((tris[0][0].color[0] - 0.214).abs() < 1e-3);
    }
}
