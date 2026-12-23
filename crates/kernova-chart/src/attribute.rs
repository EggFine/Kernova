//! The settings of a chart, as edits record them: one by one. See
//! [`Attribute`].
//!
//! Series and axes are told apart by their ids, so that a colour someone
//! gives a series stays with it whatever others put in, take out or move.

use crate::model::*;
use kernova_drawing::Color;
use kernova_drawing::style::{Effects, Fill, Outline};
use kernova_history::{Attribute, Change, Side, attributes, merged_order};
use std::collections::{BTreeMap, BTreeSet};
use std::mem::discriminant;

attributes! {
    /// How a part is filled and outlined.
    LookAttribute of Look, all Look { fill, line, effects } =>
    Fill(Option<Fill>) = fill;
    Line(Option<Outline>) = line;
    Effects(Effects) = effects;
}

attributes! {
    /// How text is written.
    TextAttribute of TextLook, all TextLook {
        family, east_asian, size, bold, italic, color, rotation,
    } =>
    Family(Option<String>) = family;
    EastAsian(Option<String>) = east_asian;
    Size(Option<f32>) = size;
    Bold(Option<bool>) = bold;
    Italic(Option<bool>) = italic;
    Color(Option<Color>) = color;
    Rotation(Option<f32>) = rotation;
}

attributes! {
    /// A setting of a title.
    TitleAttribute of Title, all Title { words, overlay, place, look, text } =>
    Words(Words) = words;
    Overlay(bool) = overlay;
    Place(Option<Place>) = place;
    @in Look(LookAttribute) = look;
    @in Text(TextAttribute) = text;
}

attributes! {
    /// A setting of the legend.
    LegendAttribute of Legend, all Legend { side, overlay, place, look, text, hidden } =>
    Side(LegendSide) = side;
    Overlay(bool) = overlay;
    Place(Option<Place>) = place;
    Hidden(Vec<u32>) = hidden;
    @in Look(LookAttribute) = look;
    @in Text(TextAttribute) = text;
}

attributes! {
    /// A setting of the table under the chart.
    DataTableAttribute of DataTable, all DataTable {
        horizontal, vertical, outline, keys, look, text,
    } =>
    Horizontal(bool) = horizontal;
    Vertical(bool) = vertical;
    Outline(bool) = outline;
    Keys(bool) = keys;
    @in Look(LookAttribute) = look;
    @in Text(TextAttribute) = text;
}

attributes! {
    /// A setting of what stands around a chart in three dimensions.
    WallsAttribute of Walls, all Walls { floor, side, back } =>
    @in Floor(LookAttribute) = floor;
    @in Side(LookAttribute) = side;
    @in Back(LookAttribute) = back;
}

attributes! {
    /// A setting of a series.
    SeriesAttribute of Series, all Series {
        id: _, name, categories, values, sizes, look, marker, smooth, inverted, explosion, points,
        labels, trendlines, errors,
    } =>
    Name(Name) = name;
    Categories(Categories) = categories;
    Values(Numbers) = values;
    Sizes(Numbers) = sizes;
    Marker(Marker) = marker;
    Smooth(bool) = smooth;
    Inverted(Option<Color>) = inverted;
    Explosion(f32) = explosion;
    Labels(Option<DataLabels>) = labels;
    Trendlines(Vec<Trendline>) = trendlines;
    Errors(Vec<ErrorBars>) = errors;
    @in Look(LookAttribute) = look;
    @in Point(PointAttribute) = points;
}

attributes! {
    /// A setting of the series drawn in one way.
    GroupAttribute of Group, all Group { kind, series: _, axes, vary_colors, labels } =>
    Kind(Kind) = kind;
    Axes(Vec<u32>) = axes;
    VaryColors(bool) = vary_colors;
    Labels(Option<DataLabels>) = labels;
}

attributes! {
    /// A setting of an axis.
    AxisAttribute of Axis, all Axis {
        id: _, kind, side, across, crosses, deleted, reversed, min, max, major, minor, log,
        between, label_every, tick_every, label_offset, base_unit, major_unit, minor_unit, format,
        major_ticks, minor_ticks, labels, major_gridlines, minor_gridlines, look, text, title,
        units, flat_levels,
    } =>
    Kind(AxisKind) = kind;
    Side(crate::model::Side) = side;
    Across(u32) = across;
    Crosses(Crosses) = crosses;
    Deleted(bool) = deleted;
    Reversed(bool) = reversed;
    Min(Option<f64>) = min;
    Max(Option<f64>) = max;
    Major(Option<f64>) = major;
    Minor(Option<f64>) = minor;
    Log(Option<f64>) = log;
    Between(bool) = between;
    LabelEvery(Option<u32>) = label_every;
    TickEvery(Option<u32>) = tick_every;
    LabelOffset(f32) = label_offset;
    BaseUnit(Option<TimeUnit>) = base_unit;
    MajorUnit(Option<TimeUnit>) = major_unit;
    MinorUnit(Option<TimeUnit>) = minor_unit;
    Format(Option<String>) = format;
    MajorTicks(Ticks) = major_ticks;
    MinorTicks(Ticks) = minor_ticks;
    Labels(AxisLabels) = labels;
    MajorGridlines(Option<Look>) = major_gridlines;
    MinorGridlines(Option<Look>) = minor_gridlines;
    Units(Option<DisplayUnits>) = units;
    FlatLevels(bool) = flat_levels;
    @in Look(LookAttribute) = look;
    @in Text(TextAttribute) = text;
    @in Title(PartAttribute<TitleAttribute>) = title;
}

