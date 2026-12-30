use std::cmp::Ordering;
use std::collections::HashSet;

/// What lies in a folder follows it.
#[derive(Clone, PartialEq, Debug)]
pub struct Node {
    /// With `/` between its parts, and none at the end.
    pub path: String,
    low: String,
    pub depth: usize,
    /// Only for a folder: where the nodes in it end.
    end: Option<usize>,
    /// It is ignored, or a folder in which everything is.
    pub ignored: bool,
}

impl Node {
    fn new(path: &str, depth: usize, end: Option<usize>, ignored: bool) -> Self {
        Self { path: path.into(), low: path.to_lowercase(), depth, end, ignored }
    }

    pub fn folder(&self) -> bool {
        self.end.is_some()
    }

    pub fn parts(&self) -> (&str, &str) {
        self.path.rsplit_once('/').unwrap_or(("", &self.path))
    }
}

#[derive(Default)]
pub struct Tree {
    pub paths: Vec<String>,
    /// A folder ends with a slash.
    pub ignored: Vec<String>,
    /// The ignored folders in which somebody looked.
    pub read: Vec<String>,
    pub nodes: Vec<Node>,
}

impl Tree {
    pub fn new(paths: Vec<String>, ignored: Vec<String>, read: Vec<String>) -> Self {
        let usual = paths.iter().map(|path| (path.as_str(), false));
        let mut sorted: Vec<(&str, bool)> = usual.chain(ignored.iter().map(|path| (path.as_str(), true))).collect();
        sorted.sort_unstable_by(|a, b| order(a.0, b.0).then(a.1.cmp(&b.1)));
        sorted.dedup_by_key(|(path, _)| *path);
        let (mut nodes, mut within) = (Vec::<Node>::new(), Vec::<usize>::new());
        for (path, is_ignored) in sorted {
            while let Some(&ix) = within.last()
                && !path.strip_prefix(nodes[ix].path.as_str()).is_some_and(|rest| rest.starts_with('/'))
            {
                nodes[ix].end = Some(nodes.len());
                within.pop();
            }
            let known = within.last().map_or(0, |ix| nodes[*ix].path.len() + 1);
            for (at, _) in path[known..].match_indices('/') {
                nodes.push(Node::new(&path[..known + at], within.len(), Some(0), true));
                within.push(nodes.len() - 1);
            }
            if !is_ignored {
                within.iter().for_each(|ix| nodes[*ix].ignored = false);
            }
            if !path.ends_with('/') {
                nodes.push(Node::new(path, within.len(), None, is_ignored));
            }
        }
        for ix in within {
            nodes[ix].end = Some(nodes.len());
        }
        Self { paths, ignored, read, nodes }
    }

    pub fn rows(&self, open: &HashSet<String>) -> Vec<usize> {
        let (mut rows, mut next) = (Vec::new(), 0);
        while let Some(node) = self.nodes.get(next) {
            rows.push(next);
            next = node.end.filter(|_| !open.contains(&node.path)).unwrap_or(next + 1);
        }
        rows
    }

    /// An ignored file only when its whole name was typed.
    pub fn find(&self, query: &str) -> Vec<usize> {
        let query = query.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        let fits = |node: &Node| match node.ignored {
            true => node.low.rsplit('/').next() == Some(query.trim()),
            false => words.iter().all(|word| node.low.contains(word)),
        };
        (0..self.nodes.len()).filter(|ix| !self.nodes[*ix].folder() && fits(&self.nodes[*ix])).collect()
    }

    /// Those of the open folders that git ignores, or that lie in one that it ignores.
    pub fn to_read(&self, open: &HashSet<String>) -> Vec<String> {
        let ignored = |path: &str| {
            let path = format!("{path}/");
            self.ignored.iter().any(|folder| folder.ends_with('/') && path.starts_with(folder.as_str()))
        };
        let mut found: Vec<String> = open.iter().filter(|path| ignored(path)).cloned().collect();
        found.sort_unstable();
        found
    }
}

pub fn above(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(|(ix, _)| &path[..ix])
}

