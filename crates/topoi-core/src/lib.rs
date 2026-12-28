//! Topoi — Pure-Rust computational geometry engine.
//!
//! Boolean operations, buffering, Voronoi diagrams, Delaunay triangulation,
//! and the `contains` and `intersects` predicates for 2D geometries.

mod algorithms;
mod buffer;
mod centroid;
mod clipping;
mod concave_hull;
mod cut_areas;
mod delaunay;
mod envelope;
mod error;
mod extend_trim;
mod features;
pub mod geojson;
mod geometry;
mod grid;
mod measured_line;
mod orthogonalize;
mod overlay;
mod parallel_line;
pub mod parcel;
mod point_grid;
mod predicates;
mod raster;
mod repair_areas;
mod repair_lines;
mod reshape;
mod rtree;
mod skeleton;
mod snap;
mod validity;
mod voronoi;
mod wkb;
mod wkt;

pub use algorithms::{convex_hull, segment_intersection, simplify};
pub use buffer::{
    JoinStyle, buffer_geometry, buffer_geometry_with_square_corners, buffer_polygon,
    buffer_polygon_with_join,
};
pub use centroid::centroid;
pub use clipping::{
    clip_linestring_rect, clip_polygon, clip_polygon_rect, clip_segment_rect, clip_to_boundary,
    intersection_area, union_area,
};
pub use concave_hull::concave_hull;
pub use cut_areas::fc_cut_areas;
pub use delaunay::{Triangle, Triangulation, delaunay};
pub use envelope::Envelope;
pub use error::Error;
pub use extend_trim::{LineEnd, extend_line, trim_line};
pub use features::{
    FeatureIssues, GridKind, JoinPredicate, OverlayKind, ValidityReport, fc_buffer,
    fc_buffer_with_square_corners, fc_centroid, fc_clip_rect, fc_concave_hull, fc_convex_hull,
    fc_delaunay, fc_dissolve, fc_grid, fc_lines_to_areas, fc_make_valid, fc_overlay, fc_simplify,
    fc_spatial_join, fc_validate, fc_voronoi, parallel_feature, points_along_feature,
    split_feature_by_length,
};
pub use geometry::{
    Coord, LineString, MultiLineString, MultiPoint, MultiPolygon, Point, Polygon, Ring,
    signed_ring_area,
};
pub use grid::{hex_grid, square_grid};
pub use orthogonalize::{orthogonalize_line, orthogonalize_polygon};
pub use overlay::{
    BooleanOp, PolygonSet, boolean_op, difference, intersection, union,
    union_keeping_collinear_vertices, xor,
};
pub use parallel_line::parallel_line;
pub use predicates::{contains, intersects};
pub use raster::{GridWindow, rasterize};
pub use repair_areas::{AreaRepair, AreaRepairChanges, RepairedAreas, fc_repair_areas};
pub use repair_lines::{LineRepair, LineRepairChanges, RepairedLines, fc_repair_lines};
pub use reshape::{reshape_line, reshape_polygon};
pub use rtree::RTree;
pub use skeleton::{SkeletonLine, skeleton_of_feature, straight_skeleton};
pub use snap::{SnapIndex, SnapKind, SnapKinds, SnapTarget, SnappedPoint};
pub use validity::{ValidityIssue, ValidityKind, make_valid, validate};
pub use voronoi::voronoi_polygons;
pub use wkb::{read_geopackage_geometry, read_wkb, write_geopackage_geometry, write_wkb};
pub use wkt::read_wkt;
