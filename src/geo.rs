//! Places and sizes, and the path language of the icons.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect { Rect { x, y, w, h } }

impl Rect {
    pub fn right(&self) -> f32 { self.x + self.w }
    pub fn bottom(&self) -> f32 { self.y + self.h }
    pub fn has(&self, x: f32, y: f32) -> bool { x >= self.x && y >= self.y && x < self.right() && y < self.bottom() }
    pub fn inset(&self, by: f32) -> Rect { rect(self.x + by, self.y + by, self.w - 2.0 * by, self.h - 2.0 * by) }
    pub fn moved(&self, x: f32, y: f32) -> Rect { rect(self.x + x, self.y + y, self.w, self.h) }
    pub fn times(&self, s: f32) -> Rect { rect(self.x * s, self.y * s, self.w * s, self.h * s) }
    pub fn meets(&self, o: &Rect) -> bool { self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom() }
    pub fn middle(&self) -> (f32, f32) { (self.x + self.w / 2.0, self.y + self.h / 2.0) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Move(f32, f32),
    Line(f32, f32),
    Curve([f32; 6]),
    /// Radius, large, clockwise, and where to.
    Arc(f32, bool, bool, f32, f32),
    Close,
}

/// Reads the part of the SVG path language that the icons use.
pub fn path(data: &str) -> Vec<Step> {
    let mut steps = Vec::new();
    let bytes = data.as_bytes();
    let mut i = 0;
    let number = |i: &mut usize| -> f32 {
        while *i < bytes.len() && matches!(bytes[*i], b' ' | b',') { *i += 1 }
        let start = *i;
        if *i < bytes.len() && matches!(bytes[*i], b'-' | b'+') { *i += 1 }
        let mut dot = false;
        while *i < bytes.len() && (bytes[*i].is_ascii_digit() || bytes[*i] == b'.' && !dot) {
            dot |= bytes[*i] == b'.';
            *i += 1;
        }
        data[start..*i].parse().unwrap_or(0.0)
    };
    let (mut x, mut y, mut sx, mut sy) = (0.0, 0.0, 0.0, 0.0);
    let (mut bx, mut by) = (0.0, 0.0);
    let mut verb = b'M';
    while i < bytes.len() {
        if matches!(bytes[i], b' ' | b',') { i += 1; continue }
        if bytes[i].is_ascii_alphabetic() {
            verb = bytes[i];
            i += 1;
        }
        let (ox, oy) = if verb.is_ascii_lowercase() { (x, y) } else { (0.0, 0.0) };
        let mut bend = false;
        match verb.to_ascii_uppercase() {
            b'M' => {
                (x, y) = (ox + number(&mut i), oy + number(&mut i));
                (sx, sy) = (x, y);
                steps.push(Step::Move(x, y));
                verb = if verb == b'm' { b'l' } else { b'L' };
            }
            b'L' => { (x, y) = (ox + number(&mut i), oy + number(&mut i)); steps.push(Step::Line(x, y)) }
            b'H' => { x = ox + number(&mut i); steps.push(Step::Line(x, y)) }
            b'V' => { y = oy + number(&mut i); steps.push(Step::Line(x, y)) }
            kind @ (b'C' | b'S') => {
                let (ax, ay) = if kind == b'C' { (ox + number(&mut i), oy + number(&mut i)) } else { (2.0 * x - bx, 2.0 * y - by) };
                (bx, by) = (ox + number(&mut i), oy + number(&mut i));
                (x, y) = (ox + number(&mut i), oy + number(&mut i));
                steps.push(Step::Curve([ax, ay, bx, by, x, y]));
                bend = true;
            }
            b'A' => {
                let r = number(&mut i);
                number(&mut i);
                number(&mut i);
                let large = number(&mut i) != 0.0;
                let clockwise = number(&mut i) != 0.0;
                (x, y) = (ox + number(&mut i), oy + number(&mut i));
                steps.push(Step::Arc(r, large, clockwise, x, y));
            }
            b'Z' => { (x, y) = (sx, sy); steps.push(Step::Close) }
            _ => break,
        }
        if !bend { (bx, by) = (x, y) }
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tight_numbers() {
        assert_eq!(path("M1.500-2l.5.25h-1z"), vec![Step::Move(1.5, -2.0), Step::Line(2.0, -1.75), Step::Line(1.0, -1.75), Step::Close]);
    }

    #[test]
    fn reads_arcs_and_smooth_curves() {
        assert_eq!(path("M12 21a8 8 0 1 0 0-16"), vec![Step::Move(12.0, 21.0), Step::Arc(8.0, true, false, 12.0, 5.0)]);
        assert_eq!(path("M0 0c1 0 2 1 2 2s1 2 2 2"), vec![Step::Move(0.0, 0.0), Step::Curve([1.0, 0.0, 2.0, 1.0, 2.0, 2.0]), Step::Curve([2.0, 3.0, 3.0, 4.0, 4.0, 4.0])]);
    }
}
