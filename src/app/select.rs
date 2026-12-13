//! Voxel selections: any set of an object's cells, how they are picked and how
//! they are highlighted.

use std::sync::Arc;

use glam::{IVec3, Vec3};
use vbuild::fill;
use vbuild::model::Grid;
use vbuild::raycast;

use super::VBuildApp;
use super::renderer::Ghost;

/// Mesh cache key for the highlight, far from any object id.
const HIGHLIGHT_ID: u64 = u64::MAX - 2;

/// How Select Voxels picks cells.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SelectBy {
    /// Drag out a box of cells.
    Box,
    /// Paint over voxels with the brush.
    Brush,
    /// Click a voxel to take those of its colour.
    Colour,
}

/// Voxels of one object chosen with Select Voxels.
#[derive(Clone)]
pub struct VoxelSelection {
    pub object: u64,
    /// Non-zero where a cell is selected; the same size as the object's grid.
    pub mask: Arc<Grid>,
    /// Bounds of the selected cells.
    pub lo: IVec3,
    pub hi: IVec3,
}

impl VoxelSelection {
    /// `current`, or an empty selection if it belongs elsewhere, with whatever
    /// `add` puts in the mask. `add` returns the bounds of what it wrote.
    fn extend(
        current: Option<Self>,
        object: u64,
        size: IVec3,
        add: impl FnOnce(&mut Grid) -> Option<(IVec3, IVec3)>,
    ) -> Option<Self> {
        let current = current.filter(|s| s.object == object && s.mask.size() == size);
        let (mut mask, old) = match current {
            Some(s) => (s.mask, Some((s.lo, s.hi))),
            None => (Arc::new(Grid::new(size)), None),
        };
        let bounds = match (old, add(Arc::make_mut(&mut mask))) {
            (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
            (a, b) => a.or(b),
        };
        bounds.map(|(lo, hi)| Self { object, mask, lo, hi })
    }

    /// Adds single cells; those outside the grid are ignored.
    pub fn with_cells(
        current: Option<Self>,
        object: u64,
        size: IVec3,
        cells: impl IntoIterator<Item = IVec3>,
    ) -> Option<Self> {
        Self::extend(current, object, size, |mask| {
            let mut bounds: Option<(IVec3, IVec3)> = None;
            for p in cells {
                if mask.contains(p) {
                    mask.set(p, 1);
                    bounds = Some(bounds.map_or((p, p), |(lo, hi)| (lo.min(p), hi.max(p))));
                }
            }
            bounds
        })
    }

    /// Adds every cell of the box with corners `a` and `b`.
    pub fn with_box(
        current: Option<Self>,
        object: u64,
        size: IVec3,
        a: IVec3,
        b: IVec3,
    ) -> Option<Self> {
        Self::extend(current, object, size, |mask| {
            let lo = a.min(b).max(IVec3::ZERO);
            let hi = a.max(b).min(size - IVec3::ONE);
            mask.fill_box(lo, hi, 1);
            lo.cmple(hi).all().then_some((lo, hi))
        })
    }

    /// The selection moved by `delta` within a grid of `size`. Cells that fall
    /// outside are dropped.
    pub fn moved(&self, delta: IVec3, size: IVec3) -> Option<Self> {
        let cells = self.mask.voxels().map(|(p, _)| p + delta);
        Self::with_cells(None, self.object, size, cells)
    }
}

/// The selected voxels as a grid of their own, kept up to date for drawing.
pub struct Highlight {
    pub grid: Arc<Grid>,
    /// Object, mask version and grid version it was made from.
    key: Option<(u64, u64, u64)>,
    /// Bounds of the selection it was made from.
    bounds: (IVec3, IVec3),
}

impl Default for Highlight {
    fn default() -> Self {
        Self {
            grid: Arc::new(Grid::new(IVec3::ONE)),
            key: None,
            bounds: (IVec3::ZERO, IVec3::ZERO),
        }
    }
}

impl VBuildApp {
    /// The selection, if it belongs to the current object.
    pub(super) fn selection(&self) -> Option<&VoxelSelection> {
        self.voxel_selection.as_ref().filter(|s| s.object == self.selected)
    }

    /// How many voxels, not counting empty cells, are selected.
    pub(super) fn selected_count(&self) -> usize {
        if self.selection().is_some() { self.highlight.grid.count() } else { 0 }
    }

