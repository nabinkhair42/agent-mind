use super::*;
use crate::graph::{Agent, LiveMap};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::Instant;

const ID: &str = "session:a";

fn open(busy: Option<bool>) -> LiveSession {
    LiveSession { agent: "claude".into(), session: "a".into(), busy, can_send: true, ..LiveSession::default() }
}

fn says(from: Source, age: i64, busy: Option<bool>) -> Fact {
    Fact { from, age, says: open(busy) }
}

fn about(open: Option<&LiveSession>, asked: Asked) -> About<'_> {
    About { open, asked, starts: false, paused: None, helpers: 0, works: None }
}

fn does(facts: &[Fact]) -> State {
    state(&about(best(facts), Asked::Yes))
}

fn session(state: State) -> Session {
    Session { state, agent: Some(Agent::Claude), ..Session::default() }
}

#[test]
fn the_better_source_counts_as_long_as_it_is_new_enough() {
    use Source::*;
    let (works, free) = (Some(true), Some(false));
    for (facts, state) in [
        (vec![says(Own, 0, free), says(List, 0, works)], State::Ready),
        (vec![says(List, 0, free), says(Own, 0, works)], State::Working),
        (vec![says(List, 2, free), says(Server, 20, works)], State::Working),
        // An answer from long ago says nothing any more, whoever gave it.
        (vec![says(List, 2, free), says(Server, ASKED, works)], State::Ready),
        (vec![says(List, ASKED, works)], State::Closed),
        // What an agent wrote down does not say that its session is open.
        (vec![says(Transcript, 1, works)], State::Closed),
        (vec![says(List, 1, None)], State::Ready),
        (vec![], State::Closed),
    ] {
        assert_eq!(does(&facts), state, "{facts:?}");
    }
}

#[test]
fn an_open_page_also_goes_by_what_the_agent_wrote() {
    use Source::*;
    // What the list says, how long the agent wrote nothing, and whether it works when its last row began a turn or ended one.
    for (list, quiet, began, ended) in [
        (Some(Some(true)), 5, true, false),
        (Some(Some(true)), 5000, true, true),
        (Some(Some(false)), 5, true, false),
        (Some(Some(false)), 15, false, false),
        (Some(None), 300, true, false),
        (Some(None), 5000, false, false),
        (None, 5, true, false),
        (None, 15, false, false),
    ] {
        let look = |busy| {
            let list_says = list.map(|busy| says(List, 0, busy));
            let facts: Vec<_> = list_says.into_iter().chain([says(Transcript, quiet, Some(busy))]).collect();
            works(&facts, list.is_none().then_some(0), false)
        };
        assert_eq!((look(true), look(false)), (began, ended), "{list:?} {quiet}");
    }
    let wrote = says(Transcript, 60, Some(true));
    assert!(works(std::slice::from_ref(&wrote), None, false), "it is an agent without a list");
    let silent = |age, tool| works(&[Fact { age, ..wrote.clone() }], None, tool);
    assert!(!silent(UNLISTED, false) && silent(UNLISTED, true), "a tool can take long");
    assert!(!silent(LONGEST_TOOL, true), "a crash cut it off");
    assert!(
        !works(&[says(Own, 0, Some(false)), says(Transcript, 1, Some(true))], None, false),
        "its program knows better"
    );
}

#[test]
fn what_a_page_read_counts_until_the_page_is_gone_or_its_look_is_old() {
    let keeper = Keeper::default();
    assert_eq!(keeper.page(ID), None, "nobody has it open");
    keeper.page_found(ID, true);
    assert_eq!(keeper.page(ID), Some(true));
    keeper.page_found_ago(ID, true, BEHIND as u64);
    assert_eq!(keeper.page(ID), None, "that look says nothing any more");
    keeper.page_found(ID, false);
    keeper.page_gone(ID);
    assert_eq!(keeper.page(ID), None);
}

/// One and the same reading of a transcript: the page, the list, the sidebar, the board, Stop and Enter say the same.
#[test]
fn the_page_and_the_list_say_the_same_about_the_same_facts() {
    use Source::*;
    for (list, wrote) in [(Some(false), true), (Some(true), false)] {
        let facts = [says(List, 3, list), says(Transcript, 1, Some(wrote))];
        let works = works(&facts, None, false);
        let page = About { works: Some(works), ..about(best(&facts), Asked::Yes) };
        assert_eq!((works, state(&page) == State::Working), (wrote, wrote), "{facts:?}");
        assert_eq!(does(&facts), if list == Some(true) { State::Working } else { State::Ready }, "no page reads it");
    }
}

