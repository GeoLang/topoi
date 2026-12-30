//! # topoi-wasm
//!
//! WebAssembly bindings for topoi computational geometry.
//! Exposes the FeatureCollection operations, the sketch tools, polygon
//! splitting and point-in-polygon to JavaScript/TypeScript clients.

use serde::{Deserialize, Serialize};
use topoi_core::geojson::{
    Feature, FeatureCollection, FeatureGeometry, read_geojson, write_geojson,
};
use topoi_core::parcel::split_polygon;
use topoi_core::{
    AreaRepair, Coord, Envelope, GridKind, JoinPredicate, LineEnd, LineRepair, LineString,
    MultiPoint, MultiPolygon, OverlayKind, Point, Polygon, Ring, SnapIndex, SnapKinds, contains,
    extend_line, fc_buffer, fc_buffer_with_square_corners, fc_centroid, fc_clip_rect,
    fc_concave_hull, fc_convex_hull, fc_cut_areas, fc_delaunay, fc_dissolve, fc_grid,
    fc_lines_to_areas, fc_make_valid, fc_overlay, fc_repair_areas, fc_repair_lines, fc_simplify,
    fc_spatial_join, fc_validate, fc_voronoi, orthogonalize_line, orthogonalize_polygon,
    parallel_feature, points_along_feature, reshape_line, reshape_polygon, skeleton_of_feature,
    split_feature_by_length, trim_line,
};
use wasm_bindgen::prelude::*;

/// A GeoJSON-like coordinate pair for JS interop.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsCoord {
    pub x: f64,
    pub y: f64,
}

/// A polygon represented as exterior ring + holes for JS.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsPolygon {
    pub exterior: Vec<JsCoord>,
    pub holes: Vec<Vec<JsCoord>>,
}

fn coords_to_points(coords: &[JsCoord]) -> Vec<Coord> {
    coords.iter().map(|c| Coord { x: c.x, y: c.y }).collect()
}

fn points_to_js(points: &[Coord]) -> Vec<JsCoord> {
    points.iter().map(|p| JsCoord { x: p.x, y: p.y }).collect()
}

fn js_to_polygon(jp: &JsPolygon) -> Polygon {
    let exterior = Ring::new(coords_to_points(&jp.exterior));
    let holes: Vec<Ring> = jp
        .holes
        .iter()
        .map(|h| Ring::new(coords_to_points(h)))
        .collect();
    Polygon::new(exterior, holes)
}

fn polygon_to_js(p: &Polygon) -> JsPolygon {
    JsPolygon {
        exterior: points_to_js(p.exterior().coords()),
        holes: p
            .interiors()
            .iter()
            .map(|h| points_to_js(h.coords()))
            .collect(),
    }
}

fn multipolygon_to_js(mp: &MultiPolygon) -> Vec<JsPolygon> {
    mp.polygons().iter().map(polygon_to_js).collect()
}

/// Split a polygon with a cutting polyline.
/// Input: JsPolygon JSON, JSON array of {x, y} forming the cut line.
/// Returns: JSON array of JsPolygon, one per resulting piece.
#[wasm_bindgen(js_name = "splitPolygon")]
pub fn wasm_split_polygon(polygon_js: JsValue, line_js: JsValue) -> Result<JsValue, JsError> {
    let jp: JsPolygon =
        serde_wasm_bindgen::from_value(polygon_js).map_err(|e| JsError::new(&e.to_string()))?;
    let line_coords: Vec<JsCoord> =
        serde_wasm_bindgen::from_value(line_js).map_err(|e| JsError::new(&e.to_string()))?;

    let pieces = split_polygon(&js_to_polygon(&jp), &coords_to_points(&line_coords));
    let result = multipolygon_to_js(&pieces);

    serde_wasm_bindgen::to_value(&result).map_err(|e| JsError::new(&e.to_string()))
}

/// Test if a point is inside a polygon.
/// Input: {x, y} point and JsPolygon.
/// Returns: boolean.
#[wasm_bindgen(js_name = "pointInPolygon")]
pub fn wasm_point_in_polygon(point_js: JsValue, polygon_js: JsValue) -> Result<bool, JsError> {
    let jc: JsCoord =
        serde_wasm_bindgen::from_value(point_js).map_err(|e| JsError::new(&e.to_string()))?;
    let jp: JsPolygon =
        serde_wasm_bindgen::from_value(polygon_js).map_err(|e| JsError::new(&e.to_string()))?;

    let point = Coord { x: jc.x, y: jc.y };
    let polygon = js_to_polygon(&jp);

    Ok(contains(&polygon, &point))
}