attributes! {
    /// A setting of a chart.
    ChartAttribute of Chart, all Chart {
        title, groups, axes, legend, data_table, area, plot_area, plot_place, text, colors, blanks,
        hidden_cells, view, walls, rounded_corners, date1904,
    } =>
    PlotPlace(Option<Place>) = plot_place;
    Colors(Vec<Color>) = colors;
    Blanks(Blanks) = blanks;
    HiddenCells(bool) = hidden_cells;
    View(Option<View>) = view;
    RoundedCorners(bool) = rounded_corners;
    Date1904(bool) = date1904;
    @in Title(PartAttribute<TitleAttribute>) = title;
    @in Legend(PartAttribute<LegendAttribute>) = legend;
    @in DataTable(PartAttribute<DataTableAttribute>) = data_table;
    @in Area(LookAttribute) = area;
    @in PlotArea(LookAttribute) = plot_area;
    @in Text(TextAttribute) = text;
    @in Walls(WallsAttribute) = walls;
    @in Plots(PlotsAttribute) = groups;
    @in Axes(AxesAttribute) = axes;
}

/// A part a chart may be without, such as its title.
#[derive(Clone, Debug, PartialEq)]
pub enum PartAttribute<A: Attribute<Owner: Clone + std::fmt::Debug + PartialEq>> {
    /// All of it, when it is put in or taken out.
    Whole(Option<Box<A::Owner>>),
    /// A setting of it while it is there.
    Of(A),
}

impl<A: Attribute<Owner: Clone + std::fmt::Debug + PartialEq>> Attribute for PartAttribute<A> {
    type Owner = Option<A::Owner>;

    fn compare(old: &Self::Owner, new: &Self::Owner, changes: &mut Vec<Change<Self>>) {
        let whole = |part: &Self::Owner| PartAttribute::Whole(part.clone().map(Box::new));
        match (old, new) {
            (Some(old), Some(new)) => {
                let of = A::changes(old, new).into_iter();
                changes.extend(of.map(|change| {
                    Change::new(PartAttribute::Of(change.old), PartAttribute::Of(change.new))
                }));
            }
            (None, None) => {}
            _ => changes.push(Change::new(whole(old), whole(new))),
        }
    }

    fn of(&self, part: &Self::Owner) -> Self {
        match (self, part) {
            (PartAttribute::Of(setting), Some(part)) => PartAttribute::Of(setting.of(part)),
            _ => PartAttribute::Whole(part.clone().map(Box::new)),
        }
    }

    fn put(&self, part: &mut Self::Owner) {
        match (self, part) {
            (PartAttribute::Whole(whole), part) => *part = whole.as_deref().cloned(),
            (PartAttribute::Of(setting), Some(part)) => setting.put(part),
            (PartAttribute::Of(_), None) => {}
        }
    }

    fn is_same_setting(&self, other: &Self) -> bool {
        match (self, other) {
            (PartAttribute::Of(a), PartAttribute::Of(b)) => a.is_same_setting(b),
            _ => discriminant(self) == discriminant(other),
        }
    }
}

/// How one point differs from its series, by its place among the points.
#[derive(Clone, Debug, PartialEq)]
pub struct PointAttribute(pub u32, pub Option<Point>);

impl Attribute for PointAttribute {
    type Owner = BTreeMap<u32, Point>;

    fn compare(old: &Self::Owner, new: &Self::Owner, changes: &mut Vec<Change<Self>>) {
        let places: BTreeSet<u32> = old.keys().chain(new.keys()).copied().collect();
        for place in places.into_iter().filter(|at| old.get(at) != new.get(at)) {
            let of = |points: &Self::Owner| PointAttribute(place, points.get(&place).cloned());
            changes.push(Change::new(of(old), of(new)));
        }
    }

