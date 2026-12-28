use super::here::own;
use super::*;
use agentmind::team::Peer;
use agentmind_messaging::Agent;
use agentmind_sync::Live;

#[test]
fn a_computer_that_forgot_this_one_is_new_only_once() {
    let near = |link| {
        [Near {
            peer: Peer { id: "ben".into(), name: "Ben".into(), synced_at: String::new() },
            mine: false,
            link,
            live: Live::default(),
        }]
    };
    let mut gone = HashSet::new();
    let new = [Link::Online, Link::Removed, Link::Removed, Link::Online, Link::Removed]
        .map(|link| newly_gone(&near(link), &mut gone).len());
    assert_eq!(new, [0, 1, 0, 0, 1]);
}

#[test]
fn a_worktree_there_is_known_also_when_that_computer_is_offline() {
    let dir = std::env::temp_dir().join(format!("agentmind-trees-{}", std::process::id()));
    let (tree, main) = (dir.join("tree"), dir.join("shop"));
    std::fs::create_dir_all(&tree).unwrap();
    std::fs::create_dir_all(main.join(".git/worktrees/tree")).unwrap();
    std::fs::write(tree.join(".git"), "gitdir: ../shop/.git/worktrees/tree\n").unwrap();
    std::fs::write(main.join(".git/worktrees/tree/HEAD"), "ref: refs/heads/fix/cart\n").unwrap();
    let sources =
        [("a", tree.clone()), ("b", tree), ("c", main)].map(|(id, folder)| (own(id), (Agent::Claude, folder)));
    let live = Live { worktrees: graph::worktrees(&sources.into()), ..Live::default() };
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    note_open(
        &store,
        &Near {
            peer: Peer { id: "ben".into(), name: "Ben".into(), synced_at: String::new() },
            mine: false,
            link: Link::Online,
            live,
        },
        &mut HashMap::new(),
    );
    assert_eq!(worktrees_on(&store, "ben"), ["a", "b"].map(|id| (id.into(), Some("fix/cart".into()))).into());
    assert!(worktrees_on(&store, "cy").is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn only_a_request_that_may_have_arrived_goes_again_under_its_name() {
    let store = Arc::new(Mutex::new(Store::open(Path::new(":memory:")).unwrap()));
    let others = Others::new(sync::internet(), Arc::default());
    // Nothing is connected, because nobody is asked.
    let team = Team::open(Path::new("none"), store, (), sync::internet());
    *held(&others.running) = Some((Arc::new(Runtime::new().unwrap()), team));
    let send = |fails: Option<sync::Error>| {
        let mut used = String::new();
        let done = others.send(["ben", "/work/shop", "hi"], async |_, id| {
            used = id.into();
            fails.map_or(Ok(String::new()), Err)
        });
        (used, done)
    };
    let (first, why) = send(Some(sync::Error::Unsure("It dropped.".into())));
    assert_eq!(why.unwrap_err(), "It dropped. It is safe to try again.");
    let (again, _) = send(Some("Ben said no.".into()));
    assert_eq!(again, first);
    assert_ne!(send(None).0, first);
}

#[test]
fn a_follow_up_that_may_have_arrived_says_so_when_this_computer_was_removed() {
    let why = |again| match outcome(Delivery::NotSent(Link::Removed), again) {
        Outcome::Failed(why) => why,
        _ => panic!("it cannot arrive any more"),
    };
    assert!(why(false).ends_with("needs a new invite."));
    assert!(why(true).contains("needs a new invite. This may have arrived"));
}
