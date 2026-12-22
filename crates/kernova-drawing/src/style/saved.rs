//! How fills and the ends of lines are saved: the plain ones as Kernova's
//! presentations always had them, so that those still read and write the
//! same.

use super::{EndSize, Fill, Gradient, LineEnd, LineEndKind, PatternFill, PictureFill};
use kernova_theme::Color;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// `"none"`, a colour, or `{"gradient": …}` and the like.
#[derive(Deserialize)]
#[serde(untagged)]
enum Saved {
    Nothing(Nothing),
    Made(Made),
    Solid(Color),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Nothing {
    None,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Made {
    Gradient(Gradient),
    Pattern(PatternFill),
    Picture(PictureFill),
}

/// [`Made`] without its own copy of what it is made of.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum MadeOf<'a> {
    Gradient(&'a Gradient),
    Pattern(&'a PatternFill),
    Picture(&'a PictureFill),
}

impl Serialize for Fill {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Fill::None => Nothing::None.serialize(serializer),
            Fill::Solid(color) => color.serialize(serializer),
            Fill::Gradient(gradient) => MadeOf::Gradient(gradient).serialize(serializer),
            Fill::Pattern(pattern) => MadeOf::Pattern(pattern).serialize(serializer),
            Fill::Picture(picture) => MadeOf::Picture(picture).serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for Fill {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match Saved::deserialize(deserializer)? {
            Saved::Nothing(Nothing::None) => Fill::None,
            Saved::Solid(color) => Fill::Solid(color),
            Saved::Made(Made::Gradient(gradient)) => Fill::Gradient(gradient),
            Saved::Made(Made::Pattern(pattern)) => Fill::Pattern(pattern),
            Saved::Made(Made::Picture(picture)) => Fill::Picture(picture),
        })
    }
}

/// An end of a size of its own.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sized {
    kind: LineEndKind,
    #[serde(default)]
    width: EndSize,
    #[serde(default)]
    length: EndSize,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SavedEnd {
    Kind(LineEndKind),
    Sized(Sized),
}

impl Serialize for LineEnd {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let LineEnd {
            kind,
            width,
            length,
        } = *self;
        if self.is_plain() {
            return kind.serialize(serializer);
        }
        let sized = Sized {
            kind,
            width,
            length,
        };
        sized.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for LineEnd {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match SavedEnd::deserialize(deserializer)? {
            SavedEnd::Kind(kind) => kind.into(),
            SavedEnd::Sized(sized) => LineEnd {
                kind: sized.kind,
                width: sized.width,
                length: sized.length,
            },
        })
    }
}
