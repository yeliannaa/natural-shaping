//! Reversible edits to rectangles in the current photo's unsaved mask draft.
//! This module never reads, writes, or weakens saved/confirmed protection.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Edit {
    pub index: usize,
    pub before: [i32; 4],
    pub after: [i32; 4],
}

pub(crate) fn valid(rect: [i32; 4], size: [u32; 2]) -> bool {
    let [x, y, w, h] = rect;
    if x < 0 || y < 0 || w <= 0 || h <= 0 {
        return false;
    }
    let Some(right) = (x as u32).checked_add(w as u32) else { return false; };
    let Some(bottom) = (y as u32).checked_add(h as u32) else { return false; };
    right <= size[0] && bottom <= size[1]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_degenerate_overflow_and_outside_without_clipping() {
        let size = [100, 80];
        assert!(valid([0, 0, 100, 80], size));
        assert!(valid([25, 30, 10, 12], size));
        for r in [[-1, 0, 1, 1], [0, 0, 0, 1], [0, 0, 1, 0], [99, 0, 2, 1], [0, 79, 1, 2], [i32::MAX, 0, i32::MAX, 1]] {
            assert!(!valid(r, size), "{r:?}");
        }
    }
}
