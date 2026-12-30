# Changelog

All notable changes to this project will be documented in this file.

## [Unreleased]

### Added

- 2026-12-28: `fc_cut_areas`, `buffer_geometry_with_square_corners`,
  `fc_buffer_with_square_corners`, `straight_skeleton`, `skeleton_of_feature`
  and `LineString::is_closed`, with the wasm bindings `fcCutAreas`,
  `fcBufferWithSquareCorners` and `skeletonOfFeature`.
- 2026-12-28: `fc_repair_lines` joins line ends, cuts crossings and removes
  duplicates and short loose ends. `fc_repair_areas` repairs outlines, joins the
  borders of neighbours, closes narrow gaps and fills holes up to an area. The
  wasm bindings are `fcRepairLines` and `fcRepairAreas`.
- 2026-12-27: `points_along_feature`, `split_feature_by_length`,
  `parallel_line`, `parallel_feature`, `concave_hull`, `fc_concave_hull`,
  `fc_delaunay`, `fc_lines_to_areas` and `OverlayKind::SymmetricDifference`,
  with the wasm bindings `pointsAlongFeature`, `splitFeatureByLength`,
  `parallelFeature`, `fcConcaveHull`, `fcDelaunay`, `fcLinesToAreas` and the
  `fcOverlay` op `symmetric-difference`.
- 2026-12-22: `reshape_line`, `reshape_polygon`, `orthogonalize_line`,
  `orthogonalize_polygon`, `extend_line`, `trim_line` and `SnapIndex`, with the
  wasm bindings `reshapeFeature`, `orthogonalizeFeature`, `extendLine`,
  `trimLine` and the class `SnapIndex`. Reshape and orthogonalize return an
  error when the resulting polygon is not valid.
- 2026-12-21: `Feature::id` is an `Option<FeatureId>`, a string or a JSON number,
  so a string, negative or fractional GeoJSON id is kept too. An id of another
  type fails the read, and `null` counts as no id.
- 2026-12-17: `Feature` has an `id: Option<u64>`, read from and written to a
  GeoJSON feature's `id`. An id that is a string, negative or not a whole number
  is not read. `fc_buffer`, `fc_centroid`, `fc_simplify`, `fc_clip_rect`,
  `fc_make_valid`, `fc_spatial_join` and the `Clip` and `Difference` overlays
  keep it. Code that builds a `Feature` with a struct literal has to set it.
- 2026-12-16: `union_keeping_collinear_vertices` is `union` without the
  removal of vertices that lie on a straight line between their neighbours. A
  border vertex on a parallel is on such a line in degrees, and is a bend once
  projected.
- 2026-11-27: `write_wkb` and `write_geopackage_geometry` encode a
  `FeatureGeometry` as little endian XY WKB, and as a GeoPackage blob with an
  XY envelope, or the empty flag and no envelope when it has no coordinates.
- 2026-10-28: `read_wkb` and `read_geopackage_geometry` decode WKB and
  GeoPackage geometry blobs into `FeatureGeometry`, which now implements
  `PartialEq`. Only XY ordinates are read.

### Changed

- 2026-12-28: `validate` reports `OverlappingRings` for parts or holes of one
  geometry that overlap or share a border.
- 2026-12-27: `delaunay` has every triangle of the convex hull, all
  counter-clockwise, uses a repeated point once and returns `None` for points on
  one line. `fc_voronoi` says that it needs points.
- 2026-12-23: the wasm `SnapIndex` constructor takes the coordinates as a
  `Float64Array` and a `Uint32Array` of feature index, `SnapPartKind` and
  vertex count per part, in place of a GeoJSON string. An index of 100,000
  vertices builds in 15 ms in place of 36 ms.
- 2026-11-27: i_overlay 9.2.1. Overlay output takes each hole's shell from i_overlay again, since 9.2.1 fixes iOverlay#104, where OGC output attached a hole to an island inside a sibling hole. The buffer imports moved to `i_overlay::mesh::float`.
- 2026-11-04: CI and the release workflow call the reusable workflows in
  `GeoLang/.github`. The `topoi-<target>.tar.gz` archives are unchanged.
