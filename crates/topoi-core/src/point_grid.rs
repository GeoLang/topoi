use crate::Coord;
use std::collections::HashMap;

pub(crate) type CoordKey = (u64, u64);

pub(crate) fn coord_key(coord: Coord) -> CoordKey {
    // -0.0 + 0.0 is 0.0, and the two zeros have different bits
    ((coord.x + 0.0).to_bits(), (coord.y + 0.0).to_bits())
}

pub(crate) struct PointGrid {
    cell_size: f64,
    points: Vec<Coord>,
    cells: HashMap<(i64, i64), Vec<usize>>,
}

impl PointGrid {
    pub(crate) fn new(cell_size: f64) -> Self {
        Self {
            cell_size,
            points: Vec::new(),
            cells: HashMap::new(),
        }
    }

    fn cell_of(&self, coord: Coord) -> (i64, i64) {
        (
            (coord.x / self.cell_size).floor() as i64,
            (coord.y / self.cell_size).floor() as i64,
        )
    }

    pub(crate) fn insert(&mut self, coord: Coord) -> usize {
        let index = self.points.len();
        self.points.push(coord);
        let cell = self.cell_of(coord);
        self.cells.entry(cell).or_default().push(index);
        index
    }

    pub(crate) fn within_cell_size(&self, coord: Coord) -> Vec<NearPoint> {
        let (column, row) = self.cell_of(coord);
        (-1..=1)
            .flat_map(|x| (-1..=1).map(move |y| (column.saturating_add(x), row.saturating_add(y))))
            .filter_map(|cell| self.cells.get(&cell))
            .flatten()
            .map(|&index| NearPoint {
                index,
                distance: self.points[index].distance_to(&coord),
            })
            .filter(|near| near.distance <= self.cell_size)
            .collect()
    }

    pub(crate) fn nearest_within_cell_size(&self, coord: Coord) -> Option<NearPoint> {
        self.within_cell_size(coord)
            .into_iter()
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
    }
}

pub(crate) struct NearPoint {
    pub(crate) index: usize,
    pub(crate) distance: f64,
}

pub(crate) struct SharedCoords {
    grid: PointGrid,
}

impl SharedCoords {
    pub(crate) fn new(rounding_distance: f64) -> Self {
        Self {
            grid: PointGrid::new(rounding_distance),
        }
    }

    pub(crate) fn shared(&mut self, coord: Coord) -> Coord {
        match self.grid.nearest_within_cell_size(coord) {
            Some(near) => self.grid.points[near.index],
            None => {
                self.grid.insert(coord);
                coord
            }
        }
    }
}
