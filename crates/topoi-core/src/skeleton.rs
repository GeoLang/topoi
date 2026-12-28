use crate::Error;
use crate::features::{polygons_of, with_columns};
use crate::geojson::{Feature, FeatureGeometry};
use crate::geometry::{Coord, LineString, Polygon, Ring, signed_ring_area};
use crate::predicates::{open_coords, polygon_rings};
use crate::validity::require_valid_polygon;
use serde_json::Value;
use std::collections::HashMap;

const TOLERANCE_PER_EXTENT: f64 = 1e-7;
const SAME_DIRECTION_RADIANS: f64 = 1e-8;
// f64 rounds two events that are at the same time apart by less than this part of the tolerance
const SAME_TIME_TOLERANCE: f64 = 1e-3;
const MOST_CORNERS: usize = 5_000;
const MOST_STEPS_AT_ONE_TIME: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkeletonLine {
    pub start: Coord,
    pub end: Coord,
    pub start_distance: f64,
    pub end_distance: f64,
    pub from_corner: bool,
}

#[derive(Clone, Copy)]
struct Side {
    direction: Coord,
    inward: Coord,
    offset: f64,
}

struct FrontEdge {
    side: Side,
    start: usize,
    end: usize,
    is_gone: bool,
}

#[derive(Clone, Copy)]
struct Hit {
    time: f64,
    edge: usize,
}

struct FrontVertex {
    arriving: usize,
    leaving: usize,
    birth: Coord,
    born_at: f64,
    velocity: Coord,
    is_reflex: bool,
    is_between_opposite_edges: bool,
    is_gone: bool,
    next_hit: Option<Hit>,
}

fn dot(left: Coord, right: Coord) -> f64 {
    left.x * right.x + left.y * right.y
}

fn cross(left: Coord, right: Coord) -> f64 {
    left.x * right.y - left.y * right.x
}

fn minus(left: Coord, right: Coord) -> Coord {
    Coord::new(left.x - right.x, left.y - right.y)
}

fn moved(point: Coord, direction: Coord, distance: f64) -> Coord {
    Coord::new(
        point.x + direction.x * distance,
        point.y + direction.y * distance,
    )
}

fn velocity_between(before: Coord, after: Coord) -> Coord {
    let cosine = dot(before, after);
    // f64 has no digits left in 1 + cosine for opposite edges, nor in the cross product for edges in a row
    if cosine > 0.0 {
        let scale = 1.0 / (1.0 + cosine);
        return Coord::new((before.x + after.x) * scale, (before.y + after.y) * scale);
    }
    let sine = cross(before, after);
    Coord::new((after.y - before.y) / sine, (before.x - after.x) / sine)
}

impl Side {
    fn between(start: Coord, end: Coord) -> Self {
        let along = minus(end, start);
        let length = along.x.hypot(along.y);
        let direction = Coord::new(along.x / length, along.y / length);
        let inward = Coord::new(-direction.y, direction.x);
        Side {
            direction,
            inward,
            offset: dot(inward, start),
        }
    }
}

fn corners_of(ring: &Ring, is_hole: bool, tolerance: f64) -> Vec<Coord> {
    let mut corners = open_coords(ring).to_vec();
    if (signed_ring_area(&corners) > 0.0) == is_hole {
        corners.reverse();
    }
    // corners on a straight edge start skeleton lines that divide nothing
    let mut index = 0;
    let mut kept_in_a_row = 0;
    while corners.len() > 3 && kept_in_a_row < corners.len() {
        let count = corners.len();
        let current = corners[index % count];
        let previous = corners[(index + count - 1) % count];
        let along = minus(corners[(index + 1) % count], previous);
        let length = along.x.hypot(along.y);
        let from_previous = minus(current, previous);
        let is_on_edge = cross(along, from_previous).abs() <= tolerance * length
            && (0.0..=length * length).contains(&dot(along, from_previous));
        if is_on_edge {
            corners.remove(index % count);
            index %= corners.len();
            kept_in_a_row = 0;
        } else {
            index = (index + 1) % count;
            kept_in_a_row += 1;
        }
    }
    corners
}

struct Front {
    edges: Vec<FrontEdge>,
    vertices: Vec<FrontVertex>,
    corner_count: usize,
    changed_edges: Vec<usize>,
    lines: Vec<SkeletonLine>,
    now: f64,
    tolerance: f64,
}

impl Front {
    fn position(&self, vertex: usize, time: f64) -> Coord {
        let vertex = &self.vertices[vertex];
        moved(vertex.birth, vertex.velocity, time - vertex.born_at)
    }

