use crate::algorithms::{point_along, rounding_distance};
use crate::buffer::{JoinStyle, buffer_polygon_with_join};
use crate::features::{at, polygons_of, ring_segments, shape, unsupported, with_geometry};
use crate::geojson::{FeatureCollection, FeatureGeometry};
use crate::geometry::closed_ring;
use crate::overlay::{enclosed_empty_spaces, union_keeping_collinear_vertices};
use crate::point_grid::{CoordKey, PointGrid, coord_key};
use crate::predicates::{contains, open_coords, polygon_rings};
use crate::repair_lines::{grown, position_on_segment, require_distance, with_points};
use crate::validity::{dedup, make_valid, validate};
use crate::{Coord, Envelope, Error, MultiPolygon, Polygon, RTree, Ring};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, Copy)]
pub struct AreaRepair {
    pub snap_distance: f64,
    pub largest_hole: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct AreaRepairChanges {
    pub shapes_repaired: usize,
    pub without_area_removed: usize,
    pub duplicates_removed: usize,
    pub border_points_joined: usize,
    pub gaps_closed: usize,
    pub holes_filled: usize,
}

#[derive(Debug, Clone)]
pub struct RepairedAreas {
    pub collection: FeatureCollection,
    pub changes: AreaRepairChanges,
}

struct Area {
    feature: usize,
    polygons: Vec<Polygon>,
}

pub fn fc_repair_areas(
    fc: &FeatureCollection,
    settings: &AreaRepair,
) -> Result<RepairedAreas, Error> {
    require_distance(settings.snap_distance, "the snap distance")?;
    require_distance(settings.largest_hole, "the largest hole")?;
    let mut changes = AreaRepairChanges::default();
    let mut areas = Vec::new();
    for (index, feature) in fc.features.iter().enumerate() {
        let Some(geometry) = &feature.geometry else {
            continue;
        };
        let polygons =
            polygons_of(geometry).ok_or_else(|| unsupported(index, geometry, "repair areas"))?;
        if validate(geometry).is_empty() {
            if polygons.iter().all(|polygon| polygon.area() == 0.0) {
                changes.without_area_removed += 1;
                continue;
            }
            areas.push(Area {
                feature: index,
                polygons: polygons.to_vec(),
            });
            continue;
        }
        match make_valid(geometry) {
            Ok(valid) => {
                changes.shapes_repaired += 1;
                areas.push(Area {
                    feature: index,
                    polygons: polygons_of(&valid)
                        .ok_or_else(|| at(index, Error::TopologyError("no polygons left".into())))?
                        .to_vec(),
                });
            }
            Err(_) => changes.without_area_removed += 1,
        }
    }
    changes.duplicates_removed = remove_duplicates(&mut areas);

    let is_narrow = |space: &Polygon| {
        settings.snap_distance > 0.0
            && buffer_polygon_with_join(space, -settings.snap_distance / 2.0, JoinStyle::Miter)
                .polygons()
                .is_empty()
    };
    if settings.snap_distance > 0.0 {
        let gaps_before = enclosed_empty_spaces(&all_polygons(&areas));
        changes.gaps_closed = gaps_before
            .polygons()
            .iter()
            .filter(|space| is_narrow(space))
            .count();
        changes.border_points_joined = join_borders(&mut areas, settings.snap_distance);
    }

    let mut to_fill = Vec::new();
    for space in enclosed_empty_spaces(&all_polygons(&areas)).polygons() {
        if is_narrow(space) {
            to_fill.push(space.clone());
        } else if space.area() <= settings.largest_hole {
            changes.holes_filled += 1;
            to_fill.push(space.clone());
        }
    }
    fill(&mut areas, to_fill)?;

    let mut polygons: HashMap<usize, Vec<Polygon>> = areas
        .into_iter()
        .map(|area| (area.feature, area.polygons))
        .collect();
    let features = fc
        .features
        .iter()
        .enumerate()
        .filter_map(|(index, feature)| match &feature.geometry {
            None => Some(feature.clone()),
            Some(_) => shape(MultiPolygon::new(polygons.remove(&index)?))
                .map(|geometry| with_geometry(feature, geometry)),
        })
        .collect();
    Ok(RepairedAreas {
        collection: FeatureCollection { features },
        changes,
    })
}

fn all_polygons(areas: &[Area]) -> Vec<Polygon> {
    areas
        .iter()
        .flat_map(|area| area.polygons.iter().cloned())
        .collect()
}

fn remove_duplicates(areas: &mut Vec<Area>) -> usize {
    let before = areas.len();
    let mut seen: HashSet<Vec<Vec<CoordKey>>> = HashSet::new();
    areas.retain(|area| {
        let mut rings: Vec<Vec<CoordKey>> = area
            .polygons
            .iter()
            .flat_map(polygon_rings)
            .map(ring_from_lowest_key)
            .collect();
        rings.sort_unstable();
        seen.insert(rings)
    });
    before - areas.len()
}

fn ring_from_lowest_key(ring: &Ring) -> Vec<CoordKey> {
    let forward: Vec<CoordKey> = open_coords(ring).iter().map(|c| coord_key(*c)).collect();
    let backward = forward.iter().rev().copied().collect();
    let [forward, backward] = [forward, backward].map(|mut keys: Vec<CoordKey>| {
        let lowest = (0..keys.len())
            .min_by_key(|index| keys[*index])
            .unwrap_or(0);
        keys.rotate_left(lowest);
        keys
    });
    forward.min(backward)
}

// --- joining borders ---

struct BorderPoint {
    coord: Coord,
    areas: Vec<usize>,
}

impl BorderPoint {
    fn is_apart_from(&self, other: &BorderPoint) -> bool {
        !self.areas.iter().any(|area| other.areas.contains(area))
    }
}

fn border_points(areas: &[Area]) -> Vec<BorderPoint> {
    let mut points: BTreeMap<CoordKey, BorderPoint> = BTreeMap::new();
    for (index, area) in areas.iter().enumerate() {
        for ring in area.polygons.iter().flat_map(polygon_rings) {
            for coord in open_coords(ring) {
                let point = points
                    .entry(coord_key(*coord))
                    .or_insert_with(|| BorderPoint {
                        coord: *coord,
                        areas: Vec::new(),
                    });
                if !point.areas.contains(&index) {
                    point.areas.push(index);
                }
            }
        }
    }
    let mut points: Vec<BorderPoint> = points.into_values().collect();
    points.sort_by(|a, b| {
        b.areas
            .len()
            .cmp(&a.areas.len())
            .then(a.coord.x.total_cmp(&b.coord.x))
            .then(a.coord.y.total_cmp(&b.coord.y))
    });
    points
}

fn join_borders(areas: &mut [Area], distance: f64) -> usize {
    let points = border_points(areas);
    let targets = corners_joined(&points, distance);
    let mut joined: HashSet<CoordKey> = targets.keys().copied().collect();
    let originals: Vec<Vec<Polygon>> = areas.iter().map(|area| area.polygons.clone()).collect();
    let mut changed: HashSet<usize> = HashSet::new();
    for point in &points {
        if targets.contains_key(&coord_key(point.coord)) {
            changed.extend(&point.areas);
        }
    }
    for index in &changed {
        let moved = areas[*index]
            .polygons
            .iter()
            .filter_map(|polygon| {
                rebuilt(polygon, |ring| {
                    open_coords(ring)
                        .iter()
                        .map(|c| targets.get(&coord_key(*c)).copied().unwrap_or(*c))
                        .collect()
                })
            })
            .collect();
        areas[*index].polygons = moved;
    }
    let bends = borders_bent(areas, distance);
    joined.extend(bends.joined);
    for (index, rings) in bends.points {
        changed.insert(index);
        let mut ring_number = 0;
        let bent = areas[index]
            .polygons
            .iter()
            .filter_map(|polygon| {
                rebuilt(polygon, |ring| {
                    let points = rings.get(&ring_number).cloned().unwrap_or_default();
                    ring_number += 1;
                    with_points(open_coords(ring), points)
                })
            })
            .collect();
        areas[index].polygons = bent;
    }
    for index in changed {
        areas[index].polygons = valid_or_original(&areas[index].polygons, &originals[index]);
    }
    joined.len()
}

fn corners_joined(points: &[BorderPoint], distance: f64) -> HashMap<CoordKey, Coord> {
    let mut grid = PointGrid::new(distance);
    let mut fixed: Vec<&BorderPoint> = Vec::new();
    let mut movable: Vec<&BorderPoint> = Vec::new();
    for point in points {
        let has_fixed_neighbour = grid
            .within_cell_size(point.coord)
            .iter()
            .any(|near| fixed[near.index].is_apart_from(point));
        if has_fixed_neighbour {
            movable.push(point);
        } else {
            grid.insert(point.coord);
            fixed.push(point);
        }
    }
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (index, point) in movable.iter().enumerate() {
        for near in grid.within_cell_size(point.coord) {
            if fixed[near.index].is_apart_from(point) {
                pairs.push((near.distance, index, near.index));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let mut targets = HashMap::new();
    let mut taken: HashSet<(usize, usize)> = HashSet::new();
    for (_, index, target) in pairs {
        let point = movable[index];
        let key = coord_key(point.coord);
        // two corners of one area joined at one point fold a narrow area flat
        let is_taken = point
            .areas
            .iter()
            .any(|area| taken.contains(&(target, *area)));
        if is_taken || targets.contains_key(&key) {
            continue;
        }
        taken.extend(point.areas.iter().map(|area| (target, *area)));
        targets.insert(key, fixed[target].coord);
    }
    targets
}

type RingPoints = HashMap<usize, Vec<(usize, f64, Coord)>>;

struct Bends {
    points: HashMap<usize, RingPoints>,
    joined: HashSet<CoordKey>,
}

struct BorderSegment {
    area: usize,
    ring: usize,
    segment: usize,
    ends: [Coord; 2],
}

struct Bend<'a> {
    segment: &'a BorderSegment,
    along: f64,
    projected: Coord,
    distance: f64,
}

fn borders_bent(areas: &[Area], distance: f64) -> Bends {
    let mut segments = Vec::new();
    let mut envelopes = Vec::new();
    for (area, polygons) in areas.iter().enumerate() {
        let rings = polygons.polygons.iter().flat_map(polygon_rings);
        for (ring, coords) in rings.enumerate() {
            for (segment, ends) in ring_segments(coords).into_iter().enumerate() {
                envelopes.extend(Envelope::from_coords(&ends));
                segments.push(BorderSegment {
                    area,
                    ring,
                    segment,
                    ends,
                });
            }
        }
    }
    let rounding = rounding_distance(segments.iter().flat_map(|segment| &segment.ends));
    let tree = RTree::new(&envelopes);
    let inside = |area: usize, point: Coord| {
        areas[area]
            .polygons
            .iter()
            .any(|polygon| contains(polygon, &point))
    };
    let mut bends = Bends {
        points: HashMap::new(),
        joined: HashSet::new(),
    };
    for point in border_points(areas) {
        let coord = point.coord;
        let around = grown(Envelope::new(coord.x, coord.y, coord.x, coord.y), distance);
        let mut nearest: BTreeMap<usize, Bend> = BTreeMap::new();
        for index in tree.search(&around) {
            let segment = &segments[index];
            if point.areas.contains(&segment.area) {
                continue;
            }
            let along = position_on_segment(coord, segment.ends);
            let projected = point_along(segment.ends[0], segment.ends[1], along);
            let bend = Bend {
                segment,
                along,
                projected,
                distance: projected.distance_to(&coord),
            };
            let is_nearer = nearest
                .get(&segment.area)
                .is_none_or(|other| bend.distance < other.distance);
            if bend.distance <= distance && is_nearer {
                nearest.insert(segment.area, bend);
            }
        }
        for (area, bend) in nearest {
            if bend.along == 0.0 || bend.along == 1.0 {
                continue;
            }
            if bend.distance > rounding {
                let between = point_along(coord, bend.projected, 0.5);
                let is_far_side = !inside(area, between)
                    && point.areas.iter().any(|owner| inside(*owner, between));
                if is_far_side {
                    continue;
                }
                bends.joined.insert(coord_key(coord));
            }
            bends
                .points
                .entry(area)
                .or_default()
                .entry(bend.segment.ring)
                .or_default()
                .push((bend.segment.segment, bend.along, coord));
        }
    }
    bends
}

fn rebuilt(polygon: &Polygon, mut coords_of: impl FnMut(&Ring) -> Vec<Coord>) -> Option<Polygon> {
    let mut rings = polygon_rings(polygon).map(|ring| {
        let mut coords = dedup(&coords_of(ring));
        if coords.len() > 1 && coords.first() == coords.last() {
            coords.pop();
        }
        (coords.len() >= 3).then(|| closed_ring(coords))
    });
    let exterior = rings.next().flatten();
    // every ring is read, the caller counts them
    let interiors: Vec<Ring> = rings.flatten().collect();
    Some(Polygon::new(exterior?, interiors))
}

fn valid_or_original(polygons: &[Polygon], original: &[Polygon]) -> Vec<Polygon> {
    let geometry = FeatureGeometry::MultiPolygon(MultiPolygon::new(polygons.to_vec()));
    if !polygons.is_empty() && validate(&geometry).is_empty() {
        return polygons.to_vec();
    }
    let valid = union_keeping_collinear_vertices(polygons, &Vec::<Polygon>::new());
    match valid.polygons() {
        [] => original.to_vec(),
        polygons => polygons.to_vec(),
    }
}

// --- filling ---

fn fill(areas: &mut [Area], spaces: Vec<Polygon>) -> Result<(), Error> {
    if spaces.is_empty() {
        return Ok(());
    }
    let mut segments = Vec::new();
    let mut envelopes = Vec::new();
    for (index, area) in areas.iter().enumerate() {
        for ring in area.polygons.iter().flat_map(polygon_rings) {
            for ends in ring_segments(ring) {
                envelopes.extend(Envelope::from_coords(&ends));
                segments.push((index, ends));
            }
        }
    }
    let rounding = rounding_distance(segments.iter().flat_map(|(_, ends)| ends));
    let tree = RTree::new(&envelopes);
    let mut added: BTreeMap<usize, Vec<Polygon>> = BTreeMap::new();
    for space in spaces {
        let mut shared_border: BTreeMap<usize, f64> = BTreeMap::new();
        for [start, end] in polygon_rings(&space).flat_map(ring_segments) {
            let middle = point_along(start, end, 0.5);
            let around = grown(
                Envelope::new(middle.x, middle.y, middle.x, middle.y),
                rounding,
            );
            let touching: HashSet<usize> = tree
                .search(&around)
                .into_iter()
                .map(|index| segments[index])
                .filter(|(_, ends)| {
                    let along = position_on_segment(middle, *ends);
                    point_along(ends[0], ends[1], along).distance_to(&middle) <= rounding
                })
                .map(|(area, _)| area)
                .collect();
            for area in touching {
                *shared_border.entry(area).or_default() += start.distance_to(&end);
            }
        }
        let (area, _) = shared_border
            .into_iter()
            .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
            .ok_or_else(|| {
                Error::TopologyError("an empty space has no area on its border".into())
            })?;
        added.entry(area).or_default().push(space);
    }
    for (area, spaces) in added {
        let filled = union_keeping_collinear_vertices(&areas[area].polygons, &spaces);
        areas[area].polygons = filled.polygons().to_vec();
    }
    Ok(())
}