// --- FeatureCollection ops, GeoJSON strings in and out ---

fn js(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

fn overlay_kind(name: &str) -> Result<OverlayKind, String> {
    match name {
        "intersection" => Ok(OverlayKind::Intersection),
        "difference" => Ok(OverlayKind::Difference),
        "clip" => Ok(OverlayKind::Clip),
        "symmetric-difference" => Ok(OverlayKind::SymmetricDifference),
        other => Err(format!(
            "unknown overlay op {other:?}, expected intersection, difference, clip or symmetric-difference"
        )),
    }
}

fn join_predicate(name: &str) -> Result<JoinPredicate, String> {
    match name {
        "intersects" => Ok(JoinPredicate::Intersects),
        "within" => Ok(JoinPredicate::Within),
        "nearest" => Ok(JoinPredicate::Nearest),
        other => Err(format!(
            "unknown join predicate {other:?}, expected intersects, within or nearest"
        )),
    }
}

fn grid_kind(name: &str) -> Result<GridKind, String> {
    match name {
        "square" => Ok(GridKind::Square),
        "hex" => Ok(GridKind::Hex),
        other => Err(format!(
            "unknown grid kind {other:?}, expected square or hex"
        )),
    }
}

fn line_end(name: &str) -> Result<LineEnd, String> {
    match name {
        "start" => Ok(LineEnd::Start),
        "end" => Ok(LineEnd::End),
        other => Err(format!("unknown line end {other:?}, expected start or end")),
    }
}

/// Buffer every feature of a GeoJSON FeatureCollection, keeping properties.
#[wasm_bindgen(js_name = "fcBuffer")]
pub fn wasm_fc_buffer(fc_json: &str, distance: f64, segments: usize) -> Result<String, JsError> {
    let fc = read_geojson(fc_json).map_err(js)?;
    Ok(write_geojson(&fc_buffer(&fc, distance, segments)))
}

#[wasm_bindgen(js_name = "fcBufferWithSquareCorners")]
pub fn wasm_fc_buffer_with_square_corners(fc_json: &str, distance: f64) -> Result<String, JsError> {
    let fc = read_geojson(fc_json).map_err(js)?;
    Ok(write_geojson(&fc_buffer_with_square_corners(&fc, distance)))
}

#[wasm_bindgen(js_name = "fcCutAreas")]
pub fn wasm_fc_cut_areas(areas_json: &str, lines_json: &str) -> Result<String, JsError> {
    let areas = read_geojson(areas_json).map_err(js)?;
    let lines = read_geojson(lines_json).map_err(js)?;
    Ok(write_geojson(&fc_cut_areas(&areas, &lines).map_err(js)?))
}

/// Union the polygon features, grouped by the `by` property when given.
#[wasm_bindgen(js_name = "fcDissolve")]
pub fn wasm_fc_dissolve(fc_json: &str, by: Option<String>) -> Result<String, JsError> {
    let fc = read_geojson(fc_json).map_err(js)?;
    let dissolved = fc_dissolve(&fc, by.as_deref()).map_err(js)?;
    Ok(write_geojson(&dissolved))
}

/// Overlay two collections. `op` is "intersection", "difference", "clip" or
/// "symmetric-difference".
#[wasm_bindgen(js_name = "fcOverlay")]
pub fn wasm_fc_overlay(a_json: &str, b_json: &str, op: &str) -> Result<String, JsError> {
    let a = read_geojson(a_json).map_err(js)?;
    let b = read_geojson(b_json).map_err(js)?;
    let out = fc_overlay(&a, &b, overlay_kind(op).map_err(js)?).map_err(js)?;
    Ok(write_geojson(&out))
}

/// Join source properties onto target features. `predicate` is "intersects",
/// "within" or "nearest".
#[wasm_bindgen(js_name = "fcSpatialJoin")]
pub fn wasm_fc_spatial_join(
    target_json: &str,
    source_json: &str,
    predicate: &str,
    prefix: &str,
) -> Result<String, JsError> {
    let target = read_geojson(target_json).map_err(js)?;
    let source = read_geojson(source_json).map_err(js)?;
    let out = fc_spatial_join(
        &target,
        &source,
        join_predicate(predicate).map_err(js)?,
        prefix,
    )
    .map_err(js)?;
    Ok(write_geojson(&out))
}

/// One convex hull over every coordinate in the collection.
#[wasm_bindgen(js_name = "fcConvexHull")]
pub fn wasm_fc_convex_hull(fc_json: &str) -> Result<String, JsError> {
    let fc = read_geojson(fc_json).map_err(js)?;
    Ok(write_geojson(&fc_convex_hull(&fc)))
}

#[wasm_bindgen(js_name = "fcConcaveHull")]
pub fn wasm_fc_concave_hull(fc_json: &str, longest_edge: f64) -> Result<String, JsError> {
    let fc = read_geojson(fc_json).map_err(js)?;
    Ok(write_geojson(
        &fc_concave_hull(&fc, longest_edge).map_err(js)?,
    ))
}

#[wasm_bindgen(js_name = "fcDelaunay")]
pub fn wasm_fc_delaunay(fc_json: &str) -> Result<String, JsError> {
    let fc = read_geojson(fc_json).map_err(js)?;
    Ok(write_geojson(&fc_delaunay(&fc).map_err(js)?))
}

#[wasm_bindgen(js_name = "fcLinesToAreas")]
pub fn wasm_fc_lines_to_areas(fc_json: &str) -> Result<String, JsError> {
    let fc = read_geojson(fc_json).map_err(js)?;
    Ok(write_geojson(&fc_lines_to_areas(&fc).map_err(js)?))
}

/// Replace every geometry with its centroid.
#[wasm_bindgen(js_name = "fcCentroid")]
pub fn wasm_fc_centroid(fc_json: &str) -> Result<String, JsError> {
    let fc = read_geojson(fc_json).map_err(js)?;
    Ok(write_geojson(&fc_centroid(&fc)))
}

/// Douglas-Peucker every linestring and polygon ring.
#[wasm_bindgen(js_name = "fcSimplify")]
pub fn wasm_fc_simplify(fc_json: &str, tolerance: f64) -> Result<String, JsError> {
    let fc = read_geojson(fc_json).map_err(js)?;
    Ok(write_geojson(&fc_simplify(&fc, tolerance)))
}

/// Clip every geometry to an axis-aligned rectangle.
#[wasm_bindgen(js_name = "fcClipRect")]
pub fn wasm_fc_clip_rect(
    fc_json: &str,
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
) -> Result<String, JsError> {
    let fc = read_geojson(fc_json).map_err(js)?;
    Ok(write_geojson(&fc_clip_rect(
        &fc, min_x, min_y, max_x, max_y,
    )))
}

/// Voronoi cells over the point features, clipped to the given rectangle.
#[wasm_bindgen(js_name = "fcVoronoi")]
pub fn wasm_fc_voronoi(
    fc_json: &str,
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
) -> Result<String, JsError> {
    let fc = read_geojson(fc_json).map_err(js)?;
    let envelope = Envelope::new(min_x, min_y, max_x, max_y);
    Ok(write_geojson(&fc_voronoi(&fc, &envelope).map_err(js)?))
}

/// A grid covering a rectangle. `kind` is "square" or "hex".
#[wasm_bindgen(js_name = "fcGrid")]
pub fn wasm_fc_grid(
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
    cell_size: f64,
    kind: &str,
) -> Result<String, JsError> {
    let envelope = Envelope::new(min_x, min_y, max_x, max_y);
    let grid = fc_grid(&envelope, cell_size, grid_kind(kind).map_err(js)?).map_err(js)?;
    Ok(write_geojson(&grid))
}

/// Validity issues per feature, as a JSON report rather than a collection.
#[wasm_bindgen(js_name = "fcValidate")]
pub fn wasm_fc_validate(fc_json: &str) -> Result<String, JsError> {
    let fc = read_geojson(fc_json).map_err(js)?;
    serde_json::to_string(&fc_validate(&fc)).map_err(js)
}

/// Repair every feature, keeping properties.
#[wasm_bindgen(js_name = "fcMakeValid")]
pub fn wasm_fc_make_valid(fc_json: &str) -> Result<String, JsError> {
    let fc = read_geojson(fc_json).map_err(js)?;
    Ok(write_geojson(&fc_make_valid(&fc).map_err(js)?))
}

fn repaired_json(
    collection: &FeatureCollection,
    changes: &impl serde::Serialize,
) -> Result<String, JsError> {
    let changes = serde_json::to_string(changes).map_err(js)?;
    let collection = write_geojson(collection);
    Ok(format!(
        r#"{{"collection":{collection},"changes":{changes}}}"#
    ))
}

#[wasm_bindgen(js_name = "fcRepairLines")]
pub fn wasm_fc_repair_lines(
    fc_json: &str,
    snap_distance: f64,
    cut_crossings: bool,
    shortest_loose_end: f64,
) -> Result<String, JsError> {
    let fc = read_geojson(fc_json).map_err(js)?;
    let settings = LineRepair {
        snap_distance,
        cut_crossings,
        shortest_loose_end,
    };
    let repaired = fc_repair_lines(&fc, &settings).map_err(js)?;
    repaired_json(&repaired.collection, &repaired.changes)
}

#[wasm_bindgen(js_name = "fcRepairAreas")]
pub fn wasm_fc_repair_areas(
    fc_json: &str,
    snap_distance: f64,
    largest_hole: f64,
) -> Result<String, JsError> {
    let fc = read_geojson(fc_json).map_err(js)?;
    let settings = AreaRepair {
        snap_distance,
        largest_hole,
    };
    let repaired = fc_repair_areas(&fc, &settings).map_err(js)?;
    repaired_json(&repaired.collection, &repaired.changes)
}

// --- sketch tools, one feature per collection ---

fn single_feature(fc_json: &str) -> Result<Feature, String> {
    let features = read_geojson(fc_json).map_err(|e| e.to_string())?.features;
    let [feature] = <[Feature; 1]>::try_from(features)
        .map_err(|features| format!("expected one feature, got {}", features.len()))?;
    Ok(feature)
}

fn geometry_of(feature: &Feature) -> Result<&FeatureGeometry, String> {
    feature
        .geometry
        .as_ref()
        .ok_or_else(|| "the feature has no geometry".into())
}

fn line_of(feature: &Feature) -> Result<&LineString, String> {
    match geometry_of(feature)? {
        FeatureGeometry::LineString(line) => Ok(line),
        _ => Err("expected a LineString feature".into()),
    }
}

fn write_with_geometry(feature: Feature, geometry: FeatureGeometry) -> String {
    write_geojson(&FeatureCollection {
        features: vec![Feature {
            geometry: Some(geometry),
            ..feature
        }],
    })
}

#[wasm_bindgen(js_name = "reshapeFeature")]
pub fn wasm_reshape_feature(
    target_json: &str,
    sketch_json: &str,
    touch_tolerance: f64,
) -> Result<String, JsError> {
    let target = single_feature(target_json).map_err(js)?;
    let sketch_feature = single_feature(sketch_json).map_err(js)?;
    let sketch = line_of(&sketch_feature).map_err(js)?;
    let reshaped = match geometry_of(&target).map_err(js)? {
        FeatureGeometry::LineString(line) => {
            FeatureGeometry::LineString(reshape_line(line, sketch, touch_tolerance).map_err(js)?)
        }
        FeatureGeometry::Polygon(polygon) => {
            FeatureGeometry::Polygon(reshape_polygon(polygon, sketch, touch_tolerance).map_err(js)?)
        }
        _ => return Err(js("reshape needs a LineString or a Polygon feature")),
    };
    Ok(write_with_geometry(target, reshaped))
}

#[wasm_bindgen(js_name = "orthogonalizeFeature")]
pub fn wasm_orthogonalize_feature(
    fc_json: &str,
    angle_threshold_degrees: f64,
) -> Result<String, JsError> {
    let feature = single_feature(fc_json).map_err(js)?;
    let squared = match geometry_of(&feature).map_err(js)? {
        FeatureGeometry::LineString(line) => FeatureGeometry::LineString(
            orthogonalize_line(line, angle_threshold_degrees).map_err(js)?,
        ),
        FeatureGeometry::Polygon(polygon) => FeatureGeometry::Polygon(
            orthogonalize_polygon(polygon, angle_threshold_degrees).map_err(js)?,
        ),
        _ => return Err(js("orthogonalize needs a LineString or a Polygon feature")),
    };
    Ok(write_with_geometry(feature, squared))
}

#[wasm_bindgen(js_name = "pointsAlongFeature")]
pub fn wasm_points_along_feature(fc_json: &str, interval: f64) -> Result<String, JsError> {
    let feature = single_feature(fc_json).map_err(js)?;
    let features = points_along_feature(&feature, interval).map_err(js)?;
    Ok(write_geojson(&FeatureCollection { features }))
}

#[wasm_bindgen(js_name = "splitFeatureByLength")]
pub fn wasm_split_feature_by_length(fc_json: &str, length: f64) -> Result<String, JsError> {
    let feature = single_feature(fc_json).map_err(js)?;
    let features = split_feature_by_length(&feature, length).map_err(js)?;
    Ok(write_geojson(&FeatureCollection { features }))
}

#[wasm_bindgen(js_name = "skeletonOfFeature")]
pub fn wasm_skeleton_of_feature(fc_json: &str) -> Result<String, JsError> {
    let area = single_feature(fc_json).map_err(js)?;
    let features = skeleton_of_feature(&area).map_err(js)?;
    Ok(write_geojson(&FeatureCollection { features }))
}

#[wasm_bindgen(js_name = "parallelFeature")]
pub fn wasm_parallel_feature(fc_json: &str, offset: f64) -> Result<String, JsError> {
    let feature = single_feature(fc_json).map_err(js)?;
    let parallel = parallel_feature(&feature, offset).map_err(js)?;
    Ok(write_geojson(&FeatureCollection {
        features: parallel.into_iter().collect(),
    }))
}

#[wasm_bindgen(js_name = "extendLine")]
pub fn wasm_extend_line(
    line_json: &str,
    end: &str,
    target_json: &str,
    touch_tolerance: f64,
) -> Result<String, JsError> {
    let feature = single_feature(line_json).map_err(js)?;
    let target = single_feature(target_json).map_err(js)?;
    let extended = extend_line(
        line_of(&feature).map_err(js)?,
        line_end(end).map_err(js)?,
        geometry_of(&target).map_err(js)?,
        touch_tolerance,
    )
    .map_err(js)?;
    Ok(write_with_geometry(
        feature,
        FeatureGeometry::LineString(extended),
    ))
}

#[wasm_bindgen(js_name = "trimLine")]
pub fn wasm_trim_line(
    line_json: &str,
    end: &str,
    target_json: &str,
    touch_tolerance: f64,
) -> Result<String, JsError> {
    let feature = single_feature(line_json).map_err(js)?;
    let target = single_feature(target_json).map_err(js)?;
    let trimmed = trim_line(
        line_of(&feature).map_err(js)?,
        line_end(end).map_err(js)?,
        geometry_of(&target).map_err(js)?,
        touch_tolerance,
    )
    .map_err(js)?;
    Ok(write_with_geometry(
        feature,
        FeatureGeometry::LineString(trimmed),
    ))
}

#[wasm_bindgen]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapPartKind {
    Points,
    Line,
    Ring,
}

