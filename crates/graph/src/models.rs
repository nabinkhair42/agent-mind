//! Which model an agent uses, how hard it thinks, and what a person chose for a task.

use crate::modes::Mode;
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

/// What a person chose for a new task, where None leaves it to the agent, or what a session last used, where None is
/// not known.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Choice {
    pub model: Option<String>,
    pub effort: Option<String>,
    /// One of the agent's `modes`. A session's node does not hold it.
    #[serde(default)]
    pub mode: Option<String>,
}

impl Choice {
    /// Leaves out what cannot be the name of a model or an effort.
    pub fn new(model: Option<&str>, effort: Option<&str>) -> Self {
        let known = |id: Option<&str>| id.filter(|id| is_id(id)).map(String::from);
        Self { model: known(model), effort: known(effort), mode: None }
    }

    /// Refuses what `new` leaves out, with a sentence for the user.
    pub fn check(&self) -> Result<(), String> {
        for (id, what) in [(&self.model, "a model"), (&self.effort, "an effort"), (&self.mode, "a mode")] {
            if id.as_deref().is_some_and(|id| !is_id(id)) {
                return Err(format!("That is not the name of {what}."));
            }
        }
        Ok(())
    }

    /// As it stands in the body of a session's node: the model, then the effort. Empty when neither is known.
    pub fn body(&self) -> String {
        let [model, effort] = [&self.model, &self.effort].map(|id| id.as_deref().unwrap_or_default());
        format!("{model}\n{effort}").trim_end().into()
    }

    /// The other way round. A teammate can have written it.
    pub fn from_body(body: &str) -> Self {
        let mut lines = body.split('\n');
        Self::new(lines.next(), lines.next())
    }
}

/// One thing that a person chose for the next message of a session.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Pick {
    /// With its effort.
    Model(Model, Option<String>),
    Mode(Mode),
}

impl Pick {
    pub fn choice(&self) -> Choice {
        match self {
            Self::Model(model, effort) => {
                Choice { model: Some(model.id.clone()), effort: effort.clone(), ..Choice::default() }
            }
            Self::Mode(mode) => Choice { mode: Some(mode.id.clone()), ..Choice::default() },
        }
    }

    /// Whether both are a model, or both a mode.
    pub fn is_like(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }

    /// Whether both are the same, whatever their names say.
    pub fn is(&self, other: &Self) -> bool {
        self.choice() == other.choice()
    }

    /// Whether a message with this choice brings it.
    pub fn is_in(&self, choice: &Choice) -> bool {
        match self {
            Self::Model(..) => Choice { mode: None, ..choice.clone() } == self.choice(),
            Self::Mode(mode) => choice.mode.as_ref() == Some(&mode.id),
        }
    }
}

/// Whether a session works with this model and effort, as its own record says it. That can add to the name of the model how
/// much it reads, and not every agent writes the effort down.
pub fn is_used(model: &Model, effort: Option<&str>, used: Option<&str>, used_effort: Option<&str>) -> bool {
    used.is_some_and(|used| same(&model.name, used))
        && (used_effort.is_none() || effort.is_none() || effort == used_effort)
}

/// Whether two names mean one model: they can differ in what stands in brackets behind them.
pub fn same(one: &str, other: &str) -> bool {
    let bare = |name: &str| {
        name.split([' ', '(', '['])
            .filter(|word| !word.is_empty() && !word.ends_with([')', ']']))
            .map(String::from)
            .collect::<Vec<_>>()
    };
    bare(one) == bare(other)
}

/// Whether a text can be the id of a model, an effort or a mode. It ends up on a command line and can come from another computer,
/// so it can neither be an option nor end the quotes around it. VS Code puts a `~` into the id of a model of the person's own.
pub fn is_id(id: &str) -> bool {
    (1..=100).contains(&id.len())
        && !id.starts_with('-')
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_:/[]@~".contains(&b))
}

