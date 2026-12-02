//! The list of rows a tree view shows.
//!
//! A user interface shows the tree as a flat, scrollable list: every visible
//! node is one row, indented by its depth. [`View`] keeps that list. Expanding
//! a folder inserts its children, sorted, below it; collapsing removes them.
//! The interface then only asks for the rows that are on screen, so it never
//! holds more than a screenful no matter how large the tree is.

use std::collections::HashSet;
use std::ops::Range;

use crate::tree::{NodeId, SortKey, Tree, ROOT};

/// One visible row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: NodeId,
    /// How deep the node is below the root, which is at depth 0.
    pub depth: u16,
}

/// The visible rows of a [`Tree`], in display order.
///
/// A `View` holds node ids, so it must only be used with the tree it was
/// created for.
pub struct View {
    rows: Vec<Row>,
    expanded: HashSet<NodeId>,
    sort: SortKey,
    descending: bool,
}

impl View {
    /// A view showing the root, expanded, with its children largest first.
    pub fn new(tree: &Tree) -> View {
        let mut view = View {
            rows: Vec::new(),
            expanded: HashSet::from([ROOT]),
            sort: SortKey::Allocated,
            descending: true,
        };
        view.rebuild(tree);
        view
    }

    /// Number of visible rows.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The rows in `range`, clipped to the rows that exist.
    pub fn rows(&self, range: Range<usize>) -> &[Row] {
        let end = range.end.min(self.rows.len());
        let start = range.start.min(end);
        &self.rows[start..end]
    }

    pub fn is_expanded(&self, id: NodeId) -> bool {
        self.expanded.contains(&id)
    }

    pub fn sort(&self) -> (SortKey, bool) {
        (self.sort, self.descending)
    }

    /// The row that shows `id`, if it is visible.
    pub fn index_of(&self, id: NodeId) -> Option<usize> {
        self.rows.iter().position(|r| r.id == id)
    }

    /// Expands the folder at row `index`, showing its children. Folders below
    /// it that were expanded before it was last collapsed open again too.
    /// Returns the number of rows added.
    pub fn expand(&mut self, tree: &Tree, index: usize) -> usize {
        let Some(&row) = self.rows.get(index) else {
            return 0;
        };
        if !tree.has_children(row.id) || !self.expanded.insert(row.id) {
            return 0;
        }
        let mut added = Vec::new();
        self.push_children(tree, row, &mut added);
        let count = added.len();
        self.rows.splice(index + 1..index + 1, added);
        count
    }

    /// Collapses the folder at row `index`, hiding everything below it.
    /// Returns the number of rows removed.
    pub fn collapse(&mut self, index: usize) -> usize {
        let Some(&row) = self.rows.get(index) else {
            return 0;
        };
        if !self.expanded.remove(&row.id) {
            return 0;
        }
        let below = &self.rows[index + 1..];
        let count = below
            .iter()
            .position(|r| r.depth <= row.depth)
            .unwrap_or(below.len());
        self.rows.drain(index + 1..index + 1 + count);
        count
    }

    /// Expands the row at `index` if it is collapsed, and the other way round.
    /// Returns `true` if the row is expanded afterwards.
    pub fn toggle(&mut self, tree: &Tree, index: usize) -> bool {
        match self.rows.get(index) {
            Some(row) if self.expanded.contains(&row.id) => {
                self.collapse(index);
                false
            }
            Some(_) => {
                self.expand(tree, index);
                self.rows
                    .get(index)
                    .is_some_and(|r| self.expanded.contains(&r.id))
            }
            None => false,
        }
    }

    /// Changes the sort order. Expanded folders stay expanded.
    pub fn set_sort(&mut self, tree: &Tree, sort: SortKey, descending: bool) {
        if (sort, descending) != (self.sort, self.descending) {
            self.sort = sort;
            self.descending = descending;
            self.rebuild(tree);
        }
    }

    /// Collapses everything except the root.
    pub fn collapse_all(&mut self, tree: &Tree) {
        self.expanded.clear();
        self.expanded.insert(ROOT);
        self.rebuild(tree);
    }

    /// Rebuilds the rows after the tree itself has changed. Folders stay
    /// expanded, and anything that was removed disappears.
    pub fn refresh(&mut self, tree: &Tree) {
        self.expanded
            .retain(|&id| !tree.node(id).has(crate::tree::flags::REMOVED));
        self.expanded.insert(ROOT);
        self.rebuild(tree);
    }