#[test]
fn a_state_is_what_the_person_has_to_know_first() {
    let (busy, free) = (open(Some(true)), open(Some(false)));
    let asks = LiveSession { needs_you: Some("a question".into()), ..busy.clone() };
    let stopping = LiveSession { stopping: true, ..busy.clone() };
    let paused = |open, why| state(&About { paused: Some(why), ..about(open, Asked::Yes) });
    assert_eq!(
        [&busy, &asks, &stopping, &free].map(|open| state(&about(Some(open), Asked::Yes))),
        [State::Working, State::NeedsYou, State::Stopping, State::Ready]
    );
    assert_eq!(
        [Asked::Yes, Asked::NotYet, Asked::Silent, Asked::Away].map(|asked| state(&about(None, asked))),
        [State::Closed, State::Looking, State::Unknown, State::Elsewhere]
    );
    assert_eq!(
        [Why::Credit, Why::Error, Why::Stopped].map(|why| (paused(Some(&free), why), paused(None, why))),
        [(State::Limit, State::Limit), (State::Failed, State::Failed), (State::Ready, State::Closed)]
    );
    assert_eq!(paused(Some(&busy), Why::Error), State::Working, "that was the turn before");
    let about = |open| About { starts: true, helpers: 1, paused: Some(Why::Error), ..about(open, Asked::Yes) };
    assert_eq!([state(&about(None)), state(&about(Some(&free)))], [State::Starting, State::Ready]);
    let silent = About { asked: Asked::Silent, ..about(None) };
    assert_eq!(state(&silent), State::Unknown, "nobody knows whether it is closed");
}

#[test]
fn a_button_is_there_only_where_it_works() {
    let stops = |session: &Session, turn| can(session, turn).stop;
    let works = session(State::Working);
    assert_eq!([stops(&works, Turn::Open), stops(&works, Turn::Named)], [Able::There, Able::Yes]);
    let reached = Session { stops: true, ..works.clone() };
    assert_eq!([stops(&reached, Turn::Open), stops(&reached, Turn::Nameless)], [Able::Yes, Able::There]);
    assert_eq!(stops(&Session { stops: true, ..session(State::Stopping) }, Turn::Named), Able::No("Stopping".into()));
    assert_eq!(stops(&Session { stops: true, ..session(State::Ready) }, Turn::Open), Able::No(String::new()));

    let come = |session: &Session| (can(session, Turn::Open).come.yes(), can(session, Turn::Open).send.yes());
    let elsewhere = Session { moves: true, blocked: Some("No way in".into()), ..session(State::Ready) };
    assert_eq!(come(&elsewhere), (true, false));
    let waits = Session { coming: Some(crate::graph::Coming::Waits), ..elsewhere };
    assert_eq!(come(&waits), (false, true), "what is written waits with it");
    let ours = Session { ours: true, ..works.clone() };
    assert!(can(&ours, Turn::Open).let_go.yes() && !can(&works, Turn::Open).let_go.yes());

    let asks = session(State::NeedsYou);
    let ours = Session { answers: true, ..asks.clone() };
    assert_eq!([can(&asks, Turn::Open).answer, can(&ours, Turn::Open).answer], [Able::There, Able::Yes]);
    assert!(can(&ours, Turn::Open).stop == Able::No(String::new()), "AgentMind asks before anything runs");

    let joins = Session { joins: true, ..works.clone() };
    assert!(can(&joins, Turn::Open).now.yes() && !can(&works, Turn::Open).now.yes());
    assert!(!can(&Session { joins: true, ..asks }, Turn::Open).now.yes(), "it waits for the person");

    let cline = Session { agent: Some(Agent::Cline), ..works };
    assert_eq!([can(&cline, Turn::Open).send, can(&cline, Turn::Open).choose], [Able::There, Able::There]);

    let paused = Session { paused: Some(crate::graph::Paused::Stopped), ..session(State::Ready) };
    let there = Session { waits_there: true, ..paused.clone() };
    let away = Session { computer: Some("Ben".into()), ..paused.clone() };
    let older = Session { older: true, ..away.clone() };
    assert_eq!(
        [&paused, &there, &away, &older].map(|session| can(session, Turn::Open).go_on),
        [Able::Yes, Able::There, Able::Yes, Able::There]
    );
    assert!(!can(&Session { state: State::Closed, ..paused }, Turn::Open).go_on.yes(), "nothing starts it again");
}

