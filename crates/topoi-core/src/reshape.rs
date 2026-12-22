use crate::Error;
use crate::algorithms::{closest_point_on_segment, line_crossing, point_along, rounding_distance};
use crate::features::{line_segments, ring_segments};
use crate::geojson::FeatureGeometry;
use crate::geometry::{Coord, LineString, Polygon, Ring, closed_ring, signed_ring_area};
use crate::predicates::{contains, open_coords, polygon_rings};
use crate::validity::validate;

pub fn reshape_line(
    line: &LineString,
    sketch: &LineString,
    touch_tolerance: f64,
) -> Result<LineString, Error> {
    let target = line.coords();
    let segments = line_segments(target);
    if segments.is_empty() {
        return Err(Error::InvalidGeometry(format!(
            "a line needs at least 2 vertices, has {}",
            target.len()
        )));
    }
    let sketch = sketch_touching(sketch, &segments, touch_tolerance)?;
    let rounding = rounding_distance(target.iter().chain(&sketch));
    let crossings = find_crossings(target, &segments, &sketch, rounding);
    let [first, .., last] = crossings.as_slice() else {
        return Err(too_few_crossings(crossings.len(), "line"));
    };

    let mut replacement = sketch_between(&sketch, first, last);
    let (start, end) = if first.on_target <= last.on_target {
        (first.on_target, last.on_target)
    } else {
        replacement.reverse();
        (last.on_target, first.on_target)
    };
    if inner(&crossings)
        .iter()
        .any(|c| c.on_target <= start || c.on_target >= end)
    {
        return Err(crosses_kept_part("line"));
    }

    let mut reshaped = vertices_where(target, |position| position < start);
    reshaped.extend(replacement);
    reshaped.extend(vertices_where(target, |position| position > end));
    reshaped.dedup();
    Ok(LineString::new(reshaped))
}

pub fn reshape_polygon(
    polygon: &Polygon,
    sketch: &LineString,
    touch_tolerance: f64,
) -> Result<Polygon, Error> {
    let ring_edges: Vec<Vec<[Coord; 2]>> = polygon_rings(polygon).map(ring_segments).collect();
    let sketch = sketch_touching(sketch, &ring_edges.concat(), touch_tolerance)?;
    let rounding = rounding_distance(ring_edges.iter().flatten().flatten().chain(&sketch));
    let mut crossed_rings = polygon_rings(polygon)
        .zip(&ring_edges)
        .map(|(ring, edges)| find_crossings(open_coords(ring), edges, &sketch, rounding))
        .enumerate()
        .filter(|(_, crossings)| !crossings.is_empty());
    let Some((ring_index, crossings)) = crossed_rings.next() else {
        return Err(too_few_crossings(0, "boundary"));
    };
    if crossed_rings.next().is_some() {
        return Err(Error::TopologyError(
            "the sketch crosses more than one ring, reshape needs every crossing on one ring"
                .into(),
        ));
    }

    let shell_is_reshaped = ring_index == 0;
    let ring = if shell_is_reshaped {
        polygon.exterior()
    } else {
        &polygon.interiors()[ring_index - 1]
    };
    let reshaped = reshape_ring(ring, &sketch, &crossings)?;

    let holes = polygon
        .interiors()
        .iter()
        .enumerate()
        .filter_map(|(index, hole)| {
            if index + 1 == ring_index {
                return Some(reshaped.clone());
            }
            (is_hole_inside(hole, &reshaped) == shell_is_reshaped).then(|| hole.clone())
        })
        .collect();
    let exterior = if shell_is_reshaped {
        reshaped
    } else {
        polygon.exterior().clone()
    };
    let result = Polygon::new(exterior, holes);
    match validate(&FeatureGeometry::Polygon(result.clone())).first() {
        Some(issue) => Err(Error::TopologyError(format!(
            "the reshaped polygon is not valid: {}",
            issue.message
        ))),
        None => Ok(result),
    }
}

