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
pub(crate) static STEP: LazyLock<String> =
    LazyLock::new(|| format!("iif(fresh + cached + written > {GPT}, {GPT}, iif(fresh + cached + written > {HAIKU}, {HAIKU}, 0))"));

/// Beyond which prompt a request costs more, and how many times as much its input and its output.
type Long = Option<(i64, f64, f64)>;
const LONG_GPT: Long = Some((GPT, 2., 1.5));

/// The fast mode of Claude costs so many times as much, and what is put into the cache for five and for sixty minutes so
/// many times as much as new input. OpenAI takes the first of these for its 30 minutes. Models of OpenAI from before GPT
/// 5.6 write down no such tokens.
const FAST: f64 = 2.;
const WRITTEN: f64 = 1.25;
const HOUR: f64 = 2.;

/// Dollars for a million tokens of new input, of output and of input from the cache, then the price of long prompts, and
/// whether there is a fast mode. A dot in an id is a dash here, because agents write both.
///
/// Read on 26 December 2026 at https://platform.claude.com/docs/en/about-claude/pricing and
/// https://developers.openai.com/api/docs/pricing, and for old Codex models on their own pages there.
const PRICES: &[(&[&str], [f64; 3], Long, bool)] = &[
    (&["claude-fable-5-2", "claude-mythos-5-2"], [8., 40., 0.2], None, true),
    (&["claude-fable-5-1", "claude-mythos-5-1"], [10., 50., 0.25], None, false),
    (&["claude-fable-5", "claude-mythos-5"], [10., 50., 1.], None, false),
    (&["claude-opus-5-6", "claude-opus-5-5"], [4., 20., 0.2], None, true),
    (&["claude-opus-5"], [5., 25., 0.5], None, true),
    (&["claude-opus-4-8", "claude-opus-4-7", "claude-opus-4-6", "claude-opus-4-5"], [5., 25., 0.5], None, false),
    (&["claude-opus-4-1", "claude-opus-4", "claude-opus-4-0"], [15., 75., 1.5], None, false),
    (&["claude-sonnet-5-6", "claude-sonnet-5-5"], [2., 10., 0.1], None, false),
    (&["claude-sonnet-5"], [2., 10., 0.2], None, false),
    (&["claude-sonnet-4-6", "claude-sonnet-4-5", "claude-sonnet-4", "claude-sonnet-4-0"], [3., 15., 0.3], None, false),
    (&["claude-haiku-5-5"], [0.1, 0.5, 0.01], Some((HAIKU, 5., 5.)), false),
    (&["claude-haiku-4-5"], [1., 5., 0.1], None, false),
    (&["gpt-6-3-astra", "gpt-6-2-astra"], [8., 40., 0.4], LONG_GPT, false),
    (&["gpt-6-astra"], [10., 50., 1.], LONG_GPT, false),
    (&["gpt-6-2-sol", "gpt-6-1-sol"], [2., 10., 0.1], LONG_GPT, false),
    (&["gpt-6-sol"], [2., 10., 0.2], LONG_GPT, false),
    (&["gpt-6-1-terra"], [1., 5., 0.05], LONG_GPT, false),
    (&["gpt-6-luna"], [0.1, 0.5, 0.01], LONG_GPT, false),
    (&["gpt-5-6-sol"], [5., 30., 0.5], LONG_GPT, false),
    (&["gpt-5-6-terra"], [2., 12., 0.2], LONG_GPT, false),
    (&["gpt-5-6-luna"], [0.2, 1.2, 0.02], LONG_GPT, false),
    (&["gpt-5-5"], [5., 30., 0.5], LONG_GPT, false),
    (&["gpt-5-4"], [2.5, 15., 0.25], LONG_GPT, false),
    (&["gpt-5-4-mini"], [0.75, 4.5, 0.075], None, false),
    (&["gpt-5-4-nano"], [0.2, 1.25, 0.02], None, false),
    (&["gpt-5-3-codex", "gpt-5-2-codex", "gpt-5-2"], [1.75, 14., 0.175], None, false),
    (&["gpt-5-1-codex-max", "gpt-5-1"], [1.25, 10., 0.125], None, false),
];

/// `hour` of the tokens in `tokens.written` stay in the cache for an hour, and `step` is what `STEP` says. None without a
/// known price.
pub(crate) fn cost(model: &str, tokens: &Tokens, hour: i64, mode: Mode, step: i64) -> Option<Cost> {
    // Without the provider before it, the date behind it, and Claude Code's sign for a large window.
    static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:.*/)?([a-z0-9.-]+?)(?:[-@]\d{4}-?\d\d-?\d\d)?(?:\[1m\])?$").expect("a valid pattern"));
    let id = ID.captures(model)?[1].replace('.', "-");
    let (_, [input, output, cached], long, fast) = PRICES.iter().find(|(ids, ..)| ids.contains(&id.as_str()))?;
    let (more_in, more_out) = match long.filter(|(above, ..)| step >= *above) {
        Some(_) if mode == Mode::Sum => return None,
        Some((_, more_in, more_out)) => (more_in, more_out),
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
        let million = Tokens { fresh: 1_000_000, cached: 1_000_000, written: 1_000_000, output: 1_000_000, reasoning: 0 };
        let dollars = |model: &str, hour, mode, step| cost(model, &million, hour, mode, step).map(|c| c.total() as f64 / 1e6);
        assert_eq!(cost("claude-opus-5-5", &million, 0, Mode::Plain, 0), Some(Cost { fresh: 4_000_000, cached: 200_000, written: 5_000_000, output: 20_000_000, ..Cost::default() }));
        assert_eq!(dollars("claude-opus-5-5", 1_000_000, Mode::Plain, GPT), Some(32.2), "an hour in the cache costs more, a long prompt does not");
        assert_eq!(dollars("claude-opus-5-5", 0, Mode::Fast, 0), Some(58.4));
        for same in ["claude-opus-4-5-20251101", "claude-opus-4-5@20251101", "claude-opus-4.5", "anthropic/claude-opus-4-5", "claude-opus-4-5[1m]"] {
            assert_eq!(dollars(same, 0, Mode::Plain, 0), Some(36.75), "{same}");
        }
        assert_eq!([0, HAIKU, GPT].map(|step| dollars("claude-haiku-5-5", 0, Mode::Plain, step)), [Some(0.735), Some(3.675), Some(3.675)]);
        assert_eq!([0, HAIKU, GPT].map(|step| dollars("gpt-6.3-astra", 0, Mode::Plain, step)), [Some(58.4), Some(58.4), Some(96.8)]);
        assert_eq!([0, GPT].map(|step| dollars("gpt-6-sol", 0, Mode::Sum, step).is_some()), [true, false], "a sum does not say how long each prompt was");
        for unknown in ["", "gpt-7-sol", "claude-opus-5-50", "kimi-k2.5", "claude-haiku-5-5-turbo", "us.anthropic.claude-opus-4-5-20251101-v1:0"] {
            assert_eq!(dollars(unknown, 0, Mode::Plain, 0), None, "{unknown}");
        }
        assert_eq!(dollars("claude-sonnet-5-5", 0, Mode::Fast, 0), None);
    }
}
