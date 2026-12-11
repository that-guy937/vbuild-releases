//! Undo and redo with whole-document snapshots. Voxel grids are reference counted,
//! so a snapshot only costs memory for the objects that changed afterwards.

use std::collections::HashSet;
use std::sync::Arc;

use crate::model::Project;

const MAX_STEPS: usize = 100;
const MAX_BYTES: usize = 768 << 20;

struct Snapshot {
    project: Project,
    revision: u64,
}

#[derive(Default)]
pub struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    revision: u64,
    last_revision: u64,
    saved: u64,
    /// Number of undo steps to keep, if not the usual number.
    limit: Option<usize>,
}

impl History {
    pub fn set_limit(&mut self, steps: usize) {
        self.limit = Some(steps.max(1));
    }

    /// Records `before`, the document as it was prior to an edit just made.
    pub fn commit(&mut self, before: Project) {
        self.undo.push(Snapshot { project: before, revision: self.revision });
        self.redo.clear();
        self.last_revision += 1;
        self.revision = self.last_revision;
        self.trim();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self, project: &mut Project) -> bool {
        let Some(step) = self.undo.pop() else { return false };
        let current = std::mem::replace(project, step.project);
        self.redo.push(Snapshot { project: current, revision: self.revision });
        self.revision = step.revision;
        true
    }

    pub fn redo(&mut self, project: &mut Project) -> bool {
        let Some(step) = self.redo.pop() else { return false };
        let current = std::mem::replace(project, step.project);
        self.undo.push(Snapshot { project: current, revision: self.revision });
        self.revision = step.revision;
        true
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.revision;
    }

    /// True when the document differs from what was last saved or opened.
    pub fn is_dirty(&self) -> bool {
        self.saved != self.revision
    }

    fn trim(&mut self) {
        while self.undo.len() > self.limit.unwrap_or(MAX_STEPS) {
            self.undo.remove(0);
        }
        // Drop the oldest steps once their grids use too much memory.
        let mut seen = HashSet::new();
        let mut bytes = 0;
        let keep_from = self
            .undo
            .iter()
            .enumerate()
            .rev()
            .find(|(_, step)| {
                for o in &step.project.objects {
                    if seen.insert(Arc::as_ptr(&o.grid)) {
                        bytes += o.grid.volume();
                    }
                }
                bytes > MAX_BYTES
            })
            .map(|(i, _)| i + 1);
        if let Some(n) = keep_from {
            self.undo.drain(..n.min(self.undo.len().saturating_sub(1)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_and_dirty() {
        let mut project = Project::new();
        let mut history = History::default();
        assert!(!history.is_dirty());
        let before = project.clone();
        project.objects[0].name = "changed".into();
        history.commit(before);
        assert!(history.is_dirty());
        assert!(history.undo(&mut project));
        assert_eq!(project.objects[0].name, "object");
        assert!(!history.is_dirty());
        assert!(history.redo(&mut project));
        assert_eq!(project.objects[0].name, "changed");
        history.mark_saved();
        assert!(!history.is_dirty());
    }
}
