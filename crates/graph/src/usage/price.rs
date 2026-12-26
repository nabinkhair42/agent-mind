//! What tokens would cost at the public prices of a provider's API. A model that is not in the table has no price, and
//! nothing is guessed for it.

use super::Tokens;
use regex::Regex;
use std::ops::AddAssign;
use std::sync::LazyLock;

/// In millionths of a dollar.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Cost {
    pub fresh: i64,
    pub cached: i64,
    pub written: i64,
    pub output: i64,
    /// What the agent wrote down itself, as one sum.
    pub whole: i64,
    /// So many tokens have no known price, and the others leave them out.
    pub unpriced: i64,
}

impl Cost {
    pub fn total(&self) -> i64 {
        self.fresh + self.cached + self.written + self.output + self.whole
    }
}

impl AddAssign for Cost {
    fn add_assign(&mut self, more: Self) {
        self.fresh += more.fresh;
        self.cached += more.cached;
        self.written += more.written;
        self.output += more.output;
        self.whole += more.whole;
        self.unpriced += more.unpriced;
    }
}

/// What the numbers of an answer do not say, but its price depends on.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) enum Mode {
    #[default]
    Plain,
    /// Claude's fast mode.
    Fast,
    /// The sum of several answers, so nobody knows how long each prompt was.
    Sum,
}

/// Prompts with more tokens than one of these cost more in some models.
const HAIKU: i64 = 100_000;
const GPT: i64 = 272_000;

/// For SQL: which of the two the prompt of an answer is longer than, or 0.
pub(crate) static STEP: LazyLock<String> = LazyLock::new(|| {
    format!("iif(fresh + cached + written > {GPT}, {GPT}, iif(fresh + cached + written > {HAIKU}, {HAIKU}, 0))")
});

/// A request with a prompt of more tokens than `above` costs more: so many times as much for its input and its output.
struct Long {
    above: i64,
    input: f64,
    output: f64,
}

const LONG_GPT: Option<Long> = Some(Long { above: GPT, input: 2., output: 1.5 });

/// The fast mode of Claude costs so many times as much, and what is put into the cache for five and for sixty minutes so
/// many times as much as new input. OpenAI takes the first of these for its 30 minutes. Models of OpenAI from before GPT
/// 5.6 write down no such tokens.
const FAST: f64 = 2.;
const WRITTEN: f64 = 1.25;
const HOUR: f64 = 2.;

/// What some models cost, in dollars for a million tokens.
struct Price {
    /// A dot in an id is a dash here, because agents write both.
    ids: &'static [&'static str],
    /// New input. What comes from the cache is `cached`.
    input: f64,
    output: f64,
    cached: f64,
    long: Option<Long>,
    /// Whether there is a fast mode.
    fast: bool,
}

/// Read on 26 December 2026 at https://platform.claude.com/docs/en/about-claude/pricing and
/// https://developers.openai.com/api/docs/pricing, and for old Codex models on their own pages there.
const PRICES: &[Price] = &[
    Price {
        ids: &["claude-fable-5-2", "claude-mythos-5-2"],
        input: 8.,
        output: 40.,
        cached: 0.2,
        long: None,
        fast: true,
    },
    Price {
        ids: &["claude-fable-5-1", "claude-mythos-5-1"],
        input: 10.,
        output: 50.,
        cached: 0.25,
        long: None,
        fast: false,
    },
    Price { ids: &["claude-fable-5", "claude-mythos-5"], input: 10., output: 50., cached: 1., long: None, fast: false },
    Price { ids: &["claude-opus-5-6", "claude-opus-5-5"], input: 4., output: 20., cached: 0.2, long: None, fast: true },
    Price { ids: &["claude-opus-5"], input: 5., output: 25., cached: 0.5, long: None, fast: true },
    Price {
        ids: &["claude-opus-4-8", "claude-opus-4-7", "claude-opus-4-6", "claude-opus-4-5"],
        input: 5.,
        output: 25.,
        cached: 0.5,
        long: None,
        fast: false,
    },
    Price {
        ids: &["claude-opus-4-1", "claude-opus-4", "claude-opus-4-0"],
        input: 15.,
        output: 75.,
        cached: 1.5,
        long: None,
        fast: false,
    },
    Price {
        ids: &["claude-sonnet-5-6", "claude-sonnet-5-5"],
        input: 2.,
        output: 10.,
        cached: 0.1,
        long: None,
        fast: false,
    },
    Price { ids: &["claude-sonnet-5"], input: 2., output: 10., cached: 0.2, long: None, fast: false },
    Price {
        ids: &["claude-sonnet-4-6", "claude-sonnet-4-5", "claude-sonnet-4", "claude-sonnet-4-0"],
        input: 3.,
        output: 15.,
        cached: 0.3,
        long: None,
        fast: false,
    },
    Price {
        ids: &["claude-haiku-5-5"],
        input: 0.1,
        output: 0.5,
        cached: 0.01,
        long: Some(Long { above: HAIKU, input: 5., output: 5. }),
        fast: false,
    },
    Price { ids: &["claude-haiku-4-5"], input: 1., output: 5., cached: 0.1, long: None, fast: false },
    Price {
        ids: &["gpt-6-3-astra", "gpt-6-2-astra"],
        input: 8.,
        output: 40.,
        cached: 0.4,
        long: LONG_GPT,
        fast: false,
    },
    Price { ids: &["gpt-6-astra"], input: 10., output: 50., cached: 1., long: LONG_GPT, fast: false },
    Price { ids: &["gpt-6-2-sol", "gpt-6-1-sol"], input: 2., output: 10., cached: 0.1, long: LONG_GPT, fast: false },
    Price { ids: &["gpt-6-sol"], input: 2., output: 10., cached: 0.2, long: LONG_GPT, fast: false },
    Price { ids: &["gpt-6-1-terra"], input: 1., output: 5., cached: 0.05, long: LONG_GPT, fast: false },
    Price { ids: &["gpt-6-luna"], input: 0.1, output: 0.5, cached: 0.01, long: LONG_GPT, fast: false },
    Price { ids: &["gpt-5-6-sol"], input: 5., output: 30., cached: 0.5, long: LONG_GPT, fast: false },
    Price { ids: &["gpt-5-6-terra"], input: 2., output: 12., cached: 0.2, long: LONG_GPT, fast: false },
    Price { ids: &["gpt-5-6-luna"], input: 0.2, output: 1.2, cached: 0.02, long: LONG_GPT, fast: false },
    Price { ids: &["gpt-5-5"], input: 5., output: 30., cached: 0.5, long: LONG_GPT, fast: false },
    Price { ids: &["gpt-5-4"], input: 2.5, output: 15., cached: 0.25, long: LONG_GPT, fast: false },
    Price { ids: &["gpt-5-4-mini"], input: 0.75, output: 4.5, cached: 0.075, long: None, fast: false },
    Price { ids: &["gpt-5-4-nano"], input: 0.2, output: 1.25, cached: 0.02, long: None, fast: false },
    Price {
        ids: &["gpt-5-3-codex", "gpt-5-2-codex", "gpt-5-2"],
        input: 1.75,
        output: 14.,
        cached: 0.175,
        long: None,
        fast: false,
    },
    Price { ids: &["gpt-5-1-codex-max", "gpt-5-1"], input: 1.25, output: 10., cached: 0.125, long: None, fast: false },
];

