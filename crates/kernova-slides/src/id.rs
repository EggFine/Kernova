use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Stable identifier of a slide.
///
/// A slide keeps its id while it is edited, moved or reordered, so the
/// editor, AI tools and MCP clients can keep addressing the same slide.
/// Displayed and parsed as `s<number>`, for example `s3`. Ids are stable
/// within a presentation and its native file; a PPTX file does not keep
/// them, so importing one numbers its slides afresh.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SlideId(pub u64);

impl fmt::Display for SlideId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "s{}", self.0)
    }
}

impl FromStr for SlideId {
    type Err = std::num::ParseIntError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.strip_prefix('s').unwrap_or(s).parse().map(SlideId)
    }
}

/// Stable identifier of a shape, unique in the whole presentation rather
/// than in its slide.
///
/// Displayed and parsed as `sh<number>`, for example `sh12`. Like
/// [`SlideId`], it is stable within a presentation but not kept by PPTX.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ShapeId(pub u64);

impl fmt::Display for ShapeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "sh{}", self.0)
    }
}

impl FromStr for ShapeId {
    type Err = std::num::ParseIntError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.strip_prefix("sh").unwrap_or(s).parse().map(ShapeId)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_through_text() {
        assert_eq!(SlideId(3).to_string(), "s3");
        assert_eq!("s3".parse::<SlideId>(), Ok(SlideId(3)));
        assert_eq!("3".parse::<SlideId>(), Ok(SlideId(3)));
        assert_eq!(ShapeId(12).to_string(), "sh12");
        assert_eq!("sh12".parse::<ShapeId>(), Ok(ShapeId(12)));
        assert_eq!("12".parse::<ShapeId>(), Ok(ShapeId(12)));
        // The two kinds are not mistaken for each other.
        assert!("sh12".parse::<SlideId>().is_err());
        assert!("s12".parse::<ShapeId>().is_err());
        assert!("sx".parse::<SlideId>().is_err());
    }
}
