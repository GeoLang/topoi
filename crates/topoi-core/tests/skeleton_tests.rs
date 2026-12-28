use std::collections::HashMap;

use serde_json::json;
use topoi_core::geojson::read_geojson;
use topoi_core::*;

fn ring(corners: &[(f64, f64)]) -> Ring {
    let mut coords: Vec<Coord> = corners.iter().map(|&(x, y)| Coord::new(x, y)).collect();
    coords.push(coords[0]);
    Ring::new(coords)
}

fn polygon(rings: &[&[(f64, f64)]]) -> Polygon {
    let holes = rings[1..].iter().map(|hole| ring(hole)).collect();
    Polygon::new(ring(rings[0]), holes)
}

type Rounded = ((f64, f64, f64), (f64, f64, f64));

fn rounded(value: f64) -> f64 {
    (value * 1e6).round() / 1e6 + 0.0
}

fn ends(line: &SkeletonLine) -> Rounded {
    let end = |place: Coord, distance: f64| (rounded(place.x), rounded(place.y), rounded(distance));
    (
        end(line.start, line.start_distance),
        end(line.end, line.end_distance),
    )
}

fn skeleton(rings: &[&[(f64, f64)]]) -> Vec<SkeletonLine> {
    straight_skeleton(&polygon(rings)).unwrap()
}

fn middle_lines(lines: &[SkeletonLine]) -> Vec<Rounded> {
    let mut middle: Vec<Rounded> = lines
        .iter()
        .filter(|line| !line.from_corner)
        .map(ends)
        .map(|(start, end)| {
            if start <= end {
                (start, end)
            } else {
                (end, start)
            }
        })
        .collect();
    middle.sort_by(|left, right| left.partial_cmp(right).unwrap());
    middle
}

fn from_corners(lines: &[SkeletonLine]) -> usize {
    lines.iter().filter(|line| line.from_corner).count()
}

#[test]
fn the_corners_of_a_square_meet_in_its_middle() {
    let lines = skeleton(&[&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]]);
    assert_eq!(lines.len(), 4);
    for line in &lines {
        assert!(line.from_corner);
        assert_eq!(ends(line).1, (5.0, 5.0, 5.0));
    }
}

#[test]
fn a_rectangle_has_a_ridge_as_long_as_its_sides_differ() {
    let around: &[(f64, f64)] = &[(0.0, 0.0), (10.0, 0.0), (10.0, 4.0), (0.0, 4.0)];
    let clockwise: Vec<(f64, f64)> = around.iter().rev().copied().collect();
    for corners in [around, &clockwise] {
        let lines = skeleton(&[corners]);
        assert_eq!(from_corners(&lines), 4);
        assert_eq!(middle_lines(&lines), [((2.0, 2.0, 2.0), (8.0, 2.0, 2.0))]);
    }
}

#[test]
fn an_l_shaped_roof_has_two_ridges_and_a_valley() {
    let lines = skeleton(&[&[
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 4.0),
        (4.0, 4.0),
        (4.0, 10.0),
        (0.0, 10.0),
    ]]);
    assert_eq!(from_corners(&lines), 6);
    assert_eq!(
        middle_lines(&lines),
        [
            ((2.0, 2.0, 2.0), (2.0, 8.0, 2.0)),
            ((2.0, 2.0, 2.0), (8.0, 2.0, 2.0)),
        ]
    );
}

#[test]
fn wings_of_other_widths_are_joined_by_a_sloping_line() {
    // a T of a 12 by 4 bar and a 2 wide stem below its middle
    let lines = skeleton(&[&[
        (0.0, 0.0),
        (5.0, 0.0),
        (5.0, -6.0),
        (7.0, -6.0),
        (7.0, 0.0),
        (12.0, 0.0),
        (12.0, 4.0),
        (0.0, 4.0),
    ]]);
    assert_eq!(from_corners(&lines), 8);
    assert_eq!(
        middle_lines(&lines),
        [
            ((2.0, 2.0, 2.0), (6.0, 2.0, 2.0)),
            ((6.0, -5.0, 1.0), (6.0, 1.0, 1.0)),
            ((6.0, 1.0, 1.0), (6.0, 2.0, 2.0)),
            ((6.0, 2.0, 2.0), (10.0, 2.0, 2.0)),
        ]
    );
}

