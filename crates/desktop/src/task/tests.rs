use super::*;
use crate::graph::State;

#[test]
fn a_choice_that_is_gone_falls_back_to_the_agent() {
    let model = |id: &str, efforts: &[&str]| Model {
        id: id.into(),
        name: id.to_uppercase(),
        efforts: efforts.iter().map(|e| e.to_string()).collect(),
        effort: None,
    };
    let models = [model("big", &["low", "high", "max"]), model("small", &["low", "high"])];
    let pick = |id: &str, effort: &str| Picked { model: Some(model(id, &[])), effort: Some(effort.into()) };
    let left = |picked: &Picked, list: Option<Reply<Vec<Model>>>| {
        let left = picked.among(list.as_ref());
        (left.model.map(|m| m.id), left.effort)
    };
    let all = || Some(Ok(models.to_vec()));
    assert_eq!(left(&pick("big", "max"), all()), (Some("big".into()), Some("max".into())));
    assert_eq!(left(&pick("small", "max"), all()), (Some("small".into()), None));
    assert_eq!(left(&pick("gone", "high"), all()), (None, None), "an effort belongs to its model");
    assert_eq!(left(&pick("big", "max"), None), (Some("big".into()), Some("max".into())), "not read yet");
    assert_eq!(
        [left(&pick("big", "max"), Some(Err("Offline".into()))), left(&pick("big", "max"), Some(Ok(vec![])))],
        [(None, None), (None, None)]
    );
}

#[test]
fn the_newest_models_come_first_and_the_strengths_begin_with_the_weakest() {
    let model = |name: &str| Model { id: name.into(), name: name.into(), ..Model::default() };
    let all = ["GPT 6.3 Astra", "GPT 6 Sol", "GPT 6.2 Astra", "One", "Two", "Three", "Four", "Five"].map(model);
    let names = |models: Vec<&Model>| models.into_iter().map(|m| m.name.clone()).collect::<Vec<_>>();
    let (main, more) = main_models(&all);
    assert_eq!(
        (names(main), names(more)),
        (
            ["GPT 6.3 Astra", "GPT 6 Sol", "One", "Two", "Three", "Four"].map(String::from).into(),
            ["Five", "GPT 6.2 Astra"].map(String::from).into()
        )
    );
    assert_eq!(main_models(&all[..6]).0.len(), 6);
    let all = ["Claude Opus 5.5", "Opus 5.4", "1", "2", "3", "4", "5"].map(model);
    assert!(names(main_models(&all).1).contains(&"Opus 5.4".into()), "with or without the company's name");
    let with = |efforts: &[&str]| {
        strengths(&Model { efforts: efforts.iter().map(|e| e.to_string()).collect(), ..Model::default() })
    };
    assert_eq!(with(&["xhigh", "low", "max", "high"]), ["low", "high", "xhigh", "max"]);
    assert_eq!(with(&["thinking", "low"]), ["thinking", "low"], "one that nobody knows stays where its agent has it");
}

#[test]
fn a_chosen_model_goes_into_the_running_turn_only_where_the_agent_can_change_it() {
    let works =
        |agent, joins| Session { agent: Some(agent), joins, ..crate::kept::tests::session("a", 1, State::Working) };
    let holds = |agent, joins, ours| words::model_holds(&works(agent, joins), ours);
    assert_eq!(
        [holds(Agent::Claude, true, true), holds(Agent::OpenCode, true, false)],
        [Some("Holds from the next step on"); 2]
    );
    assert!(holds(Agent::Claude, true, false).unwrap().ends_with("on, with your next message"));
    let next = Some("Holds from your next message on");
    assert_eq!([holds(Agent::Claude, false, true), holds(Agent::Codex, true, false)], [next; 2]);
    let rests = crate::kept::tests::session("a", 1, State::Ready);
    assert_eq!(
        (words::model_holds(&rests, true), words::mode_holds(&rests, true)),
        (None, None),
        "it is always the next"
    );
    let plan = Choice { model: Some("opus".into()), mode: Some("plan".into()), ..Choice::default() };
    assert!(!joins(&works(Agent::Claude, true), &plan) && joins(&works(Agent::Codex, true), &Choice::default()));
}

#[test]
fn the_menu_marks_the_model_of_the_provider_that_the_session_uses() {
    let model = |id: &str, name: &str| Model { id: id.into(), name: name.into(), ..Model::default() };
    let all = [model("far/glm-6", "GLM 6 (far)"), model("near/glm-6", "GLM 6 (near)")];
    let session = Session {
        model: Some("GLM 6".into()),
        model_id: Some("near/glm-6".into()),
        ..crate::kept::tests::session("a", 1, State::Ready)
    };
    assert_eq!(works_with(&session, &all).model.as_ref(), Some(&all[1]));
}

