//! With whose login Claude Code goes on. A session of another account asks its person first, because its whole conversation
//! goes to the account that is signed in (ADR 0028). Nothing that names an account is stored, shown or logged.

use super::{look_again, note_job, wake};
use crate::modes::last;
use crate::{ANSWERED, Agent, LiveSession, Res, Tell, claim, set_status};
use agentmind::live::{Answer, AskedQuestion, Choice, Did, Permission, now};
use agentmind::steps::Kind;
use agentmind::store::{Store, held};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// How often a page looks whether the question was answered.
const LOOK: Duration = Duration::from_millis(500);
const QUESTION: &str = "This session was started with another Claude account. Go on with the one you are signed in with? \
That account gets the whole conversation, and its organization may be able to read it.";
const GO_ON: [[&str; 2]; 3] = [["once", "Go on"], ["always", "Go on, and do not ask again"], ["no", "Do not send it"]];
/// What the follow-up says after a no. It stays, so that the person can send it again or take it out.
const NOT_SENT: &str = "Not sent, because this session belongs to another Claude account.";
/// What the person gets when Anthropic still refuses the conversation after a yes.
pub const REFUSED_THERE: &str = "The organization of the account you are signed in with cannot go on with this conversation. \
Sign in with the account from before, or choose Continue in another agent and Claude Code there, to go on in a new session.";

/// A session that waits for the yes of its person.
struct Asking {
    question: String,
    cwd: String,
    /// The organization that is signed in, as Claude Code names it. The yes is only for this one.
    signed: Option<String>,
    since: i64,
}

static ASKING: Mutex<BTreeMap<String, Asking>> = Mutex::new(BTreeMap::new());
/// The sessions that may go on with another account, and with which one. Only until AgentMind ends.
static AGREED: Mutex<BTreeMap<String, Option<String>>> = Mutex::new(BTreeMap::new());

/// Whether the transcript names another organization than the one that is signed in. False when one of them is not known:
/// then Claude Code itself says it, which has the last word.
pub fn differs(transcript: &Path, signed: Option<&str>) -> bool {
    let Some(signed) = signed else { return false };
    let owner = last(transcript, "session-owner");
    owner
        .as_ref()
        .and_then(|row| row["organizationUuid"].as_str())
        .is_some_and(|owner| !owner.eq_ignore_ascii_case(signed))
}

/// Whether the person said that this session may go on with who is signed in.
pub fn agreed(data: &Path, session: &str, signed: Option<&str>) -> bool {
    any(data) || held(&AGREED).get(session).is_some_and(|with| with.as_deref() == signed)
}

fn mark(data: &Path) -> PathBuf {
    data.join("claude-any-account")
}

/// Whether every session of this device goes on with the account that is signed in, without a question.
pub fn any(data: &Path) -> bool {
    mark(data).exists()
}

pub fn set_any(data: &Path, on: bool) -> Res<()> {
    if on {
        return Ok(std::fs::write(mark(data), "")?);
    }
    held(&AGREED).clear();
    if any(data) { Ok(std::fs::remove_file(mark(data))?) } else { Ok(()) }
}

/// Lets a session ask. Its follow-ups wait meanwhile.
pub fn ask(data: &Path, session: &str, cwd: &str, signed: Option<String>) -> Res<()> {
    let question = crate::local::uuid()?;
    let asking = Asking { question, cwd: cwd.into(), signed, since: now() };
    held(&ASKING).entry(session.into()).or_insert(asking);
    note_job(session, None); // No terminal has this question.
    wake(data, session);
    Ok(())
}

pub fn asks(session: &str) -> bool {
    held(&ASKING).contains_key(session)
}

/// Takes back the questions of sessions for which nothing waits any more.
pub fn tidy(waiting: &[String]) {
    held(&ASKING).retain(|session, _| waiting.contains(session));
}

pub fn sessions() -> Vec<LiveSession> {
    let session = |(id, asking): (&String, &Asking)| LiveSession {
        agent: Agent::Claude,
        session: id.clone(),
        cwd: asking.cwd.clone(),
        busy: Some(false),
        started_at: Some(asking.since),
        needs_you: Some("It asks which account it goes on with.".into()),
        can_send: true,
        blocked: None,
        joins: false,
    };
    held(&ASKING).iter().map(session).collect()
}

fn question(id: &str) -> Permission {
    let choices = GO_ON.map(|[value, name]| Choice { value: value.into(), name: name.into(), about: String::new() });
    let asked = AskedQuestion { text: QUESTION.into(), choices: choices.into(), ..AskedQuestion::default() };
    Permission {
        id: id.into(),
        open: false,
        lasting: None,
        question: true,
        kind: Kind::Used,
        about: "another account".into(),
        text: QUESTION.into(),
        asks: vec![asked],
        reads: Vec::new(),
    }
}

/// As `messaging::listen`, for as long as the session asks.
pub fn listen(session: &str, tell: &mut Tell) -> Res<bool> {
    let id = || held(&ASKING).get(session).map(|asking| asking.question.clone());
    let Some(asked) = id() else { return Ok(false) };
    let begins = [Did::Rested, Did::Began, Did::Wants(question(&asked))];
    let mut on = begins.into_iter().all(|did| tell(Some((did, now()))));
    while on && id().as_ref() == Some(&asked) {
        std::thread::sleep(LOOK);
        on = tell(None);
    }
    if on {
        [Did::Ends(asked), Did::Over].into_iter().all(|did| tell(Some((did, now()))));
    }
    Ok(!on)
}

pub fn permit(store: &Store, data: &Path, session: &str, id: &str, answer: &Answer) -> Res<()> {
    let mut asking = held(&ASKING);
    if asking.get(session).is_none_or(|asking| asking.question != id) {
        return Err(ANSWERED.into());
    }
    let Answer::Says(said) = answer else { return Err("Choose one of the answers.".into()) };
    let always = match question(id).told(said).ok_or("Choose one of the answers.")?[0].picked[..] {
        ["always"] => true,
        ["once"] => false,
        ["no"] => {
            asking.remove(session);
            drop(asking);
            if let Some(followup) = claim(store, session)? {
                set_status(store, session, followup.id, &format!("failed: {NOT_SENT}"))?;
            }
            wake(data, session);
            return Ok(());
        }
        _ => return Err("Choose one of the answers.".into()),
    };
    if always {
        set_any(data, true)?;
    }
    if let Some(Asking { signed, .. }) = asking.remove(session) {
        held(&AGREED).insert(session.into(), signed);
    }
    drop(asking);
    look_again(session);
    wake(data, session);
    Ok(())
}
