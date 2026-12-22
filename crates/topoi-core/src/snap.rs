use crate::Envelope;
use crate::algorithms::{closest_point_on_segment, segment_intersection};
use crate::features::{line_segments, segments_of};
use crate::geojson::FeatureGeometry;
use crate::geometry::{Coord, LineString};
use crate::predicates::{open_coords, polygon_rings};
use crate::rtree::RTree;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct SnapKinds {
    pub endpoint: bool,
    pub vertex: bool,
    pub intersection: bool,
    pub edge: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapKind {
    Endpoint,
    Vertex,
    Intersection,
    Edge,
}

impl SnapKind {
    fn priority(self) -> u8 {
        match self {
            SnapKind::Endpoint => 0,
            SnapKind::Vertex | SnapKind::Intersection => 1,
            SnapKind::Edge => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapTarget {
    Feature(usize),
    ExtraLine(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnappedPoint {
    pub point: Coord,
    pub kind: SnapKind,
    pub target: SnapTarget,
    pub other_target: Option<SnapTarget>,
}

#[derive(Debug)]
pub struct SnapIndex {
    vertices: Vec<SnappedPoint>,
    vertex_tree: RTree,
    segments: Vec<SnapSegment>,
    segment_tree: RTree,
    kinds: SnapKinds,
}

#[derive(Debug, Clone, Copy)]
struct SnapSegment {
    ends: [Coord; 2],
    target: SnapTarget,
}

impl SnapIndex {
    pub fn new(geometries: &[FeatureGeometry], kinds: SnapKinds) -> Self {
        let mut vertices = Vec::new();
        let mut segments = Vec::new();
        for (index, geometry) in geometries.iter().enumerate() {
            let target = SnapTarget::Feature(index);
            collect_vertices(geometry, target, kinds, &mut vertices);
            segments.extend(
                segments_of(geometry)
                    .into_iter()
                    .map(|ends| SnapSegment { ends, target }),
            );
        }
        let vertex_envelopes: Vec<Envelope> = vertices
            .iter()
            .map(|vertex| envelope_around(vertex.point, 0.0))
            .collect();
        let segment_envelopes: Vec<Envelope> = segments
            .iter()
            .map(|SnapSegment { ends: [a, b], .. }| {
                Envelope::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y))
            })
            .collect();
        Self {
            vertices,
            vertex_tree: RTree::new(&vertex_envelopes),
            segments,
            segment_tree: RTree::new(&segment_envelopes),
            kinds,
        }
    }

    pub fn snap(
        &self,
        cursor: Coord,
        tolerance: f64,
        extra_lines: &[LineString],
    ) -> Option<SnappedPoint> {
        let search_box = envelope_around(cursor, tolerance);
        let mut candidates: Vec<SnappedPoint> = self
            .vertex_tree
            .search(&search_box)
            .into_iter()
            .map(|index| self.vertices[index])
            .collect();
        let mut segments: Vec<SnapSegment> = self
            .segment_tree
            .search(&search_box)
            .into_iter()
            .map(|index| self.segments[index])
            .collect();
        for (index, line) in extra_lines.iter().enumerate() {
            let target = SnapTarget::ExtraLine(index);
            if self.kinds.vertex {
                candidates.extend(vertices_of_kind(line.coords(), SnapKind::Vertex, target));
            }
            segments.extend(
                line_segments(line.coords())
                    .into_iter()
                    .map(|ends| SnapSegment { ends, target }),
            );
        }
        segments.retain(|SnapSegment { ends: [a, b], .. }| {
            closest_point_on_segment(cursor, *a, *b).distance <= tolerance
        });

        if self.kinds.intersection {
            candidates.extend(intersections(&segments));
        }
        if self.kinds.edge {
            candidates.extend(segments.iter().map(|segment| SnappedPoint {
                point: closest_point_on_segment(cursor, segment.ends[0], segment.ends[1]).point,
                kind: SnapKind::Edge,
                target: segment.target,
                other_target: None,
            }));
        }
        candidates
            .into_iter()
            .map(|candidate| (candidate.point.distance_to(&cursor), candidate))
            .filter(|(distance, _)| *distance <= tolerance)
            .min_by(|(distance_a, a), (distance_b, b)| {
                (a.kind.priority().cmp(&b.kind.priority())).then(distance_a.total_cmp(distance_b))
            })
            .map(|(_, candidate)| candidate)
    }
}

fn envelope_around(center: Coord, distance: f64) -> Envelope {
    Envelope::new(
        center.x - distance,
        center.y - distance,
        center.x + distance,
        center.y + distance,
    )
}

fn collect_vertices(
    geometry: &FeatureGeometry,
    target: SnapTarget,
    kinds: SnapKinds,
    vertices: &mut Vec<SnappedPoint>,
) {
    let mut add = |coords: &[Coord], kind: SnapKind| {
        let is_enabled = match kind {
            SnapKind::Endpoint => kinds.endpoint,
            _ => kinds.vertex,
        };
        if is_enabled {
            vertices.extend(vertices_of_kind(coords, kind, target));
        }
    };
    let mut add_line = |line: &LineString| match line.coords() {
        [first, middle @ .., last] => {
            add(&[*first, *last], SnapKind::Endpoint);
            add(middle, SnapKind::Vertex);
        }
        coords => add(coords, SnapKind::Endpoint),
    };
    match geometry {
        FeatureGeometry::LineString(line) => add_line(line),
        FeatureGeometry::MultiLineString(lines) => lines.linestrings().iter().for_each(add_line),
        FeatureGeometry::Point(point) => add(&[point.0], SnapKind::Vertex),
        FeatureGeometry::MultiPoint(points) => {
            for point in points.points() {
                add(&[point.0], SnapKind::Vertex);
            }
        }
        FeatureGeometry::Polygon(polygon) => {
            for ring in polygon_rings(polygon) {
                add(open_coords(ring), SnapKind::Vertex);
            }
        }
        FeatureGeometry::MultiPolygon(polygons) => {
            for ring in polygons.polygons().iter().flat_map(polygon_rings) {
                add(open_coords(ring), SnapKind::Vertex);
            }
        }
        FeatureGeometry::GeometryCollection(members) => {
            for member in members {
                collect_vertices(member, target, kinds, vertices);
            }
        }
    }
}

fn vertices_of_kind(
    coords: &[Coord],
    kind: SnapKind,
    target: SnapTarget,
) -> impl Iterator<Item = SnappedPoint> {
    coords.iter().map(move |point| SnappedPoint {
        point: *point,
        kind,
        target,
        other_target: None,
    })
}

fn intersections(segments: &[SnapSegment]) -> Vec<SnappedPoint> {
    let mut found = Vec::new();
    for (index, first) in segments.iter().enumerate() {
        for second in &segments[index + 1..] {
            if first.ends.iter().any(|end| second.ends.contains(end)) {
                continue;
            }
            let crossing =
                segment_intersection(first.ends[0], first.ends[1], second.ends[0], second.ends[1]);
            found.extend(crossing.map(|point| SnappedPoint {
                point,
                kind: SnapKind::Intersection,
                target: first.target,
                other_target: Some(second.target),
            }));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{Point, Polygon};

    const ALL_KINDS: SnapKinds = SnapKinds {
        endpoint: true,
        vertex: true,
        intersection: true,
        edge: true,
    };

    fn line(points: &[(f64, f64)]) -> LineString {
        LineString::new(points.iter().map(|(x, y)| Coord::new(*x, *y)).collect())
    }

    fn line_a() -> FeatureGeometry {
        FeatureGeometry::LineString(line(&[(0.0, 0.0), (10.0, 0.0)]))
    }

    fn square(min_x: f64, min_y: f64, size: f64) -> FeatureGeometry {
        FeatureGeometry::Polygon(Polygon::from_coords(&[
            Coord::new(min_x, min_y),
            Coord::new(min_x + size, min_y),
            Coord::new(min_x + size, min_y + size),
            Coord::new(min_x, min_y + size),
        ]))
    }

    fn two_lines_and_a_square() -> [FeatureGeometry; 3] {
        [
            line_a(),
            FeatureGeometry::LineString(line(&[(5.0, -5.0), (5.0, 5.0)])),
            square(20.0, 0.0, 4.0),
        ]
    }

    fn snapped(
        (x, y): (f64, f64),
        kind: SnapKind,
        target: SnapTarget,
        other_target: Option<SnapTarget>,
    ) -> Option<SnappedPoint> {
        Some(SnappedPoint {
            point: Coord::new(x, y),
            kind,
            target,
            other_target,
        })
    }

    #[test]
    fn an_intersection_wins_over_a_closer_edge() {
        let cursor = Coord::new(5.3, 0.2);
        let index = SnapIndex::new(&two_lines_and_a_square(), ALL_KINDS);
        assert_eq!(
            index.snap(cursor, 1.0, &[]),
            snapped(
                (5.0, 0.0),
                SnapKind::Intersection,
                SnapTarget::Feature(0),
                Some(SnapTarget::Feature(1))
            )
        );

        let kinds = SnapKinds {
            intersection: false,
            ..ALL_KINDS
        };
        let hit = SnapIndex::new(&two_lines_and_a_square(), kinds)
            .snap(cursor, 1.0, &[])
            .unwrap();
        assert_eq!(hit.kind, SnapKind::Edge);
        assert_eq!(hit.target, SnapTarget::Feature(0));
        assert!(hit.point.distance_to(&Coord::new(5.3, 0.0)) < 1e-12);
    }

    #[test]
    fn endpoints_edges_and_empty_ground() {
        let index = SnapIndex::new(&two_lines_and_a_square(), ALL_KINDS);
        assert_eq!(
            index.snap(Coord::new(0.4, 0.3), 1.0, &[]),
            snapped((0.0, 0.0), SnapKind::Endpoint, SnapTarget::Feature(0), None)
        );
        assert_eq!(
            index.snap(Coord::new(5.0, 3.0), 0.5, &[]),
            snapped((5.0, 3.0), SnapKind::Edge, SnapTarget::Feature(1), None)
        );
        assert_eq!(index.snap(Coord::new(30.0, 30.0), 1.0, &[]), None);
    }

    #[test]
    fn an_endpoint_wins_over_a_closer_vertex() {
        let candidates = [
            FeatureGeometry::LineString(line(&[(0.8, 0.0), (9.0, 0.0)])),
            square(-4.3, 0.0, 4.0),
        ];
        let cursor = Coord::new(0.0, 0.0);
        assert_eq!(
            SnapIndex::new(&candidates, ALL_KINDS).snap(cursor, 1.0, &[]),
            snapped((0.8, 0.0), SnapKind::Endpoint, SnapTarget::Feature(0), None)
        );
        let kinds = SnapKinds {
            endpoint: false,
            ..ALL_KINDS
        };
        let hit = SnapIndex::new(&candidates, kinds)
            .snap(cursor, 1.0, &[])
            .unwrap();
        assert_eq!(hit.kind, SnapKind::Vertex);
        assert_eq!(hit.target, SnapTarget::Feature(1));
    }

    #[test]
    fn extra_lines_are_searched_with_the_index() {
        let index = SnapIndex::new(&[line_a()], ALL_KINDS);
        assert_eq!(
            index.snap(
                Coord::new(2.2, 2.9),
                1.0,
                &[line(&[(2.0, 3.0), (8.0, 3.0)])]
            ),
            snapped((2.0, 3.0), SnapKind::Vertex, SnapTarget::ExtraLine(0), None)
        );
        assert_eq!(
            index.snap(
                Coord::new(4.0, 0.4),
                1.0,
                &[line(&[(4.0, -2.0), (4.0, 2.0)])]
            ),
            snapped(
                (4.0, 0.0),
                SnapKind::Intersection,
                SnapTarget::Feature(0),
                Some(SnapTarget::ExtraLine(0))
            )
        );
    }

    #[test]
    fn a_member_of_a_collection_snaps_as_its_feature() {
        let collection = FeatureGeometry::GeometryCollection(vec![
            FeatureGeometry::Point(Point::new(3.0, 3.0)),
            square(20.0, 0.0, 4.0),
        ]);
        let index = SnapIndex::new(&[line_a(), collection], ALL_KINDS);
        assert_eq!(
            index.snap(Coord::new(3.1, 3.0), 0.5, &[]),
            snapped((3.0, 3.0), SnapKind::Vertex, SnapTarget::Feature(1), None)
        );
        assert_eq!(
            index.snap(Coord::new(23.9, 4.1), 0.5, &[]),
            snapped((24.0, 4.0), SnapKind::Vertex, SnapTarget::Feature(1), None)
        );
    }
}
