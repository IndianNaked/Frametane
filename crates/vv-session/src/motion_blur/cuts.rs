//! Cuts inside a clip (a recording already edited), from the frames
//! themselves.

/// Cells of a `Signature`, per side.
const GRID: usize = 16;

/// A frame reduced to the mean luma of a grid of cells.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Signature([[u8; GRID]; GRID]);

impl Signature {
    pub(super) fn of(luma: &[u8], width: usize, height: usize) -> Self {
        let mut cells = [[0; GRID]; GRID];
        for (cy, row) in cells.iter_mut().enumerate() {
            let ys = cy * height / GRID..(cy + 1) * height / GRID;
            for (cx, cell) in row.iter_mut().enumerate() {
                let xs = cx * width / GRID..(cx + 1) * width / GRID;
                let (mut sum, mut count) = (0u64, 0u64);
                for y in ys.clone().step_by(4) {
                    for &v in luma[y * width..][xs.clone()].iter().step_by(4) {
                        sum += u64::from(v);
                        count += 1;
                    }
                }
                *cell = (sum / count.max(1)) as u8;
            }
        }
        Self(cells)
    }

    /// Mean difference of the cells, each against the closest of those
    /// around it in `other`: a fast pan moves cells, a cut changes them.
    fn distance(&self, other: &Self) -> f32 {
        let mut total = 0u32;
        for (y, row) in self.0.iter().enumerate() {
            for (x, cell) in row.iter().enumerate() {
                let near = |c: usize| c.saturating_sub(2)..(c + 3).min(GRID);
                total += near(y)
                    .flat_map(|ny| near(x).map(move |nx| (ny, nx)))
                    .map(|(ny, nx)| u32::from(cell.abs_diff(other.0[ny][nx])))
                    .min()
                    .unwrap_or(0);
            }
        }
        total as f32 / (GRID * GRID) as f32
    }

    fn change(&self, other: &Self) -> f32 {
        self.distance(other).max(other.distance(self))
    }
}

/// Least change of a cut, in 8-bit levels.
const CUT: f32 = 6.0;
/// And how many times the changes just before and after it: a flash or a
/// shake changes several frames in a row.
const SPIKE: f32 = 3.0;

/// Whether the picture cuts between `around[1]` and `around[2]`, given the
/// frame before and the one after them (missing at the ends of the media).
pub(super) fn is_cut(around: [Option<Signature>; 4]) -> bool {
    let [before, Some(left), Some(right), after] = around else {
        return false;
    };
    let change = left.change(&right);
    let calm = |a: Option<Signature>, b: Signature| a.is_none_or(|a| a.change(&b) * SPIKE < change);
    change > CUT && calm(before, left) && calm(after, right)
}

#[cfg(test)]
#[path = "../tests/motion_blur/cuts.rs"]
mod tests;
