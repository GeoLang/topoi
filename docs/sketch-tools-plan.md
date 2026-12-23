# Sketch tools in topoi

A checked box is built and tested, an unchecked one is not. The plan adds
reshape, orthogonalize, extend and trim, and snapping to `topoi-core`, binds
them in `topoi-wasm`, and wires them into ViewTopia's Advanced Sketching
plugin (`viewtopia/src/plugins/sketching/index.tsx`), where the four tools
were shown disabled. The core functions take
plain topoi geometry types in a planar frame, so Ptolemy and the TerraVista
SDK can call them later with no ViewTopia code.

## Operations

### Reshape

In ArcGIS Pro a reshaped line "takes the shape of the sketch between the
first and last place it crosses or touches the feature", and by default
the sketch must meet it in two or more places
([reshape a feature](https://doc.esri.com/en/arcgis-pro/latest/help/editing/reshape-a-feature.html)).
In QGIS the reshape "replaces the line part from the first to the last
intersection", a polygon boundary must be crossed at least twice, and a
sketch crossing several rings is not allowed
([reshape features](https://docs.qgis.org/3.40/en/docs/user_manual/working_with_vector/editing_geometry_attributes.html#reshape-features)).
For a ring, the result of `QgsGeos::reshapeLine` in
`src/core/geometry/qgsgeos.cpp` is built from the longer of the two
candidate ring arcs, and in `reshapePolygon` holes outside the new shell
are dropped. In ArcGIS the polygon with the greatest perimeter is kept
unless "Choose result on finish" is set. Both rules give the same ring,
since the two candidates share the sketch part.

topoi's reshape follows those rules:

- Inputs: the target, a `LineString` or a `Polygon`, the sketch
  `LineString`, and `touch_tolerance` in planar units.
- Crossings are the points where a sketch segment meets a target segment.
  A sketch end within `touch_tolerance` of the target counts as a touch at
  its closest point on the target.
- P is the first crossing along the sketch and Q the last. The sketch part
  S runs from P to Q.
- Line: the result is the target from its start to the earlier of P and Q,
  then S, then the target from the later one to its end. S is reversed
  when P lies after Q along the target, so the result runs in the target's
  direction.
- Polygon: P and Q split the crossed ring into two arcs. Each arc closed by
  S is a candidate ring. The candidate with the longer perimeter becomes
  the ring, with the original winding. On equal perimeters the larger area
  wins. Holes outside a reshaped shell are dropped. A hole can only be fully
  inside or fully outside, since neither S nor the old arc crosses it.
- Errors: fewer than two crossings, crossings on more than one ring of a
  polygon, a crossing between P and Q that lies on the arc in the result,
  and a result that `validate` reports as invalid.

Single-crossing reshape, which ArcGIS has as an option and QGIS runs when
the sketch starts at a line end, is left out.

### Orthogonalize

JOSM's Orthogonalize Shape moves nodes so "all angles will be 90 or 180
degrees", and side lengths change
([help page](https://josm.openstreetmap.de/wiki/Help/Action/OrthogonalizeShape)).
In `OrthogonalizeAction.java` each turn between two segments is
classified as 0, +90, -90 or 180 degrees within `TOLERANCE1`, 45 degrees,
and any other turn ends the action with "Please select ways with angles
of approximately 90 or 180 degrees." The way is then rotated by its
heading, each run of horizontal segments is set to its mean y and each
run of vertical segments to its mean x, and the way is rotated back. QGIS's Orthogonalize algorithm
([vector geometry](https://docs.qgis.org/3.40/en/docs/user_manual/processing_algs/qgis/vectorgeometry.html#orthogonalize))
has a maximum angle tolerance of 15 degrees by default and runs up to
1000 iterations, as `QgsGeometry::orthogonalize(tolerance = 1e-8,
maxIterations = 1000, angleThreshold = 15.0)`. Its result is approximate,
and vertices outside the tolerance are left unmoved.

topoi uses JOSM's method, which gives exact right angles, with QGIS's
15 degree default:

- Inputs: a `LineString` or a `Polygon`, and `angle_threshold_degrees`,
  above 0 and at most 45.
- Each turn is classified as straight (within the threshold of 0 degrees)
  or square (within the threshold of plus or minus 90). Segment i gets a
  direction of 0 to 3 quarter turns from segment 0.
- The heading is the angle of the sum of each segment vector rotated back
  by its quarter turns. All vertices rotate about the pivot by minus the
  heading, runs of horizontal segments get their mean y, runs of vertical
  segments their mean x, and the vertices rotate back. The pivot is the
  line's first vertex or the outer ring's centroid from
  `centroid::ring_centroid`, made `pub(crate)`.
- A near-straight vertex sits inside a run, so it ends exactly on the
  straight line through its neighbours. It stays in the output, and the
  vertex count is unchanged.
- The two ends of an open line stay where they are. A run holding an end
  takes that end's rotated coordinate in place of its mean, as JOSM's
  heading nodes override the mean. When both ends lie on one run, the
  heading is the direction from the first end to the last, rotated back by
  that run's quarter turns, so the run passes through both. The end
  vertices are copied from the input, so they match it bit for bit.
- Holes take the outer ring's heading. A hole's segment 0 gets the quarter
  turns of its angle to that heading, and that angle must be within the
  threshold of a multiple of 90 degrees. Every ring rotates about the outer
  ring's centroid.
- Errors: a turn outside the threshold of 0 and of 90 degrees, reported with
  its vertex index and angle, a turn within the threshold of 180 degrees,
  a ring whose quarter turns do not add up to a whole turn, a hole whose
  first segment is not within the threshold of the outer heading, and a
  line or ring with a zero-length segment.

### Extend and trim

ArcGIS Pro "extends or trims polyline features to an existing feature
boundary", and trimming a selected feature "automatically trims the shorter
segment"
([extend or trim](https://doc.esri.com/en/arcgis-pro/latest/help/editing/extend-or-trim-polyline-features.html)).
The Extend Line tool "extends line segments to the first intersecting
feature", and a segment with no intersecting feature is not extended
([extend line](https://doc.esri.com/en/arcgis-pro/latest/tool-reference/editing/extend-line.html)).
QGIS's Trim/Extend Feature takes a limit segment first, trim "removes parts
of the line segment or polygon boundary, beyond the cutting line", and the
target may be a polygon boundary
([trim/extend](https://docs.qgis.org/3.40/en/docs/user_manual/working_with_vector/editing_geometry_attributes.html#trim-extend-feature)).

The plugin has no click to point at a line end, so the end is an explicit
input:

- Inputs: the line to edit, a `LineString`, `end`, `LineEnd::Start` or
  `LineEnd::End`, and the target, a `FeatureGeometry` with linework: a line,
  a multiline, polygon rings or a collection of these. `touch_tolerance`, in
  planar units, decides whether the chosen end already lies on the target. A
  value below 1e-12 of the largest coordinate counts as that distance.
- Extend: a ray starts at the chosen end vertex, along the end segment.
  The nearest hit more than `touch_tolerance` beyond the end vertex replaces
  that vertex.
  The end segment gets longer and the vertex count is unchanged.
- Trim: the crossing of the line and the target nearest the chosen end,
  measured along the line, is the cut point. The part between the end and
  the cut point is removed. A crossing within `touch_tolerance` of the end
  vertex, measured along the line, is skipped,
  so a line that already ends on the target is cut at the next crossing.
- Errors: a line with fewer than two vertices, a zero-length end segment,
  a target with no segments, a negative `touch_tolerance`, no hit for extend,
  no crossing for trim, and a trim whose only crossing is at the other end.

There is no maximum extend length and no extending to other extensions.

### Snap

ArcGIS Pro defines endpoint ("the nearest start point or endpoint of a
polyline"), vertex, edge and intersection ("two or more lines or edges")
snapping
([use snapping](https://doc.esri.com/en/arcgis-pro/latest/help/editing/enable-snapping.html)),
with a default tolerance of 10 pixels
([snapping settings](https://doc.esri.com/en/arcgis-pro/latest/help/editing/change-snapping-settings.html)).
Neither page has an order between agents. QGIS has the same types plus
intersections between snapping layers
([snapping on intersections](https://docs.qgis.org/3.40/en/docs/user_manual/working_with_vector/editing_geometry_attributes.html#enable-snapping-on-intersections)),
and in `QgsSnappingUtils::_replaceIfBetter` in
`src/core/qgssnappingutils.cpp` the order is line endpoint, then vertex
and intersection, then edge, with a comment that vertex matches beat edge
matches "even if they are closer". In `_findClosestSegmentIntersection`
the edges near the cursor are intersected at query time and the crossing
closest to the cursor is returned.

topoi's snap is a query on an index built once per candidate set:

- Index input: a list of `FeatureGeometry`, one per candidate feature, and
  the enabled kinds.
- Query input: the cursor `Coord`, `tolerance` in planar units, and a list
  of extra `LineString`s that change on every query. The caller converts
  its pixel tolerance at the current zoom. While drawing, the extra line is
  the pending sketch without its last vertex, since snapping to that vertex
  repeats it. While a vertex is dragged, the extra lines are the edited
  geometry's lines and rings cut open at the dragged vertex, without the
  two segments that touch it.
- Extra lines are searched with the index. Their vertices, ends included,
  are of kind vertex, their segments of kind edge, and their crossings with
  indexed segments and with each other are intersections.
- Kinds: endpoint is the first or last vertex of a line. Vertex is any
  other vertex, ring vertices and point features included. Intersection is
  a crossing of two indexed segments that do not share a vertex, computed
  from the segments within the tolerance box at query time. Edge is the
  closest point on a segment.
- Priority: endpoint, then vertex and intersection together, then edge.
  A higher kind within tolerance wins over a closer lower kind. Within one
  kind the closer candidate wins.
- Output: none when nothing is within `tolerance`, otherwise the snapped
  point, the kind, what was hit, either a candidate feature by index or an
  extra line by index, and for an intersection the second thing hit.

## topoi-core

topoi is planar: `Coord` has x and y, and `Coord::distance_to` is
Euclidean. Every new function works in the caller's units.

Existing code reused:

- `algorithms::segment_intersection` for intersection snapping and for the
  crossings that need only a point.
- `RTree::new` and `RTree::search` for the snap index, one tree over vertex
  envelopes and one over segment envelopes.
- the checks of `validity::validate` for the reshaped or orthogonalized polygon.
- `signed_ring_area` and `Ring::is_ccw` to restore the winding of a
  reshaped or orthogonalized ring.
- `predicates::open_coords`, made `pub(crate)`, for ring vertices without
  the closing repeat. `validity::open` is the same function and moves onto
  it in the same change.

New shared helpers in `algorithms.rs`:

- `pub(crate) fn line_crossing(p1, p2, p3, p4) -> Option<LineCrossing>`
  with `LineCrossing { point, along_first, along_second }`, the crossing of
  the two infinite lines with the parameter along each, and `None` when
  they are parallel under `segment_intersection`'s scaled test.
  `segment_intersection`'s non-collinear branch calls it. Reshape and trim
  keep crossings with both parameters in 0 to 1, and extend keeps
  `along_first > 1` with `along_second` in 0 to 1. `clipping::segment_param`
  and `clipping::line_intersection` compute the same values with an
  absolute 1e-12 parallel test. Moving them onto `line_crossing` changes
  clipping near parallel lines, so that is a separate change.
- `pub(crate) fn closest_point_on_segment(point, start, end) -> ClosestPoint`
  with `ClosestPoint { point, along, distance }`, for touches and edge
  snapping. It replaces the private `point_to_segment_distance`, which
  computes the same clamped fraction, and `simplify` reads its
  `distance`.
- `pub(crate) fn segments_of(geometry: &FeatureGeometry) -> Vec<[Coord; 2]>`
  in `features.rs` beside `collect_coords`, which walks the same variants,
  for the extend and trim target and the snap index.

New modules, each with a `#[cfg(test)] mod tests`, exported from `lib.rs`:

```rust
// src/reshape.rs
pub fn reshape_line(line: &LineString, sketch: &LineString, touch_tolerance: f64) -> Result<LineString, Error>;
pub fn reshape_polygon(polygon: &Polygon, sketch: &LineString, touch_tolerance: f64) -> Result<Polygon, Error>;

// src/orthogonalize.rs
pub fn orthogonalize_line(line: &LineString, angle_threshold_degrees: f64) -> Result<LineString, Error>;
pub fn orthogonalize_polygon(polygon: &Polygon, angle_threshold_degrees: f64) -> Result<Polygon, Error>;

// src/extend_trim.rs
pub enum LineEnd { Start, End }
pub fn extend_line(line: &LineString, end: LineEnd, target: &FeatureGeometry, touch_tolerance: f64) -> Result<LineString, Error>;
pub fn trim_line(line: &LineString, end: LineEnd, target: &FeatureGeometry, touch_tolerance: f64) -> Result<LineString, Error>;

// src/snap.rs
#[derive(Deserialize)]
pub struct SnapKinds { pub endpoint: bool, pub vertex: bool, pub intersection: bool, pub edge: bool }
pub enum SnapKind { Endpoint, Vertex, Intersection, Edge }
pub enum SnapTarget { Feature(usize), ExtraLine(usize) }
pub struct SnappedPoint { pub point: Coord, pub kind: SnapKind, pub target: SnapTarget, pub other_target: Option<SnapTarget> }
pub struct SnapIndex { /* vertices, segments, two RTrees, kinds */ }
impl SnapIndex {
    pub fn new(geometries: &[FeatureGeometry], kinds: SnapKinds) -> Self;
    pub fn snap(&self, cursor: Coord, tolerance: f64, extra_lines: &[LineString]) -> Option<SnappedPoint>;
}
```

Bad input is `Error::InvalidGeometry`. A sketch or target that does not
meet the geometry is `Error::TopologyError`. Messages name the count or
the vertex, for example "the sketch crosses the boundary once, reshape
needs two crossings".

## topoi-wasm

The bindings follow the `fc*` style in `crates/topoi-wasm/src/lib.rs`:
GeoJSON FeatureCollection strings in and out, read with `read_geojson`,
written with `write_geojson`, and errors through `js`. Each input
collection holds exactly one feature, checked by a `single_feature` helper,
and the output feature is the input feature with its geometry replaced, so
its id and properties stay. `end` is parsed by a `line_end` function next
to `overlay_kind`, with the same error text shape.

```rust
#[wasm_bindgen(js_name = "reshapeFeature")]
pub fn wasm_reshape_feature(target_json: &str, sketch_json: &str, touch_tolerance: f64) -> Result<String, JsError>;
#[wasm_bindgen(js_name = "orthogonalizeFeature")]
pub fn wasm_orthogonalize_feature(fc_json: &str, angle_threshold_degrees: f64) -> Result<String, JsError>;
#[wasm_bindgen(js_name = "extendLine")]
pub fn wasm_extend_line(line_json: &str, end: &str, target_json: &str, touch_tolerance: f64) -> Result<String, JsError>;
#[wasm_bindgen(js_name = "trimLine")]
pub fn wasm_trim_line(line_json: &str, end: &str, target_json: &str, touch_tolerance: f64) -> Result<String, JsError>;

#[wasm_bindgen]
pub enum SnapPartKind { Points, Line, Ring }
#[wasm_bindgen(js_name = "SnapIndex")]
pub struct WasmSnapIndex(SnapIndex);
#[wasm_bindgen(js_class = "SnapIndex")]
impl WasmSnapIndex {
    #[wasm_bindgen(constructor)]
    pub fn new(coordinates: &[f64], parts: &[u32], kinds_json: &str) -> Result<WasmSnapIndex, JsError>;
    pub fn snap(&self, x: f64, y: f64, tolerance: f64, extra_lines_json: &str) -> Result<Option<String>, JsError>;
}
```

`SnapIndex` is the first exported class in the crate. A free function
would read every candidate on each mouse move. `coordinates` is
`x, y, x, y, ...` for all candidates, and `parts` is a feature index, a
`SnapPartKind` and a vertex count for each line, ring or set of points, in
the order of the coordinates. `extra_lines_json` is a
JSON array of coordinate arrays, `[[[x, y], ...], ...]`, small enough to
parse on each query. `snap` returns
`{"x","y","kind","target","other_target"}` as a JSON string, with a target
written as `{"feature": i}` or `{"extra_line": i}`, so the native tests can
call it, as they call `wasm_fc_centroid`. The feature index in a target is
the one given in `parts`.
A replaced index must be released with `free()`, since the wasm memory of
a wasm-bindgen class is released only then.

## Coordinates

topoi has no CRS and computes in the plane. ViewTopia's
`src/toolbox/projection.ts` runs every topoi op in a local equirectangular
frame in meters from `frameFor`, centred on the inputs, with
`mPerDegLon = 111320 * cos(lat0)`. The four tools use that frame:

- Reshape runs in one frame over the target and the sketch. Arc lengths
  decide which ring wins, and in degrees east to west lengths are stretched
  by 1 / cos(latitude).
- Orthogonalize runs in the feature's own frame, through
  `eachInItsOwnFrame`. In degrees a right angle on the ground is a right
  angle only at the equator, and at 60 degrees north a square on the
  ground is twice as wide as it is tall in degrees. The frame has equal
  meters on both axes at `lat0`.
- Extend and trim run in one frame over the line and the target. A ray hit
  and the order of crossings along a line come out the same in degrees,
  and the frame keeps one code path with the other wrappers.
- Snap runs in a frame over the view extent, built with the index. The
  tolerance is a ground distance and has to mean the same east to west and
  north to south.

Ptolemy and TerraVista pass coordinates in a projected CRS of their own.

## ViewTopia

Wasm loading:

- `loadTopoi()` in `src/toolbox/topoi.ts` initializes the module once from
  `new URL('./wasm/topoi_wasm_bg.wasm', import.meta.url)`. `worker.ts`
  calls it in place of its own `ready ??= init(...)`, and the main thread
  calls it for the sketch tools and snapping. Single-feature edits run on
  the main thread. The toolbox worker can be busy with a whole-layer buffer.
- The vendored files in `src/toolbox/wasm/` are rebuilt as its `README.md`
  describes, with the topoi commit updated there.

Wrappers in `src/toolbox/topoi.ts`, beside `topoiBuffer`:

```ts
export type LineEnd = 'start' | 'end';
export function topoiReshape(target: Fc, sketch: Fc, touchTolerance: number): Fc;
export function topoiOrthogonalize(fc: Fc, angleThresholdDegrees: number): Fc;
export function topoiExtendLine(line: Fc, end: LineEnd, target: Fc): Fc;
export function topoiTrimLine(line: Fc, end: LineEnd, target: Fc): Fc;
```

Changes in `src/plugins/sketching/index.tsx`:

- `UNIMPLEMENTED`, the `unimplemented` check, its gray `Alert` and the
  "Not implemented" button state are deleted. The header comment and the
  plugin `description` list all ten tools.
- Reshape, orthogonalize and extend/trim replace the edited drawn feature
  through `replaceFeature`, where the other tools add a `sketch-*` layer.
  A polygon result goes back as its outer ring without the closing vertex,
  since the store keeps rings open and `drawnFeatureGeometry` closes them.
  The result line gives the vertex counts and, for a polygon, the area
  change. An "Undo last edit" button calls `undoEdit` and is shown while
  `editUndo` is not empty.
- Reshape: a "Feature to reshape" picker over drawn lines and polygons and
  a "Reshape with line" picker over drawn lines. Apply calls `topoiReshape`
  with a touch tolerance of 0.01 m.
- Orthogonalize: a picker over drawn lines and polygons and an "Angle
  threshold (°)" `NumberInput`, default 15, from 1 to 45.
- Extend / Trim: a "Line to edit" picker, a "Target" picker over drawn lines
  and polygons, an Extend or Trim `SegmentedControl` and a Start or End
  `SegmentedControl`.
- Configure Snapping: a "Snap while drawing" switch, a "Tolerance (px)"
  `NumberInput` with default 10, and endpoint, vertex, intersection and
  edge checkboxes. Each change goes through one `saveSnapping(ctx,
  snapping)` that calls `ctx.settings.set('snapping', snapping)` and the
  draw store's `setSnapping`. The panel has no Apply button for this
  tool.
- `handleApply` awaits `loadTopoi()` for the topoi tools. A thrown error's
  message goes to the existing yellow error `Alert`, so the disabled-tool
  texts become the topoi error messages above.

Snapping in the draw tool:

- `src/store/draw.ts` gets `replaceFeature(id, coords)`, which pushes the
  feature's previous version onto `editUndo: DrawnFeature[]`, and
  `undoEdit()`, which pops the last entry and puts it back by id.
  `removeFeature` and `clearAll` drop the entries of the features they
  remove.
- `src/store/draw.ts` gets `snapping: { enabled, tolerancePx, kinds }` and
  `setSnapping`. The initial value is the `snapping` entry of the
  sketching plugin's settings in `localStorage`, and a missing entry gives
  the defaults. Plugin `onLoad` is declared in `sdk.ts` and never called,
  so the store reads the entry itself. The key format,
  `viewtopia-plugin-settings:${pluginId}`, moves from `PluginHost.tsx` and
  `PluginSettings.tsx` into one `pluginSettingsKey(pluginId)` that all
  three import.
- `vertexEdit` gets `opened`, the geometry as `startVertexEdit` received
  it.
- A new `src/hooks/drawSnap.ts` holds the index and the frame it was built
  in. `buildSnapIndex(candidates, view, kinds)` frees the old wasm
  `SnapIndex` and builds a new one. `snapLngLat(lng, lat, toleranceMeters)`
  projects the cursor, calls `snap`, and returns the snapped `[lng, lat]`
  and kind, or null.
- Candidates are the drawn features from `featuresToGeoJSON` and the
  features of `visibleLayers(layers)` that pass `drawnAtZoom` and whose
  bounding box meets the view extent. The index is rebuilt on map
  `moveend`, on a change of drawn features, agent layers or snap settings,
  and only while snapping is on and a draw mode is set or a vertex edit is
  open. While a vertex edit is open, candidate features whose geometry is
  structurally equal to `vertexEdit.opened` are left out, since the
  Dataset Editor's branch layer still draws the geometry as it was opened.
  Above `MAX_SNAP_CANDIDATE_VERTICES`, 100,000 to start with, no index is
  built, and the snap panel shows "Zoom in to snap".
- The tolerance in meters is the frame distance between the screen point
  of the cursor and the point `tolerancePx` to its right, through
  `map.unproject` in MapLibre and `cartToLngLat` in Cesium.
- `snapLngLat` takes the extra lines too. While drawing they are
  `pending` without its last point. During a drag they come from
  `draggedVertexSnapLines(geometry, path)` in `drawSnap.ts`, which cuts the
  edited geometry open at the vertex at `path`.
- `useDrawMapLibre` and `useDrawCesium` each add a mouse move handler that
  queries at most once per animation frame, through
  `requestAnimationFrame`, and draws one marker at the snapped point. A
  query is an R-tree search over the tolerance box, and only the build
  scales with the candidate count. Both hooks pass a `locate` function to
  `useToolClicksMapLibre` and `useToolClicksCesium`, which gives `onClick`
  the snapped coordinates.
- The vertex drag handlers in both hooks snap too. The drag preview in
  `onMouseMove` and the position passed to `moveVertex` on release are the
  snapped coordinates.

## Parts

- [x] `line_crossing`, `closest_point_on_segment`, `segments_of`, and
      `open_coords` shared with `validity.rs`.
- [x] `reshape_line` and `reshape_polygon`.
- [x] `orthogonalize_line` and `orthogonalize_polygon`.
- [x] `LineEnd`, `extend_line` and `trim_line`.
- [x] `SnapIndex`, `SnapKinds`, `SnapKind`, `SnapTarget` and
      `SnappedPoint`, with extra lines.
- [x] The five bindings in `topoi-wasm`, `single_feature` and `line_end`.
- [x] The README feature list and CHANGELOG entry in topoi.
- [x] The rebuilt wasm in `viewtopia/src/toolbox/wasm/`, `loadTopoi` and
      the four wrappers.
- [x] `replaceFeature`, `editUndo` and `undoEdit` in the draw store.
- [x] Reshape, orthogonalize and extend/trim in the sketching panel,
      replacing the drawn feature, with the undo button.
- [x] Snap settings in the draw store, persisted under
      `pluginSettingsKey('sketching')`, and the snap panel.
- [x] `drawSnap.ts`, `draggedVertexSnapLines`, and the MapLibre mouse move,
      marker, snapped click and snapped vertex drag.
- [x] The same in Cesium.
- [ ] `MAX_SNAP_CANDIDATE_VERTICES` set from the measurement in
      `sketching.spec.js`: the largest count, rounded down to 10,000, whose
      median of five index builds on the main thread stays under 50 ms on
      the runner of `playwright.panels.config.js`.

## Tests

topoi-core, in each module's tests, with exact coordinates unless noted:

- [x] `reshape_line` on (0,0)-(10,0) with the sketch (2,-1), (2,3), (6,3),
      (6,-1) gives (0,0), (2,0), (2,3), (6,3), (6,0), (10,0). The reversed
      sketch gives the same line. The sketch (2,-1), (2,3) crosses once and
      returns an error.
- [x] `reshape_line` with a sketch that starts 0.005 from the line, with
      `touch_tolerance` 0.01, counts that end as a touch.
- [x] `reshape_polygon` on the square (0,0), (10,0), (10,10), (0,10): the
      sketch (3,1), (3,-4), (7,-4), (7,1) gives area 116 and the ring
      (0,0), (3,0), (3,-4), (7,-4), (7,0), (10,0), (10,10), (0,10). The
      sketch (3,-1), (3,4), (7,4), (7,-1) gives area 84. The sketch
      (-1,8), (2,8), (2,11) cuts the corner to area 96. The winding of the
      input ring is kept in each.
- [x] `reshape_polygon` errors: the sketch (3,-1), (3,11), (7,11), (7,-1),
      whose part between the first and last crossing crosses the top edge,
      a sketch crossing the shell and a hole, and a sketch crossing once.
- [x] `reshape_polygon` on the square with a hole at (1,1)-(2,2) and the
      sketch (-1,3), (3,3), (3,-1) drops the hole.
- [x] `orthogonalize_polygon` on an axis-aligned rectangle returns it
      within 1e-12. On (0,0), (10,0.3), (10.2,10), (0.1,9.8) every corner
      is within 1e-9 of 90 degrees and no vertex moves more than 0.5.
- [x] `orthogonalize_polygon` on (0,0), (5,0.2), (10,0), (10,10), (0,10)
      keeps five vertices, with (5, y) on the line through its neighbours
      within 1e-9.
- [x] `orthogonalize_polygon` on the triangle (0,0), (10,0), (5,8) returns
      an error naming a vertex and its angle. A threshold of 0 or 50
      returns an error.
- [x] `orthogonalize_line` on (0,0), (10,0.3), (10.2,10) returns both ends
      bit for bit and a middle corner within 1e-9 of 90 degrees. On
      (0,0), (5,0.2), (10,0), one run holding both ends, it returns
      (0,0), (5,0), (10,0) within 1e-12.
- [x] `orthogonalize_polygon` on the square (0,0), (10,0), (10,10), (0,10)
      with a hole turned 5 degrees about (5,5) returns hole edges parallel
      or perpendicular to the outer edges within 1e-9. A hole turned 30
      degrees returns an error.
- [x] `extend_line` on (0,0)-(5,0) with the target (10,-5)-(10,5) and
      `LineEnd::End` gives (0,0), (10,0). With `LineEnd::Start` it returns
      an error. With a target crossing at x = 8 and x = 12 it stops at
      (8,0). With the polygon (8,-1), (12,-1), (12,1), (8,1) as target it
      stops at (8,0).
- [x] `trim_line` on (0,0)-(10,0) with the target (7,-5)-(7,5) gives
      (0,0), (7,0) for `End` and (7,0), (10,0) for `Start`. Targets at
      x = 3 and x = 7 cut `End` at 7. A target away from the line returns
      an error. A line ending on the target at (10,0) is cut at the next
      crossing.
- [x] `extend_line` and `trim_line` with an end 0.005 past and 0.005 short of
      the target and `touch_tolerance` 0.01 go to the next crossing.
- [x] `SnapIndex` over line A (0,0)-(10,0), line B (5,-5)-(5,5) and the
      square (20,0), (24,0), (24,4), (20,4): the cursor (5.3,0.2) with
      tolerance 1 snaps to the intersection (5,0) of features 0 and 1,
      though edge A at (5.3,0) is closer. With intersection off it snaps
      to the edge point (5.3,0) of feature 0. The cursor (0.4,0.3) snaps
      to the endpoint (0,0), though edge A is closer. The cursor (5,3)
      with tolerance 0.5 snaps to the edge point (5,3) of feature 1. The
      cursor (30,30) returns none.
- [x] `SnapIndex` with a line endpoint at 0.8 and a square vertex at 0.3
      from the cursor snaps to the endpoint.
- [x] `SnapIndex` over line A with the extra line (2,3), (8,3): the cursor
      (2.2,2.9) with tolerance 1 snaps to the vertex (2,3) of extra line 0.
      The cursor (4,0.4) with the extra line (4,-2), (4,2) snaps to the
      intersection (4,0) of feature 0 and extra line 0.

topoi-wasm, native tests in `lib.rs` on the happy path, since `JsError`
needs the wasm target:

- [x] `wasm_reshape_feature`, `wasm_orthogonalize_feature`,
      `wasm_extend_line` and `wasm_trim_line` on one-feature collections
      return the edited geometry with the input properties.
- [x] `WasmSnapIndex::new` and `snap` return the intersection JSON for the
      cursor (5.3,0.2) above with `extra_lines_json` `[]`, and the extra
      line vertex JSON for the cursor (2.2,2.9) above.
- [x] `line_end` parses "start" and "end", and its error for "middle"
      names both.

ViewTopia, vitest under `vitest.config.js`:

- [x] `tests/unit/toolbox-topoi.test.ts`, which runs the vendored wasm
      through `initSync`: reshape, extend and trim on lon/lat inputs near
      45 degrees north match the planar results above scaled by the frame.
      Orthogonalize of a skewed quadrilateral at 60 degrees north has right
      corners within 1e-6 degrees when measured in `frameFor` meters, and
      not in degrees.
- [x] `tests/unit/draw-snap.test.ts`, also with `initSync`: `snapLngLat`
      returns a polygon vertex exactly for a cursor 3 m away with a 5 m
      tolerance, prefers the intersection over a closer edge, returns null
      at 6 m with a 5 m tolerance, and snaps to a pending sketch vertex.
      `draggedVertexSnapLines` on the ring (0,0), (1,0), (1,1), (0,1), (0,0)
      at path `[0, 1]` returns the one line (1,1), (0,1), (0,0).
- [x] `tests/unit/draw-store.test.ts`: `replaceFeature` then `undoEdit`
      restores the old coordinates, two replacements undo in reverse
      order, and `removeFeature` drops the feature's undo entries. The
      initial `snapping` comes from `pluginSettingsKey('sketching')` in
      `localStorage`, and a missing entry gives the defaults.
- [x] `tests/unit/sketching-panel.test.tsx`, set up like
      `toolbox-panel.test.tsx` with the `topoi.ts` wrappers mocked: no tool
      shows "Not implemented", Apply passes the picked features to the
      wrapper and replaces the drawn feature with the result, Undo restores
      it, a thrown error's message appears in the panel, and a snap setting
      change is written to `ctx.settings`.

ViewTopia, Playwright under `playwright.panels.config.js`:

- [x] `tests/e2e/panels/sketching.spec.js`: draw a polygon and a line
      crossing it through clicks at `window.__viewtopiaMap.project`
      positions, reshape from the panel, and read the reshaped polygon
      back from the `draw-features` source. Enable snapping, start a line
      4 px from a polygon vertex, and read the vertex back from the same
      source. Draw a polygon whose last click is 4 px from its first
      vertex, and read that vertex back.
- [x] The same spec measures the index build: it drops a generated layer of
      `MAX_SNAP_CANDIDATE_VERTICES` vertices on the map, pans five times,
      reads the `snap-index-build` performance measures of `buildSnapIndex`,
      attaches the median with `testInfo.attach`, and fails when the median
      is 50 ms or more.