fn reshape_ring(ring: &Ring, sketch: &[Coord], crossings: &[Crossing]) -> Result<Ring, Error> {
    let [first, .., last] = crossings else {
        return Err(too_few_crossings(crossings.len(), "boundary"));
    };
    let vertices = open_coords(ring);
    let forward = RingArc::new(vertices, first, last);
    let backward = RingArc::new(vertices, last, first);
    let sketch_part = sketch_between(sketch, first, last);
    let forward_ring = closed_by(&forward, sketch_part.iter().rev());
    let backward_ring = closed_by(&backward, sketch_part.iter());

    let (forward_length, backward_length) = (forward.length(), backward.length());
    let lengths_are_equal =
        (forward_length - backward_length).abs() <= 1e-9 * (forward_length + backward_length);
    let keeps_forward = if lengths_are_equal {
        signed_ring_area(&forward_ring).abs() >= signed_ring_area(&backward_ring).abs()
    } else {
        forward_length > backward_length
    };
    let (kept_arc, mut reshaped) = if keeps_forward {
        (forward, forward_ring)
    } else {
        (backward, backward_ring)
    };
    if inner(crossings)
        .iter()
        .any(|c| kept_arc.contains(c.on_target))
    {
        return Err(crosses_kept_part("boundary"));
    }

    reshaped.dedup();
    if (signed_ring_area(&reshaped) > 0.0) != ring.is_ccw() {
        reshaped.reverse();
    }
    if let Some(start) = reshaped.iter().position(|c| *c == vertices[0]) {
        reshaped.rotate_left(start);
    }
    Ok(closed_ring(reshaped))
}

struct RingArc {
    coords: Vec<Coord>,
    start: Position,
    end: Position,
}

impl RingArc {
    fn new(vertices: &[Coord], from: &Crossing, to: &Crossing) -> Self {
        let (start, end) = (from.on_target, to.on_target);
        let mut coords = vec![from.point];
        if start <= end {
            coords.extend(vertices_where(vertices, |p| p > start && p < end));
        } else {
            coords.extend(vertices_where(vertices, |p| p > start));
            coords.extend(vertices_where(vertices, |p| p < end));
        }
        coords.push(to.point);
        Self { coords, start, end }
    }

    fn contains(&self, position: Position) -> bool {
        if self.start <= self.end {
            position >= self.start && position <= self.end
        } else {
            position >= self.start || position <= self.end
        }
    }

    fn length(&self) -> f64 {
        self.coords
            .windows(2)
            .map(|pair| pair[0].distance_to(&pair[1]))
            .sum()
    }
}

fn closed_by<'a>(
    arc: &RingArc,
    sketch_part: impl ExactSizeIterator<Item = &'a Coord>,
) -> Vec<Coord> {
    let inner_count = sketch_part.len() - 2;
    let mut ring = arc.coords.clone();
    ring.extend(sketch_part.skip(1).take(inner_count));
    ring
}

fn is_hole_inside(hole: &Ring, ring: &Ring) -> bool {
    let edges = ring_segments(ring);
    let distance_to_ring = |vertex: &Coord| {
        edges
            .iter()
            .map(|[start, end]| closest_point_on_segment(*vertex, *start, *end).distance)
            .fold(f64::INFINITY, f64::min)
    };
    // ray casting gives either answer for a hole vertex that lies on the ring
    open_coords(hole)
        .iter()
        .max_by(|a, b| distance_to_ring(a).total_cmp(&distance_to_ring(b)))
        .is_some_and(|vertex| contains(&Polygon::new(ring.clone(), vec![]), vertex))
}

#[derive(Clone, Copy, PartialEq, PartialOrd)]
struct Position {
    segment: usize,
    along: f64,
}

impl Position {
    fn at_vertex(index: usize) -> Self {
        Self {
            segment: index,
            along: 0.0,
        }
    }

    fn is_at_vertex(&self) -> bool {
        self.along == 0.0
    }
}

struct Crossing {
    point: Coord,
    on_sketch: Position,
    on_target: Position,
}

fn inner(crossings: &[Crossing]) -> &[Crossing] {
    &crossings[1..crossings.len() - 1]
}

fn vertices_where(vertices: &[Coord], keep: impl Fn(Position) -> bool) -> Vec<Coord> {
    vertices
        .iter()
        .enumerate()
        .filter(|(index, _)| keep(Position::at_vertex(*index)))
        .map(|(_, vertex)| *vertex)
        .collect()
}

