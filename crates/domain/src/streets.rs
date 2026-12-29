//! The streets of the map, which the server downloads around each center.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Streets {
    Ready,
    Coming,
    Failed,
    /// This center does not say where it is, so nobody knows which streets it needs.
    Unplaced {
        id: Uuid,
        name: String,
    },
}
