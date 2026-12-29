//! The streets of the map, which the server downloads around each center.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Streets {
    Ready,
    Coming,
    Failed,
}
