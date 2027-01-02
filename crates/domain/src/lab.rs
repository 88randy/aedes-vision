//! From a sealed bag to a saved count.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

/// Far above what fits on a paddle.
pub const MAX_MARKS: usize = 5_000;
pub const MAX_PHOTO_BYTES: usize = 25 * 1024 * 1024;

/// A bag without a count.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingBag {
    pub visit_id: Uuid,
    pub code: String,
    pub point_code: String,
    pub point_name: String,
    pub collected_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub collected_at: OffsetDateTime,
    /// What the person saw in the paddle.
    pub has_eggs: bool,
}

/// How many bags wait for the lab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BagsLeft {
    pub to_count: i64,
    pub on_the_way: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bag {
    pub visit_id: Uuid,
    pub code: String,
    pub point_code: String,
    pub point_name: String,
    pub collected_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub collected_at: OffsetDateTime,
    /// What the field staff saw.
    pub has_eggs: bool,
    /// The one of the valid count, or the newest.
    pub photo: Option<Photo>,
    /// The valid one first. The rest were corrected.
    pub counts: Vec<EggCount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Photo {
    pub id: Uuid,
    pub width: i32,
    pub height: i32,
}

/// One egg, in pixels of the photo: a point, or a box from its upper left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub x: i32,
    pub y: i32,
    /// Width and height of a box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<(i32, i32)>,
}

impl Mark {
    pub fn fits(&self, width: i32, height: i32) -> bool {
        let (w, h) = self.size.unwrap_or_default();
        let is_real = self.size.is_none() || (w > 0 && h > 0);
        let end = |start: i32, length: i32| start.checked_add(length);
        is_real
            && self.x >= 0
            && self.y >= 0
            && end(self.x, w).is_some_and(|x| x <= width)
            && end(self.y, h).is_some_and(|y| y <= height)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EggCount {
    pub id: Uuid,
    pub marks: Vec<Mark>,
    pub counted_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub counted_at: OffsetDateTime,
    /// Seconds of work on the photo, without pauses.
    pub active_s: Option<i32>,
    /// Of these eggs, the ones that hatched. Empty where the lab did not watch them hatch: suppression
    /// programmes need the rate, replacement ones do not.
    pub hatched: Option<i32>,
    /// Why it no longer counts.
    pub void_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewCount {
    pub visit_id: Uuid,
    pub photo_id: Uuid,
    pub marks: Vec<Mark>,
    #[serde(default)]
    pub active_s: Option<i32>,
    #[serde(default)]
    pub hatched: Option<i32>,
    pub corrects: Option<Correction>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Correction {
    pub count_id: Uuid,
    pub reason: String,
}
