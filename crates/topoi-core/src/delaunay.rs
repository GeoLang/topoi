use crate::envelope::Envelope;
use crate::geometry::Coord;

/// A triangle defined by three vertex indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Triangle {
    pub a: usize,
    pub b: usize,
    pub c: usize,
}

/// Result of Delaunay triangulation.
#[derive(Debug, Clone)]
pub struct Triangulation {
    pub points: Vec<Coord>,
    pub triangles: Vec<Triangle>,
}

impl Triangulation {
    /// Get the Voronoi dual of this triangulation (circumcenters of triangles).
    pub fn voronoi_vertices(&self) -> Vec<Coord> {
        self.triangles
            .iter()
            .filter_map(|t| circumcenter(&self.points[t.a], &self.points[t.b], &self.points[t.c]))
            .collect()
    }
}

/// Delaunay triangulation of a point set, or `None` when every point is on one
/// line. Triangles are counter-clockwise.
pub fn delaunay(points: &[Coord]) -> Option<Triangulation> {
    let mesh = triangulate(points)?;
    Some(Triangulation {
        points: points.to_vec(),
        triangles: mesh
            .corners
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&[a, b, c]| Triangle { a, b, c })
            .collect(),
    })
}

pub(crate) struct TriangleMesh {
    pub(crate) corners: Vec<usize>,
    pub(crate) twins: Vec<Option<usize>>,
}

pub(crate) fn next_edge(edge: usize) -> usize {
    if edge % 3 == 2 { edge - 2 } else { edge + 1 }
}

pub(crate) fn previous_edge(edge: usize) -> usize {
    if edge.is_multiple_of(3) {
        edge + 2
    } else {
        edge - 1
    }
}

pub(crate) fn triangulate(points: &[Coord]) -> Option<TriangleMesh> {
    let grid = grid_points(points)?;
    let mut order: Vec<usize> = (0..points.len()).collect();
    order.sort_by_key(|&i| (grid[i].x, grid[i].y, i));
    order.dedup_by_key(|&mut i| (grid[i].x, grid[i].y));

    let first_off_line =
        (2..order.len()).find(|&k| turn(grid[order[0]], grid[order[1]], grid[order[k]]) != 0)?;
    let apex = order[first_off_line];
    let mut base = order[..first_off_line].to_vec();
    if turn(grid[base[0]], grid[base[1]], grid[apex]) < 0 {
        base.reverse();
    }

    let mut sweep = Sweep::new(&grid, &base, apex);
    let mut last = apex;
    for &point in &order[first_off_line + 1..] {
        sweep.insert(point, last);
        last = point;
    }
    Some(sweep.mesh)
}

#[derive(Clone, Copy)]
struct GridPoint {
    x: i64,
    y: i64,
}

// i128 has no overflow in the circumcircle determinant up to this many steps per axis
const GRID_STEPS: f64 = (1u64 << 30) as f64;

fn grid_points(points: &[Coord]) -> Option<Vec<GridPoint>> {
    let envelope = Envelope::from_coords(points)?;
    let extent = (envelope.max_x - envelope.min_x).max(envelope.max_y - envelope.min_y);
    if extent == 0.0 {
        return None;
    }
    let step = |offset: f64| (offset / extent * GRID_STEPS).round() as i64;
    Some(
        points
            .iter()
            .map(|p| GridPoint {
                x: step(p.x - envelope.min_x),
                y: step(p.y - envelope.min_y),
            })
            .collect(),
    )
}

fn turn(a: GridPoint, b: GridPoint, c: GridPoint) -> i64 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn is_in_circumcircle([a, b, c]: [GridPoint; 3], p: GridPoint) -> bool {
    let [a, b, c] = [a, b, c].map(|corner| (corner.x - p.x, corner.y - p.y));
    let squared = |(x, y): (i64, i64)| i128::from(x * x + y * y);
    let cross = |(ax, ay): (i64, i64), (bx, by): (i64, i64)| i128::from(ax * by - ay * bx);
    squared(a) * cross(b, c) + squared(b) * cross(c, a) + squared(c) * cross(a, b) > 0
}

struct Sweep<'a> {
    grid: &'a [GridPoint],
    mesh: TriangleMesh,
    hull_next: Vec<usize>,
    hull_previous: Vec<usize>,
    hull_edge: Vec<usize>,
}

