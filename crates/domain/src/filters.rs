//! How long lists are searched and read.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A part of a list, newest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page<T> {
    pub rows: Vec<T>,
    /// The last row, to ask for the ones after it. Nothing when there are no more.
    pub next: Option<Uuid>,
}

impl<T> Page<T> {
    pub const SIZE: usize = 100;

    /// From one row more than what fits, which tells that there are others.
    pub fn of(mut rows: Vec<T>, id: impl Fn(&T) -> Uuid) -> Self {
        let has_more = rows.len() > Self::SIZE;
        rows.truncate(Self::SIZE);
        Self { next: rows.last().map(id).filter(|_| has_more), rows }
    }
}

/// The value of a filter by quadrant for what has none.
pub const NO_QUADRANT: &str = "none";

/// What the lists of a center can be searched by.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Choices {
    /// By code.
    pub quadrants: Vec<(Uuid, String)>,
    /// By name, with those who left, because their work is still there.
    pub people: Vec<(Uuid, String)>,
}
