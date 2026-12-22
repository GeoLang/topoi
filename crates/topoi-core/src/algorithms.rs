use crate::geometry::{Coord, Polygon, Ring};

/// Compute the convex hull of a set of points using Andrew's monotone chain algorithm.
pub fn convex_hull(points: &[Coord]) -> Polygon {
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| {
        (a.y, a.x)
            .partial_cmp(&(b.y, b.x))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    sorted.dedup();
    if sorted.len() < 3 {
        return Polygon::new(Ring::new(sorted), vec![]);
    }

    let mut hull = left_turning_chain(sorted.iter());
    hull.pop();
    hull.extend(left_turning_chain(sorted.iter().rev()));
    hull.pop();

    // Close the ring
    if hull.len() >= 3 {
        hull.push(hull[0]);
    }

    Polygon::new(Ring::new(hull), vec![])
}

fn left_turning_chain<'a>(points: impl Iterator<Item = &'a Coord>) -> Vec<Coord> {
    let mut chain: Vec<Coord> = Vec::new();
    for point in points {
        while let [.., previous, last] = chain.as_slice()
            && cross(previous, last, point) <= 0.0
        {
            chain.pop();
        }
        chain.push(*point);
    }
    chain
}

/// Cross product of vectors OA and OB (positive = CCW turn).
fn cross(o: &Coord, a: &Coord, b: &Coord) -> f64 {
    (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x)
}

/// Test if two line segments (p1-p2) and (p3-p4) intersect.
/// Returns the intersection point if they do.
pub fn segment_intersection(p1: Coord, p2: Coord, p3: Coord, p4: Coord) -> Option<Coord> {
    match line_crossing(p1, p2, p3, p4) {
        Some(crossing) => crossing.is_on_both_segments().then_some(crossing.point),
        None => collinear_overlap(p1, p2, p3, p4),
    }
}

pub(crate) struct LineCrossing {
    pub(crate) point: Coord,
    pub(crate) along_first: f64,
    pub(crate) along_second: f64,
}

impl LineCrossing {
    pub(crate) fn is_on_both_segments(&self) -> bool {
        (0.0..=1.0).contains(&self.along_first) && (0.0..=1.0).contains(&self.along_second)
    }
}

pub(crate) fn line_crossing(p1: Coord, p2: Coord, p3: Coord, p4: Coord) -> Option<LineCrossing> {
    let d1x = p2.x - p1.x;
    let d1y = p2.y - p1.y;
    let d2x = p4.x - p3.x;
    let d2y = p4.y - p3.y;

    let denominator = d1x * d2y - d1y * d2x;
    let scale = (d1x.abs() + d1y.abs()) * (d2x.abs() + d2y.abs());
    if denominator.abs() <= 1e-12 * scale {
        return None;
    }

    let along_first = ((p3.x - p1.x) * d2y - (p3.y - p1.y) * d2x) / denominator;
    let along_second = ((p3.x - p1.x) * d1y - (p3.y - p1.y) * d1x) / denominator;
    Some(LineCrossing {
        point: point_along(p1, p2, along_first),
        along_first,
        along_second,
    })
}

pub(crate) fn point_along(start: Coord, end: Coord, along: f64) -> Coord {
    match along {
        0.0 => start,
        // f64 rounding can make start.x + (end.x - start.x) differ from end.x
        1.0 => end,
        along => Coord::new(
            start.x + along * (end.x - start.x),
            start.y + along * (end.y - start.y),
        ),
    }
}

pub(crate) fn rounding_distance<'a>(coords: impl IntoIterator<Item = &'a Coord>) -> f64 {
    let largest_coordinate = coords
        .into_iter()
        .fold(0.0_f64, |largest, c| largest.max(c.x.abs()).max(c.y.abs()));
    1e-12 * largest_coordinate
}

fn collinear_overlap(p1: Coord, p2: Coord, p3: Coord, p4: Coord) -> Option<Coord> {
    let area = cross(&p1, &p2, &p3);
    let scale =
        ((p2.x - p1.x).abs() + (p2.y - p1.y).abs()) * ((p3.x - p1.x).abs() + (p3.y - p1.y).abs());
    if area.abs() > 1e-12 * scale {
        return None;
    }
    if on_segment(p1, p2, p3) {
        return Some(p3);
    }
    if on_segment(p1, p2, p4) {
        return Some(p4);
    }
    if on_segment(p3, p4, p1) {
        return Some(p1);
    }
    if on_segment(p3, p4, p2) {
        return Some(p2);
    }
    None
}

fn on_segment(a: Coord, b: Coord, p: Coord) -> bool {
    p.x >= a.x.min(b.x) && p.x <= a.x.max(b.x) && p.y >= a.y.min(b.y) && p.y <= a.y.max(b.y)
}

