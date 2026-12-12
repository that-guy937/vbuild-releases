//! Vector icons drawn with the painter, so they stay sharp at any scale and do
//! not depend on symbol fonts.

use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, epaint, pos2, vec2};

use super::theme;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    New,
    Open,
    Save,
    SaveAs,
    Import,
    Export,
    Undo,
    Redo,
    Attach,
    Erase,
    Paint,
    Fill,
    Pick,
    Select,
    Move,
    SelectVoxels,
    MoveVoxels,
    Mirror,
    Repeat,
    Brush,
    BoxShape,
    Line,
    Duplicate,
    Delete,
    Merge,
    Rotate,
    Flip,
    Trim,
    Resize,
    Ground,
    Eye,
    EyeOff,
    Isolate,
    Front,
    Side,
    Top,
    Iso,
    Frame,
    Perspective,
    Grid,
    Bounds,
    Panel,
    Palette,
    Check,
    Hammer,
    Help,
    Settings,
}

const GREEN: Color32 = Color32::from_rgb(105, 205, 125);
const RED: Color32 = Color32::from_rgb(240, 110, 110);
const AMBER: Color32 = Color32::from_rgb(240, 190, 80);

struct Pen<'a> {
    painter: &'a Painter,
    rect: Rect,
    color: Color32,
    width: f32,
    faded: bool,
}

impl Pen<'_> {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        pos2(
            self.rect.left() + x * self.rect.width(),
            self.rect.top() + y * self.rect.height(),
        )
    }

    fn tone(&self, c: Color32) -> Color32 {
        if self.faded { self.color } else { c }
    }

    fn line(&self, points: &[(f32, f32)], color: Color32) {
        let points: Vec<Pos2> = points.iter().map(|(x, y)| self.at(*x, *y)).collect();
        self.painter
            .add(Shape::line(points, Stroke::new(self.width, self.tone(color))));
    }

    fn closed(&self, points: &[(f32, f32)], color: Color32) {
        let points: Vec<Pos2> = points.iter().map(|(x, y)| self.at(*x, *y)).collect();
        self.painter
            .add(Shape::closed_line(points, Stroke::new(self.width, self.tone(color))));
    }

    /// Filled convex polygon.
    fn fill(&self, points: &[(f32, f32)], color: Color32) {
        let points: Vec<Pos2> = points.iter().map(|(x, y)| self.at(*x, *y)).collect();
        self.painter
            .add(Shape::convex_polygon(points, self.tone(color), Stroke::NONE));
    }

    fn rect(&self, x0: f32, y0: f32, x1: f32, y1: f32, color: Color32) {
        self.painter.rect_stroke(
            Rect::from_min_max(self.at(x0, y0), self.at(x1, y1)),
            1.0,
            Stroke::new(self.width, self.tone(color)),
            StrokeKind::Middle,
        );
    }

    fn block(&self, x0: f32, y0: f32, x1: f32, y1: f32, color: Color32) {
        self.painter.rect_filled(
            Rect::from_min_max(self.at(x0, y0), self.at(x1, y1)),
            1.0,
            self.tone(color),
        );
    }

    fn circle(&self, x: f32, y: f32, r: f32, color: Color32) {
        self.painter.add(epaint::CircleShape::stroke(
            self.at(x, y),
            r * self.rect.width(),
            Stroke::new(self.width, self.tone(color)),
        ));
    }

    fn dot(&self, x: f32, y: f32, r: f32, color: Color32) {
        self.painter
            .circle_filled(self.at(x, y), r * self.rect.width(), self.tone(color));
    }

    /// Arrow head with its tip at `(x, y)` pointing along `(dx, dy)`.
    fn head(&self, x: f32, y: f32, dx: f32, dy: f32, color: Color32) {
        let d = vec2(dx, dy).normalized() * 0.2;
        let side = vec2(-d.y, d.x) * 0.75;
        self.fill(
            &[
                (x, y),
                (x - d.x + side.x, y - d.y + side.y),
                (x - d.x - side.x, y - d.y - side.y),
            ],
            color,
        );
    }

    /// An isometric cube with the chosen faces highlighted: top, left, right.
    fn cube(&self, highlight: [bool; 3], color: Color32) {
        let top = [(0.5, 0.08), (0.88, 0.29), (0.5, 0.5), (0.12, 0.29)];
        let left = [(0.12, 0.29), (0.5, 0.5), (0.5, 0.94), (0.12, 0.72)];
        let right = [(0.5, 0.5), (0.88, 0.29), (0.88, 0.72), (0.5, 0.94)];
        for (face, on) in [top, left, right].iter().zip(highlight) {
            if on {
                self.fill(face, color);
            }
            self.closed(face, self.color);
        }
    }
}

