use serde_json::{Value, json};
use topoi_core::geojson::{Feature, FeatureCollection, read_geojson, write_geojson};
use topoi_core::*;

fn collection(features: Value) -> FeatureCollection {
    read_geojson(&json!({"type": "FeatureCollection", "features": features}).to_string()).unwrap()
}

fn feature(geometry_type: &str, coordinates: Value, properties: Value) -> Feature {
    collection(json!([{
        "type": "Feature",
        "properties": properties,
        "geometry": {"type": geometry_type, "coordinates": coordinates},
    }]))
    .features
    .remove(0)
}

fn as_json(features: Vec<Feature>) -> Value {
    let text = write_geojson(&FeatureCollection { features });
    serde_json::from_str::<Value>(&text).unwrap()["features"].clone()
}

fn coordinates(features: &Value) -> Vec<Value> {
    let features = features.as_array().unwrap();
    features
        .iter()
        .map(|f| f["geometry"]["coordinates"].clone())
        .collect()
}

fn properties(features: &Value) -> Vec<Value> {
    let features = features.as_array().unwrap();
    features.iter().map(|f| f["properties"].clone()).collect()
}

fn line(coords: &[(f64, f64)]) -> LineString {
    LineString::new(coords.iter().map(|&(x, y)| Coord::new(x, y)).collect())
}

fn parallel(coords: &[(f64, f64)], offset: f64) -> Vec<Vec<(f64, f64)>> {
    let round = |value: f64| (value * 1e6).round() / 1e6 + 0.0;
    parallel_line(&line(coords), offset)
        .unwrap()
        .iter()
        .map(|part| {
            let coords = part.coords().iter();
            coords.map(|c| (round(c.x), round(c.y))).collect()
        })
        .collect()
}

fn distance_to_line(point: &Coord, coords: &[(f64, f64)]) -> f64 {
    coords
        .windows(2)
        .map(|pair| {
            let (dx, dy) = (pair[1].0 - pair[0].0, pair[1].1 - pair[0].1);
            let (px, py) = (point.x - pair[0].0, point.y - pair[0].1);
            let along = ((px * dx + py * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            (px - along * dx).hypot(py - along * dy)
        })
        .fold(f64::INFINITY, f64::min)
}

#[test]
fn points_follow_the_line_around_a_corner_with_its_attributes() {
    let road = feature(
        "LineString",
        json!([[0, 0], [10, 0], [10, 5]]),
        json!({"name": "a"}),
    );
    let points = as_json(points_along_feature(&road, 4.0).unwrap());
    assert_eq!(
        coordinates(&points),
        [
            json!([0.0, 0.0]),
            json!([4.0, 0.0]),
            json!([8.0, 0.0]),
            json!([10.0, 2.0])
        ]
    );
    assert_eq!(
        properties(&points)[3],
        json!({"name": "a", "along_m": 12.0})
    );
}

#[test]
fn a_point_at_the_end_is_kept_on_an_open_line_and_not_repeated_on_a_closed_one() {
    // the third of 0.3 is above 0.1 in floating point
    let open = feature("LineString", json!([[0, 0], [0.3, 0]]), json!({}));
    assert_eq!(points_along_feature(&open, 0.1).unwrap().len(), 4);

    let closed = feature(
        "LineString",
        json!([[0, 0], [4, 0], [4, 4], [0, 4], [0, 0]]),
        json!({}),
    );
    assert_eq!(points_along_feature(&closed, 4.0).unwrap().len(), 4);
}

#[test]
fn each_part_is_measured_from_its_first_point() {
    let road = feature(
        "MultiLineString",
        json!([[[0, 0], [5, 0]], [[20, 0], [20, 3]]]),
        json!({"part": "north"}),
    );
    let points = as_json(points_along_feature(&road, 3.0).unwrap());
    assert_eq!(
        coordinates(&points),
        [
            json!([0.0, 0.0]),
            json!([3.0, 0.0]),
            json!([20.0, 0.0]),
            json!([20.0, 3.0])
        ]
    );
    assert_eq!(
        properties(&points)[3],
        json!({"part": "north", "line_part": 2, "along_m": 3.0})
    );
}

#[test]
fn pieces_keep_the_corners_and_the_last_one_is_the_rest() {
    let road = feature(
        "LineString",
        json!([[0, 0], [10, 0], [10, 5]]),
        json!({"name": "a"}),
    );
    let pieces = as_json(split_feature_by_length(&road, 6.0).unwrap());
    assert_eq!(
        coordinates(&pieces),
        [
            json!([[0.0, 0.0], [6.0, 0.0]]),
            json!([[6.0, 0.0], [10.0, 0.0], [10.0, 2.0]]),
            json!([[10.0, 2.0], [10.0, 5.0]]),
        ]
    );
    assert_eq!(
        properties(&pieces)[2],
        json!({"name": "a", "from_m": 12.0, "to_m": 15.0})
    );
}

#[test]
fn a_cut_on_a_vertex_gives_no_empty_piece() {
    let road = feature("LineString", json!([[0, 0], [5, 0], [10, 0]]), json!({}));
    let pieces = as_json(split_feature_by_length(&road, 5.0).unwrap());
    assert_eq!(
        coordinates(&pieces),
        [
            json!([[0.0, 0.0], [5.0, 0.0]]),
            json!([[5.0, 0.0], [10.0, 0.0]])
        ]
    );
}

#[test]
fn input_that_cannot_be_measured_is_refused() {
    let area = feature(
        "Polygon",
        json!([[[0, 0], [1, 0], [1, 1], [0, 0]]]),
        json!({}),
    );
    let error = points_along_feature(&area, 1.0).unwrap_err().to_string();
    assert!(error.contains("a polygon is not a line"), "{error}");

    let spot = feature("LineString", json!([[1, 1], [1, 1]]), json!({}));
    let error = split_feature_by_length(&spot, 1.0).unwrap_err().to_string();
    assert!(error.contains("two different points"), "{error}");
    assert!(parallel_feature(&spot, 1.0).is_err());

    let road = feature("LineString", json!([[0, 0], [1, 0]]), json!({}));
    for distance in [0.0, -1.0, f64::NAN] {
        let error = points_along_feature(&road, distance)
            .unwrap_err()
            .to_string();
        assert!(error.contains("greater than zero"), "{error}");
    }
    assert!(parallel_feature(&road, 0.0).is_err());
}

#[test]
fn a_parallel_line_is_on_the_left_for_a_positive_distance() {
    let road = [(0.0, 0.0), (10.0, 0.0)];
    assert_eq!(parallel(&road, 2.0), [[(0.0, 2.0), (10.0, 2.0)]]);
    assert_eq!(parallel(&road, -2.0), [[(0.0, -2.0), (10.0, -2.0)]]);
}

#[test]
fn a_parallel_line_is_cut_inside_a_corner_and_round_outside_it() {
    let road = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)];
    assert_eq!(
        parallel(&road, 2.0),
        [[(0.0, 2.0), (8.0, 2.0), (8.0, 10.0)]]
    );

    let outside = &parallel(&road, -2.0)[0];
    assert_eq!(outside[..2], [(0.0, -2.0), (10.0, -2.0)]);
    assert_eq!(outside[outside.len() - 2..], [(12.0, 0.0), (12.0, 10.0)]);
    for &(x, y) in &outside[1..outside.len() - 1] {
        assert!(((x - 10.0).hypot(y) - 2.0).abs() < 1e-5, "{x} {y}");
    }
}

