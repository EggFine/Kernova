//! The settings of an object over a sheet's cells, as edits record them: one
//! by one. See [`Attribute`].

use crate::objects::{Traced, trace, trace_moved};
use crate::rearrange::{Follow, Rearrange};
use crate::{Anchor, Object, ObjectId, ObjectKind, SheetId, SheetShape, Step};
use kernova_chart::ChartAttribute;
use kernova_document::ImageId;
use kernova_history::{Attribute, Change, Priority, attributes};
use kernova_shapes::{GeometryAttribute, PictureAttribute, TextDelta};

attributes! {
    /// A setting of an object. The text of a shape is recorded by itself.
    ObjectAttribute of Object, all Object {
        id: _, name, description, anchor, rotation, flip_h, flip_v, layer, hidden, unprinted,
        unlocked, kind,
    } =>
    Name(String) = name;
    Description(String) = description;
    Anchor(Anchor) = anchor;
    Rotation(f64) = rotation;
    FlipH(bool) = flip_h;
    FlipV(bool) = flip_v;
    Layer(i64) = layer;
    Hidden(bool) = hidden;
    Unprinted(bool) = unprinted;
    Unlocked(bool) = unlocked;
    @in Kind(KindAttribute) = kind;
}

/// A setting of what an object is. An object never becomes one of another
/// kind.
#[derive(Clone, Debug, PartialEq)]
pub enum KindAttribute {
    Shape(GeometryAttribute),
    /// The cell a shape's text comes from.
    TextFrom(String),
    Picture(PictureAttribute),
    Chart(ChartAttribute),
}

impl Attribute for KindAttribute {
    type Owner = ObjectKind;

    fn compare(old: &ObjectKind, new: &ObjectKind, changes: &mut Vec<Change<Self>>) {
        use KindAttribute as A;
        fn note<P: Attribute>(
            (old, new): (&P::Owner, &P::Owner),
            setting: impl Fn(P) -> KindAttribute,
            changes: &mut Vec<Change<KindAttribute>>,
        ) {
            let of = P::changes(old, new).into_iter();
            changes.extend(of.map(|change| Change::new(setting(change.old), setting(change.new))));
        }
        match (old, new) {
            (ObjectKind::Shape(old), ObjectKind::Shape(new)) => {
                let SheetShape {
                    geometry,
                    text_from,
                } = &**old;
                note((geometry, &new.geometry), A::Shape, changes);
                if *text_from != new.text_from {
                    changes.push(Change::new(
                        A::TextFrom(text_from.clone()),
                        A::TextFrom(new.text_from.clone()),
                    ));
                }
            }
            (ObjectKind::Picture(old), ObjectKind::Picture(new)) => {
                note((&**old, &**new), A::Picture, changes);
            }
            (ObjectKind::Chart(old), ObjectKind::Chart(new)) => {
                note((&**old, &**new), A::Chart, changes);
            }
            _ => debug_assert!(false, "an object of another kind is another object"),
        }
    }

    fn of(&self, kind: &ObjectKind) -> Self {
        use KindAttribute as A;
        match (self, kind) {
            (A::Shape(setting), ObjectKind::Shape(shape)) => A::Shape(setting.of(&shape.geometry)),
            (A::TextFrom(_), ObjectKind::Shape(shape)) => A::TextFrom(shape.text_from.clone()),
            (A::Picture(setting), ObjectKind::Picture(picture)) => A::Picture(setting.of(picture)),
            (A::Chart(setting), ObjectKind::Chart(chart)) => A::Chart(setting.of(chart)),
            // A step is only made on what it is for: see `Object::make`.
            _ => self.clone(),
        }
    }

    fn put(&self, kind: &mut ObjectKind) {
        use KindAttribute as A;
        match (self, kind) {
            (A::Shape(setting), ObjectKind::Shape(shape)) => setting.put(&mut shape.geometry),
            (A::TextFrom(from), ObjectKind::Shape(shape)) => shape.text_from.clone_from(from),
            (A::Picture(setting), ObjectKind::Picture(picture)) => setting.put(picture),
            (A::Chart(setting), ObjectKind::Chart(chart)) => setting.put(chart),
            _ => {}
        }
    }

