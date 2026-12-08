use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

#[derive(
    Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Color {
    #[default]
    White,
    Black,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PieceType {
    King,
    Queen,
    Rook,
    Bishop,
    Knight,
    Pawn,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    pub piece_type: PieceType,
    pub color: Color,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PlacedPiece {
    pub piece_type: PieceType,
    pub color: Color,
    pub coord: crate::coord::Coord,
}

pub const PIECE_VALUES: &[(PieceType, i32)] = &[
    (PieceType::Pawn, 100),
    (PieceType::Knight, 320),
    (PieceType::Bishop, 330),
    (PieceType::Rook, 500),
    (PieceType::Queen, 900),
    (PieceType::King, 20_000),
];

pub fn piece_value(piece_type: PieceType) -> i32 {
    PIECE_VALUES
        .iter()
        .find_map(|(candidate, value)| (*candidate == piece_type).then_some(*value))
        .unwrap_or(0)
}

pub fn opposite(color: Color) -> Color {
    match color {
        Color::White => Color::Black,
        Color::Black => Color::White,
    }
}

pub fn piece_from_symbol(symbol: &str) -> anyhow::Result<Piece> {
    if symbol.chars().count() != 1 {
        anyhow::bail!("Unsupported piece symbol for first prototype: {symbol}");
    }
    let ch = symbol.chars().next().unwrap();
    let piece_type = match ch.to_ascii_uppercase() {
        'K' => PieceType::King,
        'Q' => PieceType::Queen,
        'R' => PieceType::Rook,
        'B' => PieceType::Bishop,
        'N' => PieceType::Knight,
        'P' => PieceType::Pawn,
        _ => anyhow::bail!("Unsupported piece symbol: {symbol}"),
    };
    let color = if ch.is_ascii_uppercase() {
        Color::White
    } else {
        Color::Black
    };
    Ok(Piece { piece_type, color })
}

pub fn symbol_from_piece(piece: Piece) -> &'static str {
    match (piece.color, piece.piece_type) {
        (Color::White, PieceType::King) => "K",
        (Color::White, PieceType::Queen) => "Q",
        (Color::White, PieceType::Rook) => "R",
        (Color::White, PieceType::Bishop) => "B",
        (Color::White, PieceType::Knight) => "N",
        (Color::White, PieceType::Pawn) => "P",
        (Color::Black, PieceType::King) => "k",
        (Color::Black, PieceType::Queen) => "q",
        (Color::Black, PieceType::Rook) => "r",
        (Color::Black, PieceType::Bishop) => "b",
        (Color::Black, PieceType::Knight) => "n",
        (Color::Black, PieceType::Pawn) => "p",
    }
}

pub fn format_piece(piece: Piece) -> String {
    format!("{} {}", piece.color, piece.piece_type)
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Color::White => "white",
            Color::Black => "black",
        })
    }
}

impl fmt::Display for PieceType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PieceType::King => "king",
            PieceType::Queen => "queen",
            PieceType::Rook => "rook",
            PieceType::Bishop => "bishop",
            PieceType::Knight => "knight",
            PieceType::Pawn => "pawn",
        })
    }
}

impl FromStr for Color {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "white" => Ok(Color::White),
            "black" => Ok(Color::Black),
            _ => anyhow::bail!("Unsupported color: {value}"),
        }
    }
}