    fn add_vertex(&mut self, arriving: usize, leaving: usize, birth: Coord) {
        let (before, after) = (self.edges[arriving].side, self.edges[leaving].side);
        let is_between_opposite_edges = interior_angle(&before, &after) < SAME_DIRECTION_RADIANS;
        let velocity = if is_between_opposite_edges {
            Coord::new(0.0, 0.0)
        } else {
            velocity_between(before.inward, after.inward)
        };
        let index = self.vertices.len();
        self.vertices.push(FrontVertex {
            arriving,
            leaving,
            birth,
            born_at: self.now,
            velocity,
            is_reflex: cross(before.direction, after.direction) < -SAME_DIRECTION_RADIANS,
            is_between_opposite_edges,
            is_gone: false,
            next_hit: None,
        });
        self.edges[arriving].end = index;
        self.edges[leaving].start = index;
        self.changed_edges.extend([arriving, leaving]);
    }

    fn hit(&self, vertex: usize, edge: usize) -> Option<Hit> {
        let FrontVertex {
            arriving,
            leaving,
            velocity,
            ..
        } = self.vertices[vertex];
        let target = &self.edges[edge];
        if target.is_gone || edge == arriving || edge == leaving {
            return None;
        }
        let side = &target.side;
        let place = self.position(vertex, self.now);
        let gap = dot(side.inward, place) - side.offset - self.now;
        let closing_speed = 1.0 - dot(side.inward, velocity);
        if closing_speed <= f64::EPSILON || gap < -self.tolerance {
            return None;
        }
        // vertices that left one meeting move apart, corners of two rings at one place have not met yet
        let is_born_with = |end: usize| {
            let is_after_a_meeting = end.min(vertex) >= self.corner_count;
            let (end, vertex) = (&self.vertices[end], &self.vertices[vertex]);
            is_after_a_meeting && end.born_at == vertex.born_at && end.birth == vertex.birth
        };
        if is_born_with(target.start) || is_born_with(target.end) {
            return None;
        }
        let time = self.now + gap.max(0.0) / closing_speed;
        let place = self.position(vertex, time);
        let start = self.position(target.start, time);
        let end = self.position(target.end, time);
        let is_on_edge = dot(side.direction, minus(place, start)) >= -self.tolerance
            && dot(side.direction, minus(end, place)) >= -self.tolerance;
        is_on_edge.then_some(Hit { time, edge })
    }

    fn first_hit(
        &self,
        vertex: usize,
        edges: impl Iterator<Item = usize>,
        known: Option<Hit>,
    ) -> Option<Hit> {
        edges
            .filter_map(|edge| self.hit(vertex, edge))
            .chain(known)
            .min_by(|left, right| left.time.total_cmp(&right.time))
    }

    fn find_hits(&mut self) {
        let changed = std::mem::take(&mut self.changed_edges);
        for vertex in 0..self.vertices.len() {
            if self.vertices[vertex].is_gone || !self.vertices[vertex].is_reflex {
                continue;
            }
            let known = self.vertices[vertex].next_hit;
            let is_new = self.vertices[vertex].born_at == self.now;
            let is_stale = known
                .is_some_and(|hit| self.edges[hit.edge].is_gone || changed.contains(&hit.edge));
            self.vertices[vertex].next_hit = if is_new || is_stale {
                self.first_hit(vertex, 0..self.edges.len(), None)
            } else {
                self.first_hit(vertex, changed.iter().copied(), known)
            };
        }
    }

    fn next_events(&self) -> Option<(f64, Vec<Coord>)> {
        let collapses = self
            .edges
            .iter()
            .filter(|edge| !edge.is_gone)
            .filter_map(|edge| {
                let along = |start: Coord, end: Coord| dot(edge.side.direction, minus(end, start));
                let length = along(
                    self.position(edge.start, self.now),
                    self.position(edge.end, self.now),
                );
                let growth = along(
                    self.vertices[edge.start].velocity,
                    self.vertices[edge.end].velocity,
                );
                (growth < 0.0)
                    .then(|| (self.now + length.max(0.0) / -growth, [edge.start, edge.end]))
            });
        let hits = self
            .vertices
            .iter()
            .enumerate()
            .filter(|(_, vertex)| !vertex.is_gone)
            .filter_map(|(index, vertex)| Some((vertex.next_hit?.time, [index, index])));
        let events: Vec<(f64, [usize; 2])> = collapses.chain(hits).collect();
        let first = events
            .iter()
            .map(|(time, _)| *time)
            .min_by(f64::total_cmp)?;
        let places = events
            .iter()
            .filter(|(time, _)| *time <= first + self.tolerance * SAME_TIME_TOLERANCE)
            .map(|(_, vertices)| {
                let [start, end] = vertices.map(|vertex| self.position(vertex, first));
                Coord::new((start.x + end.x) / 2.0, (start.y + end.y) / 2.0)
            })
            .collect();
        Some((first, places))
    }

