//! Which model an agent uses, and how hard it thinks.

use serde::{Deserialize, Serialize};

/// A model that an agent offers for a new task.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Model {
    /// What the agent calls it, for `Choice::model`.
    pub id: String,
    /// What a person reads.
    pub name: String,
    /// Weakest first. Empty when the model has no efforts to choose from.
    pub efforts: Vec<String>,
    /// The one it uses when nobody chooses, if the agent tells it.
    pub effort: Option<String>,
}

/// What a person chose for a new task. None leaves it to the agent.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Choice {
    pub model: Option<String>,
    pub effort: Option<String>,
}
