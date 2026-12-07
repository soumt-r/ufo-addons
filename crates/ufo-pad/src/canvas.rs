//! Dual-hand stroke storage for UFO Pad.

pub const MIN_STEP_SQ: f32 = 4.0; // ignore < 2 px tremor to keep strokes light
const MAX_STROKES: usize = 512;

#[derive(Clone, Debug)]
pub struct Stroke {
    pub color: u32,
    pub width: f32,
    pub pts: Vec<(f32, f32)>,
}

#[derive(Default)]
pub struct Board {
    pub done: Vec<Stroke>,
    /// Independent in-progress stroke per pointer (mouse, left hand, right hand).
    pub active: [Option<Stroke>; 3],
}

impl Board {
    pub fn begin(&mut self, pointer: usize, x: f32, y: f32, color: u32, width: f32) {
        self.finish(pointer);
        self.active[pointer] = Some(Stroke { color, width, pts: vec![(x, y)] });
    }

    /// Append a point if it moved at least 2 px from the previous one.
    pub fn push(&mut self, pointer: usize, x: f32, y: f32) -> bool {
        let Some(st) = self.active[pointer].as_mut() else { return false };
        if let Some(&(px, py)) = st.pts.last() {
            let (dx, dy) = (x - px, y - py);
            if dx * dx + dy * dy < MIN_STEP_SQ {
                return false;
            }
        }
        st.pts.push((x, y));
        true
    }

    pub fn finish(&mut self, pointer: usize) -> bool {
        let Some(st) = self.active[pointer].take() else { return false };
        if !st.pts.is_empty() {
            if self.done.len() >= MAX_STROKES {
                self.done.remove(0);
            }
            self.done.push(st);
        }
        true
    }

    pub fn undo(&mut self) -> bool {
        self.done.pop().is_some()
    }

    pub fn clear(&mut self) -> bool {
        let had = !self.done.is_empty() || self.active.iter().any(Option::is_some);
        self.done.clear();
        self.active = [None, None, None];
        had
    }

    pub fn is_empty(&self) -> bool {
        self.done.is_empty() && self.active.iter().all(Option::is_none)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dual_hands_draw_independently_and_filter_jitter() {
        let mut b = Board::default();
        b.begin(1, 10.0, 10.0, 0xffffff, 4.0);
        b.begin(2, 50.0, 50.0, 0x7cf2c9, 6.0);
        assert!(!b.push(1, 10.5, 10.5)); // < 2 px ignored
        assert!(b.push(1, 15.0, 12.0));
        assert!(b.push(2, 60.0, 55.0));
        assert!(b.finish(1));
        assert!(b.finish(2));
        assert_eq!(b.done.len(), 2);
        assert_eq!(b.done[0].pts.len(), 2);
        assert_eq!(b.done[1].pts.len(), 2);
    }

    #[test]
    fn undo_and_clear_work() {
        let mut b = Board::default();
        b.begin(0, 0.0, 0.0, 0xffffff, 3.0);
        b.finish(0);
        assert!(!b.is_empty());
        assert!(b.undo());
        assert!(b.is_empty());
        assert!(!b.undo());
        b.begin(0, 1.0, 1.0, 0xffffff, 3.0);
        assert!(b.clear());
        assert!(b.is_empty());
    }
}
