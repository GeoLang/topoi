use crate::Error;
use crate::centroid::ring_centroid;
use crate::features::{line_segments, ring_segments};
use crate::geometry::{Coord, LineString, Polygon, Ring, closed_ring};
use crate::predicates::open_coords;
use crate::validity::require_valid_polygon;

pub fn orthogonalize_line(
    line: &LineString,
    angle_threshold_degrees: f64,
) -> Result<LineString, Error> {
    check_threshold(angle_threshold_degrees)?;
    let coords = line.coords();
    if coords.len() < 2 {
        return Err(Error::InvalidGeometry(format!(
            "a line needs at least 2 vertices, has {}",
            coords.len()
        )));
    }
    let vectors = segment_vectors(&line_segments(coords), "line")?;
    let quarter_turns = quarter_turns_along(&vectors, angle_threshold_degrees, "line")?;

    let (first, last) = (coords[0], coords[coords.len() - 1]);
    let has_one_run = quarter_turns.iter().all(|turns| *turns == 0);
    let heading = if has_one_run {
        if first == last {
            return Err(Error::InvalidGeometry(
                "the line has no corner and ends where it starts, it has no direction".into(),
            ));
        }
        angle(difference(last, first))
    } else {
        heading(&vectors, &quarter_turns)
    };

    let mut squared = square_up(coords, &quarter_turns, heading, first);
    squared[0] = first;
    squared[coords.len() - 1] = last;
    Ok(LineString::new(squared))
}

pub fn orthogonalize_polygon(
    polygon: &Polygon,
    angle_threshold_degrees: f64,
) -> Result<Polygon, Error> {
    check_threshold(angle_threshold_degrees)?;
    let label = "exterior ring";
    let vectors = ring_vectors(polygon.exterior(), label)?;
    let quarter_turns = quarter_turns_around(&vectors, angle_threshold_degrees, label)?;
    let heading = heading(&vectors, &quarter_turns);
    let (_, pivot) = ring_centroid(polygon.exterior().coords())
        .ok_or_else(|| Error::InvalidGeometry("exterior ring has no area".into()))?;
    let exterior = square_up_ring(polygon.exterior(), &quarter_turns, heading, pivot);

    let interiors = polygon
        .interiors()
        .iter()
        .enumerate()
        .map(|(index, hole)| {
            let label = format!("hole {index}");
            let vectors = ring_vectors(hole, &label)?;
            let from_heading = (angle(vectors[0]) - heading).to_degrees();
            let first_quarter_turns = (from_heading / 90.0).round();
            let deviation = from_heading - 90.0 * first_quarter_turns;
            if deviation.abs() > angle_threshold_degrees {
                return Err(Error::TopologyError(format!(
                    "{label} is turned {:.1} degrees from the exterior ring, orthogonalize needs at most {angle_threshold_degrees}",
                    deviation.abs()
                )));
            }
            let quarter_turns: Vec<i32> =
                quarter_turns_around(&vectors, angle_threshold_degrees, &label)?
                    .into_iter()
                    .map(|turns| turns + first_quarter_turns as i32)
                    .collect();
            Ok(square_up_ring(hole, &quarter_turns, heading, pivot))
        })
        .collect::<Result<Vec<_>, _>>()?;
    require_valid_polygon(Polygon::new(exterior, interiors), "squared")
}

fn check_threshold(angle_threshold_degrees: f64) -> Result<(), Error> {
    if angle_threshold_degrees > 0.0 && angle_threshold_degrees <= 45.0 {
        return Ok(());
    }
    Err(Error::InvalidGeometry(format!(
        "the angle threshold must be above 0 and at most 45 degrees, got {angle_threshold_degrees}"
    )))
}

fn difference(a: Coord, b: Coord) -> Coord {
    Coord::new(a.x - b.x, a.y - b.y)
}

fn angle(vector: Coord) -> f64 {
    vector.y.atan2(vector.x)
}

fn ring_vectors(ring: &Ring, label: &str) -> Result<Vec<Coord>, Error> {
    let segments = ring_segments(ring);
    if segments.len() < 3 {
        return Err(Error::InvalidGeometry(format!(
            "{label} needs at least 3 vertices, has {}",
            segments.len()
        )));
    }
    segment_vectors(&segments, label)
}

fn segment_vectors(segments: &[[Coord; 2]], label: &str) -> Result<Vec<Coord>, Error> {
    segments
        .iter()
        .enumerate()
        .map(|(index, [start, end])| {
            if start == end {
                return Err(Error::InvalidGeometry(format!(
                    "{label} repeats the vertex at index {index}"
                )));
            }
            Ok(difference(*end, *start))
        })
        .collect()
}

