use serde_json::{Value, json};
use topoi_core::geojson::{FeatureCollection, FeatureGeometry, read_geojson, write_geojson};
use topoi_core::*;

fn collection(geometry_type: &str, coordinates: &[Value]) -> FeatureCollection {
    let features: Vec<Value> = coordinates
        .iter()
        .enumerate()
        .map(|(index, coordinates)| {
            json!({
                "type": "Feature",
                "id": index,
                "properties": {"name": index},
                "geometry": {"type": geometry_type, "coordinates": coordinates},
            })
        })
        .collect();
    read_geojson(&json!({"type": "FeatureCollection", "features": features}).to_string()).unwrap()
}

fn named_coordinates(fc: &FeatureCollection) -> Vec<(i64, Value)> {
    let json: Value = serde_json::from_str(&write_geojson(fc)).unwrap();
    json["features"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["properties"]["name"].as_i64().unwrap(),
                f["geometry"]["coordinates"].clone(),
            )
        })
        .collect()
}

fn repair_lines(lines: &[Value], settings: LineRepair) -> (Vec<(i64, Value)>, LineRepairChanges) {
    let repaired = fc_repair_lines(&collection("LineString", lines), &settings).unwrap();
    (named_coordinates(&repaired.collection), repaired.changes)
}

const NOTHING: LineRepair = LineRepair {
    snap_distance: 0.0,
    cut_crossings: false,
    shortest_loose_end: 0.0,
};

#[test]
fn lines_that_cross_are_cut_at_the_crossing() {
    let (lines, changes) = repair_lines(
        &[
            json!([[0.0, 0.0], [10.0, 0.0]]),
            json!([[4.0, -5.0], [4.0, 5.0]]),
        ],
        LineRepair {
            cut_crossings: true,
            ..NOTHING
        },
    );
    assert_eq!(
        lines,
        vec![
            (0, json!([[0.0, 0.0], [4.0, 0.0]])),
            (0, json!([[4.0, 0.0], [10.0, 0.0]])),
            (1, json!([[4.0, -5.0], [4.0, 0.0]])),
            (1, json!([[4.0, 0.0], [4.0, 5.0]])),
        ]
    );
    assert_eq!(changes.crossings_cut, 1);
}

#[test]
fn three_lines_through_one_place_share_one_cut_point() {
    let (lines, changes) = repair_lines(
        &[
            json!([[0.0, 0.0], [3.0, 1.0]]),
            json!([[0.0, 1.0], [3.0, 0.0]]),
            json!([[1.5, -7.0], [1.5, 7.0]]),
        ],
        LineRepair {
            cut_crossings: true,
            ..NOTHING
        },
    );
    assert_eq!(changes.crossings_cut, 1);
    assert_eq!(lines.len(), 6);
    let centre = &lines[0].1[1];
    let touching = lines
        .iter()
        .filter(|(_, line)| line[0] == *centre || line[1] == *centre);
    assert_eq!(touching.count(), 6);
}

#[test]
fn a_shared_stretch_of_two_lines_is_kept_once() {
    let (lines, changes) = repair_lines(
        &[
            json!([[0.0, 0.0], [10.0, 0.0]]),
            json!([[6.0, 0.0], [15.0, 0.0]]),
        ],
        LineRepair {
            cut_crossings: true,
            ..NOTHING
        },
    );
    assert_eq!(
        lines,
        vec![
            (0, json!([[0.0, 0.0], [6.0, 0.0]])),
            (0, json!([[6.0, 0.0], [10.0, 0.0]])),
            (1, json!([[10.0, 0.0], [15.0, 0.0]])),
        ]
    );
    assert_eq!(changes.duplicates_removed, 1);
}

#[test]
fn ends_join_the_nearest_end_and_the_nearest_line() {
    let (lines, changes) = repair_lines(
        &[
            json!([[0.0, 0.0], [10.0, 0.0]]),
            json!([[10.0, 0.0], [10.0, 9.0]]),
            json!([[10.0, -0.25], [10.0, -9.0]]),
            json!([[4.0, 0.25], [4.0, 9.0]]),
            json!([[7.0, 0.75], [7.0, 9.0]]),
        ],
        LineRepair {
            snap_distance: 0.5,
            ..NOTHING
        },
    );
    assert_eq!(
        lines,
        vec![
            (0, json!([[0.0, 0.0], [4.0, 0.0], [10.0, 0.0]])),
            (1, json!([[10.0, 0.0], [10.0, 9.0]])),
            (2, json!([[10.0, 0.0], [10.0, -9.0]])),
            (3, json!([[4.0, 0.0], [4.0, 9.0]])),
            (4, json!([[7.0, 0.75], [7.0, 9.0]])),
        ]
    );
    assert_eq!(changes.ends_joined, 2);
}