- 2026-09-16: `topoi contains --help` says the polygon comes from `--ring`. It
  never read stdin.
- 2026-09-16: docs match the code. The README's usage block unwraps `delaunay`,
  which returns an `Option` and made the snippet fail to compile. The docs page
  carries the CI badge instead of a hardcoded green one.

### Removed

- 2026-12-30: the wasm exports for single shapes: `polygonUnion`, `polygonIntersection`,
  `polygonDifference`, `polygonXor`, `bufferPolygon`, `convexHull`, `delaunayTriangulation`,
  `simplifyLine`, `clipToRect`, `polygonsIntersect` and `boundingBox`. Nothing called them.
- 2026-12-17: `Polygon::centroid`, which ignored holes and gave NaN for a polygon with no
  area. `centroid(&FeatureGeometry::Polygon(polygon))` takes both into account.

### Fixed

- 2026-12-28: miter joins keep corners that turn by under 5 degrees.
- 2026-12-23: `clip_segment_rect` and `clip_linestring_rect` return an uncut endpoint
  unchanged, so a line crossing longitude 0 is no longer split. `clip_polygon` and
  `clip_polygon_rect` no longer add a second, slightly different copy of a vertex on the
  window edge.
- 2026-12-17: `read_geojson` filled a polygon's hole when one of its coordinates did not
  parse, and turned any other geometry that did not parse into a feature with no
  geometry. Both are errors that name the feature index, and so is an unknown geometry
  type. A `null` geometry, and a Point or Polygon with an empty `coordinates` array, are
  still read as no geometry.
- 2026-12-17: `convex_hull` and `fc_convex_hull` of a ring that starts at its
  lowest left corner, such as a bbox polygon, dropped the lower right corner and
  came back as a triangle with half the area.
- 2026-12-17: `centroid` and `fc_centroid` of a 10 m
  building in lon/lat, UTM or Web Mercator were off by metres, up to 250 m.
- 2026-12-17: `simplify` and `fc_simplify` reduced a line that goes out and comes
  back near its start to the short segment between its two ends.
- 2026-12-13: `signed_ring_area` measures from the ring's first vertex. With coordinates near 1e7 it rounded to 1/128, so a small ring far from the origin got a wrong area or winding, and overlays reversed it into a hole.
- 2026-11-27: `validate` no longer reports `HoleOutsideShell` for a hole whose vertex lies on the exterior ring, which OGC allows. Ray casting put such a vertex on either side depending on the edge, so 38 holes of a valid WorldCover class 60 union were flagged where GEOS finds none.
- 2026-08-21: `intersects` on polygons tests ring edge crossings and vertex
  containment instead of the two envelopes. `segment_intersection` uses a
  relative tolerance and reports collinear overlaps.

### Changed

- 2026-08-15: docs drop "∞ precision". The fourth stat is the test count.

### Added

- 2026-08-05: `voronoi_polygons`, cells clipped to an envelope and index-aligned
  with the input sites, built by half-plane clipping so collinear, duplicate and
  outside-the-envelope sites all work.
- 2026-08-05: `square_grid` and `hex_grid` (pointy-top, `cell_size` is the
  circumradius), covering an envelope completely and refusing a cell size that
  would ask for over a million cells.
- 2026-08-05: `validate` and `make_valid` with a serializable `ValidityIssue`:
  too few points, repeated vertices, ring self-intersection and holes reaching
  outside their shell. Repair puts polygons through a self-overlay, which splits
  a bowtie into a multipolygon and normalizes winding.
- 2026-08-05: FeatureCollection level ops, all keeping properties: `fc_buffer`,
  `fc_dissolve`, `fc_overlay` (intersection, difference, clip), `fc_spatial_join`
  (intersects, within, nearest), `fc_convex_hull`, `fc_centroid`, `fc_simplify`,
  `fc_clip_rect`, `fc_voronoi`, `fc_grid`, `fc_validate` and `fc_make_valid`.
  Errors name the feature index and the reason.