fn quarter_turns_along(vectors: &[Coord], threshold: f64, label: &str) -> Result<Vec<i32>, Error> {
    let mut quarter_turns = vec![0];
    for vertex in 1..vectors.len() {
        let turn = quarter_turn(vectors[vertex - 1], vectors[vertex], threshold)
            .map_err(|turn| turn_error(label, vertex, turn, threshold))?;
        quarter_turns.push(quarter_turns[vertex - 1] + turn);
    }
    Ok(quarter_turns)
}

fn quarter_turns_around(vectors: &[Coord], threshold: f64, label: &str) -> Result<Vec<i32>, Error> {
    let quarter_turns = quarter_turns_along(vectors, threshold, label)?;
    let last = vectors.len() - 1;
    let closing_turn = quarter_turn(vectors[last], vectors[0], threshold)
        .map_err(|turn| turn_error(label, 0, turn, threshold))?;
    let total = quarter_turns[last] + closing_turn;
    if total.abs() != 4 {
        return Err(Error::TopologyError(format!(
            "the square corners of the {label} turn {} degrees in all, orthogonalize needs 360",
            total.abs() * 90
        )));
    }
    Ok(quarter_turns)
}

fn quarter_turn(incoming: Coord, outgoing: Coord, threshold: f64) -> Result<i32, f64> {
    let cross = incoming.x * outgoing.y - incoming.y * outgoing.x;
    let dot = incoming.x * outgoing.x + incoming.y * outgoing.y;
    let turn = cross.atan2(dot).to_degrees();
    if turn.abs() <= threshold {
        Ok(0)
    } else if (turn.abs() - 90.0).abs() <= threshold {
        Ok(turn.signum() as i32)
    } else {
        Err(turn.abs())
    }
}

fn turn_error(label: &str, vertex: usize, turn: f64, threshold: f64) -> Error {
    Error::TopologyError(format!(
        "{label} turns {turn:.1} degrees at vertex {vertex}, orthogonalize needs a turn within {threshold} degrees of 0 or 90"
    ))
}

fn heading(vectors: &[Coord], quarter_turns: &[i32]) -> f64 {
    let sum = vectors
        .iter()
        .zip(quarter_turns)
        .map(|(v, turns)| match turns.rem_euclid(4) {
            0 => *v,
            1 => Coord::new(v.y, -v.x),
            2 => Coord::new(-v.x, -v.y),
            _ => Coord::new(-v.y, v.x),
        })
        .fold(Coord::new(0.0, 0.0), |sum, v| {
            Coord::new(sum.x + v.x, sum.y + v.y)
        });
    angle(sum)
}

fn square_up_ring(ring: &Ring, quarter_turns: &[i32], heading: f64, pivot: Coord) -> Ring {
    closed_ring(square_up(open_coords(ring), quarter_turns, heading, pivot))
}

