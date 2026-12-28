use crate::algorithms::{line_crossing, point_along, rounding_distance};
use crate::features::{at, lines_of, with_geometry};
use crate::geojson::{Feature, FeatureCollection, FeatureGeometry};
use crate::point_grid::{CoordKey, PointGrid, SharedCoords, coord_key};
use crate::validity::dedup;
use crate::{Coord, Envelope, Error, LineString, MultiLineString, RTree};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, Copy)]
pub struct LineRepair {
    pub snap_distance: f64,
    pub cut_crossings: bool,
    pub shortest_loose_end: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct LineRepairChanges {
    pub duplicates_removed: usize,
    pub ends_joined: usize,
    pub collapsed_removed: usize,
    pub crossings_cut: usize,
    pub loose_ends_removed: usize,
}

#[derive(Debug, Clone)]
pub struct RepairedLines {
    pub collection: FeatureCollection,
    pub changes: LineRepairChanges,
}

struct Piece {
    feature: usize,
    coords: Vec<Coord>,
}

impl Piece {
    fn ends(&self) -> [Coord; 2] {
        [self.coords[0], self.coords[self.coords.len() - 1]]
    }

    fn length(&self) -> f64 {
        self.coords
            .windows(2)
            .map(|pair| pair[0].distance_to(&pair[1]))
            .sum()
    }
}

pub fn fc_repair_lines(
    fc: &FeatureCollection,
    settings: &LineRepair,
) -> Result<RepairedLines, Error> {
    require_distance(settings.snap_distance, "the snap distance")?;
    require_distance(settings.shortest_loose_end, "the shortest loose end")?;
    let mut changes = LineRepairChanges::default();
    let mut pieces = Vec::new();
    for (index, feature) in fc.features.iter().enumerate() {
        let Some(geometry) = &feature.geometry else {
            continue;
        };
        let lines = lines_of(geometry, "repair lines").map_err(|e| at(index, e))?;
        pieces.extend(lines.iter().map(|line| Piece {
            feature: index,
            coords: line.coords().to_vec(),
        }));
    }
    let rounding = rounding_distance(pieces.iter().flat_map(|piece| &piece.coords));
    if rounding == 0.0 {
        return Ok(RepairedLines {
            collection: fc.clone(),
            changes,
        });
    }
    let mut shared = SharedCoords::new(rounding);
    for piece in &mut pieces {
        let coords: Vec<Coord> = piece.coords.iter().map(|c| shared.shared(*c)).collect();
        piece.coords = dedup(&coords);
    }
    changes.collapsed_removed += remove_collapsed(&mut pieces);
    changes.duplicates_removed += remove_duplicates(&mut pieces);
    changes.ends_joined = join_ends(&mut pieces, settings.snap_distance, rounding, &mut changes);

    let mut cut_features = HashSet::new();
    if settings.cut_crossings {
        let cut = cut_crossings(pieces, rounding, &mut shared);
        pieces = cut.pieces;
        cut_features = cut.features;
        changes.crossings_cut = cut.crossings;
    }
    changes.duplicates_removed += remove_duplicates(&mut pieces);
    changes.loose_ends_removed = remove_loose_ends(&mut pieces, settings.shortest_loose_end);

    Ok(RepairedLines {
        collection: rebuilt(fc, pieces, &cut_features),
        changes,
    })
}

pub(crate) fn require_distance(value: f64, name: &str) -> Result<(), Error> {
    if value.is_finite() && value >= 0.0 {
        return Ok(());
    }
    Err(Error::InvalidGeometry(format!(
        "{name} is {value}, it has to be zero or more"
    )))
}

fn remove_collapsed(pieces: &mut Vec<Piece>) -> usize {
    let before = pieces.len();
    pieces.retain(|piece| piece.coords.len() >= 2);
    before - pieces.len()
}

fn remove_duplicates(pieces: &mut Vec<Piece>) -> usize {
    let before = pieces.len();
    let mut seen: HashSet<Vec<CoordKey>> = HashSet::new();
    pieces.retain(|piece| {
        let forward: Vec<CoordKey> = piece.coords.iter().map(|c| coord_key(*c)).collect();
        let backward: Vec<CoordKey> = forward.iter().rev().copied().collect();
        seen.insert(forward.min(backward))
    });
    before - pieces.len()
}

// --- joining ends ---

fn join_ends(
    pieces: &mut Vec<Piece>,
    snap_distance: f64,
    rounding: f64,
    changes: &mut LineRepairChanges,
) -> usize {
    let mut moved: HashSet<CoordKey> = HashSet::new();
    if snap_distance > 0.0 {
        let joined = ends_joined_to_each_other(pieces, snap_distance);
        moved.extend(joined.keys());
        move_ends(pieces, &joined);
        changes.collapsed_removed += remove_collapsed(pieces);
    }
    let touching = ends_joined_to_lines(pieces, snap_distance.max(rounding));
    moved.extend(
        touching
            .iter()
            .filter(|touch| touch.distance > rounding)
            .map(|touch| coord_key(touch.end)),
    );
    let mut insertions: Insertions = HashMap::new();
    for touch in &touching {
        insertions
            .entry(touch.piece)
            .or_default()
            .push((touch.segment, touch.along, touch.point));
    }
    let targets = touching
        .iter()
        .map(|touch| (coord_key(touch.end), touch.point))
        .collect();
    insert_points(pieces, insertions);
    move_ends(pieces, &targets);
    changes.collapsed_removed += remove_collapsed(pieces);
    moved.len()
}

fn ends_joined_to_each_other(pieces: &[Piece], distance: f64) -> HashMap<CoordKey, Coord> {
    let mut line_count: HashMap<CoordKey, (Coord, usize)> = HashMap::new();
    for end in pieces.iter().flat_map(Piece::ends) {
        line_count.entry(coord_key(end)).or_insert((end, 0)).1 += 1;
    }
    let mut ends: Vec<(Coord, usize)> = line_count.into_values().collect();
    ends.sort_by(|(a, lines_at_a), (b, lines_at_b)| {
        lines_at_b
            .cmp(lines_at_a)
            .then(a.x.total_cmp(&b.x))
            .then(a.y.total_cmp(&b.y))
    });
    let mut fixed = PointGrid::new(distance);
    let mut fixed_ends = Vec::new();
    let mut joined = HashMap::new();
    for (end, _) in ends {
        match fixed.nearest_within_cell_size(end) {
            Some(near) => {
                joined.insert(coord_key(end), fixed_ends[near.index]);
            }
            None => {
                fixed.insert(end);
                fixed_ends.push(end);
            }
        }
    }
    joined
}

fn move_ends(pieces: &mut [Piece], targets: &HashMap<CoordKey, Coord>) {
    for piece in pieces {
        let last = piece.coords.len() - 1;
        for index in [0, last] {
            if let Some(target) = targets.get(&coord_key(piece.coords[index])) {
                piece.coords[index] = *target;
            }
        }
        piece.coords = dedup(&piece.coords);
    }
}

struct Touch {
    end: Coord,
    piece: usize,
    segment: usize,
    along: f64,
    point: Coord,
    distance: f64,
}

struct Segments {
    owners: Vec<(usize, usize)>,
    tree: RTree,
}

impl Segments {
    fn of(pieces: &[Piece]) -> Self {
        let mut owners = Vec::new();
        let mut envelopes = Vec::new();
        for (index, piece) in pieces.iter().enumerate() {
            for (segment, pair) in piece.coords.windows(2).enumerate() {
                owners.push((index, segment));
                envelopes.extend(Envelope::from_coords(pair));
            }
        }
        Self {
            owners,
            tree: RTree::new(&envelopes),
        }
    }