    /// Selects the voxels of the clicked voxel's colour. With `add` they join what
    /// is selected already.
    pub(super) fn select_colour(&mut self, origin: Vec3, dir: Vec3, walls: bool, add: bool) {
        let Some(object) = self.project.object(self.selected) else { return };
        let grid = object.grid.clone();
        let start = if walls {
            raycast::walls(&grid, origin, dir).map(|hit| hit.adjacent())
        } else {
            raycast::voxels(&grid, origin, dir).map(|hit| hit.voxel)
        };
        let current = if add { self.voxel_selection.take() } else { None };
        let cells = start.map_or_else(Vec::new, |start| {
            fill::same_colour(&grid, start, self.colour_connected)
        });
        self.voxel_selection =
            VoxelSelection::with_cells(current, self.selected, grid.size(), cells);
        self.describe_selection();
    }

    /// Says in the status bar what is selected.
    pub(super) fn describe_selection(&mut self) {
        self.refresh_highlight();
        self.status = match self.selection() {
            Some(s) => {
                let d = s.hi - s.lo + IVec3::ONE;
                format!(
                    "Selected {} voxels within {} x {} x {}  (Shift adds more)",
                    self.selected_count(),
                    d.x,
                    d.y,
                    d.z
                )
            }
            None => String::new(),
        };
    }

    /// Brings the highlight in line with the selection and the object, and says
    /// whether it changed.
    pub(super) fn refresh_highlight(&mut self) -> bool {
        let Some(selection) = self.selection() else {
            let had = self.highlight.key.take().is_some();
            if had {
                self.highlight = Highlight::default();
            }
            return had;
        };
        let Some(object) = self.project.object(selection.object) else { return false };
        let key = (object.id, selection.mask.version(), object.grid.version());
        if self.highlight.key == Some(key) {
            return false;
        }
        let (source, mask) = (object.grid.clone(), selection.mask.clone());
        let new = (selection.lo, selection.hi);
        let highlight = &mut self.highlight;
        // Updating in place means only the parts that changed are meshed again.
        let (mut lo, mut hi) = new;
        if highlight.grid.size() == source.size() {
            lo = lo.min(highlight.bounds.0);
            hi = hi.max(highlight.bounds.1);
        } else {
            highlight.grid = Arc::new(Grid::new(source.size()));
        }
        let grid = Arc::make_mut(&mut highlight.grid);
        for p in vbuild::ops::box_cells(lo, hi) {
            let colour = if mask.get(p) != 0 { source.get(p) } else { 0 };
            grid.set(p, colour);
        }
        highlight.key = Some(key);
        highlight.bounds = new;
        true
    }

    /// The selected voxels tinted, for the tools that act on a selection.
    pub(super) fn highlight_ghost(&self) -> Option<Ghost> {
        use super::Tool::{Mirror, MoveVoxels, Repeat, SelectVoxels};
        if !matches!(self.tool, SelectVoxels | MoveVoxels | Mirror | Repeat) {
            return None;
        }
        let selection = self.selection()?;
        let object = self.project.object(selection.object)?;
        if self.project.is_hidden(object) || self.highlight.grid.count() == 0 {
            return None;
        }
        let place = self.project.placement(object);
        Some(Ghost {
            id: HIGHLIGHT_ID,
            grid: self.highlight.grid.clone(),
            model: place.matrix(),
            rotation: place.transform.rot.to_mat3(),
            tint: [1.0, 0.82, 0.15, 0.85],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selections_stack_and_move() {
        let size = IVec3::splat(8);
        let first = VoxelSelection::with_box(None, 1, size, IVec3::ZERO, IVec3::splat(1));
        assert_eq!(first.as_ref().unwrap().mask.count(), 8);
        // Adding keeps what was there and widens the bounds.
        let both = VoxelSelection::with_cells(first.clone(), 1, size, [IVec3::new(5, 0, 6)]);
        let both = both.unwrap();
        assert_eq!(both.mask.count(), 9);
        assert_eq!((both.lo, both.hi), (IVec3::ZERO, IVec3::new(5, 1, 6)));
        // Adding nothing changes nothing; a selection in another object is not added to.
        let same = VoxelSelection::with_cells(first.clone(), 1, size, []).unwrap();
        assert_eq!(same.mask.count(), 8);
        let other = VoxelSelection::with_cells(first, 2, size, [IVec3::ONE]).unwrap();
        assert_eq!(other.mask.count(), 1);
        assert!(VoxelSelection::with_cells(None, 1, size, [IVec3::splat(9)]).is_none());
        let moved = both.moved(IVec3::new(2, 0, 0), size).unwrap();
        assert_eq!((moved.lo, moved.hi), (IVec3::new(2, 0, 0), IVec3::new(7, 1, 6)));
    }
}
