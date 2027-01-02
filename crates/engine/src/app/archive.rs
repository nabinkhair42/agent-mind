use super::finished::{Busy, busy};
use super::{App, Compare, Reply};
use crate::agents::bare;
use agentmind::store::Marked;
use agentmind::team::from_computer;
use agentmind_messaging::{self as messaging, What};
use std::sync::Arc;

impl App {
    /// Until this is called an agent hears that nothing can be put away, and finished tasks stay.
    pub fn on_archive(self: &Arc<Self>) {
        let app = Arc::downgrade(self);
        self.team.on_archive(move |node| app.upgrade().ok_or("AgentMind is closing.")?.put_away(node));
        let app = Arc::downgrade(self);
        let _ = self.agents.finished.set(Box::new(move || {
            if let Some(Err(e)) = app.upgrade().map(|app| app.put_away_finished()) {
                eprintln!("agentmind: finished tasks were not put away: {e}");
            }
        }));
    }

    /// Renames, moves or archives a session of this device or of a connected one, see `marks`. Only changes what is
    /// in memory. Returns `SessionMarks::changes` after it.
    ///
    /// This is what the person does. The provider of a session of this device hears a name and the archive too, see
    /// `provider`; what AgentMind puts away by itself goes by `keep`, which tells nobody.
    pub fn mark(&self, session: &str, marked: Marked) -> Reply<u64> {
        if from_computer(session).is_none()
            && let Ok(graph) = self.graph()
        {
            let store = graph.store();
            let works = || crate::provider::works(&store, &self.agents, session);
            crate::provider::tell(&store, &self.folders.homes(), session, &marked, works);
        }
        self.keep(session, marked)
    }

    pub(super) fn keep(&self, session: &str, marked: Marked) -> Reply<u64> {
        let marks = &self.team.marks;
        if from_computer(session).is_none() {
            return Ok(marks.set(None, bare(session), marked));
        }
        let (computer, there) = self.on(session).ok_or("That device is not connected any more.")?;
        Ok(marks.set(Some(&computer), &there, marked))
    }