/// `hour` of the tokens in `tokens.written` stay in the cache for an hour, and `step` is what `STEP` says. None without a
/// known price.
pub(crate) fn cost(model: &str, tokens: &Tokens, hour: i64, mode: Mode, step: i64) -> Option<Cost> {
    // Without the provider before it, the date behind it, and Claude Code's sign for a large window.
    static ID: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:.*/)?([a-z0-9.-]+?)(?:[-@]\d{4}-?\d\d-?\d\d)?(?:\[1m\])?$").expect("a valid pattern")
    });
    let id = ID.captures(model)?[1].replace('.', "-");
    let Price { input, output, cached, long, fast, .. } =
        PRICES.iter().find(|price| price.ids.contains(&id.as_str()))?;
    let (more_in, more_out) = match long.as_ref().filter(|long| step >= long.above) {
        Some(_) if mode == Mode::Sum => return None,
        Some(long) => (long.input, long.output),
        None => (1., 1.),
    };
    let times = match mode {
        Mode::Fast if !fast => return None,
        Mode::Fast => FAST,
        _ => 1.,
    };
    // Dollars for a million tokens are millionths of a dollar for one.
    let price = |n: f64, each: f64| (n * each * times).round() as i64;
    let hour = hour.clamp(0, tokens.written);
    let written = (tokens.written - hour) as f64 * WRITTEN + hour as f64 * HOUR;
    Some(Cost {
        fresh: price(tokens.fresh as f64, input * more_in),
        cached: price(tokens.cached as f64, cached * more_in),
        written: price(written, input * more_in),
        output: price(tokens.output as f64, output * more_out),
        ..Cost::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_model_has_its_price_and_no_other_gets_one() {
        let million =
            Tokens { fresh: 1_000_000, cached: 1_000_000, written: 1_000_000, output: 1_000_000, reasoning: 0 };
        let dollars =
            |model: &str, hour, mode, step| cost(model, &million, hour, mode, step).map(|c| c.total() as f64 / 1e6);
        assert_eq!(
            cost("claude-opus-5-5", &million, 0, Mode::Plain, 0),
            Some(Cost { fresh: 4_000_000, cached: 200_000, written: 5_000_000, output: 20_000_000, ..Cost::default() })
        );
        assert_eq!(
            dollars("claude-opus-5-5", 1_000_000, Mode::Plain, GPT),
            Some(32.2),
            "an hour in the cache costs more, a long prompt does not"
        );
        assert_eq!(dollars("claude-opus-5-5", 0, Mode::Fast, 0), Some(58.4));
        for same in [
            "claude-opus-4-5-20251101",
            "claude-opus-4-5@20251101",
            "claude-opus-4.5",
            "anthropic/claude-opus-4-5",
            "claude-opus-4-5[1m]",
        ] {
            assert_eq!(dollars(same, 0, Mode::Plain, 0), Some(36.75), "{same}");
        }
        assert_eq!(
            [0, HAIKU, GPT].map(|step| dollars("claude-haiku-5-5", 0, Mode::Plain, step)),
            [Some(0.735), Some(3.675), Some(3.675)]
        );
        assert_eq!(
            [0, HAIKU, GPT].map(|step| dollars("gpt-6.3-astra", 0, Mode::Plain, step)),
            [Some(58.4), Some(58.4), Some(96.8)]
        );
        assert_eq!(
            [0, GPT].map(|step| dollars("gpt-6-sol", 0, Mode::Sum, step).is_some()),
            [true, false],
            "a sum does not say how long each prompt was"
        );
        for unknown in [
            "",
            "gpt-7-sol",
            "claude-opus-5-50",
            "kimi-k2.5",
            "claude-haiku-5-5-turbo",
            "us.anthropic.claude-opus-4-5-20251101-v1:0",
        ] {
            assert_eq!(dollars(unknown, 0, Mode::Plain, 0), None, "{unknown}");
        }
        assert_eq!(dollars("claude-sonnet-5-5", 0, Mode::Fast, 0), None);
    }
}