fn hears(keeper: &Keeper, busy: Option<bool>) -> LiveMap {
    keeper.hear(Agent::Claude, HashMap::from([(ID.into(), vec![says(Source::List, 0, busy)])]), Instant::now(), false);
    keeper.live()
}

#[test]
fn an_add_on_that_is_gone_in_the_middle_of_a_turn_takes_its_button_along() {
    let keeper = Keeper::default();
    let hears = |there: bool| {
        let mut fact = says(Source::List, 0, Some(true));
        (fact.says.stops, fact.says.answers, fact.says.can_send) = (there, there, there);
        keeper.hear(Agent::Claude, HashMap::from([(ID.into(), vec![fact])]), Instant::now(), false);
        let open = keeper.open(ID).unwrap();
        let session = Session { stops: open.stops, ..session(state(&about(Some(&open), Asked::Yes))) };
        (session.state, can(&session, Turn::Open).stop)
    };
    assert_eq!([hears(true), hears(false)], [(State::Working, Able::Yes), (State::Working, Able::There)]);
}

#[test]
fn a_stop_stands_until_somebody_confirms_it() {
    let keeper = Arc::new(Keeper::default());
    let (tell, told) = channel();
    keeper.tells(move || tell.send(()).unwrap());
    hears(&keeper, Some(true));
    let now = || does(&[Fact { from: Source::List, age: 0, says: keeper.open(ID).unwrap() }]);
    keeper
        .stop(ID, || {
            assert_eq!(now(), State::Stopping, "also for a page that is opened now");
            hears(&keeper, Some(true));
            assert_eq!(now(), State::Stopping);
            Ok::<_, String>(())
        })
        .unwrap();
    assert_eq!(now(), State::Ready, "the list is from before the end of the turn");
    hears(&keeper, Some(true));
    assert_eq!(now(), State::Working, "the next turn is not stopped");
    assert!(told.try_iter().count() >= 2);

    keeper.stop(ID, || Err::<(), _>("Press Esc there.")).unwrap_err();
    let open = hears(&keeper, Some(true)).remove(ID).unwrap();
    assert_eq!((open.stopping, open.still.as_deref()), (false, Some("Press Esc there.")));
    assert_eq!(hears(&keeper, Some(false))[ID].still, None);
    assert_eq!(hears(&keeper, Some(true))[ID].still, None, "that was the turn before");
}

#[test]
fn a_stop_that_nobody_confirms_is_over_after_a_while() {
    let keeper = Arc::new(Keeper::default());
    hears(&keeper, Some(true));
    keeper.stop_of(ID, STOPS - 5);
    assert!(keeper.open(ID).unwrap().stopping);
    keeper.stop_of(ID, STOPS);
    let open = keeper.open(ID).unwrap();
    assert_eq!((open.stopping, open.still.as_deref()), (false, Some("")));
    let there = "session:@1/a";
    let mut live = LiveMap::from([(there.into(), open.clone())]);
    keeper.stop_of(there, 1);
    keeper.note_stops_there(&mut live);
    assert!(live[there].stopping);
}

#[test]
fn an_answer_is_on_its_way_until_the_agent_has_it() {
    let keeper = Keeper::default();
    keeper
        .answer(ID, "q1", || {
            assert!(keeper.answering(ID, "q1") && !keeper.answering(ID, "q2"));
            Ok(())
        })
        .unwrap();
    assert!(keeper.answering(ID, "q1"), "the agent has not taken the question away");
    keeper.answer(ID, "q1", || Err::<(), _>("It did not answer.".into())).unwrap_err();
    assert!(!keeper.answering(ID, "q1"));
}

#[test]
fn a_contradiction_is_told_once() {
    let keeper = Keeper::default();
    let look = |list| keeper.differs(ID, (Source::Own, false), (Source::List, list));
    assert_eq!(look(true), None, "the list can be a moment late");
    keeper.differs_since(ID, BEHIND as u64);
    assert_eq!(look(true).unwrap(), "its program says it is free, and the list of sessions says it works");
    assert_eq!([look(true), look(false), look(true)], [None, None, None]);
}

/// What is written waits until the session is closed there or a newer Codex is found (issue 143).
#[test]
fn a_codex_without_queue_keeps_what_is_written() {
    let blocked = Some(format!("Codex 0.146.1 {}", agentmind_messaging::OLD_CODEX));
    let old = Session { agent: Some(Agent::Codex), blocked, ..session(State::Ready) };
    assert_eq!(can(&old, Turn::Open).send, Able::Yes);
    let there = Session { computer: Some("Studio".into()), ..old };
    assert!(!can(&there, Turn::Open).send.yes());
}