    fn is_at(&self, vertex: usize, place: Coord) -> bool {
        // both ends of a collapsed edge can be a tolerance away from it
        self.position(vertex, self.now).distance_to(&place) <= 2.0 * self.tolerance
    }

    fn passes_through(&self, edge: &FrontEdge, place: Coord) -> bool {
        let start = self.position(edge.start, self.now);
        let end = self.position(edge.end, self.now);
        let from_start = minus(place, start);
        dot(edge.side.inward, from_start).abs() <= self.tolerance
            && dot(edge.side.direction, from_start) > 0.0
            && dot(edge.side.direction, minus(end, place)) > 0.0
    }

    fn draw(&mut self, from: usize, to: Coord) {
        let vertex = &self.vertices[from];
        if vertex.birth.distance_to(&to) > self.tolerance {
            self.lines.push(SkeletonLine {
                start: vertex.birth,
                end: to,
                start_distance: vertex.born_at,
                end_distance: self.now,
                from_corner: vertex.born_at == 0.0,
            });
        }
    }

    fn meet_at(&mut self, place: Coord) -> Result<Vec<Coord>, Error> {
        let mut meeting = vec![false; self.vertices.len()];
        for index in 0..self.vertices.len() {
            if !self.vertices[index].is_gone && self.is_at(index, place) {
                meeting[index] = true;
                self.draw(index, place);
                self.vertices[index].is_gone = true;
            }
        }
        let mut arriving = Vec::new();
        let mut leaving = Vec::new();
        for index in 0..self.edges.len() {
            let edge = &self.edges[index];
            if edge.is_gone {
                continue;
            }
            match (meeting[edge.start], meeting[edge.end]) {
                (true, true) => self.edges[index].is_gone = true,
                (true, false) => leaving.push(index),
                (false, true) => arriving.push(index),
                (false, false) if self.passes_through(edge, place) => {
                    let FrontEdge {
                        side, start, end, ..
                    } = *edge;
                    self.edges[index].is_gone = true;
                    let before = self.edges.len();
                    // the vertex at the place is added below and sets the other end
                    for (start, end) in [(start, start), (end, end)] {
                        self.edges.push(FrontEdge {
                            side,
                            start,
                            end,
                            is_gone: false,
                        });
                    }
                    self.vertices[start].leaving = before;
                    self.vertices[end].arriving = before + 1;
                    arriving.push(before);
                    leaving.push(before + 1);
                }
                _ => {}
            }
        }

        let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
        for &into in &arriving {
            for &out_of in &leaving {
                let angle = interior_angle(&self.edges[into].side, &self.edges[out_of].side);
                pairs.push((angle, into, out_of));
            }
        }
        pairs.sort_by(|left, right| left.0.total_cmp(&right.0));
        let mut paired = Vec::new();
        let mut more_places = Vec::new();
        for (angle, into, out_of) in pairs {
            if paired.contains(&into) || paired.contains(&out_of) {
                continue;
            }
            paired.extend([into, out_of]);
            if angle < SAME_DIRECTION_RADIANS {
                let far_ends = [self.edges[into].start, self.edges[out_of].end]
                    .map(|vertex| self.position(vertex, self.now));
                let nearest = far_ends
                    .into_iter()
                    .min_by(|left, right| {
                        left.distance_to(&place)
                            .total_cmp(&right.distance_to(&place))
                    })
                    .expect("two ends");
                more_places.push(nearest);
            }
            self.add_vertex(into, out_of, place);
        }
        if paired.len() != arriving.len() + leaving.len() {
            return Err(not_computed());
        }
        Ok(more_places)
    }

    fn draw_ridges(&mut self) -> Result<(), Error> {
        for index in 0..self.vertices.len() {
            let vertex = &self.vertices[index];
            if vertex.is_gone {
                continue;
            }
            let (arriving, leaving) = (vertex.arriving, vertex.leaving);
            let other = self.edges[arriving].start;
            // a front of two edges has no area left
            if other != self.edges[leaving].end {
                if vertex.is_between_opposite_edges {
                    return Err(not_computed());
                }
                continue;
            }
            let ends = [index, other].map(|vertex| self.position(vertex, self.now));
            self.draw(index, ends[0]);
            self.draw(other, ends[1]);
            if ends[0].distance_to(&ends[1]) > self.tolerance {
                self.lines.push(SkeletonLine {
                    start: ends[0],
                    end: ends[1],
                    start_distance: self.now,
                    end_distance: self.now,
                    from_corner: false,
                });
            }
            for edge in [arriving, leaving] {
                self.edges[edge].is_gone = true;
            }
            for vertex in [index, other] {
                self.vertices[vertex].is_gone = true;
            }
        }
        Ok(())
    }

