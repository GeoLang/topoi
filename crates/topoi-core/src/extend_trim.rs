use crate::Error;
use crate::algorithms::{LineCrossing, line_crossing, rounding_distance};
use crate::features::segments_of;
use crate::geojson::FeatureGeometry;
use crate::geometry::{Coord, LineString};
use crate::reshape::check_touch_tolerance;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnd {
    Start,
    End,
}

pub fn extend_line(
    line: &LineString,
    end: LineEnd,
    target: &FeatureGeometry,
    touch_tolerance: f64,
) -> Result<LineString, Error> {
    check_touch_tolerance(touch_tolerance)?;
    edit_line_end(line, end, target, |coords, target| {
        let last = coords.len() - 1;
        let rounding = rounding_distance(coords.iter().chain(target.iter().flatten()));
        let touch_distance = touch_tolerance.max(rounding);
        let hit = crossings(coords[last - 1], coords[last], target)
            .filter(|hit| hit.along_first > 1.0 && (0.0..=1.0).contains(&hit.along_second))
            .filter(|hit| hit.point.distance_to(&coords[last]) > touch_distance)
            .min_by(|a, b| a.along_first.total_cmp(&b.along_first))
            .ok_or_else(|| {
                Error::TopologyError("the extended line does not meet the target".into())
            })?;
        coords[last] = hit.point;
        Ok(())
    })
}

pub fn trim_line(
    line: &LineString,
    end: LineEnd,
    target: &FeatureGeometry,
    touch_tolerance: f64,
) -> Result<LineString, Error> {
    check_touch_tolerance(touch_tolerance)?;
    edit_line_end(line, end, target, |coords, target| {
        let last = coords.len() - 1;
        let rounding = rounding_distance(coords.iter().chain(target.iter().flatten()));
        let touch_distance = touch_tolerance.max(rounding);
        let length_to_end = |segment: usize, point: Coord| {
            let later_segments = coords[segment + 1..].windows(2);
            point.distance_to(&coords[segment + 1])
                + later_segments
                    .map(|pair| pair[0].distance_to(&pair[1]))
                    .sum::<f64>()
        };
        let (segment, cut) = (0..last)
            .rev()
            .find_map(|segment| {
                crossings(coords[segment], coords[segment + 1], target)
                    .filter(LineCrossing::is_on_both_segments)
                    .filter(|crossing| length_to_end(segment, crossing.point) > touch_distance)
                    .max_by(|a, b| a.along_first.total_cmp(&b.along_first))
                    .map(|crossing| (segment, crossing.point))
            })
            .ok_or_else(|| Error::TopologyError("the line does not cross the target".into()))?;
        let cuts_at_vertex = cut.distance_to(&coords[segment]) <= rounding;
        if segment == 0 && cuts_at_vertex {
            return Err(Error::TopologyError(
                "the line crosses the target only at its other end, trim leaves nothing".into(),
            ));
        }
        coords.truncate(segment + 1);
        if !cuts_at_vertex {
            coords.push(cut);
        }
        Ok(())
    })
}

fn edit_line_end(
    line: &LineString,
    end: LineEnd,
    target: &FeatureGeometry,
    edit: impl FnOnce(&mut Vec<Coord>, &[[Coord; 2]]) -> Result<(), Error>,
) -> Result<LineString, Error> {
    let mut coords = line.coords().to_vec();
    if coords.len() < 2 {
        return Err(Error::InvalidGeometry(format!(
            "a line needs at least 2 vertices, has {}",
            coords.len()
        )));
    }
    let target_segments = segments_of(target);
    if target_segments.is_empty() {
        return Err(Error::InvalidGeometry("the target has no segments".into()));
    }
    if end == LineEnd::Start {
        coords.reverse();
    }
    if coords[coords.len() - 1] == coords[coords.len() - 2] {
        return Err(Error::InvalidGeometry(
            "the end segment of the line has zero length".into(),
        ));
    }
    edit(&mut coords, &target_segments)?;
    if end == LineEnd::Start {
        coords.reverse();
    }
    Ok(LineString::new(coords))
}