    /// For an agent that may do it, see `messaging::archive`. Returns a sentence for it.
    fn put_away(&self, node: &str) -> Reply<String> {
        let overview = self.overview()?;
        let session = overview.sessions.iter().find(|session| session.id == node);
        let session = session.ok_or("It stands in no list of AgentMind here, so nothing was put away.")?;
        match busy(session) {
            Some(Busy::Unknown) => {
                return Err(
                    "AgentMind cannot tell now whether it works, so it was not put away. Try again later.".into()
                );
            }
            Some(Busy::NeedsYou) => return Err("It needs your person, so it was not put away.".into()),
            Some(Busy::Works) => return Err("It still works, so it was not put away.".into()),
            None => {}
        }
        if session.worktree.is_some() {
            let left = self.changed_files(node, &Compare::Uncommitted).map_err(|why| {
                format!("AgentMind could not look for changes in its worktree, so it was not put away. {why}")
            })?;
            if !left.is_empty() {
                return Err("Its worktree has changes that are not committed, so it was not put away.".into());
            }
        }
        // Asked twice, it must not bring the session back. The clock of another device can be ahead of this one.
        if !overview.marks.as_ref().is_some_and(|marks| marks.archived.contains_key(node)) {
            self.keep(node, Marked::Archived(Some(crate::marks::now_s().max(session.at))))?;
            let store = self.graph()?.store();
            messaging::note(&store.conn, node.trim_start_matches("session:"), What::Archived, "");
        }
        Ok("It is in the archive now. Nothing was deleted, and it comes back when something happens in it.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentmind::store::{put_edge, put_node};
    use std::process::Command;

    #[test]
    fn an_agent_puts_away_only_what_rests_and_has_committed_its_work() {
        let dir = std::env::temp_dir().join(format!("agentmind-put-away-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (shop, tree) = (dir.join("shop"), dir.join("tree"));
        std::fs::create_dir_all(&shop).unwrap();
        let git = |args: &[&str]| {
            let who = ["-c", "user.name=Ana", "-c", "user.email=ana@shop.test", "-c", "commit.gpgsign=false"];
            assert!(Command::new("git").args(who).args(args).current_dir(&shop).status().unwrap().success());
        };
        git(&["init", "--quiet"]);
        git(&["commit", "--quiet", "--allow-empty", "-m", "Begin"]);
        git(&["worktree", "add", "--quiet", "-b", "fix", tree.to_str().unwrap()]);
        std::fs::write(tree.join("new.txt"), "made up").unwrap();

        let folders = crate::Folders { data: dir.join("data"), ..Default::default() };
        std::fs::create_dir_all(&folders.data).unwrap();
        // Never started, so it asks no agent and reaches nobody.
        let app = App::open_on(folders, Arc::new(|_| unreachable!("no team"))).unwrap();
        {
            let mut store = app.graph().unwrap().store();
            let sql = "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('/none/a.jsonl', 0, 'a', ?1, '', 0)";
            store.conn.execute(sql, [tree.to_str().unwrap()]).unwrap();
            let (tx, at) = (store.conn.transaction().unwrap(), "2026-01-01T00:00:00Z");
            put_node(&tx, "session:a", "session", "Fix", "", at).unwrap();
            put_node(&tx, "project:host/shop", "project", "shop", "", at).unwrap();
            put_edge(&tx, "session:a", "in", "project:host/shop", at).unwrap();
            tx.commit().unwrap();
        }
        let put = |node: &str| app.put_away(node);
        let archived = || app.overview().unwrap().marks.unwrap().archived.into_keys().collect::<Vec<_>>();
        assert!(put("session:b").unwrap_err().contains("in no list"));
        assert!(put("session:a").unwrap_err().contains("cannot tell"), "its agent was not asked yet");
        app.agents.set_open("session:a", Default::default());
        assert!(put("session:a").unwrap_err().contains("not committed"));
        assert!(archived().is_empty());
        std::fs::remove_file(tree.join("new.txt")).unwrap();
        put("session:a").unwrap();
        put("session:a").unwrap();
        assert_eq!(archived(), ["session:a"], "also without a window");
        let log = app.log(&["session:a".into()]).unwrap().events;
        assert_eq!(log.iter().map(|event| event.what).collect::<Vec<_>>(), [What::Archived]);
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }
    /// What the person does reaches the provider; what AgentMind does by itself does not. A stand-in server of OpenCode.
    #[test]
    fn only_the_person_sets_a_name_and_the_archive_at_the_provider() {
        use std::io::{BufRead, BufReader, Read, Write};
        let dir = std::env::temp_dir().join(format!("agentmind-at-provider-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (state, data) = (dir.join("opencode"), dir.join("data"));
        std::fs::create_dir_all(&state).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let service = format!(r#"{{"url":"http://{}","password":"quokka-77"}}"#, listener.local_addr().unwrap());
        std::fs::write(state.join("service.json"), service).unwrap();
        let (told, heard) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = BufReader::new(stream);
                let (mut head, mut line) = (String::new(), String::new());
                while stream.read_line(&mut line).unwrap() > 2 {
                    head += &line;
                    line.clear();
                }
                let length: usize =
                    head.lines().find_map(|l| l.strip_prefix("Content-Length: ")?.parse().ok()).unwrap_or(0);
                let mut body = vec![0; length];
                stream.read_exact(&mut body).unwrap();
                told.send(format!("{}|{}", head.lines().next().unwrap(), String::from_utf8_lossy(&body))).unwrap();
                stream.get_mut().write_all(b"HTTP/1.1 204 Made up\r\nContent-Length: 0\r\n\r\n").unwrap();
            }
        });
        let folders = crate::Folders { data, opencode_state: state, ..Default::default() };
        let app = App::open_on(folders, Arc::new(|_| unreachable!("no team"))).unwrap();
        {
            let store = app.graph().unwrap().store();
            let sql = "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('/none/opencode.db', 0, 'ses_a', '/w', '', 0)";
            store.conn.execute(sql, []).unwrap();
        }
        let wait = || heard.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        // By itself: nothing goes there.
        app.keep("session:ses_a", Marked::Archived(Some(5))).unwrap();
        app.mark("session:ses_a", Marked::Name(Some("Tidy".into()))).unwrap();
        assert_eq!(wait(), r#"PATCH /api/session/ses_a HTTP/1.1|{"title":"Tidy"}"#);
        app.mark("session:ses_a", Marked::Project(Some("p".into()))).unwrap();
        // Archive and Undo at once: the provider hears them one after the other, so the last one stands.
        app.mark("session:ses_a", Marked::Archived(Some(7))).unwrap();
        app.mark("session:ses_a", Marked::Archived(None)).unwrap();
        assert_eq!(wait(), r#"PATCH /api/session/ses_a HTTP/1.1|{"archived":true}"#);
        assert_eq!(wait(), r#"PATCH /api/session/ses_a HTTP/1.1|{"archived":false}"#);
        assert!(heard.recv_timeout(std::time::Duration::from_millis(300)).is_err(), "nothing else was said");
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
