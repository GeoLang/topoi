use crate::error::Error;
use crate::geojson::FeatureGeometry;
use crate::geometry::{
    Coord, LineString, MultiLineString, MultiPoint, MultiPolygon, Point, Polygon, Ring,
};

pub fn read_wkt(text: &str) -> Result<FeatureGeometry, Error> {
    let mut wkt = Wkt { text, pos: 0 };
    let geometry = wkt.geometry()?;
    match wkt.token() {
        None => Ok(geometry),
        Some(token) => Err(wkt.error(&format!("text after the geometry: {token}"))),
    }
}

struct Wkt<'a> {
    text: &'a str,
    pos: usize,
}

impl<'a> Wkt<'a> {
    fn error(&self, message: &str) -> Error {
        Error::ParseError(format!("wkt at byte {}: {message}", self.pos))
    }

    fn peek(&self) -> Option<&'a str> {
        let rest = self.text[self.pos..].trim_start();
        let first = rest.chars().next()?;
        let length = match first {
            '(' | ')' | ',' => 1,
            _ => rest
                .find(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ','))
                .unwrap_or(rest.len()),
        };
        Some(&rest[..length])
    }

    fn token(&mut self) -> Option<&'a str> {
        let token = self.peek()?;
        let start = self.text.len() - self.text[self.pos..].trim_start().len();
        self.pos = start + token.len();
        Some(token)
    }

    fn expect(&mut self, expected: &str) -> Result<(), Error> {
        match self.token() {
            Some(token) if token == expected => Ok(()),
            Some(token) => Err(self.error(&format!("expected {expected}, found {token}"))),
            None => Err(self.error(&format!("expected {expected}, found the end"))),
        }
    }

    fn next_is(&self, expected: &str) -> bool {
        self.peek()
            .is_some_and(|token| token.eq_ignore_ascii_case(expected))
    }

    fn number(&mut self) -> Result<f64, Error> {
        let token = self.token().unwrap_or_default();
        token
            .parse()
            .map_err(|_| self.error(&format!("expected a number, found {token:?}")))
    }

    fn coord(&mut self) -> Result<Coord, Error> {
        let coord = Coord::new(self.number()?, self.number()?);
        for _ in 0..2 {
            if self
                .peek()
                .is_some_and(|token| token.parse::<f64>().is_ok())
            {
                self.number()?;
            }
        }
        Ok(coord)
    }

    fn list<T>(
        &mut self,
        mut item: impl FnMut(&mut Self) -> Result<T, Error>,
    ) -> Result<Vec<T>, Error> {
        self.expect("(")?;
        let mut items = vec![item(self)?];
        while self.next_is(",") {
            self.token();
            items.push(item(self)?);
        }
        self.expect(")")?;
        Ok(items)
    }

    fn coords(&mut self) -> Result<Vec<Coord>, Error> {
        self.list(Self::coord)
    }

    fn polygon(&mut self) -> Result<Polygon, Error> {
        let mut rings = self.list(Self::coords)?.into_iter().map(Ring::new);
        let exterior = rings.next().expect("list returns at least one item");
        Ok(Polygon::new(exterior, rings.collect()))
    }

    fn multipoint_member(&mut self) -> Result<Point, Error> {
        // gdal reads multipoint members with or without their own parentheses
        if !self.next_is("(") {
            return Ok(Point(self.coord()?));
        }
        self.token();
        let coord = self.coord()?;
        self.expect(")")?;
        Ok(Point(coord))
    }

    fn geometry(&mut self) -> Result<FeatureGeometry, Error> {
        let kind = self
            .token()
            .ok_or_else(|| self.error("no geometry"))?
            .to_ascii_uppercase();
        if ["Z", "M", "ZM"].iter().any(|keyword| self.next_is(keyword)) {
            self.token();
        }
        if self.next_is("EMPTY") {
            self.token();
            return Ok(FeatureGeometry::GeometryCollection(Vec::new()));
        }
        match kind.as_str() {
            "POINT" => {
                self.expect("(")?;
                let coord = self.coord()?;
                self.expect(")")?;
                Ok(FeatureGeometry::Point(Point(coord)))
            }
            "LINESTRING" => Ok(FeatureGeometry::LineString(LineString::new(self.coords()?))),
            "POLYGON" => Ok(FeatureGeometry::Polygon(self.polygon()?)),
            "MULTIPOINT" => Ok(FeatureGeometry::MultiPoint(MultiPoint::new(
                self.list(Self::multipoint_member)?,
            ))),
            "MULTILINESTRING" => Ok(FeatureGeometry::MultiLineString(MultiLineString::new(
                self.list(|wkt| wkt.coords().map(LineString::new))?,
            ))),
            "MULTIPOLYGON" => Ok(FeatureGeometry::MultiPolygon(MultiPolygon::new(
                self.list(Self::polygon)?,
            ))),
            "GEOMETRYCOLLECTION" => Ok(FeatureGeometry::GeometryCollection(
                self.list(Self::geometry)?,
            )),
            _ => Err(self.error(&format!("unknown geometry type {kind}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coords(pairs: &[(f64, f64)]) -> Vec<Coord> {
        pairs.iter().map(|&(x, y)| Coord::new(x, y)).collect()
    }

    #[test]
    fn every_type_reads_with_z_and_m_dropped() {
        let line = LineString::new(coords(&[(0.0, 0.0), (1.5, -2.0)]));
        let shell = coords(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 0.0)]);
        let hole = coords(&[(1.0, 1.0), (2.0, 1.0), (2.0, 2.0), (1.0, 1.0)]);
        let polygon = Polygon::new(Ring::new(shell), vec![Ring::new(hole)]);
        let cases = [
            ("point (1 2)", FeatureGeometry::Point(Point::new(1.0, 2.0))),
            (
                "POINT Z (1 2 3)",
                FeatureGeometry::Point(Point::new(1.0, 2.0)),
            ),
            (
                "POINT ZM (1 2 3 4)",
                FeatureGeometry::Point(Point::new(1.0, 2.0)),
            ),
            (
                "POINT (1 2 3)",
                FeatureGeometry::Point(Point::new(1.0, 2.0)),
            ),
            (
                "LINESTRING M (0 0 7,1.5 -2 7)",
                FeatureGeometry::LineString(line.clone()),
            ),
            (
                "POLYGON ((0 0,4 0,4 4,0 0),(1 1,2 1,2 2,1 1))",
                FeatureGeometry::Polygon(polygon.clone()),
            ),
            (
                "MULTIPOINT ((1 2),(3 4))",
                FeatureGeometry::MultiPoint(MultiPoint::new(vec![
                    Point::new(1.0, 2.0),
                    Point::new(3.0, 4.0),
                ])),
            ),
            (
                "MULTIPOINT (1 2, 3 4)",
                FeatureGeometry::MultiPoint(MultiPoint::new(vec![
                    Point::new(1.0, 2.0),
                    Point::new(3.0, 4.0),
                ])),
            ),
            (
                "MULTILINESTRING ((0 0,1.5 -2))",
                FeatureGeometry::MultiLineString(MultiLineString::new(vec![line.clone()])),
            ),
            (
                "MULTIPOLYGON (((0 0,4 0,4 4,0 0),(1 1,2 1,2 2,1 1)))",
                FeatureGeometry::MultiPolygon(MultiPolygon::new(vec![polygon])),
            ),
            (
                "GEOMETRYCOLLECTION (POINT (1 2),LINESTRING (0 0,1.5 -2))",
                FeatureGeometry::GeometryCollection(vec![
                    FeatureGeometry::Point(Point::new(1.0, 2.0)),
                    FeatureGeometry::LineString(line),
                ]),
            ),
            (
                "POLYGON EMPTY",
                FeatureGeometry::GeometryCollection(Vec::new()),
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(read_wkt(text).unwrap(), expected, "{text}");
        }
    }

    #[test]
    fn malformed_text_fails() {
        for text in [
            "",
            "POINT (1)",
            "POINT (1 2",
            "CIRCULARSTRING (0 0,1 1,2 0)",
            "POINT (1 2) x",
        ] {
            assert!(read_wkt(text).is_err(), "{text}");
        }
    }
}