    fn advance(&mut self) -> Result<(), Error> {
        self.find_hits();
        let (time, mut places) = self.next_events().ok_or_else(not_computed)?;
        self.now = time;
        let mut met: Vec<Coord> = Vec::new();
        while let Some(place) = places.pop() {
            if met
                .iter()
                .all(|known| known.distance_to(&place) > self.tolerance)
            {
                met.push(place);
                places.extend(self.meet_at(place)?);
            }
        }
        self.draw_ridges()
    }
}

fn interior_angle(arriving: &Side, leaving: &Side) -> f64 {
    let back = Coord::new(-arriving.direction.x, -arriving.direction.y);
    let angle = cross(leaving.direction, back).atan2(dot(leaving.direction, back));
    if angle < -SAME_DIRECTION_RADIANS {
        angle + std::f64::consts::TAU
    } else {
        angle
    }
}

fn not_computed() -> Error {
    Error::TopologyError(
        "its skeleton could not be computed, because its corners are too close together".into(),
    )
}

pub fn straight_skeleton(polygon: &Polygon) -> Result<Vec<SkeletonLine>, Error> {
    let corners = open_coords(polygon.exterior());
    let Some(&origin) = corners.first() else {
        return Ok(Vec::new());
    };
    let extent = corners
        .iter()
        .map(|corner| corner.distance_to(&origin))
        .fold(0.0, f64::max);
    let mut front = Front {
        edges: Vec::new(),
        vertices: Vec::new(),
        corner_count: 0,
        changed_edges: Vec::new(),
        lines: Vec::new(),
        now: 0.0,
        tolerance: extent * TOLERANCE_PER_EXTENT,
    };
    for (index, ring) in polygon_rings(polygon).enumerate() {
        // f64 steps of map coordinates near 1e7 are larger than the tolerance of a small area
        let corners: Vec<Coord> = corners_of(ring, index > 0, front.tolerance)
            .into_iter()
            .map(|corner| minus(corner, origin))
            .collect();
        let first = front.edges.len();
        let count = corners.len();
        if first + count > MOST_CORNERS {
            return Err(Error::InvalidGeometry(format!(
                "it has over {MOST_CORNERS} corners, simplify it first"
            )));
        }
        for corner in 0..count {
            front.edges.push(FrontEdge {
                side: Side::between(corners[corner], corners[(corner + 1) % count]),
                start: 0,
                end: 0,
                is_gone: false,
            });
        }
        for (corner, &place) in corners.iter().enumerate() {
            front.add_vertex(first + (corner + count - 1) % count, first + corner, place);
        }
    }
    front.corner_count = front.vertices.len();
    let mut steps_without_time = 0;
    while steps_without_time < MOST_STEPS_AT_ONE_TIME {
        if front.edges.iter().all(|edge| edge.is_gone) {
            for line in &mut front.lines {
                line.start = moved(origin, line.start, 1.0);
                line.end = moved(origin, line.end, 1.0);
            }
            return Ok(front.lines);
        }
        let before = front.now;
        front.advance()?;
        steps_without_time = if front.now > before {
            0
        } else {
            steps_without_time + 1
        };
    }
    Err(not_computed())
}

pub fn skeleton_of_feature(area: &Feature) -> Result<Vec<Feature>, Error> {
    let Some(geometry) = &area.geometry else {
        return Ok(Vec::new());
    };
    let polygons = polygons_of(geometry)
        .ok_or_else(|| Error::InvalidGeometry("a skeleton needs an area".into()))?;
    let mut features = Vec::new();
    for polygon in polygons {
        let polygon = require_valid_polygon(polygon.clone(), "input")?;
        features.extend(straight_skeleton(&polygon)?.into_iter().map(|line| {
            let part = if line.from_corner { "corner" } else { "middle" };
            let columns = HashMap::from([
                ("part".to_string(), Value::from(part)),
                ("start_m".to_string(), Value::from(line.start_distance)),
                ("end_m".to_string(), Value::from(line.end_distance)),
            ]);
            let geometry = LineString::new(vec![line.start, line.end]);
            with_columns(area, FeatureGeometry::LineString(geometry), &columns)
        }));
    }
    Ok(features)
}
