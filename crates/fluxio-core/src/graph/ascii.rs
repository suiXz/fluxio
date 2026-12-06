use super::row::{GraphRow, Segment};

/// Draws rows as text, one line per row followed by its label (used by tests and debugging).
pub fn render_ascii(rows: &[GraphRow], labels: &[&str]) -> String {
    assert_eq!(rows.len(), labels.len(), "one label per row");
    let width = rows.iter().map(GraphRow::width).max().unwrap_or(1);
    let mut out = String::new();
    for (row, label) in rows.iter().zip(labels) {
        let graph: String = draw_row(row, width).into_iter().collect();
        let line = format!("{graph}  {label}");
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

fn draw_row(row: &GraphRow, width: usize) -> Vec<char> {
    let mut cells = vec![' '; 2 * width - 1];
    let node = 2 * row.lane;

    for segment in &row.segments {
        if let Segment::Through { lane } = *segment {
            cells[2 * lane] = '|';
        }
    }
    let edges: Vec<(usize, char)> = row
        .segments
        .iter()
        .filter_map(|s| match *s {
            Segment::ToNode { from_lane } => Some((2 * from_lane, '\'')),
            Segment::FromNode { to_lane } => Some((2 * to_lane, '.')),
            Segment::Through { .. } => None,
        })
        .collect();
    for &(end, _) in &edges {
        for cell in &mut cells[node.min(end) + 1..node.max(end)] {
            *cell = if *cell == '|' || *cell == '+' {
                '+'
            } else {
                '-'
            };
        }
    }
    for &(end, mark) in &edges {
        cells[end] = mark;
    }
    cells[node] = '*';
    cells
}