    fn rebuild(&mut self, tree: &Tree) {
        let mut rows = Vec::new();
        if !tree.is_empty() {
            let root = Row { id: ROOT, depth: 0 };
            rows.push(root);
            if self.expanded.contains(&ROOT) {
                self.push_children(tree, root, &mut rows);
            }
        }
        self.rows = rows;
    }

    /// Appends the sorted children of `parent` to `out`, and below each child
    /// that is expanded, its own children.
    fn push_children(&self, tree: &Tree, parent: Row, out: &mut Vec<Row>) {
        let depth = parent.depth.saturating_add(1);
        for id in tree.sorted_children(parent.id, self.sort, self.descending) {
            let row = Row { id, depth };
            out.push(row);
            if self.expanded.contains(&id) {
                self.push_children(tree, row, out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::tests::sample;

    fn names(tree: &Tree, view: &View) -> Vec<String> {
        view.rows(0..usize::MAX)
            .iter()
            .map(|r| format!("{}{}", "  ".repeat(r.depth as usize), tree.name(r.id)))
            .collect()
    }

    #[test]
    fn starts_with_the_root_open_largest_first() {
        let tree = sample();
        let view = View::new(&tree);
        assert_eq!(
            names(&tree, &view),
            ["root", "  Docs", "  a.txt", "  b.txt", "  empty"]
        );
        assert!(view.is_expanded(ROOT));
    }

    #[test]
    fn expand_and_collapse_insert_and_remove_rows() {
        let tree = sample();
        let mut view = View::new(&tree);

        assert_eq!(view.expand(&tree, 1), 3);
        assert_eq!(
            names(&tree, &view),
            [
                "root",
                "  Docs",
                "    big.bin",
                "    link.bin",
                "    deep",
                "  a.txt",
                "  b.txt",
                "  empty"
            ]
        );
        // Expanding again, or expanding a file or an empty folder, does nothing.
        assert_eq!(view.expand(&tree, 1), 0);
        assert_eq!(view.expand(&tree, 5), 0);
        assert_eq!(view.expand(&tree, 7), 0);
        assert_eq!(view.expand(&tree, 99), 0);

        assert_eq!(view.expand(&tree, 4), 1);
        assert_eq!(names(&tree, &view)[5], "      x");

        assert_eq!(view.collapse(1), 4);
        assert_eq!(view.len(), 5);
        assert_eq!(view.collapse(1), 0);
    }

    #[test]
    fn reopening_a_folder_restores_what_was_open_below_it() {
        let tree = sample();
        let mut view = View::new(&tree);
        view.expand(&tree, 1);
        view.expand(&tree, 4);
        view.collapse(1);

        assert_eq!(view.expand(&tree, 1), 4);
        assert_eq!(names(&tree, &view)[5], "      x");
    }

    #[test]
    fn toggle_reports_the_new_state() {
        let tree = sample();
        let mut view = View::new(&tree);
        assert!(view.toggle(&tree, 1));
        assert!(!view.toggle(&tree, 1));
        // A file cannot be expanded.
        assert!(!view.toggle(&tree, 2));
        assert!(!view.toggle(&tree, 99));
        // Collapsing the root leaves only the root.
        assert!(!view.toggle(&tree, 0));
        assert_eq!(view.len(), 1);
    }

    #[test]
    fn changing_the_sort_keeps_folders_open() {
        let tree = sample();
        let mut view = View::new(&tree);
        view.expand(&tree, 1);
        view.set_sort(&tree, SortKey::Name, false);
        assert_eq!(
            names(&tree, &view),
            [
                "root",
                "  a.txt",
                "  b.txt",
                "  Docs",
                "    big.bin",
                "    deep",
                "    link.bin",
                "  empty"
            ]
        );
        assert_eq!(view.sort(), (SortKey::Name, false));
        assert_eq!(
            view.index_of(tree.find_child(ROOT, "Docs").unwrap()),
            Some(3)
        );

        view.collapse_all(&tree);
        assert_eq!(view.len(), 5);
    }

    #[test]
    fn rows_are_clipped_to_what_exists() {
        let tree = sample();
        let view = View::new(&tree);
        assert_eq!(view.rows(3..10).len(), 2);
        assert_eq!(view.rows(10..20).len(), 0);
        assert_eq!(view.rows(0..2)[1].depth, 1);
    }
}