    fn of(&self, points: &Self::Owner) -> Self {
        PointAttribute(self.0, points.get(&self.0).cloned())
    }

    fn put(&self, points: &mut Self::Owner) {
        match &self.1 {
            Some(point) => drop(points.insert(self.0, point.clone())),
            None => drop(points.remove(&self.0)),
        }
    }

    fn is_same_setting(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

/// Something of a chart that has an id.
trait Known: PartialEq + Clone + Default {
    fn id(&self) -> u32;
    fn with_id(id: u32) -> Self;
}

impl Known for Series {
    fn id(&self) -> u32 {
        self.id
    }

    fn with_id(id: u32) -> Self {
        Series {
            id,
            ..Series::default()
        }
    }
}

impl Known for Axis {
    fn id(&self) -> u32 {
        self.id
    }

    fn with_id(id: u32) -> Self {
        Axis {
            id,
            ..Axis::default()
        }
    }
}

/// Which series there are in each group, or which axes there are, in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Listing<T> {
    pub ids: Vec<Vec<u32>>,
    /// Those that the other side of the change does not have, or has as
    /// something else.
    pub whole: BTreeMap<u32, T>,
}

#[allow(private_bounds)]
impl<T: Known> Listing<T> {
    /// The lists of one side of a change, whose other side has the ids
    /// `others`.
    fn of<'a>(lists: impl Iterator<Item = &'a [T]> + Clone, others: &BTreeSet<u32>) -> Self
    where
        T: 'a,
    {
        let all = lists.clone().flatten();
        Listing {
            ids: (lists.map(|list| list.iter().map(T::id).collect())).collect(),
            whole: (all.filter(|one| !others.contains(&one.id())))
                .map(|one| (one.id(), one.clone()))
                .collect(),
        }
    }

    /// As another chart has it.
    fn again<'a>(&self, lists: impl Iterator<Item = &'a [T]> + Clone) -> Self
    where
        T: 'a,
    {
        let all = lists.clone().flatten();
        Listing {
            ids: (lists.map(|list| list.iter().map(T::id).collect())).collect(),
            whole: (all.filter(|one| self.whole.contains_key(&one.id())))
                .map(|one| (one.id(), one.clone()))
                .collect(),
        }
    }

    /// The lists as this says, out of what there is.
    fn sorted(&self, there: impl Iterator<Item = T>) -> Vec<Vec<T>> {
        let mut there: BTreeMap<u32, T> = there.map(|one| (one.id(), one)).collect();
        there.extend(self.whole.clone());
        let mut take = |id: &u32| there.remove(id).unwrap_or_else(|| T::with_id(*id));
        let lists = self.ids.iter();
        lists
            .map(|ids| ids.iter().map(&mut take).collect())
            .collect()
    }

    fn all(&self) -> BTreeSet<u32> {
        self.ids.iter().flatten().copied().collect()
    }

    /// The same lists as one side of a change whose other side is `other`,
    /// given what is known of each on either side. One that both have, but
    /// not alike, each says all of: two may have put it in at one time.
    fn beside<'a>(
        &self,
        other: &Self,
        own: impl Fn(&u32) -> Option<&'a T>,
        others: impl Fn(&u32) -> Option<&'a T>,
    ) -> Self
    where
        T: 'a,
    {
        let there = other.all();
        let ids = self.ids.iter().flatten();
        Listing {
            ids: self.ids.clone(),
            whole: ids
                .filter(|id| !there.contains(id) || own(id) != others(id))
                .filter_map(|id| Some((*id, own(id)?.clone())))
                .collect(),
        }
    }
}

/// Two changes to the same lists, each as it is after the other. `None` if
/// both put in something of one id.
#[allow(private_bounds)]
fn lists_meet<T: Known>(
    a: &Change<Listing<T>>,
    b: &Change<Listing<T>>,
    (left, wins): (Side, Side),
) -> Option<[Change<Listing<T>>; 2]> {
    let added = |change: &Change<Listing<T>>| change.new.whole.clone().into_keys();
    if added(a).any(|id| b.new.whole.contains_key(&id)) {
        return None;
    }
    // The lists as one, with where each starts in it.
    let row = |listing: &Listing<T>| -> Vec<(bool, u32)> {
        let lists = listing.ids.iter().enumerate();
        lists
            .flat_map(|(index, ids)| {
                std::iter::once((true, index as u32)).chain(ids.iter().map(|id| (false, *id)))
            })
            .collect()
    };
    let (start, one, two) = (row(&a.old), row(&a.new), row(&b.new));
    let order = match left {
        Side::A => merged_order(&start, &one, &two, wins == Side::B),
        Side::B => merged_order(&start, &two, &one, wins == Side::A),
    };
    let mut ids: Vec<Vec<u32>> = Vec::new();
    for (starts, id) in order {
        match ids.last_mut() {
            Some(list) if !starts => list.push(id),
            _ => ids.push(Vec::new()),
        }
    }
    let after = |own: &Change<Listing<T>>, other: &Change<Listing<T>>| {
        let there = other.new.all();
        let gone = own.old.whole.iter().filter(|(id, _)| there.contains(id));
        Change::new(
            Listing {
                ids: other.new.ids.clone(),
                whole: gone.map(|(id, one)| (*id, one.clone())).collect(),
            },
            Listing {
                ids: ids.clone(),
                whole: own.new.whole.clone(),
            },
        )
    };
    Some([after(a, b), after(b, a)])
}