#[test]
fn a_notch_narrower_than_the_distance_leaves_no_loop() {
    // the notch is 1 wide and 3 deep, so at 2 to the left the line passes over it
    let road = [
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, -3.0),
        (11.0, -3.0),
        (11.0, 0.0),
        (20.0, 0.0),
    ];
    let parts = parallel(&road, 2.0);
    assert_eq!(parts.len(), 1, "{parts:?}");
    let above_notch = 3.75_f64.sqrt();
    assert_eq!(parts[0][0], (0.0, 2.0));
    assert_eq!(parts[0][parts[0].len() - 1], (20.0, 2.0));
    let lowest = parts[0].iter().map(|c| c.1).fold(f64::INFINITY, f64::min);
    assert!((lowest - above_notch).abs() < 0.01, "{lowest}");
}

#[test]
fn every_point_of_a_parallel_line_has_the_distance_to_a_winding_line() {
    let road: Vec<(f64, f64)> = (0..400)
        .map(|i| f64::from(i) * 0.5)
        .map(|x| (x, 12.0 * (x / 9.0).sin()))
        .collect();
    for offset in [3.0, 8.0, 15.0, -3.0, -8.0, -15.0] {
        let parts = parallel_line(&line(&road), offset).unwrap();
        assert_eq!(parts.len(), 1, "{offset}");
        for coord in parts[0].coords() {
            let distance = distance_to_line(coord, &road);
            let error = (distance - offset.abs()).abs();
            assert!(error < 0.005 * offset.abs(), "{offset}: {distance}");
        }
    }
}

#[test]
fn arcs_that_cross_leave_no_gap_in_a_parallel_line() {
    let road: Vec<(f64, f64)> = (0..60)
        .map(|i| f64::from(i) * 7.0)
        .map(|x| (x, 20.0 * (x / 7.0).sin()))
        .collect();
    let parts = parallel_line(&line(&road), -15.0).unwrap();
    for pair in parts.windows(2) {
        let end = pair[0].coords().last().unwrap();
        let gap = end.distance_to(&pair[1].coords()[0]);
        assert!(gap > 1.5, "{gap}");
    }
}

#[test]
fn a_ring_has_a_closed_parallel_and_none_where_there_is_no_room() {
    let ring = [(0.0, 0.0), (10.0, 0.0), (10.0, 6.0), (0.0, 6.0), (0.0, 0.0)];
    assert_eq!(
        parallel(&ring, 2.0),
        [[(2.0, 2.0), (8.0, 2.0), (8.0, 4.0), (2.0, 4.0), (2.0, 2.0)]]
    );
    let outside = &parallel(&ring, -2.0)[0];
    assert_eq!(outside[0], outside[outside.len() - 1]);
    assert!(parallel(&ring, 4.0).is_empty());
}