fn square_up(vertices: &[Coord], quarter_turns: &[i32], heading: f64, pivot: Coord) -> Vec<Coord> {
    let vertex_count = vertices.len();
    let segment_count = quarter_turns.len();
    let is_ring = segment_count == vertex_count;
    let is_horizontal = |segment: usize| quarter_turns[segment] % 2 == 0;
    let first_segment = if is_ring {
        (1..segment_count)
            .find(|segment| is_horizontal(*segment) != is_horizontal(segment - 1))
            .expect("a ring turning 360 degrees has a square corner")
    } else {
        0
    };
    let segments: Vec<usize> = (0..segment_count)
        .map(|offset| (first_segment + offset) % segment_count)
        .collect();

    let (sin, cos) = heading.sin_cos();
    let mut squared: Vec<Coord> = vertices
        .iter()
        .map(|vertex| {
            let from_pivot = difference(*vertex, pivot);
            Coord::new(
                from_pivot.x * cos + from_pivot.y * sin,
                from_pivot.y * cos - from_pivot.x * sin,
            )
        })
        .collect();
    for run in segments.chunk_by(|a, b| is_horizontal(*a) == is_horizontal(*b)) {
        let mut run_vertices = run.to_vec();
        run_vertices.push((run[run.len() - 1] + 1) % vertex_count);
        let shared_coordinate = |vertex: &Coord| {
            if is_horizontal(run[0]) {
                vertex.y
            } else {
                vertex.x
            }
        };
        let line_end = run_vertices
            .iter()
            .find(|vertex| !is_ring && (**vertex == 0 || **vertex == vertex_count - 1));
        let value = match line_end {
            Some(vertex) => shared_coordinate(&squared[*vertex]),
            None => {
                let sum: f64 = run_vertices
                    .iter()
                    .map(|vertex| shared_coordinate(&squared[*vertex]))
                    .sum();
                sum / run_vertices.len() as f64
            }
        };
        for vertex in run_vertices {
            if is_horizontal(run[0]) {
                squared[vertex].y = value;
            } else {
                squared[vertex].x = value;
            }
        }
    }
    squared
        .iter()
        .map(|c| {
            Coord::new(
                pivot.x + c.x * cos - c.y * sin,
                pivot.y + c.x * sin + c.y * cos,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geojson::FeatureGeometry;
    use crate::validity::validate;

    fn coords(points: &[(f64, f64)]) -> Vec<Coord> {
        points.iter().map(|(x, y)| Coord::new(*x, *y)).collect()
    }

    fn polygon(points: &[(f64, f64)]) -> Polygon {
        Polygon::new(closed_ring(coords(points)), vec![])
    }

    fn turn_degrees(a: Coord, b: Coord, c: Coord) -> f64 {
        let (incoming, outgoing) = (difference(b, a), difference(c, b));
        let cross = incoming.x * outgoing.y - incoming.y * outgoing.x;
        let dot = incoming.x * outgoing.x + incoming.y * outgoing.y;
        cross.atan2(dot).to_degrees()
    }

    fn assert_coords_close(actual: &[Coord], expected: &[Coord], tolerance: f64) {
        assert_eq!(actual.len(), expected.len(), "{actual:?}");
        for (a, b) in actual.iter().zip(expected) {
            assert!(a.distance_to(b) <= tolerance, "{actual:?}");
        }
    }

    const SQUARE: [(f64, f64); 4] = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];

    fn square_with_turned_hole(degrees: f64) -> Polygon {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let hole = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .map(|(x, y)| Coord::new(5.0 + x * cos - y * sin, 5.0 + x * sin + y * cos));
        Polygon::new(
            closed_ring(coords(&SQUARE)),
            vec![closed_ring(hole.to_vec())],
        )
    }

    #[test]
    fn a_rectangle_does_not_move() {
        let rectangle = polygon(&[(1.0, 2.0), (8.0, 2.0), (8.0, 5.0), (1.0, 5.0)]);
        let squared = orthogonalize_polygon(&rectangle, 15.0).unwrap();
        assert_coords_close(
            squared.exterior().coords(),
            rectangle.exterior().coords(),
            1e-12,
        );
    }

    #[test]
    fn a_skewed_polygon_gets_right_corners() {
        let skewed = polygon(&[(0.0, 0.0), (10.0, 0.3), (10.2, 10.0), (0.1, 9.8)]);
        let squared = orthogonalize_polygon(&skewed, 15.0).unwrap();
        assert_coords_close(squared.exterior().coords(), skewed.exterior().coords(), 0.5);
        let corners = open_coords(squared.exterior());
        for i in 0..4 {
            let turn = turn_degrees(corners[i], corners[(i + 1) % 4], corners[(i + 2) % 4]);
            assert!((turn - 90.0).abs() < 1e-9, "{turn}");
        }
    }

    #[test]
    fn a_near_straight_vertex_lands_on_the_side() {
        let bent = polygon(&[
            (0.0, 0.0),
            (5.0, 0.2),
            (10.0, 0.0),
            (10.0, 10.0),
            (0.0, 10.0),
        ]);
        let squared = orthogonalize_polygon(&bent, 15.0).unwrap();
        let vertices = open_coords(squared.exterior());
        assert_eq!(vertices.len(), 5);
        assert!((vertices[1].x - 5.0).abs() < 1e-9);
        let bend = turn_degrees(vertices[0], vertices[1], vertices[2]);
        assert!(bend.abs() < 1e-9, "{bend}");
        assert!((vertices[1].y - vertices[0].y).abs() < 1e-9);
    }

    #[test]
    fn a_run_through_the_first_vertex_is_one_side() {
        let bent = polygon(&[
            (5.0, 0.2),
            (10.0, 0.0),
            (10.0, 10.0),
            (0.0, 10.0),
            (0.0, 0.0),
        ]);
        let squared = orthogonalize_polygon(&bent, 15.0).unwrap();
        let vertices = open_coords(squared.exterior());
        assert!((vertices[4].y - vertices[1].y).abs() < 1e-9);
        assert!((vertices[0].y - vertices[1].y).abs() < 1e-9);
    }

    #[test]
    fn a_triangle_is_an_error_naming_the_vertex() {
        let triangle = polygon(&[(0.0, 0.0), (10.0, 0.0), (5.0, 8.0)]);
        let error = orthogonalize_polygon(&triangle, 15.0)
            .unwrap_err()
            .to_string();
        assert!(error.contains("122.0 degrees at vertex 1"), "{error}");
        assert!(orthogonalize_polygon(&polygon(&SQUARE), 0.0).is_err());
        assert!(orthogonalize_polygon(&polygon(&SQUARE), 50.0).is_err());
    }

    #[test]
    fn a_ring_without_four_corners_is_an_error() {
        let octagon: Vec<(f64, f64)> = (0..8)
            .map(|i| f64::from(i) * std::f64::consts::FRAC_PI_4)
            .map(|angle| (angle.cos(), angle.sin()))
            .collect();
        let error = orthogonalize_polygon(&polygon(&octagon), 45.0)
            .unwrap_err()
            .to_string();
        assert!(error.contains("needs 360"), "{error}");
    }

    #[test]
    fn a_line_turning_back_or_repeating_a_vertex_is_an_error() {
        let back = LineString::new(coords(&[(0.0, 0.0), (10.0, 0.0), (0.0, 1.0)]));
        let error = orthogonalize_line(&back, 15.0).unwrap_err().to_string();
        assert!(error.contains("at vertex 1"), "{error}");

        let repeated = LineString::new(coords(&[(0.0, 0.0), (5.0, 0.0), (5.0, 0.0)]));
        let error = orthogonalize_line(&repeated, 15.0).unwrap_err().to_string();
        assert!(error.contains("index 1"), "{error}");
    }

    #[test]
    fn a_line_keeps_its_ends() {
        let bent = coords(&[(0.0, 0.0), (10.0, 0.3), (10.2, 10.0)]);
        let squared = orthogonalize_line(&LineString::new(bent.clone()), 15.0).unwrap();
        let vertices = squared.coords();
        assert_eq!(vertices.len(), 3);
        assert_eq!(vertices[0], bent[0]);
        assert_eq!(vertices[2], bent[2]);
        let turn = turn_degrees(vertices[0], vertices[1], vertices[2]);
        assert!((turn - 90.0).abs() < 1e-9, "{turn}");

        let one_run = LineString::new(coords(&[(0.0, 0.0), (5.0, 0.2), (10.0, 0.0)]));
        let squared = orthogonalize_line(&one_run, 15.0).unwrap();
        assert_coords_close(
            squared.coords(),
            &coords(&[(0.0, 0.0), (5.0, 0.0), (10.0, 0.0)]),
            1e-12,
        );
    }

    #[test]
    fn a_hole_takes_the_exterior_heading() {
        let squared = orthogonalize_polygon(&square_with_turned_hole(5.0), 15.0).unwrap();
        assert_coords_close(open_coords(squared.exterior()), &coords(&SQUARE), 1e-9);
        for [start, end] in ring_segments(&squared.interiors()[0]) {
            let side = difference(end, start);
            assert!(side.x.abs().min(side.y.abs()) < 1e-9, "{side:?}");
            assert!(side.x.abs().max(side.y.abs()) > 1.9, "{side:?}");
        }

        let error = orthogonalize_polygon(&square_with_turned_hole(30.0), 15.0)
            .unwrap_err()
            .to_string();
        assert!(error.contains("hole 0 is turned 30.0 degrees"), "{error}");
    }

    #[test]
    fn a_hole_left_outside_the_squared_shell_is_an_error() {
        let shell = [
            (0.0, 0.0),
            (5.0, -0.5),
            (10.0, 0.0),
            (10.0, 10.0),
            (0.0, 10.0),
        ];
        let hole = [(4.5, -0.35), (5.5, -0.35), (5.5, -0.25), (4.5, -0.25)];
        let bulging = Polygon::new(
            closed_ring(coords(&shell)),
            vec![closed_ring(coords(&hole))],
        );
        assert!(validate(&FeatureGeometry::Polygon(bulging.clone())).is_empty());
        let error = orthogonalize_polygon(&bulging, 15.0)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("squared polygon is not valid: hole 0 reaches outside"),
            "{error}"
        );
    }
}