fn sketch_between(sketch: &[Coord], first: &Crossing, last: &Crossing) -> Vec<Coord> {
    let mut part = vec![first.point];
    part.extend(vertices_where(sketch, |p| {
        p > first.on_sketch && p < last.on_sketch
    }));
    part.push(last.point);
    part
}

pub(crate) fn check_touch_tolerance(touch_tolerance: f64) -> Result<(), Error> {
    if touch_tolerance.is_finite() && touch_tolerance >= 0.0 {
        return Ok(());
    }
    Err(Error::InvalidGeometry(format!(
        "touch tolerance must be 0 or more, got {touch_tolerance}"
    )))
}

fn sketch_touching(
    sketch: &LineString,
    target: &[[Coord; 2]],
    touch_tolerance: f64,
) -> Result<Vec<Coord>, Error> {
    check_touch_tolerance(touch_tolerance)?;
    let mut coords = sketch.coords().to_vec();
    if coords.len() < 2 {
        return Err(Error::InvalidGeometry(format!(
            "the sketch needs at least 2 vertices, has {}",
            coords.len()
        )));
    }
    for index in [0, coords.len() - 1] {
        let closest = target
            .iter()
            .map(|[start, end]| closest_point_on_segment(coords[index], *start, *end))
            .min_by(|a, b| a.distance.total_cmp(&b.distance));
        if let Some(closest) = closest
            && closest.distance <= touch_tolerance
        {
            coords[index] = closest.point;
        }
    }
    Ok(coords)
}

fn find_crossings(
    target: &[Coord],
    target_segments: &[[Coord; 2]],
    sketch: &[Coord],
    rounding: f64,
) -> Vec<Crossing> {
    let position = |vertices: &[Coord], segment: usize, along: f64| {
        let next = (segment + 1) % vertices.len();
        let (start, end) = (vertices[segment], vertices[next]);
        let point = point_along(start, end, along);
        if point.distance_to(&start) <= rounding {
            Position::at_vertex(segment)
        } else if point.distance_to(&end) <= rounding {
            Position::at_vertex(next)
        } else {
            Position { segment, along }
        }
    };

    let mut crossings = Vec::new();
    for (sketch_index, sketch_segment) in line_segments(sketch).into_iter().enumerate() {
        for (target_index, target_segment) in target_segments.iter().enumerate() {
            for meeting in segment_meetings(sketch_segment, *target_segment, rounding) {
                let on_sketch = position(sketch, sketch_index, meeting.along_sketch);
                let on_target = position(target, target_index, meeting.along_target);
                let point = if on_target.is_at_vertex() {
                    target[on_target.segment]
                } else if on_sketch.is_at_vertex() {
                    sketch[on_sketch.segment]
                } else {
                    point_along(target_segment[0], target_segment[1], on_target.along)
                };
                crossings.push(Crossing {
                    point,
                    on_sketch,
                    on_target,
                });
            }
        }
    }
    crossings.sort_by(|a, b| {
        (a.on_sketch.segment.cmp(&b.on_sketch.segment))
            .then(a.on_sketch.along.total_cmp(&b.on_sketch.along))
    });
    crossings.dedup_by(|a, b| a.point == b.point);
    crossings
}

struct SegmentMeeting {
    along_sketch: f64,
    along_target: f64,
}

fn segment_meetings(sketch: [Coord; 2], target: [Coord; 2], rounding: f64) -> Vec<SegmentMeeting> {
    let mut meetings: Vec<SegmentMeeting> =
        line_crossing(target[0], target[1], sketch[0], sketch[1])
            .filter(|crossing| crossing.is_on_both_segments())
            .map(|crossing| SegmentMeeting {
                along_sketch: crossing.along_second,
                along_target: crossing.along_first,
            })
            .into_iter()
            .collect();
    // rounding can put a crossing at a segment end just past the end of both segments that share it
    for (end, along_end) in [(0, 0.0), (1, 1.0)] {
        let on_target = closest_point_on_segment(sketch[end], target[0], target[1]);
        if on_target.distance <= rounding {
            meetings.push(SegmentMeeting {
                along_sketch: along_end,
                along_target: on_target.along,
            });
        }
        let on_sketch = closest_point_on_segment(target[end], sketch[0], sketch[1]);
        if on_sketch.distance <= rounding {
            meetings.push(SegmentMeeting {
                along_sketch: on_sketch.along,
                along_target: along_end,
            });
        }
    }
    meetings
}