#[test]
fn a_record_names_the_same_model_in_its_own_way() {
    let picked = |name: &str, effort: Option<&str>| Picked {
        model: Some(Model { name: name.into(), ..Model::default() }),
        effort: effort.map(String::from),
    };
    assert!(picked("Claude Opus 5.5 [1m]", Some("high")).is_in(Some("Claude Opus 5.5"), None));
    assert!(picked("GLM 6 (near)", None).is_in(Some("GLM 6"), Some("high")));
    assert!(
        !picked("GPT 6", None).is_in(Some("GPT 6 Sol"), None)
            && !picked("GPT 6", Some("low")).is_in(Some("GPT 6"), Some("high"))
    );
    assert!(!picked("GPT 6", None).is_in(None, None));
}

fn folder(project: &str, path: &str) -> Folder {
    Folder { project: project.into(), path: path.into() }
}

#[test]
fn the_last_project_comes_back_and_no_other_is_guessed() {
    let all = [folder("shop", "/a/shop"), folder("api", "/a/api"), folder("shop", "/b/shop")];
    let recall = |folders, project: &str, path: &str| {
        recall(folders, Some(&(project.into(), path.into()))).map(|f| f.path.clone())
    };
    assert_eq!(recall(&all, "shop", "/b/shop").as_deref(), Some("/b/shop"));
    assert_eq!(recall(&all, "api", "/moved/api").as_deref(), Some("/a/api"));
    assert_eq!(recall(&all, "shop", "/moved/shop"), None, "two have this name");
    assert_eq!(recall(&all, "gone", "/a/gone"), None);
    assert_eq!(recall(&all, "api", "").as_deref(), Some("/a/api"), "the plus of a project knows no path");
    assert_eq!(recall(&all, "other name", "/a/api").as_deref(), Some("/a/api"));
    assert_eq!(super::recall(&all, None), None);
    assert_eq!(super::recall(&all[..1], None), Some(&all[0]));
    let chosen = |folders: &[Folder], last: Option<(&str, &str)>| {
        let last = last.map(|(project, path)| (project.into(), path.into()));
        super::recall(&or_none(folders.into()), last.as_ref()).map(|f| f.path.clone())
    };
    assert_eq!(
        [chosen(&all, None), chosen(&all[..1], None), chosen(&[], None)],
        [None, Some("/a/shop".into()), Some(ALONE.into())]
    );
    for path in [ALONE, "", "/a/AgentMind/2026-01-31-1"] {
        assert_eq!(
            chosen(&all, Some((NO_PROJECT, path))).as_deref(),
            Some(ALONE),
            "also from its plus, and after a restart"
        );
    }
}

#[test]
fn an_opened_folder_stands_once_and_can_be_recalled() {
    let (all, opened) = (vec![folder("shop", "/a/shop")], ["/a/shop", "/a/new", "/a/new"]);
    let opened = opened.map(|path| folder(path.rsplit('/').next().unwrap(), path));
    let both = with_opened(all, &opened);
    assert_eq!(both, [folder("shop", "/a/shop"), folder("new", "/a/new")]);
    assert_eq!(recall(&both, Some(&("new".into(), "/a/new".into()))), Some(&both[1]));
}

#[test]
fn only_what_is_certain_to_work_can_be_forked() {
    let session = |copies| Session { copies, ..crate::kept::tests::session("a", 1, State::Closed) };
    assert!(forks(&session(true)) && !forks(&session(false)));
    assert!(!forks(&Session { computer: Some("Studio".into()), ..session(true) }));
}

#[test]
fn another_installed_agent_goes_on_with_a_session_of_this_computer() {
    let of = |agent| Session {
        agent: Some(agent),
        folder: Some("/a/shop".into()),
        ..crate::kept::tests::session("a", 1, State::Closed)
    };
    let (claude, open_code) = (of(Agent::Claude), of(Agent::OpenCode));
    assert_eq!(next_agent(&claude, &STARTS, "claude"), Some(Agent::Codex));
    assert_eq!(next_agent(&claude, &[Agent::Claude], ""), None, "no other one is installed");
    assert_eq!(next_agent(&of(Agent::Cline), &STARTS, ""), Some(Agent::Claude));
    assert_eq!(
        [next_agent(&open_code, &STARTS, "codex"), next_agent(&open_code, &STARTS, "")],
        [Some(Agent::Codex), Some(Agent::Claude)]
    );
    assert_eq!(next_agent(&Session { computer: Some("Studio".into()), ..claude.clone() }, &STARTS, ""), None);
    let there = Session {
        computer: Some("Studio".into()),
        folder: None,
        others: vec![Agent::OpenCode, Agent::Codex, Agent::Claude],
        ..claude.clone()
    };
    assert_eq!(next_agents(&there, &STARTS), [Agent::Codex, Agent::OpenCode], "those of its own device");
    assert_eq!(next_agent(&there, &STARTS, ""), None, "a new task takes the work of this device only");
    assert_eq!(next_agent(&Session { folder: None, ..claude }, &STARTS, ""), None);
}