#[test]
fn a_courtyard_has_a_closed_ridge_around_it() {
    let lines = skeleton(&[
        &[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
        &[(4.0, 4.0), (6.0, 4.0), (6.0, 6.0), (4.0, 6.0)],
    ]);
    assert_eq!(from_corners(&lines), 8);
    assert_eq!(
        middle_lines(&lines),
        [
            ((2.0, 2.0, 2.0), (2.0, 8.0, 2.0)),
            ((2.0, 2.0, 2.0), (8.0, 2.0, 2.0)),
            ((2.0, 8.0, 2.0), (8.0, 8.0, 2.0)),
            ((8.0, 2.0, 2.0), (8.0, 8.0, 2.0)),
        ]
    );
}

#[test]
fn a_corner_that_points_inwards_cuts_the_front_in_two() {
    // the notch reaches the bottom edge before the two halves are gone
    let lines = skeleton(&[&[
        (0.0, 0.0),
        (20.0, 0.0),
        (20.0, 10.0),
        (10.0, 2.0),
        (0.0, 10.0),
    ]]);
    assert_eq!(from_corners(&lines), 5);
    // a tree of five corners: one line less than its places
    let mut places: HashMap<String, usize> = HashMap::new();
    for line in &lines {
        for (x, y, _) in [ends(line).0, ends(line).1] {
            *places.entry(format!("{x:.4} {y:.4}")).or_default() += 1;
        }
    }
    assert_eq!(lines.len() + 1, places.len());
    let split = lines
        .iter()
        .find(|line| (line.start.x - 10.0).abs() < 1e-9)
        .unwrap();
    // the notch moves down by the offset over the cosine of its edges' slope
    let slope = (1.0_f64 + 0.8 * 0.8).sqrt();
    assert!(
        (split.end.y - 2.0 / (1.0 + slope)).abs() < 1e-9,
        "{split:?}"
    );
}

#[test]
fn an_area_on_map_coordinates_with_extra_corners_gives_the_same_lines() {
    let (east, north) = (2_678_000.0, 1_247_000.0);
    let lines = skeleton(&[&[
        (east, north),
        (east + 5.0, north),
        (east + 10.0, north),
        (east + 10.0, north + 4.0),
        (east, north + 4.0),
    ]]);
    assert_eq!(from_corners(&lines), 4);
    assert_eq!(
        middle_lines(&lines),
        [(
            (east + 2.0, north + 2.0, 2.0),
            (east + 8.0, north + 2.0, 2.0)
        )]
    );
}

#[test]
fn a_feature_gives_a_line_feature_for_each_part_and_keeps_its_columns() {
    let area = |coordinates| {
        let feature = json!({
            "type": "Feature",
            "properties": {"house": 7, "part": "roof"},
            "geometry": {"type": "Polygon", "coordinates": coordinates},
        });
        read_geojson(&json!({"type": "FeatureCollection", "features": [feature]}).to_string())
            .unwrap()
            .features
            .remove(0)
    };
    let house = area(json!([[[0, 0], [10, 0], [10, 4], [0, 4], [0, 0]]]));
    let lines = skeleton_of_feature(&house).unwrap();
    assert_eq!(lines.len(), 5);
    let ridge = lines
        .iter()
        .find(|line| line.properties["line_part"] == "middle")
        .unwrap();
    assert_eq!(ridge.properties["house"], 7);
    assert_eq!(ridge.properties["part"], "roof");
    assert_eq!(ridge.properties["start_m"], 2.0);

    let bowtie = area(json!([[[0, 0], [4, 4], [4, 0], [0, 4], [0, 0]]]));
    let refusal = skeleton_of_feature(&bowtie).unwrap_err().to_string();
    assert!(refusal.contains("not valid"), "{refusal}");
}

fn star(corners: u32) -> Vec<(f64, f64)> {
    (0..corners)
        .map(|corner| {
            let angle = std::f64::consts::TAU * f64::from(corner) / f64::from(corners);
            let reach = if corner % 2 == 1 { 0.8 } else { 1.0 };
            (758.0 * reach * angle.cos(), 1111.0 * reach * angle.sin())
        })
        .collect()
}

#[test]
fn a_star_with_a_thousand_narrow_points_has_a_line_from_each() {
    assert_eq!(from_corners(&skeleton(&[&star(1000)])), 1000);
}

#[test]
fn the_skeleton_of_a_star_is_a_tree() {
    let lines = skeleton(&[&star(200)]);
    assert_eq!(from_corners(&lines), 200);
    let (joined, places) = lines_and_places(&lines);
    assert_eq!(joined + 1, places);
}

#[test]
fn a_hole_that_touches_the_outline_has_a_closed_line_around_it() {
    let lines = skeleton(&[
        &[
            (0.0, 0.0),
            (5.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (0.0, 10.0),
        ],
        &[(5.0, 0.0), (6.0, 3.0), (4.0, 3.0)],
    ]);
    let (joined, places) = lines_and_places(&lines);
    assert_eq!(joined, places);
    let inside = |place: Coord| (0.0..=10.0).contains(&place.x) && (0.0..=10.0).contains(&place.y);
    assert!(
        lines
            .iter()
            .all(|line| inside(line.start) && inside(line.end))
    );
}

fn lines_and_places(lines: &[SkeletonLine]) -> (usize, usize) {
    let mut places: Vec<Coord> = Vec::new();
    let mut place_of = |place: Coord| {
        let known = places
            .iter()
            .position(|known| known.distance_to(&place) < 1e-3);
        known.unwrap_or_else(|| {
            places.push(place);
            places.len() - 1
        })
    };
    let joined = lines
        .iter()
        .filter(|line| place_of(line.start) != place_of(line.end))
        .count();
    (joined, places.len())
}