fn snap_part_kind(code: u32) -> Result<SnapPartKind, String> {
    [SnapPartKind::Points, SnapPartKind::Line, SnapPartKind::Ring]
        .into_iter()
        .find(|kind| *kind as u32 == code)
        .ok_or_else(|| format!("unknown snap part kind {code}"))
}

fn snap_geometries(coordinates: &[f64], parts: &[u32]) -> Result<Vec<FeatureGeometry>, String> {
    if let Some(index) = coordinates.iter().position(|value| !value.is_finite()) {
        return Err(format!("vertex {} is not finite", index / 2));
    }
    let (mut vertices, odd_coordinate) = coordinates.as_chunks::<2>();
    let (parts, incomplete_part) = parts.as_chunks::<3>();
    if !odd_coordinate.is_empty() || !incomplete_part.is_empty() {
        return Err("expected x, y pairs and feature, kind, vertex count triples".into());
    }

    let mut members_by_feature: Vec<Vec<FeatureGeometry>> = Vec::new();
    for &[feature, kind, vertex_count] in parts {
        let (part_vertices, rest) = vertices
            .split_at_checked(vertex_count as usize)
            .ok_or("the parts have more vertices than the coordinates")?;
        vertices = rest;
        let coords = part_vertices.iter().map(|&[x, y]| Coord { x, y });
        let member = match snap_part_kind(kind)? {
            SnapPartKind::Points => {
                FeatureGeometry::MultiPoint(MultiPoint::new(coords.map(Point).collect()))
            }
            SnapPartKind::Line => FeatureGeometry::LineString(LineString::new(coords.collect())),
            SnapPartKind::Ring => {
                FeatureGeometry::Polygon(Polygon::new(Ring::new(coords.collect()), vec![]))
            }
        };
        let feature = feature as usize;
        if members_by_feature.len() <= feature {
            members_by_feature.resize_with(feature + 1, Vec::new);
        }
        members_by_feature[feature].push(member);
    }
    if !vertices.is_empty() {
        return Err("the coordinates have more vertices than the parts".into());
    }
    Ok(members_by_feature
        .into_iter()
        .map(FeatureGeometry::GeometryCollection)
        .collect())
}

