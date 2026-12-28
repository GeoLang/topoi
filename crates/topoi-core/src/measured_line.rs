use crate::Error;
use crate::algorithms::point_along;
use crate::geometry::{Coord, LineString};
use crate::validity::dedup;

pub(crate) struct MeasuredLine {
    coords: Vec<Coord>,
    distances: Vec<f64>,
}

impl MeasuredLine {
    pub(crate) fn new(line: &LineString) -> Result<Self, Error> {
        let coords = dedup(line.coords());
        if coords.len() < 2 {
            return Err(Error::InvalidGeometry(
                "a line needs at least two different points".into(),
            ));
        }
        let mut distances = vec![0.0];
        let mut length = 0.0;
        for pair in coords.windows(2) {
            length += pair[0].distance_to(&pair[1]);
            distances.push(length);
        }
        Ok(Self { coords, distances })
    }

    fn length(&self) -> f64 {
        self.distances[self.distances.len() - 1]
    }

    fn rounding(&self) -> f64 {
        // degrees projected to metres can turn a line of 100 m into 99.99999999 m
        1e-9 * self.length()
    }

    fn multiples(&self, interval: f64) -> Vec<f64> {
        let count = ((self.length() + self.rounding()) / interval).floor() as usize;
        (0..=count)
            .map(|k| (k as f64 * interval).min(self.length()))
            .collect()
    }

    fn is_end(&self, distance: f64) -> bool {
        self.length() - distance <= self.rounding()
    }

    pub(crate) fn stations(&self, interval: f64) -> Vec<f64> {
        let mut stations = self.multiples(interval);
        let is_closed = self.coords.first() == self.coords.last();
        stations.retain(|&distance| !is_closed || !self.is_end(distance));
        stations
    }

    pub(crate) fn pieces(&self, length: f64) -> Vec<[f64; 2]> {
        let mut cuts = self.multiples(length);
        cuts.retain(|&distance| !self.is_end(distance));
        cuts.push(self.length());
        cuts.windows(2).map(|cut| [cut[0], cut[1]]).collect()
    }

    pub(crate) fn coord_at(&self, distance: f64) -> Coord {
        let after = self.distances.partition_point(|&d| d <= distance);
        if after == self.coords.len() {
            return self.coords[after - 1];
        }
        let before = after - 1;
        let along =
            (distance - self.distances[before]) / (self.distances[after] - self.distances[before]);
        point_along(self.coords[before], self.coords[after], along)
    }

    pub(crate) fn between(&self, from: f64, to: f64) -> Vec<Coord> {
        let mut coords = vec![self.coord_at(from)];
        coords.extend(
            self.coords
                .iter()
                .zip(&self.distances)
                .filter(|&(_, &d)| d > from + self.rounding() && d < to - self.rounding())
                .map(|(coord, _)| *coord),
        );
        coords.push(self.coord_at(to));
        coords
    }
}
