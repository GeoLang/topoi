use crate::Error;
use crate::algorithms::{closest_point_on_segment, line_crossing, point_along, rounding_distance};
use crate::buffer::ROUND_JOIN_ANGLE;
use crate::envelope::Envelope;
use crate::features::line_segments;
use crate::geometry::{Coord, LineString};
use crate::rtree::RTree;
use crate::validity::dedup;
use std::f64::consts::{FRAC_PI_2, PI};

pub fn parallel_line(line: &LineString, offset: f64) -> Result<Vec<LineString>, Error> {
    if !offset.is_finite() || offset == 0.0 {
        return Err(Error::InvalidGeometry(format!(
            "the distance of a parallel line must not be zero, got {offset}"
        )));
    }
    let source = SourceLine::new(line)?;
    let radius = offset.abs();
    let segments = offset_segments(&source, offset);
    let opposite = offset_segments(&source, -offset);

    let mut cutters: Vec<[Coord; 2]> = segments.iter().map(|s| s.ends).collect();
    cutters.extend(opposite.iter().map(|s| s.ends));
    if !source.is_closed {
        let last = source.segments.len() - 1;
        let start = source.segments[0][0];
        let end = source.segments[last][1];
        let direction = |i: usize, turn: f64| rotate(source.directions[i], turn);
        cutters.extend(line_segments(&arc(
            start,
            radius,
            direction(0, FRAC_PI_2),
            PI,
        )));
        cutters.extend(line_segments(&arc(
            end,
            radius,
            direction(last, -FRAC_PI_2),
            PI,
        )));
    }
    let cutters = SegmentIndex::new(cutters);
    let source_index = SegmentIndex::new(source.segments.clone());

    let tolerance = 1e-6 * radius + rounding_distance(line.coords());
    // arcs with 11 degree sides left gaps of up to 3 percent of the distance on 13,800 osm roads
    let longest_gap = 0.1 * radius;
    let mut chains: Vec<Vec<Coord>> = Vec::new();
    for segment in &segments {
        for [start, end] in segment.parts_outside(&cutters, &source_index, radius - tolerance) {
            if start.distance_to(&end) <= tolerance {
                continue;
            }
            let gap = chains.last().map(|chain| end_of(chain).distance_to(&start));
            match chains.last_mut().zip(gap) {
                Some((chain, gap)) if gap <= tolerance => chain.push(end),
                Some((chain, gap)) if gap <= longest_gap => chain.extend([start, end]),
                _ => chains.push(vec![start, end]),
            }
        }
    }
    if source.is_closed {
        join_around_start(&mut chains, tolerance, longest_gap);
    }
    Ok(chains.into_iter().map(LineString::new).collect())
}

struct SourceLine {
    segments: Vec<[Coord; 2]>,
    directions: Vec<Coord>,
    is_closed: bool,
}

impl SourceLine {
    fn new(line: &LineString) -> Result<Self, Error> {
        let coords = dedup(line.coords());
        if coords.len() < 2 {
            return Err(Error::InvalidGeometry(
                "a line needs at least two different points".into(),
            ));
        }
        let segments = line_segments(&coords);
        let directions = segments
            .iter()
            .map(|[a, b]| {
                let length = a.distance_to(b);
                Coord::new((b.x - a.x) / length, (b.y - a.y) / length)
            })
            .collect();
        Ok(Self {
            segments,
            directions,
            is_closed: coords.first() == coords.last(),
        })
    }
}

struct OffsetSegment {
    ends: [Coord; 2],
    arc_center: Option<Coord>,
}

fn offset_segments(source: &SourceLine, offset: f64) -> Vec<OffsetSegment> {
    let radius = offset.abs();
    let side = offset.signum();
    let count = source.segments.len();
    let turn_after = |i: usize| -> Option<f64> {
        if i + 1 == count && !source.is_closed {
            return None;
        }
        let (a, b) = (source.directions[i], source.directions[(i + 1) % count]);
        Some((a.x * b.y - a.y * b.x).atan2(a.x * b.x + a.y * b.y))
    };
    let overlap_after = |i: usize| -> f64 {
        turn_after(i).map_or(0.0, |turn| (radius * (side * turn / 2.0).tan()).max(0.0))
    };
    let before = |i: usize| (i + count - 1) % count;
    let has_room = |i: usize| {
        let [a, b] = source.segments[i];
        overlap_after(before(i)) + overlap_after(i) < a.distance_to(&b)
    };
    let trim_after = |i: usize| {
        if has_room(i) && has_room((i + 1) % count) {
            overlap_after(i)
        } else {
            0.0
        }
    };

    let mut segments = Vec::new();
    for (i, [start, end]) in source.segments.iter().enumerate() {
        let direction = source.directions[i];
        let normal = rotate(direction, side * FRAC_PI_2);
        let shifted = |from: &Coord, along: f64| {
            Coord::new(
                from.x + direction.x * along + normal.x * radius,
                from.y + direction.y * along + normal.y * radius,
            )
        };
        segments.push(OffsetSegment {
            ends: [
                shifted(start, trim_after(before(i))),
                shifted(end, -trim_after(i)),
            ],
            arc_center: None,
        });
        if let Some(turn) = turn_after(i).filter(|turn| side * turn < 0.0 || turn.abs() == PI) {
            let turn = -side * turn.abs();
            segments.extend(
                line_segments(&arc(*end, radius, normal, turn))
                    .into_iter()
                    .map(|ends| OffsetSegment {
                        ends,
                        arc_center: Some(*end),
                    }),
            );
        }
    }
    segments
}