#[wasm_bindgen(js_name = "SnapIndex")]
pub struct WasmSnapIndex(SnapIndex);

#[wasm_bindgen(js_class = "SnapIndex")]
impl WasmSnapIndex {
    #[wasm_bindgen(constructor)]
    pub fn new(
        coordinates: &[f64],
        parts: &[u32],
        kinds_json: &str,
    ) -> Result<WasmSnapIndex, JsError> {
        let kinds: SnapKinds = serde_json::from_str(kinds_json).map_err(js)?;
        let geometries = snap_geometries(coordinates, parts).map_err(js)?;
        Ok(WasmSnapIndex(SnapIndex::new(&geometries, kinds)))
    }

    pub fn snap(
        &self,
        x: f64,
        y: f64,
        tolerance: f64,
        extra_lines_json: &str,
    ) -> Result<Option<String>, JsError> {
        let extra_lines: Vec<Vec<[f64; 2]>> = serde_json::from_str(extra_lines_json).map_err(js)?;
        let extra_lines: Vec<LineString> = extra_lines
            .into_iter()
            .map(|line| LineString::new(line.into_iter().map(|[x, y]| Coord { x, y }).collect()))
            .collect();
        let snapped = self.0.snap(Coord { x, y }, tolerance, &extra_lines);
        Ok(snapped.map(|snapped| {
            serde_json::json!({
                "x": snapped.point.x,
                "y": snapped.point.y,
                "kind": snapped.kind,
                "target": snapped.target,
                "other_target": snapped.other_target,
            })
            .to_string()
        }))
    }
}

