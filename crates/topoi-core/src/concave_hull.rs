use crate::delaunay::{next_edge, previous_edge, triangulate};
use crate::geometry::{Coord, Polygon, closed_polygon};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

#[derive(PartialEq)]
struct OutlineEdge {
    length: f64,
    edge: usize,
}

impl Eq for OutlineEdge {}

impl Ord for OutlineEdge {
    fn cmp(&self, other: &Self) -> Ordering {
        self.length
            .total_cmp(&other.length)
            .then(self.edge.cmp(&other.edge))
    }
}

impl PartialOrd for OutlineEdge {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub fn concave_hull(points: &[Coord], longest_edge: f64) -> Option<Polygon> {
    let mesh = triangulate(points)?;
    let outline_edge = |edge: usize| OutlineEdge {
        length: points[mesh.corners[edge]].distance_to(&points[mesh.corners[next_edge(edge)]]),
        edge,
    };
    let mut is_removed = vec![false; mesh.corners.len() / 3];
    let mut is_on_outline = vec![false; points.len()];
    let mut outline = BinaryHeap::new();
    for edge in (0..mesh.corners.len()).filter(|&edge| mesh.twins[edge].is_none()) {
        is_on_outline[mesh.corners[edge]] = true;
        outline.push(outline_edge(edge));
    }

    while let Some(OutlineEdge { length, edge }) = outline.pop() {
        if length <= longest_edge {
            break;
        }
        let opposite = mesh.corners[previous_edge(edge)];
        if is_on_outline[opposite] {
            continue;
        }
        is_on_outline[opposite] = true;
        is_removed[edge / 3] = true;
        outline.extend(
            [next_edge(edge), previous_edge(edge)]
                .into_iter()
                .filter_map(|inner| mesh.twins[inner])
                .map(outline_edge),
        );
    }

    let mut next_on_outline = vec![None; points.len()];
    for edge in (0..mesh.corners.len()).filter(|edge| !is_removed[edge / 3]) {
        if mesh.twins[edge].is_none_or(|twin| is_removed[twin / 3]) {
            next_on_outline[mesh.corners[edge]] = Some(mesh.corners[next_edge(edge)]);
        }
    }
    let start = next_on_outline.iter().position(Option::is_some)?;
    let ring = std::iter::successors(Some(start), |&i| {
        next_on_outline[i].filter(|&next| next != start)
    });
    Some(closed_polygon(ring.map(|i| points[i]).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u_shape() -> Vec<Coord> {
        // an 11 by 11 square of points one apart, open at the top between x 4 and x 6
        (0..=10)
            .flat_map(|x| (0..=10).map(move |y| (x, y)))
            .filter(|&(x, y)| !(4..=6).contains(&x) || y <= 2)
            .map(|(x, y)| Coord::new(f64::from(x), f64::from(y)))
            .collect()
    }

    #[test]
    fn a_long_edge_limit_gives_the_convex_hull() {
        let hull = concave_hull(&u_shape(), 4.0).unwrap();
        assert_eq!(hull.area(), 100.0);
    }

    #[test]
    fn an_edge_limit_below_the_gap_opens_the_u() {
        let hull = concave_hull(&u_shape(), 1.5).unwrap();
        // the slot from x 3 to x 7 and y 2 to y 10 is 32, and each of its two lower corners can keep half a unit square
        let area = hull.area();
        assert!((68.0..=69.0).contains(&area), "{area}");
        assert!(
            hull.exterior()
                .coords()
                .windows(2)
                .all(|edge| edge[0].distance_to(&edge[1]) <= 1.5)
        );
    }

    #[test]
    fn a_limit_shorter_than_every_edge_keeps_every_point_on_one_ring() {
        let points = [
            Coord::new(0.0, 0.0),
            Coord::new(12.0, 0.0),
            Coord::new(10.0, 10.0),
            Coord::new(0.0, 10.0),
            Coord::new(5.0, 2.0),
        ];
        let hull = concave_hull(&points, 0.1).unwrap();
        // the trapezoid of 110 without the triangle between its 12 long lower side and the point 2 above it
        assert_eq!(hull.area(), 98.0);
        assert_eq!(hull.exterior().coords().len(), 6);
    }

    #[test]
    fn points_on_one_line_have_no_hull() {
        let points: Vec<Coord> = (0..4).map(|i| Coord::new(f64::from(i), 0.0)).collect();
        assert!(concave_hull(&points, 1.0).is_none());
    }
}