- 2026-08-05: GeoJSON-string WebAssembly bindings for every FeatureCollection op
  (`fcBuffer`, `fcDissolve`, `fcOverlay`, ...), taking and returning whole
  collections as strings, with enum arguments as lowercase names.
- `MultiPoint` and `MultiLineString` geometry types, and the matching
  `FeatureGeometry::MultiPoint`, `FeatureGeometry::MultiLineString` and
  `FeatureGeometry::GeometryCollection` variants, so GeoJSON I/O covers the
  whole RFC 7946 geometry model including nested collections.
- `centroid` for any `FeatureGeometry`, resolved by dimension: area-weighted
  for polygons, length-weighted for lines, mean for points, and for a mixed
  collection only the highest dimension present counts. A member with no
  extent at its own dimension falls to the next one down.
- `buffer_geometry`, buffering any geometry at a caller-chosen arc resolution.
  Points become discs, lines become round-capped capsules, polygons offset as
  before, and collection members are unioned. A negative distance shrinks
  polygons and leaves points and lines empty.
- `rasterize` and `GridWindow`: burn geometry-value pairs onto a grid, NaN
  background, last wins. Polygons fill by scanline (even-odd, holes), lines
  burn every cell the segment intersects via grid traversal, points use
  half-open cell membership, so tiled output matches whole-window output
  along pixel-aligned seams.
- `clip_segment_rect` (Liang-Barsky) and `clip_linestring_rect`, clipping
  segments and polylines to an axis-aligned rectangle, polylines split into
  parts where they leave the rectangle.
- `clip_to_boundary`, clipping any `FeatureGeometry` to a `MultiPolygon`
  boundary: polygons through the overlay engine, shaped back to a `Polygon`
  or a `MultiPolygon`, lines cut at their crossings with the boundary rings
  and kept where the midpoint is inside, points by containment, collections
  member by member. Vertices the boundary does not touch stay bit-exact.

- General polygon overlay backed by `i_overlay`: `union`, `intersection`,
  `difference`, `xor` and `boolean_op`, handling concave rings, holes,
  self-intersections and multipolygon operands. Operands are anything
  implementing `PolygonSet` (`Polygon`, `MultiPolygon`, `Vec<Polygon>`,
  `[Polygon]`) and results are always a `MultiPolygon`.
- `topoi overlay --op <union|intersection|difference|xor>` CLI command, printing
  GeoJSON.
- `polygonUnion`, `polygonIntersection`, `polygonDifference` and `polygonXor`
  WebAssembly bindings.
- `Polygon::from_coords` and `signed_ring_area`.
- `JoinStyle` and `buffer_polygon_with_join`, for round, miter or bevel corners.
- `splitPolygon` WebAssembly binding.

### Changed

- `intersection_area` and `union_area` go through the overlay engine, so they are
  correct for concave rings instead of convex operands only.
- `parcel::merge_polygons` runs a real union, so inputs may be concave and may
  overlap instead of only sharing an edge. It still returns None when the result
  cannot be expressed as a single ring.
- The `clipToRect` WebAssembly binding returns an array of polygons and keeps
  holes, since a clip can split the input.
- `Ring::signed_area` no longer assumes the ring repeats its first coordinate.
- `buffer_polygon` uses the `i_overlay` outline engine instead of a vertex
  bisector approximation. It takes any `PolygonSet` and returns a `MultiPolygon`,
  handles concave rings and holes, and shrinks correctly for negative distances,
  including collapsing to nothing and splitting into separate pieces. The
  `bufferPolygon` WebAssembly binding returns an array of polygons to match.
- `parcel::split_polygon` cuts with a polyline through the `i_overlay` slice
  engine, replacing the two-crossing scan. It now takes `(subject, line)` and
  returns a `MultiPolygon`, so a cut may produce more than two pieces, and it
  handles concave rings and holes. A line that does not cross the boundary leaves
  the subject whole instead of returning None.
- Minimum supported Rust version is 1.88, required by `i_overlay`.

### Removed

- `polygon_intersection`, which was an alias for `clip_polygon` limited to convex
  operands. Use `intersection`.

## [0.1.0] - 2026-05-30

### Added

- Initial release.
