use crate::Error;
use crate::envelope::Envelope;
use crate::features::{geometry_envelope, lines_of, polygons_of, unsupported};
use crate::geojson::{Feature, FeatureCollection, FeatureGeometry};
use crate::geometry::{Coord, Polygon};
use crate::parcel::split_by_lines;
use crate::rtree::RTree;

pub fn fc_cut_areas(
    areas: &FeatureCollection,
    lines: &FeatureCollection,
) -> Result<FeatureCollection, Error> {
    let mut cuts: Vec<Vec<Coord>> = Vec::new();
    for line in &lines.features {
        let Some(geometry) = &line.geometry else {
            continue;
        };
        let parts = lines_of(geometry, "the cut")?.iter();
        cuts.extend(
            parts
                .filter(|part| part.coords().len() >= 2)
                .map(|part| part.coords().to_vec()),
        );
    }
    let envelopes: Vec<Envelope> = cuts
        .iter()
        .filter_map(|line| Envelope::from_coords(line))
        .collect();
    let rtree = RTree::new(&envelopes);

    let mut features = Vec::new();
    for (index, area) in areas.features.iter().enumerate() {
        let Some(geometry) = &area.geometry else {
            features.push(area.clone());
            continue;
        };
        let polygons =
            polygons_of(geometry).ok_or_else(|| unsupported(index, geometry, "the cut"))?;
        let near = geometry_envelope(geometry)
            .map(|envelope| rtree.search(&envelope))
            .unwrap_or_default();
        if near.is_empty() {
            features.push(area.clone());
            continue;
        }
        let near: Vec<Vec<Coord>> = near.into_iter().map(|line| cuts[line].clone()).collect();
        let pieces: Vec<Polygon> = polygons
            .iter()
            .flat_map(|polygon| {
                let pieces = split_by_lines(polygon, &near);
                // a cut from the edge to a hole leaves one piece, whose ring runs along the line twice
                match pieces.polygons() {
                    [_] => vec![polygon.clone()],
                    several => several.to_vec(),
                }
            })
            .collect();
        if pieces.len() == polygons.len() {
            features.push(area.clone());
            continue;
        }
        features.extend(pieces.into_iter().map(|piece| Feature {
            id: None,
            geometry: Some(FeatureGeometry::Polygon(piece)),
            properties: area.properties.clone(),
        }));
    }
    Ok(FeatureCollection { features })
}
