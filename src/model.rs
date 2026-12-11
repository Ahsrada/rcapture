use std::collections::VecDeque;
use std::f32::consts::FRAC_PI_2;
use std::mem;

#[derive(Clone, Copy, Default, PartialEq)]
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

#[derive(Default)]
pub struct Document {
    pub marks: Vec<Mark>,
    pub selected: Option<usize>,
    undo: VecDeque<Vec<Mark>>,
    redo: Vec<Vec<Mark>>,
    saved_marks: Vec<Mark>,
}

impl Document {
    pub fn record(&mut self) {
        self.record_before(self.marks.clone());
    }

    pub fn record_before(&mut self, marks: Vec<Mark>) {
        if self.undo.len() == 64 {
            self.undo.pop_front();
        }
        self.undo.push_back(marks);
        self.redo.clear();
    }

    pub fn undo(&mut self) {
        if let Some(marks) = self.undo.pop_back() {
            self.redo.push(mem::replace(&mut self.marks, marks));
            self.selected = None;
        }
    }

    pub fn redo(&mut self) {
        if let Some(marks) = self.redo.pop() {
            self.undo.push_back(mem::replace(&mut self.marks, marks));
            self.selected = None;
        }
    }

    pub fn delete(&mut self) {
        if let Some(index) = self
            .selected
            .take()
            .filter(|&index| index < self.marks.len())
        {
            self.record();
            self.marks.remove(index);
        }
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
        document.delete();
        assert!(document.modified());
        document.undo();
        assert!(!document.modified());
        document.redo();
        assert_eq!(document.pick(edge, 1.0), Some(0));
    }
}