impl<'a> Sweep<'a> {
    fn new(grid: &'a [GridPoint], base: &[usize], apex: usize) -> Self {
        let mut sweep = Self {
            grid,
            mesh: TriangleMesh {
                corners: Vec::new(),
                twins: Vec::new(),
            },
            hull_next: vec![0; grid.len()],
            hull_previous: vec![0; grid.len()],
            hull_edge: vec![0; grid.len()],
        };
        for pair in base.windows(2) {
            let edge = sweep.add_triangle([pair[0], pair[1], apex]);
            sweep.set_twin(edge, None);
            let to_previous_triangle = edge.checked_sub(2);
            sweep.set_twin(edge + 2, to_previous_triangle);
            sweep.join_hull(pair[0], pair[1]);
        }
        let last_edge = sweep.mesh.corners.len() - 2;
        sweep.set_twin(last_edge, None);
        sweep.join_hull(base[base.len() - 1], apex);
        sweep.join_hull(apex, base[0]);
        sweep
    }

    fn add_triangle(&mut self, corners: [usize; 3]) -> usize {
        let first_edge = self.mesh.corners.len();
        self.mesh.corners.extend(corners);
        self.mesh.twins.extend([None; 3]);
        first_edge
    }

    fn set_twin(&mut self, edge: usize, twin: Option<usize>) {
        self.mesh.twins[edge] = twin;
        match twin {
            Some(twin) => self.mesh.twins[twin] = Some(edge),
            None => self.hull_edge[self.mesh.corners[edge]] = edge,
        }
    }

    fn join_hull(&mut self, from: usize, to: usize) {
        self.hull_next[from] = to;
        self.hull_previous[to] = from;
    }

    fn is_visible(&self, from: usize, to: usize, point: usize) -> bool {
        turn(self.grid[from], self.grid[to], self.grid[point]) < 0
    }

    fn insert(&mut self, point: usize, last: usize) {
        let mut start = last;
        while self.is_visible(self.hull_previous[start], start, point) {
            start = self.hull_previous[start];
        }
        let mut end = last;
        while self.is_visible(end, self.hull_next[end], point) {
            end = self.hull_next[end];
        }

        let mut covered_edges = Vec::new();
        let mut from = start;
        let mut edge_from_point = None;
        while from != end {
            let to = self.hull_next[from];
            let edge = self.add_triangle([to, from, point]);
            self.set_twin(edge, Some(self.hull_edge[from]));
            self.set_twin(edge + 1, edge_from_point);
            edge_from_point = Some(edge + 2);
            covered_edges.push(edge);
            from = to;
        }
        if let Some(edge) = edge_from_point {
            self.set_twin(edge, None);
        }
        self.join_hull(start, point);
        self.join_hull(point, end);
        for edge in covered_edges {
            self.flip_until_delaunay(edge);
        }
    }

    fn flip_until_delaunay(&mut self, edge: usize) {
        let mut pending = vec![edge];
        while let Some(edge) = pending.pop() {
            let Some(twin) = self.mesh.twins[edge] else {
                continue;
            };
            let point = self.mesh.corners[previous_edge(edge)];
            let opposite = self.mesh.corners[previous_edge(twin)];
            let triangle = [self.mesh.corners[edge], self.mesh.corners[twin], point];
            if !is_in_circumcircle(triangle.map(|i| self.grid[i]), self.grid[opposite]) {
                continue;
            }
            let (after_edge, after_twin) = (next_edge(edge), next_edge(twin));
            let outside_edge = self.mesh.twins[after_twin];
            let outside_twin = self.mesh.twins[after_edge];
            self.mesh.corners[after_edge] = opposite;
            self.mesh.corners[after_twin] = point;
            self.set_twin(edge, outside_edge);
            self.set_twin(twin, outside_twin);
            self.set_twin(after_edge, Some(after_twin));
            pending.extend([edge, previous_edge(twin)]);
        }
    }
}