// Native tests (not wasm_bindgen_test, since those require wasm32 target)
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_coords_to_points() {
        let coords = vec![JsCoord { x: 1.0, y: 2.0 }, JsCoord { x: 3.0, y: 4.0 }];
        let points = coords_to_points(&coords);
        assert_eq!(points.len(), 2);
        assert_eq!(points[0].x, 1.0);
        assert_eq!(points[1].y, 4.0);
    }

    #[test]
    fn test_points_to_js() {
        let points = vec![Coord { x: 5.0, y: 6.0 }];
        let js = points_to_js(&points);
        assert_eq!(js.len(), 1);
        assert_eq!(js[0].x, 5.0);
        assert_eq!(js[0].y, 6.0);
    }

    #[test]
    fn test_js_polygon_roundtrip() {
        let jp = JsPolygon {
            exterior: vec![
                JsCoord { x: 0.0, y: 0.0 },
                JsCoord { x: 9.0, y: 0.0 },
                JsCoord { x: 9.0, y: 9.0 },
                JsCoord { x: 0.0, y: 9.0 },
                JsCoord { x: 0.0, y: 0.0 },
            ],
            holes: vec![vec![
                JsCoord { x: 1.0, y: 1.0 },
                JsCoord { x: 2.0, y: 1.0 },
                JsCoord { x: 2.0, y: 2.0 },
                JsCoord { x: 1.0, y: 1.0 },
            ]],
        };
        let polygon = js_to_polygon(&jp);
        let restored = polygon_to_js(&polygon);
        assert_eq!(restored.exterior.len(), 5);
        assert_eq!(restored.holes.len(), 1);
        assert_eq!(restored.holes[0][1].x, 2.0);
    }

    #[test]
    fn test_point_in_polygon_logic() {
        let polygon = Polygon::new(
            Ring::new(vec![
                Coord { x: 0.0, y: 0.0 },
                Coord { x: 10.0, y: 0.0 },
                Coord { x: 10.0, y: 10.0 },
                Coord { x: 0.0, y: 10.0 },
                Coord { x: 0.0, y: 0.0 },
            ]),
            vec![],
        );
        let inside = Coord { x: 5.0, y: 5.0 };
        let outside = Coord { x: 15.0, y: 5.0 };
        assert!(contains(&polygon, &inside));
        assert!(!contains(&polygon, &outside));
    }

    #[test]
    fn test_multipolygon_to_js() {
        let square = Polygon::from_coords(&[
            Coord { x: 0.0, y: 0.0 },
            Coord { x: 1.0, y: 0.0 },
            Coord { x: 1.0, y: 1.0 },
            Coord { x: 0.0, y: 1.0 },
        ]);
        let js = multipolygon_to_js(&MultiPolygon::new(vec![square.clone(), square]));
        assert_eq!(js.len(), 2);
        assert_eq!(js[0].exterior.len(), 4);
    }

    // only the happy path: building a JsError needs the wasm target
    #[test]
    fn test_fc_binding_round_trips_geojson_strings() {
        let json = r#"{"type":"FeatureCollection","features":[
            {"type":"Feature","properties":{"zone":"a"},
             "geometry":{"type":"Polygon","coordinates":[[[0,0],[4,0],[4,4],[0,4],[0,0]]]}}]}"#;
        let out = wasm_fc_centroid(json).unwrap();
        assert!(out.contains("\"Point\""), "{out}");
        assert!(out.contains("[2.0,2.0]"), "{out}");
        assert!(out.contains("\"zone\":\"a\""), "{out}");

        let report = wasm_fc_validate(json).unwrap();
        assert_eq!(report, r#"{"valid":true,"invalid":[]}"#);
    }

    #[test]
    fn test_enum_names_parse() {
        assert_eq!(overlay_kind("clip").unwrap(), OverlayKind::Clip);
        assert_eq!(join_predicate("nearest").unwrap(), JoinPredicate::Nearest);
        assert_eq!(grid_kind("hex").unwrap(), GridKind::Hex);
    }

    #[test]
    fn test_unknown_enum_names_say_what_was_expected() {
        let err = overlay_kind("Union").unwrap_err();
        assert!(err.contains("\"Union\""), "{err}");
        assert!(err.contains("intersection"), "{err}");
        assert!(join_predicate("touches").is_err());
        assert!(
            grid_kind("triangle").unwrap_err().contains("square"),
            "{err}"
        );
    }

    fn feature_json(geometry_type: &str, coordinates: &str) -> String {
        format!(
            r#"{{"type":"FeatureCollection","features":[{{"type":"Feature","id":7,
                "properties":{{"zone":"a"}},
                "geometry":{{"type":"{geometry_type}","coordinates":{coordinates}}}}}]}}"#
        )
    }

    fn assert_edited(output: &str, expected: &[[f64; 2]]) {
        let output: serde_json::Value = serde_json::from_str(output).unwrap();
        let feature = &output["features"][0];
        assert_eq!(feature["id"], 7);
        assert_eq!(feature["properties"]["zone"], "a");
        let coordinates = &feature["geometry"]["coordinates"];
        let coordinates = match feature["geometry"]["type"].as_str() {
            Some("Polygon") => &coordinates[0],
            _ => coordinates,
        };
        let actual: Vec<[f64; 2]> = serde_json::from_value(coordinates.clone()).unwrap();
        assert_eq!(actual.len(), expected.len(), "{actual:?}");
        for (a, b) in actual.iter().zip(expected) {
            let is_close = (a[0] - b[0]).abs() < 1e-12 && (a[1] - b[1]).abs() < 1e-12;
            assert!(is_close, "{actual:?}");
        }
    }

    #[test]
    fn sketch_tools_edit_the_geometry_and_keep_the_feature() {
        let square = feature_json("Polygon", "[[[0,0],[10,0],[10,10],[0,10],[0,0]]]");
        let line = feature_json("LineString", "[[0,0],[10,0]]");

        let corner_cut = feature_json("LineString", "[[-1,8],[2,8],[2,11]]");
        assert_edited(
            &wasm_reshape_feature(&square, &corner_cut, 0.0).unwrap(),
            &[
                [0.0, 0.0],
                [10.0, 0.0],
                [10.0, 10.0],
                [2.0, 10.0],
                [2.0, 8.0],
                [0.0, 8.0],
                [0.0, 0.0],
            ],
        );
        let bump = feature_json("LineString", "[[2,0.005],[2,3],[6,3],[6,-1]]");
        assert_edited(
            &wasm_reshape_feature(&line, &bump, 0.01).unwrap(),
            &[
                [0.0, 0.0],
                [2.0, 0.0],
                [2.0, 3.0],
                [6.0, 3.0],
                [6.0, 0.0],
                [10.0, 0.0],
            ],
        );

        let bent = feature_json("LineString", "[[0,0],[5,0.2],[10,0]]");
        assert_edited(
            &wasm_orthogonalize_feature(&bent, 15.0).unwrap(),
            &[[0.0, 0.0], [5.0, 0.0], [10.0, 0.0]],
        );
        let bent = feature_json("Polygon", "[[[0,0],[5,0.3],[10,0],[10,9],[0,9],[0,0]]]");
        assert_edited(
            &wasm_orthogonalize_feature(&bent, 15.0).unwrap(),
            &[
                [0.0, 0.1],
                [5.0, 0.1],
                [10.0, 0.1],
                [10.0, 9.0],
                [0.0, 9.0],
                [0.0, 0.1],
            ],
        );

        let at_twelve = feature_json("LineString", "[[12,-5],[12,5]]");
        assert_edited(
            &wasm_extend_line(&line, "end", &at_twelve, 0.01).unwrap(),
            &[[0.0, 0.0], [12.0, 0.0]],
        );
        let at_seven = feature_json("LineString", "[[7,-5],[7,5]]");
        let near_and_far = feature_json(
            "MultiLineString",
            "[[[10.005,-5],[10.005,5]],[[12,-5],[12,5]]]",
        );
        assert_edited(
            &wasm_extend_line(&line, "end", &near_and_far, 0.01).unwrap(),
            &[[0.0, 0.0], [12.0, 0.0]],
        );
        let near_and_middle =
            feature_json("MultiLineString", "[[[9.995,-5],[9.995,5]],[[4,-5],[4,5]]]");
        assert_edited(
            &wasm_trim_line(&line, "end", &near_and_middle, 0.01).unwrap(),
            &[[0.0, 0.0], [4.0, 0.0]],
        );
        assert_edited(
            &wasm_trim_line(&line, "start", &at_seven, 0.01).unwrap(),
            &[[7.0, 0.0], [10.0, 0.0]],
        );
    }

    #[test]
    fn snap_index_returns_the_hit_as_json() {
        let line = SnapPartKind::Line as u32;
        let ring = SnapPartKind::Ring as u32;
        let points = SnapPartKind::Points as u32;
        let coordinates = [
            [0.0, 0.0, 10.0, 0.0].as_slice(),
            &[5.0, -5.0, 5.0, 5.0],
            &[20.0, 0.0, 24.0, 0.0, 24.0, 4.0, 20.0, 0.0],
            &[40.0, 0.0],
        ]
        .concat();
        let parts = [[0, line, 2], [2, line, 2], [3, ring, 4], [3, points, 1]].concat();
        let kinds = r#"{"endpoint":true,"vertex":true,"intersection":true,"edge":true}"#;
        let index = WasmSnapIndex::new(&coordinates, &parts, kinds).unwrap();
        let snap = |x: f64, y: f64, extra_lines: &str| {
            index
                .snap(x, y, 1.0, extra_lines)
                .unwrap()
                .map(|hit| serde_json::from_str::<serde_json::Value>(&hit).unwrap())
        };
        assert_eq!(
            snap(5.3, 0.2, "[]"),
            Some(serde_json::json!({
                "x": 5.0, "y": 0.0, "kind": "intersection",
                "target": {"feature": 0}, "other_target": {"feature": 2},
            }))
        );
        assert_eq!(
            snap(2.2, 2.9, "[[[2,3],[8,3]]]"),
            Some(serde_json::json!({
                "x": 2.0, "y": 3.0, "kind": "vertex",
                "target": {"extra_line": 0}, "other_target": null,
            }))
        );
        for (x, y) in [(20.0, 0.0), (40.0, 0.0)] {
            assert_eq!(
                snap(x + 0.1, y, "[]"),
                Some(serde_json::json!({
                    "x": x, "y": y, "kind": "vertex",
                    "target": {"feature": 3}, "other_target": null,
                }))
            );
        }
        assert_eq!(snap(30.0, 30.0, "[]"), None);
    }

    #[test]
    fn snap_geometries_rejects_parts_that_do_not_fit_the_coordinates() {
        let line = SnapPartKind::Line as u32;
        let error =
            |coordinates: &[f64], parts: &[u32]| snap_geometries(coordinates, parts).unwrap_err();
        assert!(error(&[0.0, 0.0], &[0, line, 2]).contains("parts have more"));
        assert!(error(&[0.0, 0.0, 1.0, 1.0], &[0, line, 1]).contains("coordinates have more"));
        assert!(error(&[0.0, 0.0, 1.0], &[0, line, 1]).contains("expected x, y pairs"));
        assert!(error(&[0.0, 0.0], &[0, 9, 1]).contains("kind 9"));
        assert!(error(&[0.0, 0.0, f64::NAN, 1.0], &[0, line, 2]).contains("vertex 1"));
    }

    #[test]
    fn line_end_parses_start_and_end() {
        assert_eq!(line_end("start").unwrap(), LineEnd::Start);
        assert_eq!(line_end("end").unwrap(), LineEnd::End);
        let error = line_end("middle").unwrap_err();
        assert!(error.ends_with("expected start or end"), "{error}");
    }

    #[test]
    fn single_feature_rejects_other_counts() {
        let none = r#"{"type":"FeatureCollection","features":[]}"#;
        assert!(single_feature(none).unwrap_err().contains("got 0"));
    }
}