/// A setting of the series and of how they are drawn.
#[derive(Clone, Debug, PartialEq)]
pub enum PlotsAttribute {
    /// The groups without their series, and which series are in each, when
    /// there become more groups or fewer. Comprises the two below.
    Groups(Vec<Group>, Listing<Series>),
    /// Which series are in each group.
    Order(Listing<Series>),
    /// A setting of the group at a place.
    Group(usize, Box<GroupAttribute>),
    /// A setting of the series with an id.
    Series(u32, Box<SeriesAttribute>),
}

fn series_lists(groups: &[Group]) -> impl Iterator<Item = &[Series]> + Clone {
    groups.iter().map(|group| group.series.as_slice())
}

fn shells(groups: &[Group]) -> Vec<Group> {
    let shell = |group: &Group| Group {
        kind: group.kind.clone(),
        series: Vec::new(),
        axes: group.axes.clone(),
        vary_colors: group.vary_colors,
        labels: group.labels.clone(),
    };
    groups.iter().map(shell).collect()
}

impl Attribute for PlotsAttribute {
    type Owner = Vec<Group>;

    fn compare(old: &Vec<Group>, new: &Vec<Group>, changes: &mut Vec<Change<Self>>) {
        use PlotsAttribute as A;
        let ids = |groups: &[Group]| series_lists(groups).flatten().map(Series::id).collect();
        let (had, has): (BTreeSet<u32>, BTreeSet<u32>) = (ids(old), ids(new));
        let listings = Change::new(
            Listing::of(series_lists(old), &has),
            Listing::of(series_lists(new), &had),
        );
        if old.len() != new.len() {
            changes.push(Change::new(
                A::Groups(shells(old), listings.old),
                A::Groups(shells(new), listings.new),
            ));
        } else {
            for (index, (old, new)) in old.iter().zip(new).enumerate() {
                let of = GroupAttribute::changes(old, new).into_iter();
                changes.extend(of.map(|change| {
                    Change::new(
                        A::Group(index, Box::new(change.old)),
                        A::Group(index, Box::new(change.new)),
                    )
                }));
            }
            if listings.old.ids != listings.new.ids {
                let order = Change::new(A::Order(listings.old), A::Order(listings.new));
                changes.push(order);
            }
        }
        for one in series_lists(new).flatten() {
            let Some(was) = series_lists(old).flatten().find(|was| was.id == one.id) else {
                continue;
            };
            let of = SeriesAttribute::changes(was, one).into_iter();
            changes.extend(of.map(|change| {
                Change::new(
                    A::Series(one.id, Box::new(change.old)),
                    A::Series(one.id, Box::new(change.new)),
                )
            }));
        }
    }

    fn of(&self, groups: &Vec<Group>) -> Self {
        use PlotsAttribute as A;
        match self {
            A::Groups(_, listing) => A::Groups(shells(groups), listing.again(series_lists(groups))),
            A::Order(listing) => A::Order(listing.again(series_lists(groups))),
            A::Group(index, setting) => {
                let group = groups.get(*index).cloned().unwrap_or_default();
                A::Group(*index, Box::new(setting.of(&group)))
            }
            A::Series(id, setting) => {
                let series = series_lists(groups).flatten().find(|one| one.id == *id);
                let series = series.cloned().unwrap_or_default();
                A::Series(*id, Box::new(setting.of(&series)))
            }
        }
    }

    fn put(&self, groups: &mut Vec<Group>) {
        use PlotsAttribute as A;
        let taken = |groups: &mut Vec<Group>| {
            let all = groups.iter_mut().flat_map(|group| group.series.drain(..));
            all.collect::<Vec<_>>().into_iter()
        };
        match self {
            A::Groups(shells, listing) => {
                let series = taken(groups);
                groups.clone_from(shells);
                for (group, series) in groups.iter_mut().zip(listing.sorted(series)) {
                    group.series = series;
                }
            }
            A::Order(listing) => {
                let series = taken(groups);
                for (group, series) in groups.iter_mut().zip(listing.sorted(series)) {
                    group.series = series;
                }
            }
            A::Group(index, setting) => {
                if let Some(group) = groups.get_mut(*index) {
                    setting.put(group);
                }
            }
            A::Series(id, setting) => {
                let mut all = groups.iter_mut().flat_map(|group| &mut group.series);
                if let Some(series) = all.find(|series| series.id == *id) {
                    setting.put(series);
                }
            }
        }
    }