/// Draws `icon` inside the square `rect`. `faded` renders it all in `color`.
pub fn draw(painter: &Painter, rect: Rect, icon: Icon, color: Color32, faded: bool) {
    let accent = theme::current().theme.accent;
    let p = Pen {
        painter,
        rect,
        color,
        width: (rect.width() / 16.0).max(1.2),
        faded,
    };
    let c = color;
    match icon {
        Icon::New => {
            p.closed(&[(0.2, 0.08), (0.6, 0.08), (0.8, 0.3), (0.8, 0.92), (0.2, 0.92)], c);
            p.line(&[(0.5, 0.42), (0.5, 0.74)], GREEN);
            p.line(&[(0.34, 0.58), (0.66, 0.58)], GREEN);
        }
        Icon::Open => {
            p.line(&[(0.1, 0.82), (0.1, 0.2), (0.38, 0.2), (0.48, 0.32), (0.82, 0.32), (0.82, 0.46)], AMBER);
            p.closed(&[(0.1, 0.82), (0.26, 0.46), (0.96, 0.46), (0.82, 0.82)], AMBER);
        }
        Icon::Save | Icon::SaveAs => {
            p.closed(&[(0.12, 0.12), (0.74, 0.12), (0.88, 0.26), (0.88, 0.88), (0.12, 0.88)], accent);
            p.rect(0.3, 0.12, 0.68, 0.36, c);
            p.rect(0.26, 0.56, 0.74, 0.88, c);
            if icon == Icon::SaveAs {
                p.line(&[(0.52, 0.8), (0.96, 0.36)], AMBER);
                p.line(&[(0.46, 0.92), (0.52, 0.8)], AMBER);
            }
        }
        Icon::Import => {
            p.line(&[(0.14, 0.58), (0.14, 0.88), (0.86, 0.88), (0.86, 0.58)], c);
            p.line(&[(0.5, 0.08), (0.5, 0.6)], GREEN);
            p.head(0.5, 0.7, 0.0, 1.0, GREEN);
        }
        Icon::Export => {
            p.line(&[(0.14, 0.58), (0.14, 0.88), (0.86, 0.88), (0.86, 0.58)], c);
            p.line(&[(0.5, 0.22), (0.5, 0.7)], accent);
            p.head(0.5, 0.08, 0.0, -1.0, accent);
        }
        Icon::Undo => {
            p.line(&[(0.2, 0.42), (0.6, 0.42), (0.78, 0.5), (0.82, 0.64), (0.72, 0.78), (0.54, 0.82)], c);
            p.head(0.1, 0.42, -1.0, 0.0, c);
        }
        Icon::Redo => {
            p.line(&[(0.8, 0.42), (0.4, 0.42), (0.22, 0.5), (0.18, 0.64), (0.28, 0.78), (0.46, 0.82)], c);
            p.head(0.9, 0.42, 1.0, 0.0, c);
        }
        Icon::Attach => {
            p.cube([true, false, false], Color32::from_rgb(70, 140, 90));
            p.line(&[(0.78, 0.66), (0.78, 1.0)], GREEN);
            p.line(&[(0.61, 0.83), (0.95, 0.83)], GREEN);
        }
        Icon::Erase => {
            p.fill(&[(0.1, 0.62), (0.32, 0.4), (0.58, 0.66), (0.4, 0.86), (0.3, 0.86)], RED);
            p.closed(&[(0.1, 0.62), (0.58, 0.14), (0.88, 0.44), (0.46, 0.86), (0.3, 0.86)], c);
            p.line(&[(0.46, 0.86), (0.9, 0.86)], c);
        }
        Icon::Paint => {
            p.line(&[(0.9, 0.1), (0.46, 0.54)], c);
            p.fill(&[(0.4, 0.46), (0.56, 0.62), (0.44, 0.8), (0.24, 0.86), (0.12, 0.9), (0.18, 0.76), (0.24, 0.58)], accent);
        }
        Icon::Fill => {
            p.closed(&[(0.12, 0.5), (0.46, 0.16), (0.78, 0.48), (0.44, 0.82)], c);
            p.fill(&[(0.12, 0.5), (0.78, 0.48), (0.44, 0.82)], AMBER);
            p.line(&[(0.46, 0.16), (0.3, 0.04)], c);
            p.dot(0.88, 0.76, 0.09, AMBER);
            p.line(&[(0.88, 0.56), (0.88, 0.7)], AMBER);
        }
        Icon::Pick => {
            p.line(&[(0.12, 0.88), (0.2, 0.68), (0.58, 0.3)], c);
            p.line(&[(0.12, 0.88), (0.32, 0.8), (0.7, 0.42)], c);
            p.fill(&[(0.52, 0.22), (0.6, 0.14), (0.86, 0.4), (0.78, 0.48)], accent);
            p.dot(0.78, 0.22, 0.14, accent);
        }
        Icon::Select => {
            p.fill(&[(0.24, 0.08), (0.8, 0.56), (0.5, 0.6)], c);
            p.fill(&[(0.24, 0.08), (0.5, 0.6), (0.24, 0.8)], c);
            p.line(&[(0.48, 0.58), (0.66, 0.92)], c);
        }
        Icon::Move => {
            p.line(&[(0.5, 0.16), (0.5, 0.84)], c);
            p.line(&[(0.16, 0.5), (0.84, 0.5)], c);
            p.head(0.5, 0.02, 0.0, -1.0, accent);
            p.head(0.5, 0.98, 0.0, 1.0, accent);
            p.head(0.02, 0.5, -1.0, 0.0, accent);
            p.head(0.98, 0.5, 1.0, 0.0, accent);
        }
        Icon::SelectVoxels => {
            for (a, corner, b) in [
                ((0.1, 0.34), (0.1, 0.1), (0.34, 0.1)),
                ((0.66, 0.1), (0.9, 0.1), (0.9, 0.34)),
                ((0.1, 0.66), (0.1, 0.9), (0.34, 0.9)),
                ((0.66, 0.9), (0.9, 0.9), (0.9, 0.66)),
            ] {
                p.line(&[a, corner, b], accent);
            }
            p.block(0.36, 0.36, 0.64, 0.64, c);
        }
        Icon::MoveVoxels => {
            p.line(&[(0.5, 0.16), (0.5, 0.84)], c);
            p.line(&[(0.16, 0.5), (0.84, 0.5)], c);
            p.head(0.5, 0.02, 0.0, -1.0, accent);
            p.head(0.5, 0.98, 0.0, 1.0, accent);
            p.head(0.02, 0.5, -1.0, 0.0, accent);
            p.head(0.98, 0.5, 1.0, 0.0, accent);
            p.block(0.38, 0.38, 0.62, 0.62, AMBER);
        }
        Icon::Mirror => {
            // A shape, the mirror line and the faint reflection.
            for y in [0.04, 0.28, 0.52, 0.76] {
                p.line(&[(0.5, y), (0.5, y + 0.16)], c);
            }
            p.fill(&[(0.04, 0.82), (0.34, 0.18), (0.34, 0.82)], accent);
            p.closed(&[(0.96, 0.82), (0.66, 0.18), (0.66, 0.82)], c);
        }
        Icon::Repeat => {
            p.block(0.02, 0.56, 0.3, 0.84, accent);
            p.block(0.36, 0.38, 0.64, 0.66, accent.gamma_multiply(0.65));
            p.rect(0.7, 0.2, 0.98, 0.48, c);
        }
        Icon::Brush => {
            p.dot(0.5, 0.5, 0.24, accent);
            p.circle(0.5, 0.5, 0.4, c);
        }
        Icon::BoxShape => {
            p.block(0.2, 0.26, 0.8, 0.74, accent.gamma_multiply(0.45));
            p.rect(0.14, 0.2, 0.86, 0.8, c);
        }
        Icon::Line => {
            p.line(&[(0.18, 0.82), (0.82, 0.18)], c);
            p.dot(0.18, 0.82, 0.11, accent);
            p.dot(0.82, 0.18, 0.11, accent);
        }
        Icon::Duplicate => {
            p.rect(0.1, 0.1, 0.64, 0.64, c);
            p.rect(0.36, 0.36, 0.9, 0.9, accent);
        }
        Icon::Delete => {
            p.line(&[(0.12, 0.24), (0.88, 0.24)], RED);
            p.line(&[(0.36, 0.24), (0.4, 0.1), (0.6, 0.1), (0.64, 0.24)], RED);
            p.line(&[(0.22, 0.24), (0.28, 0.92), (0.72, 0.92), (0.78, 0.24)], RED);
            p.line(&[(0.42, 0.4), (0.43, 0.76)], c);
            p.line(&[(0.58, 0.4), (0.57, 0.76)], c);
        }
        Icon::Merge => {
            p.block(0.08, 0.08, 0.52, 0.52, accent.gamma_multiply(0.7));
            p.block(0.48, 0.48, 0.92, 0.92, accent.gamma_multiply(0.7));
            p.closed(&[(0.08, 0.08), (0.52, 0.08), (0.52, 0.48), (0.92, 0.48), (0.92, 0.92), (0.48, 0.92), (0.48, 0.52), (0.08, 0.52)], c);
        }
        Icon::Rotate => {
            p.line(&[(0.82, 0.5), (0.74, 0.74), (0.5, 0.84), (0.26, 0.74), (0.16, 0.5), (0.26, 0.26), (0.5, 0.16), (0.66, 0.2)], c);
            p.head(0.86, 0.28, 1.0, 0.7, accent);
        }
        Icon::Flip => {
            p.fill(&[(0.08, 0.8), (0.38, 0.2), (0.38, 0.8)], accent);
            p.closed(&[(0.92, 0.8), (0.62, 0.2), (0.62, 0.8)], c);
            p.line(&[(0.5, 0.08), (0.5, 0.92)], c);
        }
        Icon::Trim => {
            p.line(&[(0.1, 0.32), (0.1, 0.1), (0.32, 0.1)], c);
            p.line(&[(0.68, 0.1), (0.9, 0.1), (0.9, 0.32)], c);
            p.line(&[(0.9, 0.68), (0.9, 0.9), (0.68, 0.9)], c);
            p.line(&[(0.32, 0.9), (0.1, 0.9), (0.1, 0.68)], c);
            p.block(0.3, 0.3, 0.7, 0.7, accent);
        }
        Icon::Resize => {
            p.rect(0.1, 0.44, 0.56, 0.9, c);
            p.line(&[(0.5, 0.5), (0.82, 0.18)], accent);
            p.head(0.92, 0.08, 1.0, -1.0, accent);
        }
        Icon::Ground => {
            p.line(&[(0.5, 0.06), (0.5, 0.52)], accent);
            p.head(0.5, 0.7, 0.0, 1.0, accent);
            p.line(&[(0.1, 0.82), (0.9, 0.82)], c);
        }
        Icon::Eye | Icon::EyeOff | Icon::Isolate => {
            p.closed(&[(0.06, 0.5), (0.28, 0.28), (0.5, 0.22), (0.72, 0.28), (0.94, 0.5), (0.72, 0.72), (0.5, 0.78), (0.28, 0.72)], c);
            p.dot(0.5, 0.5, 0.14, if icon == Icon::Isolate { AMBER } else { accent });
            if icon == Icon::EyeOff {
                p.line(&[(0.14, 0.9), (0.86, 0.1)], RED);
            }
        }
        Icon::Front => p.cube([false, true, false], accent),
        Icon::Side => p.cube([false, false, true], accent),
        Icon::Top => p.cube([true, false, false], accent),
        Icon::Iso => p.cube([true, true, true], accent.gamma_multiply(0.5)),
        Icon::Frame => {
            p.line(&[(0.1, 0.32), (0.1, 0.1), (0.32, 0.1)], c);
            p.line(&[(0.68, 0.1), (0.9, 0.1), (0.9, 0.32)], c);
            p.line(&[(0.9, 0.68), (0.9, 0.9), (0.68, 0.9)], c);
            p.line(&[(0.32, 0.9), (0.1, 0.9), (0.1, 0.68)], c);
            p.circle(0.5, 0.5, 0.18, accent);
        }
        Icon::Perspective => {
            p.closed(&[(0.32, 0.2), (0.68, 0.2), (0.94, 0.82), (0.06, 0.82)], c);
            p.line(&[(0.5, 0.2), (0.5, 0.82)], accent);
            p.line(&[(0.19, 0.51), (0.81, 0.51)], accent);
        }
        Icon::Grid => {
            for v in [0.12, 0.37, 0.63, 0.88] {
                p.line(&[(v, 0.12), (v, 0.88)], c);
                p.line(&[(0.12, v), (0.88, v)], c);
            }
        }
        Icon::Bounds => {
            p.rect(0.1, 0.34, 0.66, 0.9, accent);
            p.rect(0.34, 0.1, 0.9, 0.66, c);
            p.line(&[(0.1, 0.34), (0.34, 0.1)], c);
            p.line(&[(0.66, 0.34), (0.9, 0.1)], c);
            p.line(&[(0.66, 0.9), (0.9, 0.66)], c);
        }
        Icon::Panel => {
            p.rect(0.08, 0.14, 0.92, 0.86, c);
            p.block(0.62, 0.18, 0.88, 0.82, accent);
        }
        Icon::Palette => {
            let colours = [RED, AMBER, GREEN, accent];
            for y in 0..3 {
                for x in 0..3 {
                    let (px, py) = (0.1 + x as f32 * 0.28, 0.1 + y as f32 * 0.28);
                    p.block(px, py, px + 0.23, py + 0.23, colours[(x + y * 2) % 4]);
                }
            }
        }
        Icon::Check => {
            p.circle(0.5, 0.5, 0.42, c);
            p.line(&[(0.28, 0.52), (0.44, 0.68), (0.74, 0.34)], GREEN);
        }
        Icon::Hammer => {
            p.line(&[(0.14, 0.9), (0.6, 0.44)], AMBER);
            p.fill(&[(0.42, 0.18), (0.58, 0.06), (0.94, 0.44), (0.8, 0.56)], c);
        }
        Icon::Settings => {
            // A cog: eight teeth around a ring.
            for i in 0..8 {
                let (sin, cos) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                let point = |r: f32| (0.5 + cos * r, 0.5 + sin * r);
                p.line(&[point(0.28), point(0.45)], c);
            }
            p.circle(0.5, 0.5, 0.28, c);
            p.dot(0.5, 0.5, 0.1, accent);
        }
        Icon::Help => {
            p.circle(0.5, 0.5, 0.42, c);
            p.line(&[(0.37, 0.39), (0.41, 0.29), (0.52, 0.26), (0.63, 0.34), (0.61, 0.45), (0.5, 0.54), (0.5, 0.62)], accent);
            p.dot(0.5, 0.74, 0.055, accent);
        }
    }
}