#[test]
fn a_line_ending_near_its_own_middle_is_joined_there() {
    let (lines, changes) = repair_lines(
        &[json!([
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 5.0],
            [5.0, 5.0],
            [5.0, 0.25]
        ])],
        LineRepair {
            snap_distance: 0.5,
            ..NOTHING
        },
    );
    assert_eq!(
        lines[0].1,
        json!([
            [0.0, 0.0],
            [5.0, 0.0],
            [10.0, 0.0],
            [10.0, 5.0],
            [5.0, 5.0],
            [5.0, 0.0]
        ])
    );
    assert_eq!(changes.ends_joined, 1);
}

#[test]
fn an_overshoot_is_cut_and_removed_and_the_line_keeps_its_length() {
    let (lines, changes) = repair_lines(
        &[
            json!([[0.0, 0.0], [10.0, 0.0]]),
            json!([[4.0, -1.0], [4.0, 5.0]]),
        ],
        LineRepair {
            cut_crossings: true,
            shortest_loose_end: 2.0,
            ..NOTHING
        },
    );
    assert_eq!(
        lines,
        vec![
            (0, json!([[0.0, 0.0], [4.0, 0.0]])),
            (0, json!([[4.0, 0.0], [10.0, 0.0]])),
            (1, json!([[4.0, 0.0], [4.0, 5.0]])),
        ]
    );
    assert_eq!(changes.loose_ends_removed, 1);
}

#[test]
fn only_the_shorter_tip_of_a_fork_is_a_loose_end() {
    let (lines, changes) = repair_lines(
        &[
            json!([[0.0, 0.0], [20.0, 0.0]]),
            json!([[20.0, 0.0], [21.0, 1.0]]),
            json!([[20.0, 0.0], [20.0, 1.0]]),
        ],
        LineRepair {
            shortest_loose_end: 3.0,
            ..NOTHING
        },
    );
    let names: Vec<i64> = lines.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, vec![0, 1]);
    assert_eq!(changes.loose_ends_removed, 1);
}

#[test]
fn the_same_line_drawn_backwards_is_a_duplicate() {
    let (lines, changes) = repair_lines(
        &[
            json!([[0.0, 0.0], [5.0, 1.0], [10.0, 0.0]]),
            json!([[10.0, 0.0], [5.0, 1.0], [5.0, 1.0], [0.0, 0.0]]),
        ],
        NOTHING,
    );
    assert_eq!(lines.len(), 1);
    assert_eq!(changes.duplicates_removed, 1);
}

#[test]
fn a_repaired_network_needs_no_second_repair() {
    let settings = LineRepair {
        snap_distance: 0.5,
        cut_crossings: true,
        shortest_loose_end: 1.0,
    };
    let lines: Vec<Value> = (0..12)
        .map(|index| {
            let turn = index as f64 * 0.5;
            json!([
                [10.0 * turn.cos(), 10.0 * turn.sin()],
                [-9.0 * (turn * 1.3).cos(), 7.0 * (turn * 1.1).sin()]
            ])
        })
        .collect();
    let first = fc_repair_lines(&collection("LineString", &lines), &settings).unwrap();
    assert!(first.changes.crossings_cut > 5, "{:?}", first.changes);
    let second = fc_repair_lines(&first.collection, &settings).unwrap();
    assert_eq!(second.changes, LineRepairChanges::default());
    assert_eq!(
        named_coordinates(&second.collection),
        named_coordinates(&first.collection)
    );
}

#[test]
fn a_wrong_geometry_and_a_negative_distance_are_refused() {
    let points = collection("Point", &[json!([1.0, 2.0])]);
    let error = fc_repair_lines(&points, &NOTHING).unwrap_err().to_string();
    assert!(
        error.contains("feature 0: a point is not a line"),
        "{error}"
    );
    let lines = collection("LineString", &[json!([[0.0, 0.0], [1.0, 0.0]])]);
    let error = fc_repair_areas(
        &lines,
        &AreaRepair {
            snap_distance: 0.0,
            largest_hole: 0.0,
        },
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("needs polygons"), "{error}");
    let negative = LineRepair {
        snap_distance: -1.0,
        ..NOTHING
    };
    assert!(fc_repair_lines(&lines, &negative).is_err());
}

fn rectangle(min_x: f64, min_y: f64, max_x: f64, max_y: f64) -> Value {
    json!([
        [min_x, min_y],
        [max_x, min_y],
        [max_x, max_y],
        [min_x, max_y],
        [min_x, min_y]
    ])
}