    fn is_same_setting(&self, other: &Self) -> bool {
        use KindAttribute as A;
        match (self, other) {
            (A::Shape(a), A::Shape(b)) => a.is_same_setting(b),
            (A::TextFrom(_), A::TextFrom(_)) => true,
            (A::Picture(a), A::Picture(b)) => a.is_same_setting(b),
            (A::Chart(a), A::Chart(b)) => a.is_same_setting(b),
            _ => false,
        }
    }
}

impl KindAttribute {
    fn is_of(&self, kind: &ObjectKind) -> bool {
        use KindAttribute as A;
        matches!(
            (self, kind),
            (A::Shape(_) | A::TextFrom(_), ObjectKind::Shape(_))
                | (A::Picture(_), ObjectKind::Picture(_))
                | (A::Chart(_), ObjectKind::Chart(_))
        )
    }

    /// Something of its kind with little more than what this sets.
    fn alone(&self) -> ObjectKind {
        let mut kind = match self {
            KindAttribute::Shape(_) | KindAttribute::TextFrom(_) => {
                ObjectKind::Shape(Box::default())
            }
            KindAttribute::Picture(_) => ObjectKind::Picture(Box::new(kernova_shapes::Picture {
                image: ImageId(0),
                crop: kernova_shapes::Crop::default(),
            })),
            KindAttribute::Chart(setting) => ObjectKind::Chart(Box::new(setting.alone())),
        };
        self.put(&mut kind);
        kind
    }
}

impl ObjectAttribute {
    fn chart(&self) -> Option<&ChartAttribute> {
        match self {
            ObjectAttribute::Kind(KindAttribute::Chart(setting)) => Some(setting),
            _ => None,
        }
    }

    /// See [`ChartAttribute::is_list`].
    pub(crate) fn is_list(&self) -> bool {
        self.chart().is_some_and(ChartAttribute::is_list)
    }

    /// A change to a setting of a chart, with what it says of that setting.
    fn of_chart(change: &Change<Self>) -> Option<Change<ChartAttribute>> {
        let (old, new) = change.old.chart().zip(change.new.chart())?;
        Some(Change::new(old.clone(), new.clone()))
    }

    fn to_chart(change: Change<ChartAttribute>) -> Change<Self> {
        let of = |setting| ObjectAttribute::Kind(KindAttribute::Chart(setting));
        Change::new(of(change.old), of(change.new))
    }

    /// See [`ChartAttribute::taking`].
    pub(crate) fn taking(whole: &Change<Self>, part: &Change<Self>) -> Option<Change<Self>> {
        let (whole, part) = Self::of_chart(whole).zip(Self::of_chart(part))?;
        ChartAttribute::taking(&whole, &part).map(Self::to_chart)
    }

    /// See [`ChartAttribute::lists_meet`].
    pub(crate) fn lists_meet(
        a: &Change<Self>,
        b: &Change<Self>,
        priority: Priority,
    ) -> Option<[Change<Self>; 2]> {
        let (a, b) = Self::of_chart(a).zip(Self::of_chart(b))?;
        let met = ChartAttribute::lists_meet(&a, &b, (priority.left, priority.wins))?;
        Some(met.map(Self::to_chart))
    }

    /// An object with little more than what this sets, which no change to
    /// the rows and columns moves unless this says where it is.
    fn alone(&self) -> Object {
        let kind = match self {
            ObjectAttribute::Kind(kind) => kind.alone(),
            _ => ObjectKind::Shape(Box::default()),
        };
        let by_the_sheet = Anchor::Page {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        };
        let mut object = Object::new("", by_the_sheet, kind);
        self.put(&mut object);
        object
    }

    /// The pictures it shows.
    pub(crate) fn images(&self) -> Vec<ImageId> {
        match self {
            ObjectAttribute::Kind(_) => self.alone().images(),
            _ => Vec::new(),
        }
    }