    fn is_same_setting(&self, other: &Self) -> bool {
        use PlotsAttribute as A;
        match (self, other) {
            (A::Group(at, a), A::Group(other, b)) => at == other && a.is_same_setting(b),
            (A::Series(id, a), A::Series(other, b)) => id == other && a.is_same_setting(b),
            _ => discriminant(self) == discriminant(other),
        }
    }
}

/// A setting of the axes.
#[derive(Clone, Debug, PartialEq)]
pub enum AxesAttribute {
    /// Which axes there are.
    Order(Listing<Axis>),
    /// A setting of the axis with an id.
    Axis(u32, Box<AxisAttribute>),
}

impl Attribute for AxesAttribute {
    type Owner = Vec<Axis>;

    fn compare(old: &Vec<Axis>, new: &Vec<Axis>, changes: &mut Vec<Change<Self>>) {
        use AxesAttribute as A;
        let list = |axes: &'_ Vec<Axis>| axes.iter().map(Axis::id).collect::<BTreeSet<u32>>();
        let listings = Change::new(
            Listing::of(std::iter::once(old.as_slice()), &list(new)),
            Listing::of(std::iter::once(new.as_slice()), &list(old)),
        );
        if listings.old.ids != listings.new.ids {
            let order = Change::new(A::Order(listings.old), A::Order(listings.new));
            changes.push(order);
        }
        for axis in new {
            let Some(was) = old.iter().find(|was| was.id == axis.id) else {
                continue;
            };
            let of = AxisAttribute::changes(was, axis).into_iter();
            changes.extend(of.map(|change| {
                Change::new(
                    A::Axis(axis.id, Box::new(change.old)),
                    A::Axis(axis.id, Box::new(change.new)),
                )
            }));
        }
    }

    fn of(&self, axes: &Vec<Axis>) -> Self {
        use AxesAttribute as A;
        match self {
            A::Order(listing) => A::Order(listing.again(std::iter::once(axes.as_slice()))),
            A::Axis(id, setting) => {
                let axis = axes.iter().find(|axis| axis.id == *id);
                A::Axis(
                    *id,
                    Box::new(setting.of(&axis.cloned().unwrap_or_default())),
                )
            }
        }
    }

    fn put(&self, axes: &mut Vec<Axis>) {
        use AxesAttribute as A;
        match self {
            A::Order(listing) => {
                let sorted = listing.sorted(std::mem::take(axes).into_iter());
                *axes = sorted.into_iter().flatten().collect();
            }
            A::Axis(id, setting) => {
                if let Some(axis) = axes.iter_mut().find(|axis| axis.id == *id) {
                    setting.put(axis);
                }
            }
        }
    }

    fn is_same_setting(&self, other: &Self) -> bool {
        use AxesAttribute as A;
        match (self, other) {
            (A::Axis(id, a), A::Axis(other, b)) => id == other && a.is_same_setting(b),
            _ => discriminant(self) == discriminant(other),
        }
    }
}

impl ChartAttribute {
    /// A chart with little more than what this is a setting of, as this
    /// sets it.
    pub fn alone(&self) -> Chart {
        let mut chart = Chart {
            title: Some(Title::default()),
            legend: Some(Legend::default()),
            data_table: Some(DataTable::default()),
            ..Chart::default()
        };
        match self {
            ChartAttribute::Plots(PlotsAttribute::Group(index, _)) => {
                chart.groups.resize_with(index + 1, Group::default);
            }
            ChartAttribute::Plots(PlotsAttribute::Order(listing)) => {
                chart.groups.resize_with(listing.ids.len(), Group::default);
            }
            ChartAttribute::Plots(PlotsAttribute::Series(id, _)) => {
                chart.groups.push(Group {
                    series: vec![Series::with_id(*id)],
                    ..Group::default()
                });
            }
            ChartAttribute::Axes(AxesAttribute::Axis(id, _)) => {
                chart.axes.push(Axis {
                    title: Some(Title::default()),
                    ..Axis::with_id(*id)
                });
            }
            _ => {}
        }
        self.put(&mut chart);
        chart
    }

