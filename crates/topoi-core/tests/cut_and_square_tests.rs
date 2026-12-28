use serde_json::{Value, json};
use topoi_core::geojson::{FeatureCollection, FeatureGeometry, read_geojson, write_geojson};
use topoi_core::*;

fn collection(geometries: &[(&str, Value)]) -> FeatureCollection {
    let features: Vec<Value> = geometries
        .iter()
        .enumerate()
        .map(|(index, (kind, coordinates))| {
            json!({
                "type": "Feature",
                "id": index,
                "properties": {"plot": index},
                "geometry": {"type": kind, "coordinates": coordinates},
            })
        })
        .collect();
    read_geojson(&json!({"type": "FeatureCollection", "features": features}).to_string()).unwrap()
}

fn area_of(geometry: &FeatureGeometry) -> f64 {
    match geometry {
        FeatureGeometry::Polygon(polygon) => polygon.area(),
        FeatureGeometry::MultiPolygon(polygons) => polygons.area(),
        other => panic!("{other:?} has no area"),
    }
}

fn plots_and_areas(fc: &FeatureCollection) -> Vec<(i64, f64)> {
    let mut found: Vec<(i64, f64)> = fc
        .features
        .iter()
        .map(|feature| {
            let area = area_of(feature.geometry.as_ref().unwrap());
            let plot = feature.properties["plot"].as_i64().unwrap();
            (plot, (area * 1e6).round() / 1e6)
        })
        .collect();
    found.sort_by(|left, right| left.partial_cmp(right).unwrap());
    found
}

fn square(low: f64, high: f64) -> Value {
    json!([[
        [low, low],
        [high, low],
        [high, high],
        [low, high],
        [low, low]
    ]])
}

#[test]
fn every_piece_of_a_cut_keeps_the_columns_of_its_area() {
    let areas = collection(&[
        ("Polygon", square(0.0, 10.0)),
        ("Polygon", square(20.0, 30.0)),
    ]);
    let lines = collection(&[("LineString", json!([[3.0, -5.0], [3.0, 40.0]]))]);
    let cut = fc_cut_areas(&areas, &lines).unwrap();
    assert_eq!(plots_and_areas(&cut), [(0, 30.0), (0, 70.0), (1, 100.0)]);
    assert_eq!(
        cut.features.last().unwrap().geometry,
        areas.features[1].geometry
    );
    assert_eq!(cut.features.last().unwrap().id, areas.features[1].id);
    assert_eq!(cut.features[0].id, None);
}

#[test]
fn lines_that_meet_inside_an_area_cut_it_together() {
    let areas = collection(&[("Polygon", square(0.0, 10.0))]);
    let lines = collection(&[
        ("LineString", json!([[5.0, -1.0], [5.0, 11.0]])),
        ("LineString", json!([[5.0, 4.0], [11.0, 4.0]])),
    ]);
    let cut = fc_cut_areas(&areas, &lines).unwrap();
    assert_eq!(plots_and_areas(&cut), [(0, 20.0), (0, 30.0), (0, 50.0)]);
}

#[test]
fn a_line_that_ends_inside_or_reaches_only_a_hole_leaves_the_area_as_it_was() {
    let mut ring = square(0.0, 10.0);
    let hole = square(4.0, 6.0)[0].clone();
    ring.as_array_mut().unwrap().push(hole);
    let areas = collection(&[("Polygon", ring)]);
    for line in [
        json!([[-1.0, 2.0], [7.0, 2.0]]),
        json!([[-1.0, 5.0], [5.0, 5.0]]),
    ] {
        let cut = fc_cut_areas(&areas, &collection(&[("LineString", line)])).unwrap();
        assert_eq!(write_geojson(&cut), write_geojson(&areas));
    }
    let across = collection(&[("LineString", json!([[-1.0, 5.0], [11.0, 5.0]]))]);
    let cut = fc_cut_areas(&areas, &across).unwrap();
    assert_eq!(plots_and_areas(&cut), [(0, 48.0), (0, 48.0)]);
}