fn crossings(
    start: Coord,
    end: Coord,
    target: &[[Coord; 2]],
) -> impl Iterator<Item = LineCrossing> {
    target
        .iter()
        .filter_map(move |[from, to]| line_crossing(start, end, *from, *to))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{MultiLineString, Point, Polygon};

    fn line(points: &[(f64, f64)]) -> LineString {
        LineString::new(points.iter().map(|(x, y)| Coord::new(*x, *y)).collect())
    }

    fn vertical_at(x: f64) -> LineString {
        line(&[(x, -5.0), (x, 5.0)])
    }

    fn target(lines: &[LineString]) -> FeatureGeometry {
        FeatureGeometry::MultiLineString(MultiLineString::new(lines.to_vec()))
    }

    #[test]
    fn extend_moves_the_chosen_end_to_the_target() {
        let short = line(&[(0.0, 0.0), (5.0, 0.0)]);
        let at_ten = FeatureGeometry::LineString(vertical_at(10.0));
        let extended = extend_line(&short, LineEnd::End, &at_ten, 0.0).unwrap();
        assert_eq!(extended, line(&[(0.0, 0.0), (10.0, 0.0)]));
        assert!(extend_line(&short, LineEnd::Start, &at_ten, 0.0).is_err());

        let behind = FeatureGeometry::LineString(vertical_at(-3.0));
        let extended = extend_line(&short, LineEnd::Start, &behind, 0.0).unwrap();
        assert_eq!(extended, line(&[(-3.0, 0.0), (5.0, 0.0)]));
    }

    #[test]
    fn extend_stops_at_the_nearest_hit() {
        let short = line(&[(0.0, 0.0), (5.0, 0.0)]);
        let expected = line(&[(0.0, 0.0), (8.0, 0.0)]);
        let two = target(&[vertical_at(12.0), vertical_at(8.0)]);
        assert_eq!(
            extend_line(&short, LineEnd::End, &two, 0.0).unwrap(),
            expected
        );

        let polygon = FeatureGeometry::Polygon(Polygon::from_coords(&[
            Coord::new(8.0, -1.0),
            Coord::new(12.0, -1.0),
            Coord::new(12.0, 1.0),
            Coord::new(8.0, 1.0),
        ]));
        assert_eq!(
            extend_line(&short, LineEnd::End, &polygon, 0.0).unwrap(),
            expected
        );
    }

    #[test]
    fn extend_from_a_target_goes_to_the_next_one() {
        let slanted = line(&[(0.0, 0.0), (0.3, 0.1)]);
        let two = target(&[vertical_at(0.7), vertical_at(1.9)]);
        let once = extend_line(&slanted, LineEnd::End, &two, 0.0).unwrap();
        let twice = extend_line(&once, LineEnd::End, &two, 0.0).unwrap();
        assert!((once.coords()[1].x - 0.7).abs() < 1e-12);
        assert!((twice.coords()[1].x - 1.9).abs() < 1e-12);
    }

    #[test]
    fn trim_cuts_the_chosen_end() {
        let long = line(&[(0.0, 0.0), (10.0, 0.0)]);
        let at_seven = FeatureGeometry::LineString(vertical_at(7.0));
        assert_eq!(
            trim_line(&long, LineEnd::End, &at_seven, 0.0).unwrap(),
            line(&[(0.0, 0.0), (7.0, 0.0)])
        );
        assert_eq!(
            trim_line(&long, LineEnd::Start, &at_seven, 0.0).unwrap(),
            line(&[(7.0, 0.0), (10.0, 0.0)])
        );
        let two = target(&[vertical_at(3.0), vertical_at(7.0)]);
        assert_eq!(
            trim_line(&long, LineEnd::End, &two, 0.0).unwrap(),
            line(&[(0.0, 0.0), (7.0, 0.0)])
        );
        let away = FeatureGeometry::LineString(vertical_at(20.0));
        assert!(trim_line(&long, LineEnd::End, &away, 0.0).is_err());
    }

    #[test]
    fn trim_skips_a_crossing_at_the_end_itself() {
        let long = line(&[(0.0, 0.0), (10.0, 0.0)]);
        let two = target(&[vertical_at(10.0), vertical_at(4.0)]);
        assert_eq!(
            trim_line(&long, LineEnd::End, &two, 0.0).unwrap(),
            line(&[(0.0, 0.0), (4.0, 0.0)])
        );
        let only_at_start = FeatureGeometry::LineString(vertical_at(0.0));
        assert!(trim_line(&long, LineEnd::End, &only_at_start, 0.0).is_err());
    }

    #[test]
    fn trim_removes_the_vertices_past_the_cut() {
        let bent = line(&[(0.0, 0.0), (4.0, 0.0), (8.0, 0.0), (8.0, 3.0)]);
        assert_eq!(
            trim_line(
                &bent,
                LineEnd::End,
                &FeatureGeometry::LineString(vertical_at(2.0)),
                0.0
            )
            .unwrap(),
            line(&[(0.0, 0.0), (2.0, 0.0)])
        );
        assert_eq!(
            trim_line(
                &bent,
                LineEnd::End,
                &FeatureGeometry::LineString(vertical_at(4.0)),
                0.0
            )
            .unwrap(),
            line(&[(0.0, 0.0), (4.0, 0.0)])
        );
    }

    #[test]
    fn a_point_target_or_a_zero_length_end_is_an_error() {
        let long = line(&[(0.0, 0.0), (10.0, 0.0)]);
        let point = FeatureGeometry::Point(Point::new(5.0, 0.0));
        assert!(trim_line(&long, LineEnd::End, &point, 0.0).is_err());

        let repeated = line(&[(0.0, 0.0), (5.0, 0.0), (5.0, 0.0)]);
        let at_ten = FeatureGeometry::LineString(vertical_at(10.0));
        assert!(extend_line(&repeated, LineEnd::End, &at_ten, 0.0).is_err());
    }

    #[test]
    fn an_end_within_the_touch_tolerance_is_on_the_target() {
        let long_way = target(&[
            vertical_at(0.0),
            vertical_at(4.0),
            vertical_at(10.0),
            vertical_at(14.0),
        ]);
        for end_x in [10.005, 9.995] {
            let forward = line(&[(2.0, 0.0), (end_x, 0.0)]);
            let backward = line(&[(end_x, 0.0), (2.0, 0.0)]);
            assert_eq!(
                extend_line(&forward, LineEnd::End, &long_way, 0.01).unwrap(),
                line(&[(2.0, 0.0), (14.0, 0.0)])
            );
            assert_eq!(
                extend_line(&backward, LineEnd::Start, &long_way, 0.01).unwrap(),
                line(&[(14.0, 0.0), (2.0, 0.0)])
            );
            assert_eq!(
                trim_line(&forward, LineEnd::End, &long_way, 0.01).unwrap(),
                line(&[(2.0, 0.0), (4.0, 0.0)])
            );
            assert_eq!(
                trim_line(&backward, LineEnd::Start, &long_way, 0.01).unwrap(),
                line(&[(4.0, 0.0), (2.0, 0.0)])
            );
        }

        let short = line(&[(2.0, 0.0), (9.995, 0.0)]);
        let extended = extend_line(&short, LineEnd::End, &long_way, 0.001).unwrap();
        assert!((extended.coords()[1].x - 10.0).abs() < 1e-12);
        let past = line(&[(2.0, 0.0), (10.005, 0.0)]);
        let trimmed = trim_line(&past, LineEnd::End, &long_way, 0.001).unwrap();
        assert!((trimmed.coords()[1].x - 10.0).abs() < 1e-12);
    }

    #[test]
    fn trim_measures_the_touch_along_the_line() {
        let returning = line(&[
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 5.0),
            (3.0, 5.0),
            (3.0, 0.005),
        ]);
        let at_three = FeatureGeometry::LineString(line(&[(3.0, -1.0), (3.004, 1.0)]));
        let trimmed = trim_line(&returning, LineEnd::End, &at_three, 0.01).unwrap();
        assert_eq!(trimmed.coords().len(), 2);
        assert!((trimmed.coords()[1].x - 3.002).abs() < 1e-12);
    }

    #[test]
    fn a_trim_cut_near_a_vertex_keeps_the_vertex() {
        let bent = line(&[(0.0, 0.0), (4.0, 0.0), (8.0, 0.0)]);
        let past_vertex = FeatureGeometry::LineString(vertical_at(4.005));
        let trimmed = trim_line(&bent, LineEnd::End, &past_vertex, 0.01).unwrap();
        assert_eq!(trimmed.coords().len(), 3);
        assert!((trimmed.coords()[2].x - 4.005).abs() < 1e-12);
    }

    #[test]
    fn a_negative_or_nan_touch_tolerance_is_an_error() {
        let long = line(&[(0.0, 0.0), (10.0, 0.0)]);
        let at_seven = FeatureGeometry::LineString(vertical_at(7.0));
        let at_twelve = FeatureGeometry::LineString(vertical_at(12.0));
        for tolerance in [-1.0, f64::NAN] {
            assert!(trim_line(&long, LineEnd::End, &at_seven, tolerance).is_err());
            assert!(extend_line(&long, LineEnd::End, &at_twelve, tolerance).is_err());
        }
    }
}