/// Simplify a linestring using the Douglas-Peucker algorithm.
pub fn simplify(coords: &[Coord], epsilon: f64) -> Vec<Coord> {
    if coords.len() <= 2 {
        return coords.to_vec();
    }

    // Find the point with the maximum distance from the segment between first and last
    let mut max_dist = 0.0;
    let mut max_idx = 0;

    let first = coords[0];
    let last = coords[coords.len() - 1];

    for (i, coord) in coords.iter().enumerate().skip(1).take(coords.len() - 2) {
        let d = closest_point_on_segment(*coord, first, last).distance;
        if d > max_dist {
            max_dist = d;
            max_idx = i;
        }
    }

    if max_dist > epsilon {
        // Recursively simplify
        let mut left = simplify(&coords[..=max_idx], epsilon);
        let right = simplify(&coords[max_idx..], epsilon);
        left.pop(); // Remove duplicate point
        left.extend(right);
        left
    } else {
        vec![first, last]
    }
}

pub(crate) struct ClosestPoint {
    pub(crate) point: Coord,
    pub(crate) along: f64,
    pub(crate) distance: f64,
}

pub(crate) fn closest_point_on_segment(point: Coord, start: Coord, end: Coord) -> ClosestPoint {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let len_sq = dx * dx + dy * dy;

    if len_sq == 0.0 {
        return ClosestPoint {
            point: start,
            along: 0.0,
            distance: point.distance_to(&start),
        };
    }

    let offset_x = point.x - start.x;
    let offset_y = point.y - start.y;
    let along = ((offset_x * dx + offset_y * dy) / len_sq).clamp(0.0, 1.0);
    ClosestPoint {
        point: point_along(start, end, along),
        along,
        distance: (offset_x - along * dx).hypot(offset_y - along * dy),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_convex_hull_square() {
        let points = vec![
            Coord::new(0.0, 0.0),
            Coord::new(1.0, 0.0),
            Coord::new(0.5, 0.5), // interior point
            Coord::new(1.0, 1.0),
            Coord::new(0.0, 1.0),
        ];
        let hull = convex_hull(&points);
        // Hull should have 4 unique vertices + closing point = 5
        assert_eq!(hull.exterior().coords().len(), 5);
    }

    #[test]
    fn test_segment_intersection_cross() {
        let p = segment_intersection(
            Coord::new(0.0, 0.0),
            Coord::new(2.0, 2.0),
            Coord::new(0.0, 2.0),
            Coord::new(2.0, 0.0),
        );
        assert!(p.is_some());
        let pt = p.unwrap();
        assert!((pt.x - 1.0).abs() < 1e-10);
        assert!((pt.y - 1.0).abs() < 1e-10);
    }

    #[test]
    fn test_segment_no_intersection() {
        let p = segment_intersection(
            Coord::new(0.0, 0.0),
            Coord::new(1.0, 0.0),
            Coord::new(0.0, 1.0),
            Coord::new(1.0, 1.0),
        );
        assert!(p.is_none());
    }

    #[test]
    fn test_segment_intersection_small_right_angle() {
        let p = segment_intersection(
            Coord::new(0.0, 5e-8),
            Coord::new(1e-7, 5e-8),
            Coord::new(5e-8, 0.0),
            Coord::new(5e-8, 1e-7),
        );
        assert!(p.is_some());
        let pt = p.unwrap();
        assert!((pt.x - 5e-8).abs() < 1e-16);
        assert!((pt.y - 5e-8).abs() < 1e-16);
    }

    #[test]
    fn test_segment_intersection_collinear_overlap() {
        let p = segment_intersection(
            Coord::new(0.0, 0.0),
            Coord::new(2.0, 0.0),
            Coord::new(1.0, 0.0),
            Coord::new(3.0, 0.0),
        );
        assert!(p.is_some());
        let pt = p.unwrap();
        assert!(pt.y.abs() < 1e-10);
        assert!(pt.x >= 1.0 - 1e-10 && pt.x <= 2.0 + 1e-10);
    }

    #[test]
    fn test_segment_intersection_shared_endpoint() {
        let p = segment_intersection(
            Coord::new(0.0, 0.0),
            Coord::new(1.0, 0.0),
            Coord::new(1.0, 0.0),
            Coord::new(1.0, 1.0),
        );
        let pt = p.unwrap();
        assert!((pt.x - 1.0).abs() < 1e-10);
        assert!(pt.y.abs() < 1e-10);
    }

    #[test]
    fn test_simplify() {
        let coords = vec![
            Coord::new(0.0, 0.0),
            Coord::new(1.0, 0.1),
            Coord::new(2.0, -0.1),
            Coord::new(3.0, 5.0),
            Coord::new(4.0, 6.0),
            Coord::new(5.0, 7.0),
            Coord::new(6.0, 8.1),
            Coord::new(7.0, 9.0),
            Coord::new(8.0, 9.0),
            Coord::new(9.0, 9.0),
        ];
        let simplified = simplify(&coords, 1.0);
        assert!(simplified.len() < coords.len());
        // First and last must be preserved
        assert_eq!(simplified[0], coords[0]);
        assert_eq!(simplified[simplified.len() - 1], coords[coords.len() - 1]);
    }
}