#[test]
fn going_on_with_a_session_keeps_what_was_written() {
    let one = go_on_with("@One", "", None);
    assert_eq!(one, "Continue the work of @One ");
    assert_eq!(go_on_with("@One", &one, Some("@One")), one, "asked twice");
    assert_eq!(go_on_with("@Two", &one, Some("@One")), "Continue the work of @Two ");
    assert_eq!(
        go_on_with("@One", "Continue the work of @One but faster", Some("@One")),
        "Continue the work of @One but faster"
    );
    assert_eq!(go_on_with("@Two", "Fix the cart", None), "Continue the work of @Two \n\nFix the cart");
}

#[test]
fn a_fork_waits_for_the_task_that_starts_and_new_task_makes_it_plain() {
    let fork = |id| Some(Source { session: Arc::new(crate::kept::tests::session(id, 1, State::Ready)), at: None });
    let id = |origin: &Origin| origin.now.as_ref().map(|from| from.session.id.clone());
    for runs in [true, false] {
        let mut origin = Origin::default();
        assert!(origin.choose(fork("a"), false));
        assert!(!origin.choose(fork("b"), true) && id(&origin).unwrap() == "a", "the one that starts keeps its own");
        origin.ended(runs);
        assert_eq!(id(&origin).unwrap(), "b");
    }
    let mut origin = Origin::default();
    origin.choose(fork("a"), false);
    origin.ended(false);
    assert_eq!(id(&origin).unwrap(), "a", "still to be sent again");
    assert!(origin.choose(None, false) && origin.now.is_none());
    assert!(!origin.choose(None, false), "a plain task that failed keeps its reason");
    origin.choose(fork("a"), true);
    origin.choose(None, true);
    origin.ended(true);
    assert!(origin.now.is_none());
}

#[test]
fn what_is_in_the_way_is_said_and_an_empty_box_is_not() {
    let at = |id: &str| Computer {
        id: id.into(),
        name: "Studio".into(),
        synced_at: String::new(),
        online: true,
        mine: false,
    };
    let here = at(HERE);
    let there = at("x");
    let some = Ok(vec![folder("shop", "/a/shop")]);
    assert_eq!(obstacle(&here, &some, true, "Fix it"), None);
    assert_eq!(obstacle(&here, &some, false, " "), None);
    assert_eq!(obstacle(&here, &some, false, "Fix it").unwrap(), "Choose a project first.");
    assert!(obstacle(&here, &some, true, &"x".repeat(MAX_BYTES + 1)).unwrap().contains("too long"));
    assert!(obstacle(&there, &Ok(vec![]), false, "").unwrap().contains("on Studio"));
    assert_eq!(obstacle(&there, &Err("Studio is offline.".into()), false, "").unwrap(), "Studio is offline.");
}

#[test]
fn a_new_session_for_another_account_begins_as_the_old_one_worked_or_says_why_not() {
    let model =
        |id: &str| Model { id: id.into(), name: format!("GPT {id}"), efforts: vec!["low".into()], effort: None };
    let picked = |id: &str, effort: &str| Picked { model: Some(model(id)), effort: Some(effort.into()) };
    let session = |name: &str| Session { model: Some(name.into()), effort: Some("low".into()), ..Session::default() };
    let before = |session: &Session, picked: Picked| as_before(session, picked, vec![model("6")]);
    assert_eq!(before(&session("GPT 6"), Picked::default()), Ok(picked("6", "low")), "as the session worked");
    assert!(before(&session("GPT 7"), Picked::default()).unwrap_err().starts_with("GPT 7 is not offered now"));
    assert_eq!(before(&session("GPT 7"), picked("6", "low")), Ok(picked("6", "low")));
    assert!(before(&session("GPT 6"), picked("6", "max")).unwrap_err().contains("does not offer Max"));
    assert_eq!(before(&Session::default(), Picked::default()), Ok(Picked::default()));
}
