use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize)]
pub struct Coord {
    pub x: i64,
    pub y: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisWindow {
    pub min_x: i64,
    pub max_x: i64,
    pub min_y: i64,
    pub max_y: i64,
}

pub const KING_DELTAS: [Coord; 8] = [
    Coord { x: -1, y: 1 },
    Coord { x: 0, y: 1 },
    Coord { x: 1, y: 1 },
    Coord { x: -1, y: 0 },
    Coord { x: 1, y: 0 },
    Coord { x: -1, y: -1 },
    Coord { x: 0, y: -1 },
    Coord { x: 1, y: -1 },
];

pub fn coord(x: impl Into<i64>, y: impl Into<i64>) -> Coord {
    Coord {
        x: x.into(),
        y: y.into(),
    }
}

pub fn coord_key(c: Coord) -> String {
    format!("{},{}", c.x, c.y)
}

pub fn parse_coord_key(key: &str) -> anyhow::Result<Coord> {
    let (x, y) = key
        .trim()
        .split_once(',')
        .ok_or_else(|| anyhow::anyhow!("Invalid coordinate key: {key}"))?;
    Ok(Coord {
        x: x.parse()?,
        y: y.parse()?,
    })
}

pub fn add_coord(a: Coord, b: Coord) -> Coord {
    Coord {
        x: a.x + b.x,
        y: a.y + b.y,
    }
}

pub fn subtract_coord(a: Coord, b: Coord) -> Coord {
    Coord {
        x: a.x - b.x,
        y: a.y - b.y,
    }
}

pub fn chebyshev_distance(a: Coord, b: Coord) -> i64 {
    let delta = subtract_coord(a, b);
    delta.x.abs().max(delta.y.abs())
}

pub fn sign(value: i64) -> i64 {
    value.signum()
}

pub fn gcd(a: i64, b: i64) -> i64 {
    let mut x = a.abs();
    let mut y = b.abs();
    while y != 0 {
        let next = x % y;
        x = y;
        y = next;
    }
    x
}

pub fn window_around(center: Coord, radius: i64) -> anyhow::Result<AnalysisWindow> {
    if radius < 0 {
        anyhow::bail!("Analysis window radius must be non-negative: {radius}");
    }
    Ok(AnalysisWindow {
        min_x: center.x - radius,
        max_x: center.x + radius,
        min_y: center.y - radius,
        max_y: center.y + radius,
    })
}

impl AnalysisWindow {
    /// Return the Chebyshev radius of this window (half the larger edge length).
    pub fn radius(&self) -> i64 {
        ((self.max_x - self.min_x)
            .abs()
            .max((self.max_y - self.min_y).abs()))
            / 2
    }

    /// Return the integer center of this window.
    pub fn center(&self) -> Coord {
        coord((self.min_x + self.max_x) / 2, (self.min_y + self.max_y) / 2)
    }
}

pub fn coord_in_window(c: Coord, window: AnalysisWindow) -> bool {
    c.x >= window.min_x && c.x <= window.max_x && c.y >= window.min_y && c.y <= window.max_y
}

pub fn is_boundary_square(c: Coord, window: AnalysisWindow) -> bool {
    c.x == window.min_x || c.x == window.max_x || c.y == window.min_y || c.y == window.max_y
}

pub fn coords_in_window(window: AnalysisWindow) -> Vec<Coord> {
    let mut squares = Vec::new();
    for y in window.min_y..=window.max_y {
        for x in window.min_x..=window.max_x {
            squares.push(coord(x, y));
        }
    }
    squares
}

pub fn format_coord(c: Coord) -> String {
    coord_key(c)
}

impl<'de> Deserialize<'de> for Coord {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct CoordVisitor;

        impl<'de> Visitor<'de> for CoordVisitor {
            type Value = Coord;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a coordinate as [x, y], {x, y}, or \"x,y\"")
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                parse_coord_key(value).map_err(E::custom)
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let x: CoordScalar = seq
                    .next_element()?
                    .ok_or_else(|| de::Error::invalid_length(0, &self))?;
                let y: CoordScalar = seq
                    .next_element()?
                    .ok_or_else(|| de::Error::invalid_length(1, &self))?;
                Ok(coord(x.into_i64()?, y.into_i64()?))
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut x = None;
                let mut y = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "x" => x = Some(map.next_value::<CoordScalar>()?.into_i64()?),
                        "y" => y = Some(map.next_value::<CoordScalar>()?.into_i64()?),
                        _ => {
                            let _ = map.next_value::<de::IgnoredAny>()?;
                        }
                    }
                }
                Ok(coord(
                    x.ok_or_else(|| de::Error::missing_field("x"))?,
                    y.ok_or_else(|| de::Error::missing_field("y"))?,
                ))
            }
        }

        deserializer.deserialize_any(CoordVisitor)
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum CoordScalar {
    I64(i64),
    U64(u64),
    String(String),
}

impl CoordScalar {
    fn into_i64<E>(self) -> Result<i64, E>
    where
        E: de::Error,
    {
        match self {
            CoordScalar::I64(value) => Ok(value),
            CoordScalar::U64(value) => i64::try_from(value).map_err(E::custom),
            CoordScalar::String(value) => value.parse::<i64>().map_err(E::custom),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_stable_keys_for_negative_sparse_coordinates() {
        assert_eq!(coord_key(coord(-12, 34)), "-12,34");
        assert_eq!(parse_coord_key("-12,34").unwrap(), coord(-12, 34));
    }

    #[test]
    fn computes_distances_and_windows() {
        assert_eq!(chebyshev_distance(coord(-4, 1), coord(2, -3)), 6);
        assert_eq!(gcd(24, -18), 6);
        assert_eq!(
            window_around(coord(5, -2), 3).unwrap(),
            AnalysisWindow {
                min_x: 2,
                max_x: 8,
                min_y: -5,
                max_y: 1,
            },
        );
    }

    #[test]
    fn deserializes_fixture_coordinate_forms() {
        let tuple: Coord = serde_json::from_str("[-3,\"4\"]").unwrap();
        let object: Coord = serde_json::from_str("{\"x\":\"-3\",\"y\":4}").unwrap();
        let key: Coord = serde_json::from_str("\"-3,4\"").unwrap();
        assert_eq!(tuple, coord(-3, 4));
        assert_eq!(object, coord(-3, 4));
        assert_eq!(key, coord(-3, 4));
    }
}
