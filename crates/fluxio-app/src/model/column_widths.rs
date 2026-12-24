//! Widths of the columns of the commit list, in pixels at 100 % zoom.

/// A column whose width can be chosen; the message takes the room that is left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SizedColumn {
    Refs,
    Graph,
    Author,
    Date,
    Sha,
}

/// Widths chosen by the user; `None` is the width the column has at first.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ColumnWidths {
    pub refs: Option<f32>,
    pub graph: Option<f32>,
    pub author: Option<f32>,
    pub date: Option<f32>,
    pub sha: Option<f32>,
}

impl ColumnWidths {
    pub fn get(&self, column: SizedColumn) -> Option<f32> {
        match column {
            SizedColumn::Refs => self.refs,
            SizedColumn::Graph => self.graph,
            SizedColumn::Author => self.author,
            SizedColumn::Date => self.date,
            SizedColumn::Sha => self.sha,
        }
    }

    /// `None` gives the column its first width back.
    pub fn set(&mut self, column: SizedColumn, width: Option<f32>) {
        let slot = match column {
            SizedColumn::Refs => &mut self.refs,
            SizedColumn::Graph => &mut self.graph,
            SizedColumn::Author => &mut self.author,
            SizedColumn::Date => &mut self.date,
            SizedColumn::Sha => &mut self.sha,
        };
        *slot = width;
    }
}
