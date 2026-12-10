//! Which line of one column of the conflict editor faces a line of another.

/// Rows that face each other in the three columns, in order: the edges of each chunk.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineMap {
    anchors: Vec<[usize; 3]>,
}

impl LineMap {
    pub fn new(anchors: Vec<[usize; 3]>) -> Self {
        Self { anchors }
    }

    /// The row of column `to` facing `row` of column `from`; linear between two anchors.
    pub fn map(&self, from: usize, to: usize, row: f64) -> f64 {
        let at = |i: usize, column: usize| self.anchors[i][column] as f64;
        let Some(first) = self.anchors.first() else {
            return row;
        };
        if row < first[from] as f64 {
            return row - first[from] as f64 + first[to] as f64;
        }
        for i in 1..self.anchors.len() {
            let (start, end) = (at(i - 1, from), at(i, from));
            // An empty span faces a jump: the row goes on to the next span.
            if row < end && end > start {
                let part = (row - start) / (end - start);
                return at(i - 1, to) + part * (at(i, to) - at(i - 1, to));
            }
        }
        let last = self.anchors.len() - 1;
        row - at(last, from) + at(last, to)
    }
}