/// Folders first, then by name, where capital letters are not told from small ones.
fn order(mut a: &str, mut b: &str) -> Ordering {
    loop {
        let (x, y) = (a.split_once('/'), b.split_once('/'));
        match (x, y) {
            (Some((x, rest_a)), Some((y, rest_b))) if x == y => (a, b) = (rest_a, rest_b),
            _ => {
                let (one, other) = (x.map_or(a, |x| x.0), y.map_or(b, |y| y.0));
                let low = |name: &str| name.to_lowercase();
                return y
                    .is_some()
                    .cmp(&x.is_some())
                    .then_with(|| low(one).cmp(&low(other)))
                    .then_with(|| one.cmp(other));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_come_first_and_open_and_close() {
        let tree = Tree::new(
            ["b.rs", "src/ui/a.rs", "README.md", "src/z.rs", "src/ui-old.rs", "Src/x.rs", "docs/a.md", "a"]
                .map(String::from)
                .to_vec(),
            Vec::new(),
            Vec::new(),
        );
        let rows = |open: &[&str]| {
            let open = open.iter().map(|path| path.to_string()).collect();
            tree.rows(&open)
                .into_iter()
                .map(|ix| (tree.nodes[ix].depth, tree.nodes[ix].path.as_str()))
                .collect::<Vec<_>>()
        };
        assert_eq!(rows(&[]), [(0, "docs"), (0, "Src"), (0, "src"), (0, "a"), (0, "b.rs"), (0, "README.md")]);
        assert_eq!(rows(&["src"])[2..6], [(0, "src"), (1, "src/ui"), (1, "src/ui-old.rs"), (1, "src/z.rs")]);
        assert_eq!(rows(&["src/ui"]).len(), 6);
        assert_eq!(rows(&["src", "src/ui"])[3..5], [(1, "src/ui"), (2, "src/ui/a.rs")]);
        let found =
            |query: &str| tree.find(query).into_iter().map(|ix| tree.nodes[ix].path.as_str()).collect::<Vec<_>>();
        assert_eq!(found("UI a"), ["src/ui/a.rs"]);
        assert_eq!(found("readme"), ["README.md"]);
        assert_eq!(above("src/ui/a.rs").collect::<Vec<_>>(), ["src", "src/ui"]);
        assert!(Tree::default().rows(&HashSet::new()).is_empty());
    }

    #[test]
    fn ignored_files_stand_between_the_others_and_their_folders_are_read_when_open() {
        let all = |paths: &[&str]| paths.iter().map(|path| path.to_string()).collect::<Vec<_>>();
        let tree = |ignored: &[&str]| Tree::new(all(&["src/cart.rs", "web/a.rs"]), all(ignored), Vec::new());
        let closed = tree(&["target/", ".env", "src/b.log", "src/cart.rs"]);
        let rows = |tree: &Tree, open: &[&str]| {
            let rows = tree.rows(&all(open).into_iter().collect());
            rows.into_iter().map(|ix| (tree.nodes[ix].path.clone(), tree.nodes[ix].ignored)).collect::<Vec<_>>()
        };
        let want = |rows: &[(&str, bool)]| rows.iter().map(|row| (row.0.to_string(), row.1)).collect::<Vec<_>>();
        assert_eq!(
            rows(&closed, &["src", "target"]),
            want(&[
                ("src", false),
                ("src/b.log", true),
                ("src/cart.rs", false),
                ("target", true),
                ("web", false),
                (".env", true)
            ])
        );
        assert!(closed.nodes.iter().any(|node| node.path == "target" && node.folder()));
        let found = |query: &str| closed.find(query).into_iter().map(|ix| &*closed.nodes[ix].path).collect::<Vec<_>>();
        assert_eq!((found("env"), found(".ENV"), found("cart")), (vec![], vec![".env"], vec!["src/cart.rs"]));

        let open: HashSet<String> = all(&["src", "target", "target/deep"]).into_iter().collect();
        assert_eq!(closed.to_read(&open), ["target", "target/deep"]);
        let read = tree(&["target/", "target/deep/", "target/deep/x", "target/a"]);
        assert_eq!(
            rows(&read, &["target"])[1..4],
            want(&[("target", true), ("target/deep", true), ("target/a", true)])
        );
    }
}