fn area_of(geometry: &FeatureGeometry) -> f64 {
    match geometry {
        FeatureGeometry::Polygon(polygon) => polygon.area(),
        FeatureGeometry::MultiPolygon(polygons) => polygons.area(),
        other => panic!("not an area: {other:?}"),
    }
}

fn repair_areas(
    areas: &[Value],
    snap_distance: f64,
    largest_hole: f64,
) -> (Vec<f64>, FeatureCollection, AreaRepairChanges) {
    let settings = AreaRepair {
        snap_distance,
        largest_hole,
    };
    let repaired = fc_repair_areas(&collection("Polygon", areas), &settings).unwrap();
    let sizes = repaired
        .collection
        .features
        .iter()
        .map(|f| area_of(f.geometry.as_ref().unwrap()))
        .collect();
    (sizes, repaired.collection, repaired.changes)
}

fn overlap(fc: &FeatureCollection) -> f64 {
    let polygons: Vec<Polygon> = fc
        .features
        .iter()
        .map(|f| match f.geometry.as_ref().unwrap() {
            FeatureGeometry::Polygon(polygon) => polygon.clone(),
            other => panic!("not one polygon: {other:?}"),
        })
        .collect();
    let covered = union(&polygons, &Vec::<Polygon>::new()).area();
    polygons.iter().map(Polygon::area).sum::<f64>() - covered
}

#[test]
fn a_sliver_and_a_thin_overlap_between_neighbours_are_closed() {
    let (sizes, fc, changes) = repair_areas(
        &[
            json!([rectangle(0.0, 0.0, 10.0, 10.0)]),
            json!([rectangle(10.25, 0.0, 20.0, 10.0)]),
            json!([rectangle(0.0, 9.75, 20.0, 20.0)]),
        ],
        0.5,
        0.0,
    );
    assert!(overlap(&fc).abs() < 1e-9, "{}", overlap(&fc));
    assert!(
        (sizes.iter().sum::<f64>() - 400.0).abs() < 1e-9,
        "{sizes:?}"
    );
    assert_eq!(changes.border_points_joined, 5, "{fc:?}");
}

#[test]
fn a_neighbour_corner_on_a_long_side_bends_the_side() {
    let (sizes, fc, changes) = repair_areas(
        &[
            json!([rectangle(0.0, 0.0, 10.0, 30.0)]),
            json!([rectangle(10.25, 0.0, 20.0, 10.0)]),
            json!([rectangle(10.25, 10.0, 20.0, 30.0)]),
        ],
        0.5,
        0.0,
    );
    assert!(overlap(&fc).abs() < 1e-9);
    // the side runs from (10, 0) over (10.25, 10) to (10, 30), a triangle of 30 by 0.25 more
    assert!((sizes[0] - 303.75).abs() < 1e-9, "{sizes:?}");
    assert!((sizes.iter().sum::<f64>() - 600.0).abs() < 1e-9);
    assert_eq!(changes.border_points_joined, 3);
}

#[test]
fn an_enclosed_gap_and_a_small_hole_are_filled_and_a_large_one_stays() {
    let frame = |min: f64, max: f64| {
        json!([
            rectangle(0.0, 0.0, 30.0, 30.0),
            rectangle(min, min, max, max)
        ])
    };
    let (sizes, _, changes) = repair_areas(&[frame(10.0, 12.0)], 0.0, 4.0);
    assert_eq!(sizes, vec![900.0]);
    assert_eq!(changes.holes_filled, 1);
    let (sizes, _, changes) = repair_areas(&[frame(10.0, 12.5)], 0.0, 4.0);
    assert_eq!(sizes, vec![893.75]);
    assert_eq!(changes.holes_filled, 0);
    let (sizes, _, changes) = repair_areas(&[frame(10.0, 10.25)], 0.5, 0.0);
    assert_eq!(sizes, vec![900.0]);
    assert_eq!((changes.gaps_closed, changes.holes_filled), (1, 0));
}

#[test]
fn a_hole_with_another_area_in_it_is_not_filled() {
    let (sizes, _, changes) = repair_areas(
        &[
            json!([
                rectangle(0.0, 0.0, 30.0, 30.0),
                rectangle(10.0, 10.0, 12.0, 12.0)
            ]),
            json!([rectangle(10.0, 10.0, 12.0, 12.0)]),
        ],
        0.0,
        100.0,
    );
    assert_eq!(sizes, vec![896.0, 4.0]);
    assert_eq!(changes, AreaRepairChanges::default());
}