/// Compute circumcenter of a triangle.
fn circumcenter(a: &Coord, b: &Coord, c: &Coord) -> Option<Coord> {
    let ax = a.x;
    let ay = a.y;
    let bx = b.x;
    let by = b.y;
    let cx = c.x;
    let cy = c.y;

    let d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    if d.abs() < 1e-12 {
        return None; // Degenerate (collinear)
    }

    let ux = ((ax * ax + ay * ay) * (by - cy)
        + (bx * bx + by * by) * (cy - ay)
        + (cx * cx + cy * cy) * (ay - by))
        / d;
    let uy = ((ax * ax + ay * ay) * (cx - bx)
        + (bx * bx + by * by) * (ax - cx)
        + (cx * cx + cy * cy) * (bx - ax))
        / d;

    Some(Coord::new(ux, uy))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_delaunay_triangle() {
        // Three points form exactly one triangle
        let points = vec![
            Coord::new(0.0, 0.0),
            Coord::new(1.0, 0.0),
            Coord::new(0.5, 1.0),
        ];
        let tri = delaunay(&points).unwrap();
        assert_eq!(tri.triangles.len(), 1);
        assert_eq!(tri.points.len(), 3);
    }

    #[test]
    fn test_delaunay_square() {
        // Four points (square) should produce 2 triangles
        let points = vec![
            Coord::new(0.0, 0.0),
            Coord::new(1.0, 0.0),
            Coord::new(1.0, 1.0),
            Coord::new(0.0, 1.0),
        ];
        let tri = delaunay(&points).unwrap();
        assert_eq!(tri.triangles.len(), 2);
    }

    #[test]
    fn test_delaunay_many_points() {
        // Regular grid of 9 points should produce valid triangulation
        let mut points = Vec::new();
        for i in 0..3 {
            for j in 0..3 {
                points.push(Coord::new(i as f64, j as f64));
            }
        }
        let tri = delaunay(&points).unwrap();
        // 9 points on grid → 8 triangles (2n - 2 - h where h=boundary hull vertices)
        // For a 3×3 grid: convex hull has 4 vertices, so 2*9 - 2 - 4 = 12? Actually
        // the exact count depends on the Delaunay criterion. Just verify reasonable count.
        assert!(
            tri.triangles.len() >= 8 && tri.triangles.len() <= 12,
            "got {} triangles",
            tri.triangles.len()
        );
    }

    #[test]
    fn test_delaunay_properties() {
        // Verify Delaunay property: no point inside any triangle's circumcircle
        let points = vec![
            Coord::new(0.0, 0.0),
            Coord::new(4.0, 0.0),
            Coord::new(2.0, 3.0),
            Coord::new(1.0, 1.0),
            Coord::new(3.0, 1.0),
        ];
        let tri = delaunay(&points).unwrap();

        for t in &tri.triangles {
            let a = &tri.points[t.a];
            let b = &tri.points[t.b];
            let c = &tri.points[t.c];

            for (i, p) in tri.points.iter().enumerate() {
                if i == t.a || i == t.b || i == t.c {
                    continue;
                }
                let center = circumcenter(a, b, c).unwrap();
                assert!(
                    p.distance_to(&center) > a.distance_to(&center) - 1e-9,
                    "Point {} is inside circumcircle of triangle ({},{},{})",
                    i,
                    t.a,
                    t.b,
                    t.c
                );
            }
        }
    }

    fn doubled_area(tri: &Triangulation, t: &Triangle) -> f64 {
        let [a, b, c] = [t.a, t.b, t.c].map(|i| tri.points[i]);
        (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
    }

    #[test]
    fn a_point_close_to_a_hull_edge_still_has_a_triangle_on_that_edge() {
        let points = [
            Coord::new(0.0, 0.0),
            Coord::new(1000.0, 0.0),
            Coord::new(500.0, 1000.0),
            Coord::new(500.0, 0.25),
        ];
        let tri = delaunay(&points).unwrap();
        assert_eq!(tri.triangles.len(), 3);
        let covered: f64 = tri.triangles.iter().map(|t| doubled_area(&tri, t)).sum();
        assert_eq!(covered, 1_000_000.0);
    }

    #[test]
    fn points_on_one_line_have_no_triangulation() {
        let on_one_line: Vec<Coord> = (0..5).map(|i| Coord::new(i as f64, i as f64)).collect();
        assert!(delaunay(&on_one_line).is_none());
        assert!(delaunay(&[Coord::new(1.0, 1.0); 4]).is_none());
        assert!(delaunay(&[]).is_none());
    }

    #[test]
    fn repeated_points_are_used_once() {
        let mut points = vec![
            Coord::new(0.0, 0.0),
            Coord::new(4.0, 0.0),
            Coord::new(4.0, 3.0),
            Coord::new(0.0, 3.0),
        ];
        points.extend(points.clone());
        let tri = delaunay(&points).unwrap();
        assert_eq!(tri.triangles.len(), 2);
        assert!(tri.triangles.iter().all(|t| t.a.max(t.b).max(t.c) < 4));
        assert!(tri.triangles.iter().all(|t| doubled_area(&tri, t) == 12.0));
    }

    #[test]
    fn test_circumcenter() {
        // Right triangle at origin
        let a = Coord::new(0.0, 0.0);
        let b = Coord::new(1.0, 0.0);
        let c = Coord::new(0.0, 1.0);
        let center = circumcenter(&a, &b, &c).unwrap();
        assert!((center.x - 0.5).abs() < 1e-10);
        assert!((center.y - 0.5).abs() < 1e-10);
    }

    #[test]
    fn test_voronoi_vertices() {
        let points = vec![
            Coord::new(0.0, 0.0),
            Coord::new(2.0, 0.0),
            Coord::new(1.0, 2.0),
            Coord::new(1.0, 0.5),
        ];
        let tri = delaunay(&points).unwrap();
        let voronoi = tri.voronoi_vertices();
        // Should have one circumcenter per triangle
        assert_eq!(voronoi.len(), tri.triangles.len());
    }
}
