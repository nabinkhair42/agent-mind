//! The files of a project as a tree, from their paths alone.

use std::cmp::Ordering;
use std::collections::HashSet;

/// A folder or a file. What lies in a folder follows it.
#[derive(Clone, PartialEq, Debug)]
pub struct Node {
    /// With `/` between its parts, and none at the end.
    pub path: String,
    low: String,
    pub depth: usize,
    /// Only for a folder: where the nodes in it end.
    end: Option<usize>,
}

impl Node {
    fn new(path: &str, depth: usize, end: Option<usize>) -> Self {
        Self { path: path.into(), low: path.to_lowercase(), depth, end }
    }

    pub fn folder(&self) -> bool {
        self.end.is_some()
    }

    /// The folder it is in, and its name.
    pub fn parts(&self) -> (&str, &str) {
        self.path.rsplit_once('/').unwrap_or(("", &self.path))
    }
}

#[derive(Default)]
pub struct Tree {
    /// What it was made from.
    pub paths: Vec<String>,
    pub nodes: Vec<Node>,
}

impl Tree {
    pub fn new(paths: Vec<String>) -> Self {
        let mut sorted: Vec<&str> = paths.iter().map(String::as_str).collect();
        sorted.sort_unstable_by(|a, b| order(a, b));
        sorted.dedup();
        // The folders that the path before lies in.
        let (mut nodes, mut within) = (Vec::<Node>::new(), Vec::<usize>::new());
        for path in sorted {
            while let Some(&ix) = within.last()
                && !path.strip_prefix(nodes[ix].path.as_str()).is_some_and(|rest| rest.starts_with('/'))
            {
                nodes[ix].end = Some(nodes.len());
                within.pop();
            }
            let known = within.last().map_or(0, |ix| nodes[*ix].path.len() + 1);
            for (at, _) in path[known..].match_indices('/') {
                nodes.push(Node::new(&path[..known + at], within.len(), Some(0)));
                within.push(nodes.len() - 1);
            }
            nodes.push(Node::new(path, within.len(), None));
        }
        for ix in within {
            nodes[ix].end = Some(nodes.len());
        }
        Self { paths, nodes }
    }

    /// The nodes in the folders that are open.
    pub fn rows(&self, open: &HashSet<String>) -> Vec<usize> {
        let (mut rows, mut next) = (Vec::new(), 0);
        while let Some(node) = self.nodes.get(next) {
            rows.push(next);
            next = node.end.filter(|_| !open.contains(&node.path)).unwrap_or(next + 1);
        }
        rows
    }

    /// The files with every word of the query in their path.
    pub fn find(&self, query: &str) -> Vec<usize> {
        let query = query.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        (0..self.nodes.len())
            .filter(|ix| !self.nodes[*ix].folder() && words.iter().all(|word| self.nodes[*ix].low.contains(word)))
            .collect()
    }
}

/// The folders that a path lies in.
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
        // One that is open in a closed folder shows nothing.
        assert_eq!(rows(&["src/ui"]).len(), 6);
        assert_eq!(rows(&["src", "src/ui"])[3..5], [(1, "src/ui"), (2, "src/ui/a.rs")]);
        let found =
            |query: &str| tree.find(query).into_iter().map(|ix| tree.nodes[ix].path.as_str()).collect::<Vec<_>>();
        assert_eq!(found("UI a"), ["src/ui/a.rs"]);
        assert_eq!(found("readme"), ["README.md"]);
        assert_eq!(above("src/ui/a.rs").collect::<Vec<_>>(), ["src", "src/ui"]);
        assert!(Tree::new(Vec::new()).rows(&HashSet::new()).is_empty());
    }
}