    /// Whether it is a list, of which one side of a change does not say all:
    /// it says what the other side does not have.
    pub fn is_list(&self) -> bool {
        matches!(
            self,
            ChartAttribute::Plots(PlotsAttribute::Groups(..) | PlotsAttribute::Order(_))
                | ChartAttribute::Axes(AxesAttribute::Order(_))
        )
    }

    /// `whole` as it is after `part`, a change made at the same time to
    /// something that `whole` takes away or puts something else in the place
    /// of. `None` if it does not.
    pub fn taking(whole: &Change<Self>, part: &Change<Self>) -> Option<Change<Self>> {
        use ChartAttribute::Plots;
        use PlotsAttribute::{Groups, Order};
        if !whole.old.takes(&part.new) {
            return None;
        }
        if let (Plots(Groups(was, old)), Plots(Groups(is, new))) = (&whole.old, &whole.new)
            && let (Plots(Order(before)), Plots(Order(after))) = (&part.old, &part.new)
        {
            // What a series is at the start, after the one and after the
            // other; nothing for those that neither says all of.
            let start = |id: &u32| old.whole.get(id).or_else(|| before.whole.get(id));
            let one = |id: &u32| after.whole.get(id).or_else(|| start(id));
            let two = |id: &u32| new.whole.get(id).or_else(|| start(id));
            return Some(Change::new(
                Plots(Groups(was.clone(), after.beside(new, one, two))),
                Plots(Groups(is.clone(), new.beside(after, two, one))),
            ));
        }
        let mut chart = whole.old.alone();
        part.new.put(&mut chart);
        Some(Change::new(whole.old.of(&chart), whole.new.clone()))
    }