/// A readable name for an id: `claude-opus-5-5` is Claude Opus 5.5, and `gpt-6-sol` is GPT 6 Sol. A date in it is left
/// out. This is a rule and no list, so a new model needs no update. An id it cannot read stays as it is.
pub fn name(id: &str) -> String {
    let last = id.rsplit('/').next().unwrap_or(id).split('@').next().unwrap_or(id);
    let (words, extra) = last.split_at(last.find('[').unwrap_or(last.len()));
    if words.contains(':') {
        return id.into(); // Such as Amazon's, which hold a region and a version.
    }
    let digits = |word: &str| word.bytes().all(|b| b.is_ascii_digit());
    let mut name = String::new();
    let mut number = false;
    for word in words.split('-').filter(|word| !word.is_empty() && !(word.len() == 8 && digits(word))) {
        let short = digits(word) && word.len() < 3;
        if !name.is_empty() {
            name.push(if short && number { '.' } else { ' ' });
        }
        number = short;
        let letters = word.bytes().all(|b| b.is_ascii_alphabetic());
        if letters && !word.to_ascii_lowercase().contains(['a', 'e', 'i', 'o', 'u', 'y']) {
            name += &word.to_ascii_uppercase(); // Nobody can say it as a word.
        } else {
            name.extend(word.chars().take(1).map(|c| c.to_ascii_uppercase()));
            name.extend(word.chars().skip(1));
        }
    }
    if !extra.is_empty() && !name.is_empty() {
        name = format!("{name} {extra}");
    }
    if name.is_empty() { id.into() } else { name }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_becomes_a_name_by_rule() {
        for (id, want) in [
            ("claude-opus-5-5", "Claude Opus 5.5"),
            ("claude-sonnet-4-5-20250929", "Claude Sonnet 4.5"),
            ("claude-3-5-haiku-20241022", "Claude 3.5 Haiku"),
            ("claude-opus-4-6[1m]", "Claude Opus 4.6 [1m]"),
            ("claude-opus-4-5@20251101", "Claude Opus 4.5"),
            ("gpt-6.3-astra", "GPT 6.3 Astra"),
            ("gpt-oss-120b", "GPT Oss 120b"),
            ("moonshotai/kimi-k2.5", "Kimi K2.5"),
            ("us.anthropic.claude-opus-4-5-20251101-v1:0", "us.anthropic.claude-opus-4-5-20251101-v1:0"),
            ("o3", "O3"),
            ("20250101", "20250101"),
            ("[]", "[]"),
        ] {
            assert_eq!(name(id), want, "{id}");
        }
    }

    #[test]
    fn only_a_short_plain_id_is_one() {
        for good in ["opus", "opus[1m]", "gpt-6.3-astra", "eu.anthropic.claude-v1:0", "projects/x/models/y@1", "xhigh"]
        {
            assert!(is_id(good), "{good}");
        }
        let long = "a".repeat(101);
        for bad in [
            "",
            "-",
            "--dangerously-skip-permissions",
            "a b",
            "a\"b",
            "a'b",
            "a=b",
            "a\\b",
            "a\nb",
            "a,b",
            "$(id)",
            "é",
            "<synthetic>",
            &long,
        ] {
            assert!(!is_id(bad), "{bad}");
        }
        let used = Choice::new(Some("gpt-6-sol"), None);
        assert_eq!((used.body().as_str(), Choice::from_body(&used.body())), ("gpt-6-sol", used.clone()));
        let both = Choice::new(None, Some("high"));
        assert_eq!(Choice::from_body(&both.body()), both);
        assert_eq!(Choice::from_body("not an id\n--effort"), Choice::default());
        assert_eq!(Choice::default().body(), "");
        assert!(both.check().is_ok() && Choice::default().check().is_ok());
        let odd = Choice { effort: Some("--effort".into()), ..used };
        assert_eq!(odd.check().unwrap_err(), "That is not the name of an effort.");
    }
}