fn rotate(direction: Coord, angle: f64) -> Coord {
    let (sin, cos) = angle.sin_cos();
    Coord::new(
        direction.x * cos - direction.y * sin,
        direction.x * sin + direction.y * cos,
    )
}

fn arc(center: Coord, radius: f64, from: Coord, turn: f64) -> Vec<Coord> {
    let steps = (turn.abs() / ROUND_JOIN_ANGLE).ceil().max(1.0) as usize;
    (0..=steps)
        .map(|k| {
            let direction = rotate(from, turn * k as f64 / steps as f64);
            Coord::new(
                center.x + radius * direction.x,
                center.y + radius * direction.y,
            )
        })
        .collect()
}

impl OffsetSegment {
    fn parts_outside(
        &self,
        cutters: &SegmentIndex,
        source: &SegmentIndex,
        radius: f64,
    ) -> Vec<[Coord; 2]> {
        let [start, end] = self.ends;
        let mut cuts = cutters.cuts_across(self.ends);
        cuts.extend([0.0, 1.0]);
        cuts.sort_by(f64::total_cmp);
        cuts.dedup();

        let mut kept: Vec<[f64; 2]> = Vec::new();
        for cut in cuts.windows(2) {
            let middle = self.on_true_arc(point_along(start, end, (cut[0] + cut[1]) / 2.0));
            if source.has_segment_within(middle, radius) {
                continue;
            }
            match kept.last_mut() {
                Some(part) if part[1] == cut[0] => part[1] = cut[1],
                _ => kept.push([cut[0], cut[1]]),
            }
        }
        kept.into_iter()
            .map(|part| part.map(|along| point_along(start, end, along)))
            .collect()
    }

    fn on_true_arc(&self, point: Coord) -> Coord {
        let Some(center) = self.arc_center else {
            return point;
        };
        let scale = center.distance_to(&self.ends[0]) / center.distance_to(&point);
        point_along(center, point, scale)
    }
}

struct SegmentIndex {
    segments: Vec<[Coord; 2]>,
    tree: RTree,
}

impl SegmentIndex {
    fn new(segments: Vec<[Coord; 2]>) -> Self {
        let envelopes: Vec<Envelope> = segments
            .iter()
            .map(|[a, b]| Envelope::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)))
            .collect();
        Self {
            segments,
            tree: RTree::new(&envelopes),
        }
    }

    fn near(&self, [a, b]: [Coord; 2], margin: f64) -> impl Iterator<Item = [Coord; 2]> {
        let envelope = Envelope::new(
            a.x.min(b.x) - margin,
            a.y.min(b.y) - margin,
            a.x.max(b.x) + margin,
            a.y.max(b.y) + margin,
        );
        self.tree
            .search(&envelope)
            .into_iter()
            .map(|i| self.segments[i])
    }

    fn cuts_across(&self, segment: [Coord; 2]) -> Vec<f64> {
        let [start, end] = segment;
        let rounding = 4.0 * rounding_distance(&segment);
        let mut cuts = Vec::new();
        for cutter in self.near(segment, rounding) {
            // segments that only touch end to end can miss each other by rounding
            for end_of_cutter in cutter {
                let closest = closest_point_on_segment(end_of_cutter, start, end);
                if closest.distance <= rounding {
                    cuts.push(closest.along);
                }
            }
            cuts.extend(
                line_crossing(start, end, cutter[0], cutter[1])
                    .filter(|crossing| crossing.is_on_both_segments())
                    .map(|crossing| crossing.along_first),
            );
        }
        cuts
    }

    fn has_segment_within(&self, point: Coord, distance: f64) -> bool {
        self.near([point; 2], distance)
            .any(|[a, b]| closest_point_on_segment(point, a, b).distance < distance)
    }
}

fn end_of(chain: &[Coord]) -> Coord {
    chain[chain.len() - 1]
}

fn join_around_start(chains: &mut Vec<Vec<Coord>>, tolerance: f64, longest_gap: f64) {
    let (Some(first), Some(last)) = (chains.first(), chains.last()) else {
        return;
    };
    let start = first[0];
    let gap = end_of(last).distance_to(&start);
    if gap > longest_gap || last.len() < 3 && chains.len() == 1 {
        return;
    }
    let mut joined = chains.pop().unwrap_or_default();
    if gap <= tolerance {
        joined.pop();
    }
    match chains.first_mut() {
        Some(first) => {
            joined.append(first);
            *first = joined;
        }
        None => {
            joined.push(start);
            chains.push(joined);
        }
    }
}