#[test]
fn a_cut_names_the_layer_that_has_the_wrong_type() {
    let areas = collection(&[("Polygon", square(0.0, 10.0))]);
    let line = collection(&[("LineString", json!([[0.0, 0.0], [1.0, 1.0]]))]);
    let not_areas = fc_cut_areas(&line, &line).unwrap_err().to_string();
    assert!(not_areas.contains("needs polygons"), "{not_areas}");
    let not_lines = fc_cut_areas(&areas, &areas).unwrap_err().to_string();
    assert!(not_lines.contains("needs lines"), "{not_lines}");
}

#[test]
fn square_corners_add_whole_squares_to_a_buffer() {
    let shapes = collection(&[
        ("Point", json!([50.0, 50.0])),
        ("LineString", json!([[0.0, 0.0], [10.0, 0.0], [10.0, 5.0]])),
        ("Polygon", square(0.0, 10.0)),
    ]);
    // the line is 1 longer at both ends: 12 by 2 and, above it, 5 by 2
    assert_eq!(
        plots_and_areas(&fc_buffer_with_square_corners(&shapes, 1.0)),
        [(0, 4.0), (1, 34.0), (2, 144.0)]
    );
    assert_eq!(
        plots_and_areas(&fc_buffer_with_square_corners(&shapes, -1.0)),
        [(2, 64.0)]
    );
}

#[test]
fn a_square_buffer_of_a_closed_line_has_no_ends() {
    let hexagon = json!([
        [0.0, 0.0],
        [10.0, 0.0],
        [13.0, 4.0],
        [10.0, 8.0],
        [0.0, 8.0],
        [-3.0, 4.0],
        [0.0, 0.0]
    ]);
    let buffered = fc_buffer_with_square_corners(&collection(&[("LineString", hexagon)]), 1.0);
    // 2 wide along a perimeter of 40
    let area = plots_and_areas(&buffered)[0].1;
    assert!((area - 80.0).abs() < 0.001, "{area}");
}

#[test]
fn a_square_buffer_fills_the_inner_corners_of_an_l_without_a_notch() {
    let l_shape = json!([[
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 4.0],
        [4.0, 4.0],
        [4.0, 10.0],
        [0.0, 10.0],
        [0.0, 0.0]
    ]]);
    let buffered = fc_buffer_with_square_corners(&collection(&[("Polygon", l_shape)]), 1.0);
    // 12 by 6 and, above it, 6 by 6
    assert_eq!(plots_and_areas(&buffered), [(0, 108.0)]);
}

#[test]
fn a_square_buffer_is_nowhere_nearer_than_its_distance() {
    // one corner of about 11 degrees, one that turns by 3 degrees, and a sharp corner that points inwards
    let area = json!([[
        [0.0, 0.0],
        [50.0, 0.0],
        [100.0, 2.6],
        [50.0, 10.0],
        [20.0, 1.0],
        [15.0, 10.0],
        [0.0, 10.0],
        [0.0, 0.0]
    ]]);
    let area = collection(&[("Polygon", area)]);
    let FeatureGeometry::Polygon(polygon) = area.features[0].geometry.clone().unwrap() else {
        unreachable!()
    };
    for distance in [5.0, -1.0] {
        let square = fc_buffer_with_square_corners(&area, distance);
        let round = buffer_polygon(&polygon, distance).area();
        let square = plots_and_areas(&square)[0].1;
        let is_beyond_round = if distance > 0.0 {
            square > round
        } else {
            square < round + 1e-6
        };
        assert!(is_beyond_round, "{distance}: {square} and {round}");
    }
    let grown = fc_buffer_with_square_corners(&area, 5.0);
    let grown = match grown.features[0].geometry.clone().unwrap() {
        FeatureGeometry::Polygon(polygon) => polygon,
        other => panic!("{other:?}"),
    };
    // a point as sharp as the corner at 100 ends 50 away, and is cut off
    let farthest = grown
        .exterior()
        .coords()
        .iter()
        .map(|corner| corner.x)
        .fold(0.0, f64::max);
    assert!((105.0..110.0).contains(&farthest), "{farthest}");
}
