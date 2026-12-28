# Topoi

[![CI](https://github.com/GeoLang/topoi/actions/workflows/ci.yml/badge.svg)](https://github.com/GeoLang/topoi/actions)
[![License: AGPL-3.0](https://img.shields.io/badge/License-AGPL--3.0-blue.svg)](LICENSE)

Pure-Rust computational geometry engine for the GeoLang GIS stack.

[Documentation](https://geolang.github.io/topoi/) · [GitHub](https://github.com/GeoLang/topoi)

## Features

- **Geometry types**: Point, LineString, Polygon, MultiPoint, MultiLineString, MultiPolygon, Ring, Envelope
- **Spatial predicates**: point-in-polygon (ray casting), `contains` with holes excluded, `intersects` for two polygons by ring crossings and vertex containment, envelope intersection and containment
- **Measurements**: area, signed area, length, distance, and `centroid` for any geometry. In a mixed collection the centroid comes from the polygons alone, or the lines when there are no polygons
- **Buffering**: `buffer_geometry` for any geometry, points into discs and lines into round-capped capsules, and polygon offsetting with round, miter or bevel joins, positive or negative, on concave polygons. `buffer_geometry_with_square_corners` gives points squares and lines square ends, and cuts off corners sharper than 60 degrees at about twice the distance and polygons with holes
- **Convex hull**: monotone chain algorithm
- **Delaunay triangulation**: a sweep with edge flips, exact on a grid of 2^30 steps over the extent, with the Voronoi vertices (triangle circumcenters)
- **Voronoi cells**: `voronoi_polygons` builds cells clipped to an envelope by half-plane clipping, index-aligned with the input sites
- **Grids**: `square_grid` and `hex_grid` (pointy-top, `cell_size` is the circumradius) cover an envelope completely and refuse a cell size that would ask for over a million cells
- **Boolean operations**: general polygon overlay (union, intersection, difference, xor) on concave polygons, polygons with holes and multipolygons, via [i_overlay](https://crates.io/crates/i_overlay)
- **Clipping**: Sutherland-Hodgman fast path for convex clip windows, rectangle clipping, Liang-Barsky segment and polyline clipping, and `clip_to_boundary` for any geometry against a `MultiPolygon`
- **Simplification**: Douglas-Peucker polyline/polygon simplification
- **Reshape**: `reshape_line` and `reshape_polygon` replace the part of a line or ring between the first and last place a sketched line crosses it
- **Orthogonalize**: `orthogonalize_line` and `orthogonalize_polygon` make near-square corners exactly square, within an angle threshold of up to 45 degrees
- **Extend and trim**: `extend_line` moves a line end out to the nearest segment of a target geometry, `trim_line` cuts the end off at its nearest crossing
- **Snapping**: `SnapIndex` finds the endpoint, vertex, intersection or edge within a tolerance of a point
- **Segment intersection**: 2D segment intersection point, collinear overlaps included
- **Validity**: `validate` reports too few points, repeated vertices, ring self-intersection and holes reaching outside their shell. `make_valid` runs polygons through a self-overlay, which splits a bowtie into a multipolygon and normalizes winding, and drops repeated vertices from lines
- **Rasterization**: `rasterize` burns geometry-value pairs onto a `GridWindow`, polygons by scanline, lines by grid traversal, points by half-open cell membership, so tiled output matches whole-window output along pixel-aligned seams
- **R-tree spatial index**: bulk-loaded, bounding-box queries, nearest-neighbor
- **GeoJSON I/O**: read/write FeatureCollections over the full RFC 7946 geometry model, nested GeometryCollections included. A geometry that does not parse is an error with the feature index
- **Binary geometry**: read and write WKB and GeoPackage geometry blobs in Rust
- **FeatureCollection operations**: `fc_buffer`, `fc_dissolve`, `fc_overlay` (intersection, difference, clip, symmetric difference), `fc_spatial_join` (intersects, within, nearest), `fc_convex_hull`, `fc_centroid`, `fc_simplify`, `fc_clip_rect`, `fc_voronoi`, `fc_delaunay`, `fc_concave_hull`, `fc_lines_to_areas`, `fc_grid`, `fc_validate`, `fc_make_valid`, `fc_repair_lines` and `fc_repair_areas`, all keeping feature properties
- **Line operations**: `points_along_feature` puts a point every given distance along a line, `split_feature_by_length` cuts it into pieces, `parallel_line` and `parallel_feature` draw it at an offset, positive to the left
- **Concave hull**: `concave_hull` takes triangles off the convex hull while an outline edge is longer than a given length
- **Parcel operations**: split a polygon set with a cutting polyline, merge adjacent or overlapping polygons. `fc_cut_areas` cuts every area of a layer with all lines of another
- **Straight skeleton**: `straight_skeleton` gives the ridges, hips and valleys of a polygon with holes, each with its distance to the edges. Up to 5,000 corners
- **WebAssembly SDK**: `topoi-wasm` crate exposing convex hull, buffer, clip, split, Delaunay, simplify, point-in-polygon, polygon intersection test, boolean overlay, and bounding box to JavaScript via `wasm-bindgen`, plus a GeoJSON-string binding for every FeatureCollection op (`fcBuffer`, `fcDissolve`, `fcOverlay` and the rest), taking and returning whole collections as strings, `pointsAlongFeature`, `splitFeatureByLength` and `parallelFeature` for one line feature, and `reshapeFeature`, `orthogonalizeFeature`, `extendLine`, `trimLine` and a `SnapIndex` class for sketch tools

## Usage

Requires Rust 1.88 or newer. Polygon overlay uses `i_overlay` 9.2.1.

Try the point-in-polygon check from a checkout. It prints `true` for
the point `(2, 2)` inside the square.

```sh
cargo install --path crates/topoi-cli
topoi contains --px 2 --py 2 --ring 0,0,4,0,4,4,0,4,0,0
```

```rust
use topoi_core::{Coord, Polygon, Ring, contains, convex_hull, delaunay, simplify};

// Point-in-polygon
let ring = Ring::new(vec![
    Coord::new(0.0, 0.0),
    Coord::new(4.0, 0.0),
    Coord::new(4.0, 4.0),
    Coord::new(0.0, 4.0),
    Coord::new(0.0, 0.0),
]);
let polygon = Polygon::new(ring, vec![]);
assert!(contains(&polygon, &Coord::new(2.0, 2.0)));

// Convex hull
let points = vec![
    Coord::new(0.0, 0.0), Coord::new(1.0, 3.0),
    Coord::new(3.0, 1.0), Coord::new(2.0, 2.0),
];
let hull = convex_hull(&points);

// Delaunay triangulation, None under three points
let tri = delaunay(&points).unwrap();
let voronoi = tri.voronoi_vertices();

// Simplification
let line = vec![
    Coord::new(0.0, 0.0), Coord::new(1.0, 0.1),
    Coord::new(2.0, 0.0), Coord::new(3.0, 0.0),
];
let simplified = simplify(&line, 0.2);
```

### Boolean overlay

`union`, `intersection`, `difference` and `xor` take a `Polygon`, a
`MultiPolygon` or a slice of polygons on either side, and always return a
`MultiPolygon` because any of them can split the input or punch holes in it.

```rust
use topoi_core::{Coord, Polygon, difference, union};

let outer = Polygon::from_coords(&[
    Coord::new(0.0, 0.0), Coord::new(10.0, 0.0),
    Coord::new(10.0, 10.0), Coord::new(0.0, 10.0),
]);
let inner = Polygon::from_coords(&[
    Coord::new(4.0, 4.0), Coord::new(6.0, 4.0),
    Coord::new(6.0, 6.0), Coord::new(4.0, 6.0),
]);

// One polygon with a hole, area 96
let holed = difference(&outer, &inner);
assert_eq!(holed.polygons()[0].interiors().len(), 1);

// Filling the hole back in
let whole = union(&holed, &inner);
assert!((whole.area() - 100.0).abs() < 1e-9);
```

Interior rings are treated as holes whatever winding they were given, and
results follow the GeoJSON right-hand rule: exteriors counter-clockwise, holes
clockwise.

### Buffering and splitting

`buffer_polygon` offsets a polygon set outward for a positive distance and
inward for a negative one. `parcel::split_polygon` cuts a polygon set with a
polyline. Both take the same operands as the boolean ops and return a
`MultiPolygon`, because a buffer can merge or erase pieces and a cut can produce
any number of them.

```rust
use topoi_core::{Coord, JoinStyle, Polygon, buffer_polygon, buffer_polygon_with_join};
use topoi_core::parcel::split_polygon;

let square = Polygon::from_coords(&[
    Coord::new(0.0, 0.0), Coord::new(10.0, 0.0),
    Coord::new(10.0, 10.0), Coord::new(0.0, 10.0),
]);

// Shrinking a convex ring adds no arcs, so this is exactly 8x8
let inset = buffer_polygon(&square, -1.0);
assert!((inset.area() - 64.0).abs() < 1e-9);

// A negative distance past the inradius leaves nothing
assert!(buffer_polygon(&square, -6.0).polygons().is_empty());

// Sharp corners instead of arcs
let mitred = buffer_polygon_with_join(&square, 1.0, JoinStyle::Miter);
assert!((mitred.area() - 144.0).abs() < 1e-9);

// Cut into two halves
let halves = split_polygon(&square, &[Coord::new(-1.0, 5.0), Coord::new(11.0, 5.0)]);
assert_eq!(halves.polygons().len(), 2);
```

The cutting line is used as given, so it has to cross the boundary to cut. A
line that stops inside leaves the polygon whole.

## CLI

`cargo install --path crates/topoi-cli` builds the `topoi` binary. Tagged
releases attach it for Linux and macOS on x86_64 and aarch64.

```sh
topoi contains --px 2 --py 2 --ring 0,0,4,0,4,4,0,4,0,0
topoi area --ring 0,0,4,0,4,4,0,4,0,0
topoi overlay --op union --subject 0,0,2,0,2,2,0,2 --clip 1,1,3,1,3,3,1,3
```

## Architecture

```
topoi-core:   geometry types, algorithms, predicates, R-tree
topoi-wasm:   wasm-bindgen bindings for the browser
topoi-cli:    command-line interface
```

## License

AGPL-3.0-or-later, see [LICENSE](LICENSE).

Copyright (C) 2026 Grok Image Compression Inc.