    fn near(&self, around: Envelope) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.tree
            .search(&around)
            .into_iter()
            .map(|index| self.owners[index])
    }
}

pub(crate) fn grown(envelope: Envelope, by: f64) -> Envelope {
    Envelope::new(
        envelope.min_x - by,
        envelope.min_y - by,
        envelope.max_x + by,
        envelope.max_y + by,
    )
}

pub(crate) fn position_on_segment(point: Coord, [start, end]: [Coord; 2]) -> f64 {
    let (dx, dy) = (end.x - start.x, end.y - start.y);
    let length_squared = dx * dx + dy * dy;
    if length_squared == 0.0 {
        return 0.0;
    }
    (((point.x - start.x) * dx + (point.y - start.y) * dy) / length_squared).clamp(0.0, 1.0)
}

fn ends_joined_to_lines(pieces: &[Piece], distance: f64) -> Vec<Touch> {
    let segments = Segments::of(pieces);
    let mut lines_at: BTreeMap<CoordKey, (Coord, Vec<usize>)> = BTreeMap::new();
    for (index, piece) in pieces.iter().enumerate() {
        for end in piece.ends() {
            let entry = lines_at.entry(coord_key(end)).or_insert((end, Vec::new()));
            entry.1.push(index);
        }
    }
    let mut touches = Vec::new();
    for (end, ending_here) in lines_at.into_values() {
        let nearest = segments
            .near(grown(Envelope::new(end.x, end.y, end.x, end.y), distance))
            .filter_map(|(piece, segment)| {
                let coords = &pieces[piece].coords;
                let pair = [coords[segment], coords[segment + 1]];
                let along = position_on_segment(end, pair);
                let point = point_along(pair[0], pair[1], along);
                let touch = Touch {
                    end,
                    piece,
                    segment,
                    along,
                    point,
                    distance: point.distance_to(&end),
                };
                let is_other_place = !ending_here.contains(&piece)
                    || is_far_along(&pieces[piece], &touch, 2.0 * distance);
                (touch.distance <= distance && is_other_place).then_some(touch)
            })
            .min_by(|a, b| {
                a.distance
                    .total_cmp(&b.distance)
                    .then((a.piece, a.segment).cmp(&(b.piece, b.segment)))
            });
        touches.extend(nearest);
    }
    touches
}

