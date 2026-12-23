//! Edits made at the same time, one after the other.
//!
//! Two edits of the same content that did not know of each other each say
//! what to do to the content as it was. [`meet`] tells each in terms of the
//! content the other leaves, so that both can be made in either order and
//! lead to the same: it is what taking back an earlier edit under later ones
//! needs, and people editing together. All that a kind of file has to say is
//! what becomes of two single steps, see [`Meets`].

/// One of two edits that meet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    A,
    B,
}

/// What decides where two edits want the same thing.
///
/// People who edit together must all decide alike, whichever change reaches
/// them first, such as by whose session has the lower number.
#[derive(Clone, Copy, Debug)]
pub struct Priority {
    /// Whose text, rows or shapes go first when both put some at one place.
    pub left: Side,
    /// Whose value stays when both set the same thing.
    pub wins: Side,
}

/// Two edits that cannot both be made: which one is not, as a whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clash {
    Loses(Side),
    /// The one that does not have [`Priority::wins`].
    Loser,
}

/// Two edits that met: each as it is after the other.
#[derive(Clone, Debug)]
pub struct Met<S> {
    pub a: Vec<S>,
    pub b: Vec<S>,
    /// Whether something the first did does not hold after the second, and
    /// the other way round.
    pub lost: (bool, bool),
}

/// A step of an edit that can be told in terms of another one's outcome.
pub trait Meets: Clone {
    /// The order the kinds of steps are in, for [`Meets::meet`] to have to
    /// say only once what becomes of two kinds.
    fn rank(&self) -> u8;

    /// Takes two steps past each other, of which this one does not have the
    /// higher rank.
    fn meet(&self, other: &Self, priority: Priority) -> Result<Met<Self>, Clash>;

    fn inverted(&self) -> Self;

    /// Whether the two can be told at a glance to have nothing to do with
    /// each other, so that both stay as they are. An edit of a long document
    /// may have to pass thousands of such.
    fn are_apart(&self, _other: &Self) -> bool {
        false
    }

    /// Puts a step at the end of others, as a part of the last one where it
    /// can be.
    fn push(steps: &mut Vec<Self>, step: Self) {
        steps.push(step);
    }
}

impl Side {
    pub fn other(self) -> Side {
        match self {
            Side::A => Side::B,
            Side::B => Side::A,
        }
    }
}

impl Priority {
    fn swapped(self) -> Priority {
        Priority {
            left: self.left.other(),
            wins: self.wins.other(),
        }
    }
}

impl Clash {
    /// The same with the two edits the other way round.
    pub fn swapped(self) -> Clash {
        match self {
            Clash::Loses(side) => Clash::Loses(side.other()),
            Clash::Loser => Clash::Loser,
        }
    }
}

impl<S> Default for Met<S> {
    /// Two that come to nothing after each other, as when both did the same.
    fn default() -> Self {
        Met {
            a: Vec::new(),
            b: Vec::new(),
            lost: (false, false),
        }
    }
}

impl<S> Met<S> {
    /// Two steps that hold as well after each other, told anew.
    pub fn new(a: impl Into<Vec<S>>, b: impl Into<Vec<S>>) -> Met<S> {
        Met {
            a: a.into(),
            b: b.into(),
            lost: (false, false),
        }
    }

    /// Two steps that have nothing to do with each other.
    pub fn both(a: S, b: S) -> Met<S> {
        Met::new([a], [b])
    }

    /// Two that set the same thing, each as it is after the other: only the
    /// one that wins stays, and neither if they are `equal`.
    pub fn one_of(a: S, b: S, equal: bool, priority: Priority) -> Met<S> {
        let (a, b) = match (equal, priority.wins) {
            (true, _) => (Vec::new(), Vec::new()),
            (_, Side::A) => (vec![a], Vec::new()),
            (_, Side::B) => (Vec::new(), vec![b]),
        };
        let lost = (!equal && a.is_empty(), !equal && b.is_empty());
        Met { a, b, lost }
    }

    /// The same, but something each did does not hold after the other.
    pub fn losing(self) -> Met<S> {
        Met {
            lost: (true, true),
            ..self
        }
    }

    /// The same with the two edits the other way round.
    pub fn swapped(self) -> Met<S> {
        Met {
            a: self.b,
            b: self.a,
            lost: (self.lost.1, self.lost.0),
        }
    }
}

/// Takes the steps of two edits past each other.
pub fn meet<S: Meets>(a: &[S], b: &[S], priority: Priority) -> Result<Met<S>, Clash> {
    let mut met = Met::new([], b);
    for step in a {
        let mut one = vec![step.clone()];
        let mut rest = Vec::with_capacity(met.b.len());
        for next in std::mem::take(&mut met.b) {
            if one.iter().all(|step| step.are_apart(&next)) {
                S::push(&mut rest, next);
                continue;
            }
            let past = match one.as_slice() {
                [step] if step.rank() <= next.rank() => step.meet(&next, priority)?,
                [step] => {
                    let met = next.meet(step, priority.swapped());
                    met.map(Met::swapped).map_err(Clash::swapped)?
                }
                steps => meet(steps, &[next], priority)?,
            };
            one = past.a;
            past.b.into_iter().for_each(|step| S::push(&mut rest, step));
            met.lost.0 |= past.lost.0;
            met.lost.1 |= past.lost.1;
        }
        one.into_iter().for_each(|step| S::push(&mut met.a, step));
        met.b = rest;
    }
    Ok(met)
}

/// [`meet`] for two whole edits: of two that cannot both be made, the one
/// that loses is as if it had never been.
pub fn meet_or_drop<S: Meets>(a: &[S], b: &[S], priority: Priority) -> (Vec<S>, Vec<S>) {
    // Takes one back and makes the other in its place.
    let instead = |gone: &[S], made: &[S]| {
        let back = gone.iter().rev().map(S::inverted);
        back.chain(made.iter().cloned()).collect()
    };
    match meet(a, b, priority) {
        Ok(met) => (met.a, met.b),
        Err(clash) => {
            let loses = match clash {
                Clash::Loses(side) => side,
                Clash::Loser => priority.wins.other(),
            };
            match loses {
                Side::A => (Vec::new(), instead(a, b)),
                Side::B => (instead(b, a), Vec::new()),
            }
        }
    }
}

/// Turns steps that were not made into those that do the same after `next`.
/// Gives `false`, for [`Undoable::carry`](crate::Undoable::carry), if
/// something `next` did would be lost with them.
pub fn carry<S: Meets>(steps: &mut Vec<S>, next: &[S]) -> bool {
    let priority = Priority {
        left: Side::A,
        wins: Side::B,
    };
    match meet(steps, next, priority) {
        Ok(met) => {
            *steps = met.a;
            !met.lost.1
        }
        Err(_) => false,
    }
}