#[test]
fn a_line_that_crosses_itself_has_its_parallel_in_parts() {
    let cross = [
        (0.0, 0.0),
        (20.0, 0.0),
        (20.0, 10.0),
        (10.0, 10.0),
        (10.0, -10.0),
    ];
    let parts = parallel(&cross, 2.0);
    assert_eq!(
        parts[1],
        [
            (12.0, 2.0),
            (18.0, 2.0),
            (18.0, 8.0),
            (12.0, 8.0),
            (12.0, 2.0)
        ]
    );
    assert_eq!(parts[0], [(0.0, 2.0), (8.0, 2.0)]);
    assert_eq!(parts[2], [(12.0, -2.0), (12.0, -10.0)]);
}

#[test]
fn closed_lines_become_areas_with_holes_and_open_ones_are_left_out() {
    let fc = collection(json!([
        {"type": "Feature", "id": 7, "properties": {"name": "lake"}, "geometry": {
            "type": "MultiLineString",
            "coordinates": [
                [[0, 0], [10, 0], [10, 10], [0, 10], [0, 0]],
                [[4, 4], [4, 6], [6, 6], [6, 4], [4, 4]]
            ]}},
        {"type": "Feature", "properties": {}, "geometry":
            {"type": "LineString", "coordinates": [[0, 0], [1, 0], [1, 1]]}},
        {"type": "Feature", "properties": {}, "geometry":
            {"type": "LineString", "coordinates": [[0, 0], [1, 0], [2, 0], [0, 0]]}},
        {"type": "Feature", "properties": {}, "geometry": null},
    ]));
    let areas = as_json(fc_lines_to_areas(&fc).unwrap().features);
    assert_eq!(areas.as_array().unwrap().len(), 1);
    assert_eq!(areas[0]["id"], 7);
    assert_eq!(areas[0]["properties"], json!({"name": "lake"}));
    let rings = areas[0]["geometry"]["coordinates"].as_array().unwrap();
    assert_eq!(rings.len(), 2);
    assert_eq!(rings[1].as_array().unwrap().len(), 5);
}

#[test]
fn a_vertex_on_a_straight_side_stays_when_a_line_becomes_an_area() {
    let fc = collection(json!([{"type": "Feature", "properties": {}, "geometry":
        {"type": "LineString", "coordinates": [[0, 0], [5, 0], [10, 0], [10, 10], [0, 0]]}}]));
    let areas = as_json(fc_lines_to_areas(&fc).unwrap().features);
    let ring = areas[0]["geometry"]["coordinates"][0].as_array().unwrap();
    assert!(ring.contains(&json!([5.0, 0.0])), "{ring:?}");
}

#[test]
fn symmetric_difference_has_the_parts_of_both_layers() {
    let square = |west: i32, properties: Value| {
        let east = west + 10;
        collection(
            json!([{"type": "Feature", "id": 1, "properties": properties, "geometry":
            {"type": "Polygon", "coordinates":
                [[[west, 0], [east, 0], [east, 10], [west, 10], [west, 0]]]}}]),
        )
    };
    let a = square(0, json!({"name": "a"}));
    let b = square(4, json!({"name": "b", "zone": 3}));
    let parts = fc_overlay(&a, &b, OverlayKind::SymmetricDifference).unwrap();
    let envelopes: Vec<Value> = coordinates(&as_json(parts.features.clone()))
        .iter()
        .map(|polygon| {
            let ring = polygon[0].as_array().unwrap();
            let xs = ring.iter().map(|c| c[0].as_f64().unwrap());
            json!([
                xs.clone().fold(f64::MAX, f64::min),
                xs.fold(f64::MIN, f64::max)
            ])
        })
        .collect();
    assert_eq!(envelopes, [json!([0.0, 4.0]), json!([10.0, 14.0])]);
    assert_eq!(
        properties(&as_json(parts.features)),
        [json!({"name": "a"}), json!({"b_name": "b", "zone": 3})]
    );
    let same = fc_overlay(&a, &a, OverlayKind::SymmetricDifference).unwrap();
    assert!(same.features.is_empty());
}

#[test]
fn triangulation_and_concave_hull_say_what_they_need() {
    let on_one_line = collection(json!([{"type": "Feature", "properties": {}, "geometry":
        {"type": "MultiPoint", "coordinates": [[0, 0], [1, 1], [2, 2]]}}]));
    for error in [
        fc_delaunay(&on_one_line).unwrap_err(),
        fc_concave_hull(&on_one_line, 1.0).unwrap_err(),
    ] {
        assert!(error.to_string().contains("not on one line"), "{error}");
    }
    let road = collection(json!([{"type": "Feature", "properties": {}, "geometry":
        {"type": "LineString", "coordinates": [[0, 0], [1, 1]]}}]));
    let error = fc_delaunay(&road).unwrap_err().to_string();
    assert!(
        error.contains("feature 0 is a linestring, triangulation needs points"),
        "{error}"
    );
}
