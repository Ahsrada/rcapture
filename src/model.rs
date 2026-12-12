use std::collections::VecDeque;
use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2, SQRT_2};
use std::mem;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, PartialEq)]
pub enum Kind {
    Arrow,
    Line,
    Rectangle,
    Ellipse,
    Text(String),
}

impl Kind {
    pub fn constrained(&self, origin: Point, cursor: Point, min: Point, max: Point) -> Point {
        let dx = cursor.x - origin.x;
        let dy = cursor.y - origin.y;
        let width = dx.abs();
        let height = dy.abs();
        let direction = |delta: f32, start, upper| {
            if delta < 0.0 || (delta == 0.0 && start == upper) {
                -1.0
            } else {
                1.0
            }
        };
        let x = direction(dx, origin.x, max.x);
        let y = direction(dy, origin.y, max.y);
        let (x, y, extent) = match self {
            Kind::Rectangle | Kind::Ellipse => (x, y, width.max(height)),
            Kind::Arrow | Kind::Line => {
                // The octant boundary is halfway between an axis and a diagonal.
                let boundary = SQRT_2 - 1.0;
                let length = dx.hypot(dy);
                if height <= width * boundary {
                    (x, 0.0, length)
                } else if width <= height * boundary {
                    (0.0, y, length)
                } else {
                    (x, y, length * FRAC_1_SQRT_2)
                }
            }
            Kind::Text(_) => return cursor,
        };

        // Shrink along the snapped direction so reaching an edge keeps the angle or ratio.
        let mut near = 0.0_f32;
        let mut far = f32::INFINITY;
        for (start, direction, min, max) in
            [(origin.x, x, min.x, max.x), (origin.y, y, min.y, max.y)]
        {
            if direction != 0.0 {
                let from_min = (min - start) * direction;
                let from_max = (max - start) * direction;
                near = near.max(from_min.min(from_max));
                far = far.min(from_min.max(from_max));
            }
        }
        let extent = extent.max(near).min(far).max(0.0);
        Point {
            x: (origin.x + x * extent).clamp(min.x, max.x),
            y: (origin.y + y * extent).clamp(min.y, max.y),
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Mark {
    pub a: Point,
    pub b: Point,
    pub kind: Kind,
    pub color: u32,
    pub width: f32,
}

impl Mark {
    pub fn arrow_head(&self) -> [Point; 2] {
        let dx = self.b.x - self.a.x;
        let dy = self.b.y - self.a.y;
        let length = dx.hypot(dy);
        if length == 0.0 {
            return [self.b; 2];
        }

        let scale = (self.width * 4.0).min(length) / length;
        let base = Point {
            x: self.b.x - dx * scale,
            y: self.b.y - dy * scale,
        };
        [-0.5, 0.5].map(|side| Point {
            x: base.x - dy * scale * side,
            y: base.y + dx * scale * side,
        })
    }

    pub fn hit(&self, p: Point, tolerance: f32) -> bool {
        let reach = tolerance + self.width / 2.0;
        match &self.kind {
            Kind::Arrow => {
                if segment_distance(p, self.a, self.b) <= reach {
                    return true;
                }

                let [first, second] = self.arrow_head();
                let edges = [(self.b, first), (first, second), (second, self.b)];
                // The filled head lies on the same side of all three directed edges.
                edges
                    .iter()
                    .any(|&(a, b)| segment_distance(p, a, b) <= tolerance)
                    || (first != second
                        && edges
                            .iter()
                            .all(|&(a, b)| (b.x - a.x) * (p.y - a.y) <= (b.y - a.y) * (p.x - a.x)))
            }
            Kind::Line => segment_distance(p, self.a, self.b) <= reach,
            Kind::Ellipse => ellipse_distance(p, self.a, self.b) <= reach,
            Kind::Rectangle | Kind::Text(_) => {
                let dx = (self.a.x.min(self.b.x) - p.x).max(p.x - self.a.x.max(self.b.x));
                let dy = (self.a.y.min(self.b.y) - p.y).max(p.y - self.a.y.max(self.b.y));
                if matches!(self.kind, Kind::Text(_)) {
                    dx <= 0.0 && dy <= 0.0
                } else if dx <= 0.0 && dy <= 0.0 {
                    -dx.max(dy) <= reach
                } else {
                    dx.max(0.0).hypot(dy.max(0.0)) <= reach
                }
            }
        }
    }

    pub fn shift(&mut self, dx: f32, dy: f32) {
        self.a.x += dx;
        self.a.y += dy;
        self.b.x += dx;
        self.b.y += dy;
    }
}

fn segment_distance(p: Point, a: Point, b: Point) -> f32 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let length_squared = dx * dx + dy * dy;
    let x = p.x - a.x;
    let y = p.y - a.y;
    if length_squared == 0.0 {
        return x.hypot(y);
    }

    let t = ((x * dx + y * dy) / length_squared).clamp(0.0, 1.0);
    (x - dx * t).hypot(y - dy * t)
}

fn ellipse_distance(p: Point, a: Point, b: Point) -> f32 {
    let rx = (a.x - b.x).abs() / 2.0;
    let ry = (a.y - b.y).abs() / 2.0;
    let x = (p.x - (a.x + b.x) / 2.0).abs();
    let y = (p.y - (a.y + b.y) / 2.0).abs();
    let mut low = 0.0;
    let mut high = FRAC_PI_2;

    // In the first quadrant the distance derivative changes sign at most once.
    for _ in 0..24 {
        let angle = (low + high) / 2.0;
        let (sin, cos) = angle.sin_cos();
        if ry * cos * (ry * sin - y) < rx * sin * (rx * cos - x) {
            low = angle;
        } else {
            high = angle;
        }
    }

    let (sin, cos) = ((low + high) / 2.0).sin_cos();
    (rx * cos - x).hypot(ry * sin - y)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    Select,
    Arrow,
    Line,
    #[default]
    Rect,
    Oval,
    Text,
}

struct Edit {
    marks: Vec<Mark>,
    created_with: Option<Tool>,
}

#[derive(Default)]
pub struct Document {
    pub marks: Vec<Mark>,
    pub selected: Option<usize>,
    undo: VecDeque<Edit>,
    redo: Vec<Edit>,
    saved_marks: Vec<Mark>,
}

impl Document {
    pub fn record(&mut self) {
        self.record_before(self.marks.clone(), None);
    }

    pub fn record_before(&mut self, marks: Vec<Mark>, created_with: Option<Tool>) {
        if self.undo.len() == 64 {
            self.undo.pop_front();
        }
        self.undo.push_back(Edit {
            marks,
            created_with,
        });
        self.redo.clear();
    }

    pub fn undo(&mut self, tool: &mut Tool) -> bool {
        let Some(mut edit) = self.undo.pop_back() else {
            return false;
        };
        mem::swap(&mut self.marks, &mut edit.marks);
        self.selected = None;
        if let Some(previous) = edit.created_with {
            *tool = previous;
        }
        self.redo.push(edit);
        true
    }

    pub fn redo(&mut self, tool: &mut Tool) -> bool {
        let Some(mut edit) = self.redo.pop() else {
            return false;
        };
        mem::swap(&mut self.marks, &mut edit.marks);
        self.selected = None;
        if edit.created_with.is_some() {
            *tool = Tool::Select;
        }
        self.undo.push_back(edit);
        true
    }

    pub fn delete(&mut self) -> bool {
        let Some(index) = self
            .selected
            .take()
            .filter(|&index| index < self.marks.len())
        else {
            return false;
        };
        self.record();
        self.marks.remove(index);
        true
    }

    pub fn pick(&self, p: Point, tolerance: f32) -> Option<usize> {
        self.marks.iter().rposition(|mark| mark.hit(p, tolerance))
    }

    pub fn modified(&self) -> bool {
        self.marks != self.saved_marks
    }

    pub fn saved(&mut self) {
        self.saved_marks.clone_from(&self.marks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f32, y: f32) -> Point {
        Point { x, y }
    }

    #[test]
    fn rectangle_and_ellipse_use_the_larger_drag_dimension() {
        let origin = point(40.0, 40.0);
        let min = Point::default();
        let max = point(100.0, 100.0);
        for kind in [Kind::Rectangle, Kind::Ellipse] {
            for (cursor, expected) in [
                (point(50.0, 70.0), point(70.0, 70.0)),
                (point(10.0, 30.0), point(10.0, 10.0)),
                (point(50.0, 20.0), point(60.0, 20.0)),
                (origin, origin),
            ] {
                assert_eq!(kind.constrained(origin, cursor, min, max), expected);
            }
        }
    }

    #[test]
    fn line_and_arrow_snap_to_axes_and_diagonals() {
        let origin = Point::default();
        let min = point(-100.0, -100.0);
        let max = point(100.0, 100.0);
        let diagonal = 5.0 * FRAC_1_SQRT_2;
        for kind in [Kind::Line, Kind::Arrow] {
            for (cursor, expected) in [
                (point(40.0, 9.0), point(41.0, 0.0)),
                (point(9.0, -40.0), point(0.0, -41.0)),
                (point(-3.0, 4.0), point(-diagonal, diagonal)),
                (origin, origin),
            ] {
                assert_eq!(kind.constrained(origin, cursor, min, max), expected);
            }
        }
    }

    #[test]
    fn constrained_endpoints_fit_the_visible_bounds() {
        let min = Point::default();
        let max = point(100.0, 100.0);
        for kind in [Kind::Rectangle, Kind::Ellipse, Kind::Line, Kind::Arrow] {
            assert_eq!(
                kind.constrained(point(80.0, 50.0), point(97.0, 80.0), min, max),
                point(100.0, 70.0)
            );
        }
        assert_eq!(
            Kind::Rectangle.constrained(max, point(90.0, 100.0), min, max),
            point(90.0, 90.0)
        );
        assert_eq!(
            Kind::Line.constrained(point(-40.0, 0.0), point(1.0, 20.0), min, max),
            point(0.0, 40.0)
        );
        assert_eq!(
            Kind::Line.constrained(point(0.0, -10.0), point(100.0, 0.0), min, max),
            point(100.0, 0.0)
        );
    }

    #[test]
    fn deleting_a_selected_mark_can_be_undone_and_redone() {
        let mut document = Document::default();
        let mark = Mark {
            a: Point::default(),
            b: Point { x: 30.0, y: 30.0 },
            kind: Kind::Rectangle,
            color: 0xff0000,
            width: 2.0,
        };
        document.marks = vec![mark.clone(), mark];
        document.saved();

        let edge = Point { x: 15.0, y: 0.0 };
        document.selected = document.pick(edge, 1.0);
        assert_eq!(document.selected, Some(1));
        let mut tool = Tool::Line;
        assert!(document.delete());
        assert!(document.modified());
        assert!(document.undo(&mut tool));
        assert!(!document.modified());
        assert!(document.redo(&mut tool));
        assert_eq!(tool, Tool::Line);
        assert_eq!(document.pick(edge, 1.0), Some(0));
    }
}