    /// The setting of an object on the sheet `on` before and after a change
    /// that formulas follow.
    pub(crate) fn trace(&self, on: SheetId, follows: &[Follow]) -> TracedSetting {
        self.traced(|object| trace(object, on, follows))
    }

    /// The same for a change that moves cells.
    pub(crate) fn trace_moved(&self, on: SheetId, step: &Rearrange) -> TracedSetting {
        let traced = self.traced(|object| trace_moved(object, on, step));
        let ObjectAttribute::Anchor(anchor) = self else {
            return traced;
        };
        if traced.after.is_some() {
            return traced;
        }
        // The cells it was put on go: it stays, on those next to them.
        let beside = ObjectAttribute::Anchor(anchor.beside(&step.change));
        TracedSetting {
            first: vec![Change::new(self.clone(), beside.clone())],
            lossy: true,
            ..beside.traced(|object| trace_moved(object, on, step))
        }
    }

    fn traced(&self, trace: impl Fn(&Object) -> Traced) -> TracedSetting {
        let object = self.alone();
        let traced = trace(&object);
        let before = traced.before.as_ref();
        TracedSetting {
            first: before.map_or(Vec::new(), |before| Self::changes(&object, before)),
            after: traced.after.map(|after| self.of(&after)),
            lossy: traced.lossy,
        }
    }
}

/// [`Traced`] for one setting.
pub(crate) struct TracedSetting {
    /// What must be done to it before the change for nothing to be lost.
    pub first: Vec<Change<ObjectAttribute>>,
    pub after: Option<ObjectAttribute>,
    pub lossy: bool,
}

impl Object {
    /// Makes a change, or gives `false` if it is not for this object.
    pub(crate) fn make(&mut self, change: &Change<ObjectAttribute>) -> bool {
        let fits = match &change.old {
            ObjectAttribute::Kind(setting) => setting.is_of(&self.kind),
            _ => true,
        };
        fits && kernova_history::make(change, self)
    }

    /// Makes a step that changes this object, such as one that is taken
    /// off.
    pub(crate) fn take(&mut self, step: &Step) -> bool {
        match step {
            Step::SetObject { change, .. } => self.make(change),
            Step::ObjectText { delta, .. } => self.make_text(delta),
            _ => false,
        }
    }

    /// Makes a change to the text of a shape.
    pub(crate) fn make_text(&mut self, delta: &TextDelta) -> bool {
        let ObjectKind::Shape(shape) = &mut self.kind else {
            return false;
        };
        let paragraphs = &mut shape.geometry.text.paragraphs;
        match delta.apply(paragraphs) {
            Some(made) => {
                *paragraphs = made;
                true
            }
            None => false,
        }
    }
}

/// The steps that turn an object into another version of it, put it over the
/// cells or take it off.
pub(crate) fn object_steps(
    sheet: SheetId,
    old: Option<&Object>,
    new: Option<&Object>,
) -> Vec<Step> {
    let (Some(old), Some(new)) = (old, new) else {
        let boxed = |object: Option<&Object>| object.cloned().map(Box::new);
        let step = Step::Object {
            sheet,
            old: boxed(old),
            new: boxed(new),
        };
        return (old.is_some() || new.is_some())
            .then_some(step)
            .into_iter()
            .collect();
    };
    let id: ObjectId = old.id;
    let set = |change| Step::SetObject {
        sheet,
        object: id,
        change: Box::new(change),
    };
    let changes = ObjectAttribute::changes(old, new).into_iter();
    let mut steps: Vec<Step> = changes.map(set).collect();
    if let (Some(old), Some(new)) = (old.shape(), new.shape()) {
        let text = |shape: &'_ SheetShape| shape.geometry.text.paragraphs.clone();
        let (old, new) = (text(old), text(new));
        if old != new {
            steps.push(Step::ObjectText {
                sheet,
                object: id,
                delta: TextDelta::between(&old, &new),
            });
        }
    }
    steps
}
