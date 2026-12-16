//! The result of analysing a model's behaviour with `bpmn_soundness/3`.

use std::fmt;

use serde::{Deserialize, Serialize};

/// What the bounded token game found out about a rendered model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Behaviour {
    /// Every run can end properly, no activity is dead and no tokens pile
    /// up. Always `false` if [`truncated`](Self::truncated).
    pub sound: bool,
    /// The number of explored states.
    pub states: u32,
    /// The state limit was reached, so the findings are incomplete.
    pub truncated: bool,
    /// What is wrong, or worth a look.
    pub findings: Vec<Finding>,
}

impl Behaviour {
    /// The findings that make the model unsound.
    pub fn errors(&self) -> impl Iterator<Item = &Finding> {
        self.findings.iter().filter(|finding| !finding.is_warning())
    }

    /// The findings that do not affect soundness.
    pub fn warnings(&self) -> impl Iterator<Item = &Finding> {
        self.findings.iter().filter(|finding| finding.is_warning())
    }
}

/// One finding of the behavioural analysis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Finding {
    /// No run of the model ends without tokens left behind.
    NoProperEnd,
    /// A run gets stuck with tokens waiting before these elements.
    Deadlock {
        /// The nodes the stuck tokens wait at.
        waiting: Vec<String>,
    },
    /// Some runs can no longer end, without being stuck, e.g. in a loop
    /// without exit.
    CannotComplete,
    /// No run executes this activity.
    DeadActivity {
        /// The activity's id.
        activity: String,
    },
    /// Tokens (or messages) pile up without bound at this element.
    Unbounded {
        /// A sequence flow, message flow or node id.
        element: String,
    },
    /// Two tokens can be on this sequence flow at once: the work after it
    /// may be done twice (a possible lack of synchronisation).
    MultipleTokens {
        /// The sequence flow's id.
        flow: String,
    },
}

impl Finding {
    /// Whether the finding leaves the model sound.
    #[must_use]
    pub fn is_warning(&self) -> bool {
        matches!(self, Self::MultipleTokens { .. })
    }

    /// The ids of the diagram elements the finding is about.
    #[must_use]
    pub fn elements(&self) -> &[String] {
        match self {
            Self::NoProperEnd | Self::CannotComplete => &[],
            Self::Deadlock { waiting } => waiting,
            Self::DeadActivity { activity: id }
            | Self::Unbounded { element: id }
            | Self::MultipleTokens { flow: id } => std::slice::from_ref(id),
        }
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoProperEnd => write!(f, "no run reaches an end without leaving tokens behind"),
            Self::Deadlock { waiting } => {
                write!(f, "a run gets stuck waiting at {}", waiting.join(", "))
            }
            Self::CannotComplete => {
                write!(f, "some runs can never end (a loop without a way out?)")
            }
            Self::DeadActivity { activity } => write!(f, "{activity} is never executed"),
            Self::Unbounded { element } => write!(f, "tokens pile up without limit at {element}"),
            Self::MultipleTokens { flow } => write!(
                f,
                "{flow} can carry two tokens at once, so what follows may run twice"
            ),
        }
    }
}
