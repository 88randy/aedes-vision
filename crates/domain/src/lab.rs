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
    pub code: String,
    pub point_name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub collected_at: OffsetDateTime,
    pub is_received: bool,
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

/// In pixels of the photo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EggCount {
    pub id: Uuid,
    pub marks: Vec<Mark>,
    pub counted_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub counted_at: OffsetDateTime,
    /// Why it no longer counts.
    pub void_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewCount {
    pub visit_id: Uuid,
    pub photo_id: Uuid,
    pub marks: Vec<Mark>,
    pub corrects: Option<Correction>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Correction {
    pub count_id: Uuid,
    pub reason: String,
}