    /// Whether a change from this takes away what a change to `part` sets.
    fn takes(&self, part: &Self) -> bool {
        use ChartAttribute as C;
        fn whole<A, B>(one: &PartAttribute<A>, two: &PartAttribute<B>) -> bool
        where
            A: Attribute<Owner: Clone + std::fmt::Debug + PartialEq>,
            B: Attribute<Owner: Clone + std::fmt::Debug + PartialEq>,
        {
            matches!((one, two), (PartAttribute::Whole(_), PartAttribute::Of(_)))
        }
        match (self, part) {
            (C::Title(one), C::Title(two)) => whole(one, two),
            (C::Legend(one), C::Legend(two)) => whole(one, two),
            (C::DataTable(one), C::DataTable(two)) => whole(one, two),
            (C::Plots(one), C::Plots(two)) => {
                use PlotsAttribute as A;
                match (one, two) {
                    (A::Groups(..), A::Order(_) | A::Group(..)) => true,
                    (A::Groups(_, listing) | A::Order(listing), A::Series(id, _)) => {
                        listing.whole.contains_key(id)
                    }
                    _ => false,
                }
            }
            (C::Axes(one), C::Axes(two)) => {
                use AxesAttribute as A;
                match (one, two) {
                    (A::Order(listing), A::Axis(id, _)) => listing.whole.contains_key(id),
                    (A::Axis(one, a), A::Axis(two, b)) if one == two => match (&**a, &**b) {
                        (AxisAttribute::Title(a), AxisAttribute::Title(b)) => whole(a, b),
                        _ => false,
                    },
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// Two changes to which series or axes there are, each as it is after
    /// the other: `left` says whose come first where both put some in at one
    /// place, and `wins` who decides where one goes that both moved. `None`
    /// if they are not that, or cannot both be.
    pub fn lists_meet(
        a: &Change<Self>,
        b: &Change<Self>,
        sides: (Side, Side),
    ) -> Option<[Change<Self>; 2]> {
        use ChartAttribute::{Axes, Plots};
        use {AxesAttribute::Order as Axis, PlotsAttribute::Order as Series};
        fn meet<T: Known>(
            [old, new, other_old, other_new]: [&Listing<T>; 4],
            sides: (Side, Side),
            set: impl Fn(Listing<T>) -> ChartAttribute,
        ) -> Option<[Change<ChartAttribute>; 2]> {
            let a = Change::new(old.clone(), new.clone());
            let b = Change::new(other_old.clone(), other_new.clone());
            let met = lists_meet(&a, &b, sides)?;
            Some(met.map(|change| Change::new(set(change.old), set(change.new))))
        }
        match (&a.old, &a.new, &b.old, &b.new) {
            (
                Plots(Series(old)),
                Plots(Series(new)),
                Plots(Series(other_old)),
                Plots(Series(other_new)),
            ) => {
                let lists = [old, new, other_old, other_new];
                meet(lists, sides, |list| Plots(Series(list)))
            }
            (Axes(Axis(old)), Axes(Axis(new)), Axes(Axis(other_old)), Axes(Axis(other_new))) => {
                let lists = [old, new, other_old, other_new];
                meet(lists, sides, |list| Axes(Axis(list)))
            }
            _ => None,
        }
    }
}

impl Chart {
    /// Whether no two series, and no two axes, have the same id.
    pub fn has_own_ids(&self) -> bool {
        let mut series = BTreeSet::new();
        let mut axes = BTreeSet::new();
        self.series().all(|(_, one)| series.insert(one.id))
            && self.axes.iter().all(|axis| axes.insert(axis.id))
    }

    /// Gives series and axes that have the id of one before them another
    /// one. An axis goes: nothing can be drawn by it.
    pub fn repair_ids(&mut self) {
        let mut next = self.series().map(|(_, one)| one.id).max().unwrap_or(0);
        let mut taken = BTreeSet::new();
        for series in self.series_mut() {
            while !taken.insert(series.id) {
                next = next.wrapping_add(1);
                series.id = next;
            }
        }
        let mut axes = BTreeSet::new();
        self.axes.retain(|axis| axes.insert(axis.id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChartKind, Phrases, Table};

    fn chart() -> Chart {
        Chart::new(
            ChartKind::ColumnClustered,
            &Table::sample(ChartKind::ColumnClustered, &Phrases::chinese()),
            10.0,
        )
    }

    fn series(chart: &Chart) -> Vec<Vec<u32>> {
        let of = |group: &Group| group.series.iter().map(|series| series.id).collect();
        chart.groups.iter().map(of).collect()
    }

    /// The changes made one by one to what was there, and back.
    fn goes_both_ways(old: &Chart, new: &Chart) -> Vec<Change<ChartAttribute>> {
        let changes = ChartAttribute::changes(old, new);
        let mut chart = old.clone();
        for change in &changes {
            assert_eq!(change.old.of(&chart), change.old);
            change.new.put(&mut chart);
        }
        assert_eq!(&chart, new);
        for change in changes.iter().rev() {
            assert_eq!(change.new.of(&chart), change.new);
            change.old.put(&mut chart);
        }
        assert_eq!(&chart, old);
        changes
    }

    #[test]
    fn every_kind_becomes_every_other_and_back() {
        let charts: Vec<Chart> = (ChartKind::ALL.iter())
            .map(|kind| Chart::new(*kind, &Table::sample(*kind, &Phrases::chinese()), 9.0))
            .collect();
        for old in &charts {
            assert!(old.has_own_ids());
            for new in &charts {
                goes_both_ways(old, new);
            }
        }
    }

    #[test]
    fn data_titles_and_series_are_recorded_by_themselves() {
        let old = chart();
        let mut new = old.clone();
        new.title = Some(Title::typed("销售"));
        new.groups[0].series[1].values = Numbers::new([7.0, 8.0]);
        new.groups[0].series[0].look = Look::filled(Color::rgb(1, 2, 3));
        new.axes[1].max = Some(9.0);
        let changes = goes_both_ways(&old, &new);
        let has = |wanted: &dyn Fn(&ChartAttribute) -> bool| {
            changes.iter().filter(|change| wanted(&change.new)).count()
        };
        use ChartAttribute as C;
        let series = |to: &C, wanted: u32| match to {
            C::Plots(PlotsAttribute::Series(id, of)) if *id == wanted => Some((**of).clone()),
            _ => None,
        };
        let is_data = |to: &C| matches!(series(to, 1), Some(SeriesAttribute::Values(_)));
        let is_look = |to: &C| matches!(series(to, 0), Some(SeriesAttribute::Look(_)));
        assert_eq!((has(&is_data), has(&is_look)), (1, 1));
        assert_eq!(has(&|to| matches!(to, C::Axes(AxesAttribute::Axis(..)))), 1);
        assert!(has(&|to| matches!(to, C::Title(_))) >= 1);

        // Taking back the data leaves the colour someone gave meanwhile.
        new.groups[0].series[1].look = Look::filled(Color::rgb(4, 5, 6));
        for change in &changes {
            change.old.put(&mut new);
        }
        let mut wanted = old.clone();
        wanted.groups[0].series[1].look = Look::filled(Color::rgb(4, 5, 6));
        assert_eq!(new, wanted);
    }

    #[test]
    fn two_series_of_one_id_are_told_apart() {
        let start = chart();
        let of = |chart: &Chart| -> Change<ChartAttribute> {
            let changes = goes_both_ways(&start, chart).into_iter();
            let mut lists = changes.filter(|change| change.new.is_list());
            lists.next().expect("a change to which series there are")
        };
        let put_in = |chart: &mut Chart, name: &str| {
            let series = Series {
                name: Name {
                    text: name.into(),
                    ..Name::default()
                },
                ..Series::with_id(9)
            };
            chart.groups[0].series.push(series);
        };
        // One puts in a series; the other does too, and a group.
        let (mut one, mut two) = (start.clone(), start.clone());
        put_in(&mut one, "甲");
        put_in(&mut two, "乙");
        two.groups.push(Group::default());
        let two_after_one = ChartAttribute::taking(&of(&two), &of(&one)).unwrap();
        assert_eq!(two_after_one.old.of(&one), two_after_one.old);
        let mut both = one.clone();
        two_after_one.new.put(&mut both);
        assert_eq!(both, two);
        two_after_one.old.put(&mut both);
        assert_eq!(both, one);
    }

    #[test]
    fn series_go_from_group_to_group_with_all_they_have() {
        let mut old = chart();
        old.groups[0].series[2].look = Look::filled(Color::rgb(1, 2, 3));
        let mut new = old.clone();
        let line = new.groups[0].series.remove(2);
        new.groups.push(Group {
            kind: Kind::Line(Lines::default()),
            series: vec![line],
            axes: old.groups[0].axes.clone(),
            ..Group::default()
        });
        assert_eq!(goes_both_ways(&old, &new).len(), 1);
        // One comes and one goes, and one changes places.
        let mut other = new.clone();
        other.groups[0].series[0] = Series::with_id(9);
        let series = other.groups[0].series.pop().unwrap();
        other.groups[1].series.push(series);
        assert_eq!(goes_both_ways(&new, &other).len(), 1);
    }

    #[test]
    fn two_who_change_which_series_there_are_both_get_theirs() {
        let old = chart();
        let changed = |f: &dyn Fn(&mut Vec<Series>)| {
            let mut new = old.clone();
            f(&mut new.groups[0].series);
            let [change] = <[_; 1]>::try_from(ChartAttribute::changes(&old, &new)).unwrap();
            (new, change)
        };
        let named = |id: u32, name: &str| Series {
            name: name.into(),
            ..Series::with_id(id)
        };
        let (one, a) = changed(&|series| {
            series.remove(0);
            series.push(named(7, "甲"));
        });
        let (two, b) = changed(&|series| {
            series.swap(0, 2);
            series.push(named(8, "乙"));
        });
        let sides = (Side::A, Side::B);
        let [a_after, b_after] = ChartAttribute::lists_meet(&a, &b, sides).unwrap();
        let after = |mut chart: Chart, change: &Change<ChartAttribute>| {
            assert_eq!(change.old.of(&chart), change.old);
            change.new.put(&mut chart);
            chart
        };
        let both = after(one, &b_after);
        assert_eq!(both, after(two, &a_after));
        // The first's comes after the one it was put after.
        assert_eq!(series(&both), [[2, 7, 1, 8]]);
        assert_eq!(both.groups[0].series[1], named(7, "甲"));

        // Both put in one of the same id: only one of the two can be.
        let (_, b) = changed(&|series| series.push(named(7, "乙")));
        assert!(ChartAttribute::lists_meet(&a, &b, sides).is_none());
    }

    #[test]
    fn what_goes_takes_its_settings_along() {
        let old = chart();
        let mut without = old.clone();
        without.title = None;
        without.groups[0].series.remove(1);
        let mut other = old.clone();
        other.title.as_mut().unwrap().overlay = true;
        other.groups[0].series[1].smooth = true;
        other.groups[0].series[2].smooth = true;
        let taken: Vec<bool> = ChartAttribute::changes(&old, &other)
            .iter()
            .map(|part| {
                (ChartAttribute::changes(&old, &without).iter())
                    .any(|whole| whole.old.takes(&part.new))
            })
            .collect();
        assert_eq!(taken, [true, true, false]);
    }

    #[test]
    fn a_setting_alone_is_on_a_chart_that_can_have_it() {
        let old = Chart::default();
        for kind in ChartKind::ALL {
            let mut new = Chart::new(*kind, &Table::sample(*kind, &Phrases::chinese()), 9.0);
            let mut changes = ChartAttribute::changes(&old, &new);
            let from = new.clone();
            for series in new.series_mut() {
                series.smooth = true;
                series.points.insert(3, Point::default());
            }
            for axis in &mut new.axes {
                axis.title = Some(Title::typed("轴"));
                axis.min = Some(1.0);
            }
            changes.extend(ChartAttribute::changes(&from, &new));
            for change in changes {
                assert_eq!(change.new.of(&change.new.alone()), change.new);
            }
        }
    }

    #[test]
    fn ids_are_made_to_differ() {
        let mut chart = chart();
        chart.groups[0].series[2].id = 0;
        assert!(!chart.has_own_ids());
        chart.repair_ids();
        assert!(chart.has_own_ids());
        assert_eq!(series(&chart), [[0, 1, 2]]);
    }
}