fn is_far_along(piece: &Piece, touch: &Touch, distance: f64) -> bool {
    let from_start: f64 = piece.coords[..=touch.segment]
        .windows(2)
        .map(|pair| pair[0].distance_to(&pair[1]))
        .sum::<f64>()
        + piece.coords[touch.segment].distance_to(&touch.point);
    let to_end = piece.length() - from_start;
    let [start, end] = piece.ends();
    let starts_here = start == touch.end;
    let ends_here = end == touch.end;
    (!starts_here || from_start > distance) && (!ends_here || to_end > distance)
}

type Insertions = HashMap<usize, Vec<(usize, f64, Coord)>>;

fn insert_points(pieces: &mut [Piece], insertions: Insertions) {
    for (piece, points) in insertions {
        let coords = with_points(&pieces[piece].coords, points);
        pieces[piece].coords = coords;
    }
}

pub(crate) fn with_points(coords: &[Coord], mut points: Vec<(usize, f64, Coord)>) -> Vec<Coord> {
    points.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut out = Vec::with_capacity(coords.len() + points.len());
    let mut points = points.into_iter().peekable();
    for (index, coord) in coords.iter().enumerate() {
        out.push(*coord);
        while let Some((_, _, point)) = points.next_if(|(segment, _, _)| *segment == index) {
            out.push(point);
        }
    }
    dedup(&out)
}

// --- cutting ---

struct Cut {
    pieces: Vec<Piece>,
    features: HashSet<usize>,
    crossings: usize,
}

fn cut_crossings(pieces: Vec<Piece>, rounding: f64, shared: &mut SharedCoords) -> Cut {
    let segments = Segments::of(&pieces);
    let mut insertions: Insertions = HashMap::new();
    let mut cut_at: HashMap<usize, HashSet<CoordKey>> = HashMap::new();
    for (index, piece) in pieces.iter().enumerate() {
        for (segment, pair) in piece.coords.windows(2).enumerate() {
            let envelope = Envelope::new(
                pair[0].x.min(pair[1].x),
                pair[0].y.min(pair[1].y),
                pair[0].x.max(pair[1].x),
                pair[0].y.max(pair[1].y),
            );
            for (other, other_segment) in segments.near(grown(envelope, rounding)) {
                let is_next = other == index && other_segment <= segment + 1;
                if other < index || is_next {
                    continue;
                }
                let first = [pair[0], pair[1]];
                let coords = &pieces[other].coords;
                let second = [coords[other_segment], coords[other_segment + 1]];
                for point in common_points(first, second, rounding) {
                    let point = shared.shared(point);
                    for (piece, segment, pair) in
                        [(index, segment, first), (other, other_segment, second)]
                    {
                        let along = position_on_segment(point, pair);
                        insertions
                            .entry(piece)
                            .or_default()
                            .push((segment, along, point));
                        cut_at.entry(piece).or_default().insert(coord_key(point));
                    }
                }
            }
        }
    }

    let mut cut = Cut {
        pieces: Vec::with_capacity(pieces.len()),
        features: HashSet::new(),
        crossings: 0,
    };
    let mut crossings: HashSet<CoordKey> = HashSet::new();
    for (index, piece) in pieces.into_iter().enumerate() {
        let (Some(points), Some(cut_here)) = (insertions.remove(&index), cut_at.remove(&index))
        else {
            cut.pieces.push(piece);
            continue;
        };
        let coords = with_points(&piece.coords, points);
        let mut start = 0;
        for position in 1..coords.len() {
            let is_last = position == coords.len() - 1;
            let key = coord_key(coords[position]);
            if !is_last && !cut_here.contains(&key) {
                continue;
            }
            if !is_last {
                crossings.insert(key);
                cut.features.insert(piece.feature);
            }
            cut.pieces.push(Piece {
                feature: piece.feature,
                coords: coords[start..=position].to_vec(),
            });
            start = position;
        }
    }
    cut.crossings = crossings.len();
    cut
}

