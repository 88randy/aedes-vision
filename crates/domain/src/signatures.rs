//! Signatures drawn with a finger, a pen or a mouse on what people hand over and receive.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::inventory::{MovementKind, Unit};

/// The box where people sign. A drawing is kept as lines, so it prints sharp at any size.
pub const WIDTH: u16 = 600;
pub const HEIGHT: u16 = 300;
pub const MAX_POINTS: usize = 1500;
/// Less ink than this is a touch by accident.
const LEAST_INK: f64 = 100.0;

/// Each line, from where the finger touched to where it left.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drawing(pub Vec<Vec<(u16, u16)>>);

impl Drawing {
    pub fn points(&self) -> usize {
        self.0.iter().map(Vec::len).sum()
    }

    pub fn check(&self) -> Result<(), &'static str> {
        let inside =
            self.0.iter().all(|line| !line.is_empty() && line.iter().all(|(x, y)| *x <= WIDTH && *y <= HEIGHT));
        let length = |(a, b): (&(u16, u16), &(u16, u16))| {
            (f64::from(a.0) - f64::from(b.0)).hypot(f64::from(a.1) - f64::from(b.1))
        };
        let ink: f64 = self.0.iter().flat_map(|line| line.iter().zip(line.iter().skip(1))).map(length).sum();
        if inside && self.points() <= MAX_POINTS && ink >= LEAST_INK { Ok(()) } else { Err("invalid_signature") }
    }

    /// For the `d` of an SVG path. A line of one point is a dot.
    pub fn path(&self) -> String {
        let mut path = String::new();
        for line in &self.0 {
            for (i, (x, y)) in line.iter().enumerate() {
                path.push_str(&format!("{}{x} {y}", if i == 0 { 'M' } else { 'L' }));
            }
            if line.len() == 1 {
                path.push_str("h0");
            }
        }
        path
    }
}

/// What is signed. Its number finds it together with the kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Paper {
    /// An operation of the inventory.
    Voucher,
    /// The paper of responsibility of a motorcycle.
    Loan,
    /// The same paper, when the motorcycle comes back.
    Return,
}

impl Paper {
    pub const ALL: [Self; 3] = [Self::Voucher, Self::Loan, Self::Return];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Voucher => "voucher",
            Self::Loan => "loan",
            Self::Return => "return",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|paper| paper.as_str() == value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Gives,
    Receives,
    /// Nobody else takes part, like when a shelf is counted.
    Records,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gives => "gives",
            Self::Receives => "receives",
            Self::Records => "records",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [Self::Gives, Self::Receives, Self::Records].into_iter().find(|side| side.as_str() == value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signature {
    pub by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    /// Whose session was open when it was signed on a screen. Missing when it was the phone of the person.
    pub in_front_of: Option<String>,
    pub drawing: Drawing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signer {
    pub side: Side,
    /// Missing while anyone of the center that receives can sign.
    pub name: Option<String>,
    /// Whether this is who the paper waits for, and not who made it.
    pub is_awaited: bool,
    /// Whether it can be signed on this screen, by who is using it or in front of them.
    pub can_sign: bool,
    pub signature: Option<Signature>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewSignature {
    pub side: Side,
    pub drawing: Drawing,
}

/// A paper without the signature of who had to sign it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unsigned {
    pub paper: Paper,
    pub folio: i32,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub side: Side,
    /// Missing when goods come from another center.
    pub person_name: Option<String>,
}

/// The newest ones, and how many there are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsignedList {
    pub total: i64,
    pub rows: Vec<Unsigned>,
}

/// What the phone shows before signing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldPaper {
    pub folio: i32,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub side: Side,
    /// Who handed it over, or received it back.
    pub other_name: String,
    pub content: PaperContent,
}

impl FieldPaper {
    pub fn paper(&self) -> Paper {
        match self.content {
            PaperContent::Voucher { .. } => Paper::Voucher,
            PaperContent::Loan { .. } => Paper::Loan,
            PaperContent::Return { .. } => Paper::Return,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "paper", rename_all = "snake_case")]
pub enum PaperContent {
    Voucher { lines: Vec<PaperLine> },
    Loan { motorcycle: String, odometer: i32, note: Option<String>, terms: String },
    Return { motorcycle: String, odometer: i32, note: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaperLine {
    pub kind: MovementKind,
    pub supply_name: String,
    pub lot_code: String,
    pub quantity: i32,
    pub unit: Unit,
}

/// Signed on a phone, perhaps without signal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureRecord {
    pub id: Uuid,
    pub paper: Paper,
    pub folio: i32,
    pub drawing: Drawing,
    #[serde(with = "time::serde::rfc3339")]
    pub device_time: OffsetDateTime,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_touch_by_accident_is_not_a_signature() {
        let real = Drawing(vec![vec![(10, 100), (80, 40), (150, 120)], vec![(200, 90)]]);
        assert_eq!(real.check(), Ok(()));
        for wrong in [
            vec![],
            vec![vec![(10, 10)]],
            vec![vec![(10, 10), (30, 10)]],
            vec![vec![(10, 10), (WIDTH + 1, 10)]],
            vec![vec![(10, 10), (300, HEIGHT + 1)]],
            vec![vec![(10, 10), (300, 10)], vec![]],
            vec![[(0, 0), (600, 0)].repeat(MAX_POINTS)],
        ] {
            assert_eq!(Drawing(wrong).check(), Err("invalid_signature"));
        }
    }

    #[test]
    fn a_drawing_becomes_lines() {
        assert_eq!(Drawing(vec![vec![(1, 2), (3, 4)], vec![(5, 6)]]).path(), "M1 2L3 4M5 6h0");
    }
}