#[test]
fn an_area_narrower_than_the_snap_distance_keeps_its_shape() {
    let strip = rectangle(10.0, 0.0, 10.25, 30.0);
    let (sizes, fc, _) = repair_areas(
        &[
            json!([rectangle(0.0, 0.0, 10.0, 30.0)]),
            json!([strip]),
            json!([rectangle(10.25, 0.0, 20.0, 30.0)]),
        ],
        0.5,
        0.0,
    );
    assert_eq!(sizes, vec![300.0, 7.5, 292.5], "{fc:?}");
}

#[test]
fn a_crossed_ring_is_repaired_and_a_duplicate_with_another_start_is_removed() {
    let (sizes, _, changes) = repair_areas(
        &[
            json!([[[0.0, 0.0], [2.0, 2.0], [2.0, 0.0], [0.0, 2.0], [0.0, 0.0]]]),
            json!([rectangle(5.0, 5.0, 7.0, 7.0)]),
            json!([[[7.0, 7.0], [7.0, 5.0], [5.0, 5.0], [5.0, 7.0], [7.0, 7.0]]]),
            json!([[[8.0, 8.0], [9.0, 9.0], [10.0, 10.0], [8.0, 8.0]]]),
        ],
        0.0,
        0.0,
    );
    assert_eq!(sizes, vec![2.0, 4.0]);
    assert_eq!(changes.shapes_repaired, 1);
    assert_eq!(changes.duplicates_removed, 1);
    assert_eq!(changes.without_area_removed, 1);
}

#[test]
fn parts_and_holes_that_share_a_border_are_invalid_and_get_joined() {
    let shell = rectangle(0.0, 0.0, 10.0, 10.0);
    let cases = [
        // the parts share the side at x = 10
        (
            json!([[shell], [rectangle(10.0, 0.0, 20.0, 10.0)]]),
            true,
            200.0,
        ),
        // the parts overlap in 5 by 10
        (
            json!([[shell], [rectangle(5.0, 0.0, 15.0, 10.0)]]),
            true,
            150.0,
        ),
        // the holes share the side at x = 4
        (
            json!([[
                shell,
                rectangle(2.0, 2.0, 4.0, 4.0),
                rectangle(4.0, 2.0, 6.0, 4.0)
            ]]),
            true,
            92.0,
        ),
        // the parts touch in one corner
        (
            json!([[shell], [rectangle(10.0, 10.0, 20.0, 20.0)]]),
            false,
            200.0,
        ),
    ];
    for (coordinates, is_broken, area) in cases {
        let layer = collection("MultiPolygon", std::slice::from_ref(&coordinates));
        let settings = AreaRepair {
            snap_distance: 0.0,
            largest_hole: 0.0,
        };
        assert_eq!(fc_validate(&layer).valid, !is_broken, "{coordinates}");
        let repaired = fc_repair_areas(&layer, &settings).unwrap();
        assert_eq!(
            repaired.changes.shapes_repaired,
            usize::from(is_broken),
            "{coordinates}"
        );
        assert!(fc_validate(&repaired.collection).valid, "{coordinates}");
        let geometry = repaired.collection.features[0].geometry.as_ref().unwrap();
        assert!((area_of(geometry) - area).abs() < 1e-9, "{coordinates}");
    }
}

#[test]
fn a_gap_whose_corners_lie_on_the_sides_of_turned_neighbours_is_filled() {
    let turned = |min_x: f64, min_y: f64, max_x: f64, max_y: f64| {
        let corners = [
            (min_x, min_y),
            (max_x, min_y),
            (max_x, max_y),
            (min_x, max_y),
            (min_x, min_y),
        ];
        let (sin, cos) = 0.3_f64.sin_cos();
        json!([corners
            .iter()
            .map(|(x, y)| json!([x * cos - y * sin, x * sin + y * cos]))
            .collect::<Vec<Value>>()])
    };
    // the gap is 1 by 10 at x = 9, and its corners are on the long sides above and below
    let lots = [
        turned(-3.0, -10.0, 21.0, 0.0),
        turned(0.0, 0.0, 9.0, 10.0),
        turned(10.0, 0.0, 20.0, 10.0),
        turned(-1.0, 10.0, 23.0, 20.0),
    ];
    let (sizes, _, changes) = repair_areas(&lots, 0.0, 10.5);
    assert!(
        (sizes.iter().sum::<f64>() - 680.0).abs() < 1e-6,
        "{sizes:?}"
    );
    assert_eq!(changes.holes_filled, 1);
    let (sizes, _, changes) = repair_areas(&lots, 1.5, 0.0);
    assert!(
        (sizes.iter().sum::<f64>() - 680.0).abs() < 1e-6,
        "{sizes:?}"
    );
    assert_eq!(changes.gaps_closed, 1);
}