fn too_few_crossings(count: usize, crossed: &str) -> Error {
    let crossings = if count == 0 {
        format!("the sketch does not cross the {crossed}")
    } else {
        format!("the sketch crosses the {crossed} once")
    };
    Error::TopologyError(format!("{crossings}, reshape needs two crossings"))
}

fn crosses_kept_part(crossed: &str) -> Error {
    Error::TopologyError(format!(
        "the sketch crosses the part of the {crossed} that reshape keeps"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    type Points<'a> = &'a [(f64, f64)];

    fn coords(points: Points) -> Vec<Coord> {
        points.iter().map(|(x, y)| Coord::new(*x, *y)).collect()
    }

    fn line(points: &[(f64, f64)]) -> LineString {
        LineString::new(coords(points))
    }

    fn ring(points: &[(f64, f64)]) -> Ring {
        closed_ring(coords(points))
    }

    fn reversed(ring: &Ring) -> Ring {
        Ring::new(ring.coords().iter().rev().copied().collect())
    }

    const SQUARE: [(f64, f64); 4] = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];

    fn square() -> Polygon {
        Polygon::new(ring(&SQUARE), vec![])
    }

    fn assert_coords_close(actual: &[Coord], expected: &[(f64, f64)]) {
        let expected = coords(expected);
        assert_eq!(actual.len(), expected.len(), "{actual:?}");
        for (a, b) in actual.iter().zip(&expected) {
            assert!(a.distance_to(b) < 1e-12, "{actual:?}");
        }
    }

    fn message<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
        result.unwrap_err().to_string()
    }

    #[test]
    fn a_line_takes_the_sketch_between_the_crossings() {
        let target = line(&[(0.0, 0.0), (10.0, 0.0)]);
        let sketch = [(2.0, -1.0), (2.0, 3.0), (6.0, 3.0), (6.0, -1.0)];
        let expected = [
            (0.0, 0.0),
            (2.0, 0.0),
            (2.0, 3.0),
            (6.0, 3.0),
            (6.0, 0.0),
            (10.0, 0.0),
        ];
        let reshaped = reshape_line(&target, &line(&sketch), 0.0).unwrap();
        assert_coords_close(reshaped.coords(), &expected);

        let mut backwards = sketch;
        backwards.reverse();
        let reshaped = reshape_line(&target, &line(&backwards), 0.0).unwrap();
        assert_coords_close(reshaped.coords(), &expected);

        let once = message(reshape_line(&target, &line(&sketch[..2]), 0.0));
        assert!(once.contains("crosses the line once"), "{once}");
    }

    #[test]
    fn a_sketch_end_near_the_line_is_a_touch() {
        let target = line(&[(0.0, 0.0), (10.0, 0.0)]);
        let sketch = line(&[(2.0, 0.005), (2.0, 3.0), (6.0, 3.0), (6.0, -1.0)]);
        let reshaped = reshape_line(&target, &sketch, 0.01).unwrap();
        assert_coords_close(
            reshaped.coords(),
            &[
                (0.0, 0.0),
                (2.0, 0.0),
                (2.0, 3.0),
                (6.0, 3.0),
                (6.0, 0.0),
                (10.0, 0.0),
            ],
        );
        assert!(reshape_line(&target, &sketch, 0.001).is_err());
    }

    #[test]
    fn a_sketch_end_just_past_the_line_counts_once() {
        let target = line(&[(0.0, 0.0), (10.0, 0.0)]);
        let sketch = line(&[(2.0, -0.005), (3.0, 0.1), (4.0, 3.0)]);
        let once = message(reshape_line(&target, &sketch, 0.01));
        assert!(once.contains("once"), "{once}");
    }

    #[test]
    fn a_sketch_through_a_vertex_crosses_once_there() {
        let target = line(&[(0.0, 0.0), (0.1, 0.3), (0.7, 0.3), (1.0, 0.0)]);
        let sketch = line(&[(0.0, 0.7), (0.1, 0.3), (0.2, -0.1)]);
        let once = message(reshape_line(&target, &sketch, 0.0));
        assert!(once.contains("once"), "{once}");

        let through_both = line(&[(0.1, 0.3), (0.4, 0.9), (0.7, 0.3)]);
        let reshaped = reshape_line(&target, &through_both, 0.0).unwrap();
        assert_coords_close(
            reshaped.coords(),
            &[(0.0, 0.0), (0.1, 0.3), (0.4, 0.9), (0.7, 0.3), (1.0, 0.0)],
        );
    }

    #[test]
    fn a_line_sketch_crossing_the_kept_part_is_an_error() {
        let target = line(&[(0.0, 0.0), (10.0, 0.0)]);
        let sketch = line(&[(2.0, -1.0), (2.0, 1.0), (8.0, 1.0), (8.0, -1.0), (5.0, 1.0)]);
        let kept = message(reshape_line(&target, &sketch, 0.0));
        assert!(kept.contains("reshape keeps"), "{kept}");
    }

    #[test]
    fn a_polygon_grows_shrinks_and_loses_a_corner() {
        let cases: [(Points, f64, Points); 3] = [
            (
                &[(3.0, 1.0), (3.0, -4.0), (7.0, -4.0), (7.0, 1.0)],
                116.0,
                &[
                    (0.0, 0.0),
                    (3.0, 0.0),
                    (3.0, -4.0),
                    (7.0, -4.0),
                    (7.0, 0.0),
                    (10.0, 0.0),
                    (10.0, 10.0),
                    (0.0, 10.0),
                    (0.0, 0.0),
                ],
            ),
            (
                &[(3.0, -1.0), (3.0, 4.0), (7.0, 4.0), (7.0, -1.0)],
                84.0,
                &[
                    (0.0, 0.0),
                    (3.0, 0.0),
                    (3.0, 4.0),
                    (7.0, 4.0),
                    (7.0, 0.0),
                    (10.0, 0.0),
                    (10.0, 10.0),
                    (0.0, 10.0),
                    (0.0, 0.0),
                ],
            ),
            (
                &[(-1.0, 8.0), (2.0, 8.0), (2.0, 11.0)],
                96.0,
                &[
                    (0.0, 0.0),
                    (10.0, 0.0),
                    (10.0, 10.0),
                    (2.0, 10.0),
                    (2.0, 8.0),
                    (0.0, 8.0),
                    (0.0, 0.0),
                ],
            ),
        ];
        for (sketch, area, expected) in cases {
            let reshaped = reshape_polygon(&square(), &line(sketch), 0.0).unwrap();
            assert!((reshaped.area() - area).abs() < 1e-12, "{reshaped:?}");
            assert_coords_close(reshaped.exterior().coords(), expected);

            let clockwise = Polygon::new(reversed(square().exterior()), vec![]);
            let reshaped = reshape_polygon(&clockwise, &line(sketch), 0.0).unwrap();
            assert!((reshaped.exterior().signed_area() + area).abs() < 1e-12);
        }
    }

    #[test]
    fn a_rotated_polygon_in_projected_meters_reshapes_from_its_own_vertices() {
        let (sin, cos) = 0.3_f64.sin_cos();
        let placed = |points: Points| -> Vec<Coord> {
            points
                .iter()
                .map(|(x, y)| Coord::new(5e5 + x * cos - y * sin, 5e6 + x * sin + y * cos))
                .collect()
        };
        let polygon = Polygon::new(closed_ring(placed(&SQUARE)), vec![]);
        let cases: [(Points, f64); 3] = [
            (&[(0.0, 0.0), (5.0, -4.0), (10.0, 0.0)], 120.0),
            (&[(10.0, 0.0), (5.0, 4.0), (0.0, 0.0)], 80.0),
            (&[(-1.0, 8.0), (2.0, 8.0), (2.0, 11.0)], 96.0),
        ];
        for (sketch, area) in cases {
            let sketch = LineString::new(placed(sketch));
            let reshaped = reshape_polygon(&polygon, &sketch, 0.0).unwrap();
            assert!((reshaped.area() - area).abs() < 1e-6, "{reshaped:?}");
        }
    }

    #[test]
    fn a_sketch_crossing_the_kept_boundary_is_an_error() {
        let sketch = line(&[(3.0, -1.0), (3.0, 11.0), (7.0, 11.0), (7.0, -1.0)]);
        let kept = message(reshape_polygon(&square(), &sketch, 0.0));
        assert!(kept.contains("reshape keeps"), "{kept}");
    }

    #[test]
    fn a_sketch_crossing_two_rings_is_an_error() {
        let hole = ring(&[(4.0, 4.0), (6.0, 4.0), (6.0, 6.0), (4.0, 6.0)]);
        let polygon = Polygon::new(ring(&SQUARE), vec![hole]);
        let sketch = line(&[(5.0, -1.0), (5.0, 5.0)]);
        let rings = message(reshape_polygon(&polygon, &sketch, 0.0));
        assert!(rings.contains("more than one ring"), "{rings}");
    }

    #[test]
    fn a_sketch_crossing_the_boundary_once_is_an_error() {
        let once = message(reshape_polygon(
            &square(),
            &line(&[(5.0, -1.0), (5.0, 5.0)]),
            0.0,
        ));
        assert!(once.contains("crosses the boundary once"), "{once}");
        let never = message(reshape_polygon(
            &square(),
            &line(&[(4.0, 4.0), (5.0, 5.0)]),
            0.0,
        ));
        assert!(never.contains("does not cross"), "{never}");
    }

    #[test]
    fn a_self_crossing_sketch_is_an_error() {
        let sketch = line(&[
            (3.0, 1.0),
            (3.0, -4.0),
            (7.0, -4.0),
            (2.0, -2.0),
            (7.0, -1.0),
            (7.0, 1.0),
        ]);
        let invalid = message(reshape_polygon(&square(), &sketch, 0.0));
        assert!(invalid.contains("crosses itself"), "{invalid}");
    }

    #[test]
    fn a_hole_outside_the_new_shell_is_dropped() {
        let cut_off = ring(&[(1.0, 1.0), (2.0, 1.0), (2.0, 2.0), (1.0, 2.0)]);
        let kept = ring(&[(6.0, 6.0), (7.0, 6.0), (7.0, 7.0), (6.0, 7.0)]);
        let sketch = line(&[(-1.0, 3.0), (3.0, 3.0), (3.0, -1.0)]);

        let one_hole = Polygon::new(ring(&SQUARE), vec![cut_off.clone()]);
        let reshaped = reshape_polygon(&one_hole, &sketch, 0.0).unwrap();
        assert!(reshaped.interiors().is_empty());
        assert!((reshaped.area() - 91.0).abs() < 1e-12);

        let two_holes = Polygon::new(ring(&SQUARE), vec![cut_off, kept.clone()]);
        let reshaped = reshape_polygon(&two_holes, &sketch, 0.0).unwrap();
        assert_eq!(reshaped.interiors(), [kept]);
    }

    #[test]
    fn a_reshaped_hole_absorbs_the_holes_it_surrounds() {
        let grown = ring(&[(2.0, 2.0), (2.0, 5.0), (5.0, 5.0), (5.0, 2.0)]);
        let surrounded = ring(&[(5.5, 3.0), (5.5, 3.5), (6.0, 3.5), (6.0, 3.0)]);
        let apart = ring(&[(8.0, 8.0), (8.0, 9.0), (9.0, 9.0), (9.0, 8.0)]);
        let polygon = Polygon::new(
            ring(&SQUARE),
            vec![grown.clone(), surrounded, apart.clone()],
        );
        let sketch = line(&[(4.0, 2.5), (7.0, 2.5), (7.0, 4.5), (4.0, 4.5)]);
        let reshaped = reshape_polygon(&polygon, &sketch, 0.0).unwrap();
        assert_eq!(reshaped.exterior(), polygon.exterior());
        let [hole, other] = reshaped.interiors() else {
            panic!("expected two holes, got {reshaped:?}");
        };
        assert_eq!(*other, apart);
        assert!((hole.area() - 13.0).abs() < 1e-12);
        assert_eq!(hole.is_ccw(), grown.is_ccw());
    }
}