fn common_points(first: [Coord; 2], second: [Coord; 2], rounding: f64) -> Vec<Coord> {
    let touches = |point: Coord, pair: [Coord; 2]| {
        let nearest = point_along(pair[0], pair[1], position_on_segment(point, pair));
        nearest.distance_to(&point) <= rounding
    };
    let mut points: Vec<Coord> = first.into_iter().filter(|c| touches(*c, second)).collect();
    points.extend(second.into_iter().filter(|c| touches(*c, first)));
    if points.is_empty()
        && let Some(crossing) = line_crossing(first[0], first[1], second[0], second[1])
        && crossing.is_on_both_segments()
    {
        points.push(crossing.point);
    }
    points
}

// --- loose ends ---

struct Network {
    pieces_at: HashMap<CoordKey, Vec<usize>>,
    passing: HashSet<CoordKey>,
    lengths: Vec<f64>,
    removed: Vec<bool>,
}

struct LooseEnd {
    end: CoordKey,
    length: f64,
    pieces: Vec<usize>,
}

impl Network {
    fn of(pieces: &[Piece]) -> Self {
        let mut pieces_at: HashMap<CoordKey, Vec<usize>> = HashMap::new();
        let mut passing = HashSet::new();
        for (index, piece) in pieces.iter().enumerate() {
            for end in piece.ends() {
                pieces_at.entry(coord_key(end)).or_default().push(index);
            }
            let inner = &piece.coords[1..piece.coords.len() - 1];
            passing.extend(inner.iter().map(|c| coord_key(*c)));
        }
        Self {
            pieces_at,
            passing,
            lengths: pieces.iter().map(Piece::length).collect(),
            removed: vec![false; pieces.len()],
        }
    }

    fn left_at(&self, end: CoordKey) -> Vec<usize> {
        self.pieces_at[&end]
            .iter()
            .copied()
            .filter(|index| !self.removed[*index])
            .collect()
    }

    fn loose_end_from(&self, pieces: &[Piece], end: CoordKey, limit: f64) -> Option<LooseEnd> {
        let mut here = end;
        let mut next = match self.left_at(end)[..] {
            [only] if !self.passing.contains(&end) => only,
            _ => return None,
        };
        let mut found = LooseEnd {
            end,
            length: 0.0,
            pieces: Vec::new(),
        };
        loop {
            found.pieces.push(next);
            found.length += self.lengths[next];
            if found.length >= limit {
                return None;
            }
            let [start, finish] = pieces[next].ends().map(coord_key);
            here = if start == here { finish } else { start };
            next = match self.left_at(here)[..] {
                [a, b] if a != b && !self.passing.contains(&here) => {
                    if a == next {
                        b
                    } else {
                        a
                    }
                }
                _ => return Some(found),
            };
        }
    }
}

fn remove_loose_ends(pieces: &mut Vec<Piece>, limit: f64) -> usize {
    if limit == 0.0 {
        return 0;
    }
    let mut network = Network::of(pieces);
    let mut count = 0;
    let ends: Vec<CoordKey> = network.pieces_at.keys().copied().collect();
    loop {
        let mut found: Vec<LooseEnd> = ends
            .iter()
            .filter_map(|end| network.loose_end_from(pieces, *end, limit))
            .collect();
        if found.is_empty() {
            break;
        }
        found.sort_by(|a, b| a.length.total_cmp(&b.length).then(a.end.cmp(&b.end)));
        for loose in found {
            // removing the first of two loose ends at a node makes the second one part of a longer line
            let Some(now) = network.loose_end_from(pieces, loose.end, limit) else {
                continue;
            };
            if now.pieces != loose.pieces {
                continue;
            }
            for piece in now.pieces {
                network.removed[piece] = true;
            }
            count += 1;
        }
    }
    let mut removed = network.removed.into_iter();
    pieces.retain(|_| !removed.next().unwrap_or(false));
    count
}

// --- output ---

fn rebuilt(
    fc: &FeatureCollection,
    pieces: Vec<Piece>,
    cut_features: &HashSet<usize>,
) -> FeatureCollection {
    let mut lines: HashMap<usize, Vec<LineString>> = HashMap::new();
    for piece in pieces {
        lines
            .entry(piece.feature)
            .or_default()
            .push(LineString::new(piece.coords));
    }
    let mut features = Vec::new();
    for (index, feature) in fc.features.iter().enumerate() {
        if feature.geometry.is_none() {
            features.push(feature.clone());
            continue;
        }
        let Some(mut parts) = lines.remove(&index) else {
            continue;
        };
        if cut_features.contains(&index) && parts.len() > 1 {
            features.extend(parts.into_iter().map(|line| Feature {
                id: None,
                geometry: Some(FeatureGeometry::LineString(line)),
                properties: feature.properties.clone(),
            }));
            continue;
        }
        let geometry = match parts.len() {
            1 => FeatureGeometry::LineString(parts.remove(0)),
            _ => FeatureGeometry::MultiLineString(MultiLineString::new(parts)),
        };
        features.push(with_geometry(feature, geometry));
    }
    FeatureCollection { features }
}
