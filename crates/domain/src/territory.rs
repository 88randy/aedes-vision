//! Quadrants, their blocks, and the points inside. The map editor and the server share these rules,
//! so what the screen accepts is what gets saved.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    shapes::{Position, Shape, distance_m, is_position, round, touch},
    text,
};

/// Things changed at once.
pub const MAX_ITEMS: usize = 500;
/// Quadrants in one file, and its size.
pub const MAX_IMPORT: usize = 2_000;
pub const MAX_IMPORT_BYTES: usize = 10 * 1024 * 1024;
/// Closer points of one block say the same twice.
pub const SPACING_M: f64 = 50.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Quadrant,
    Block,
    Sampling,
    Release,
}

impl Kind {
    pub fn is_area(self) -> bool {
        matches!(self, Self::Quadrant | Self::Block)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub id: Uuid,
    pub kind: Kind,
    pub center_id: Uuid,
    /// The quadrant of a block.
    pub quadrant_id: Option<Uuid>,
    pub code: String,
    pub revision: i32,
    pub is_active: bool,
    pub shape: Shape,
}

/// A place where eggs are collected or mosquitoes are released.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    pub id: Uuid,
    pub kind: Kind,
    pub center_id: Uuid,
    /// The block of a sampling point, or the quadrant of a release point.
    pub area_id: Option<Uuid>,
    pub code: String,
    pub position: Position,
    pub is_active: bool,
}

/// Retired things are included, because their codes stay taken.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Territory {
    pub areas: Vec<Area>,
    pub spots: Vec<Spot>,
}

impl Territory {
    pub fn area(&self, id: Uuid) -> Option<&Area> {
        self.areas.iter().find(|area| area.id == id)
    }

    pub fn spot(&self, id: Uuid) -> Option<&Spot> {
        self.spots.iter().find(|spot| spot.id == id)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Area(Shape),
    Spot(Position),
}

/// How it was when someone started to change it, to notice that someone else did it first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Before {
    Revision(i32),
    Position(Position),
}

/// Something drawn or moved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: Uuid,
    pub kind: Kind,
    pub code: String,
    /// Only a new quadrant needs it.
    pub center_id: Option<Uuid>,
    pub place: Place,
    /// Nothing when it is new.
    pub before: Option<Before>,
}

/// What to do with a point that a new shape leaves out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Keep,
    Retire,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub items: Vec<Item>,
    pub decisions: BTreeMap<Uuid, Decision>,
    /// Required when there are decisions.
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub item: Uuid,
    pub code: String,
    /// The other thing involved.
    pub other: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outside {
    pub id: Uuid,
    pub kind: Kind,
    pub code: String,
    /// The area whose new shape leaves it out.
    pub area: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlannedArea {
    pub area: Area,
    pub is_new: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlannedSpot {
    pub spot: Spot,
    pub is_new: bool,
}

/// The result of reading a draft: what to save, and what stops it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    pub areas: Vec<PlannedArea>,
    pub spots: Vec<PlannedSpot>,
    /// Points that had no block and are inside a new one.
    pub adopted: Vec<(Uuid, Uuid)>,
    pub outside: Vec<Outside>,
    pub issues: Vec<Issue>,
    /// Worth a look, but it can be saved.
    pub notices: Vec<Issue>,
}

impl Plan {
    pub fn issue(&self, item: Uuid) -> Option<&Issue> {
        self.issues.iter().find(|issue| issue.item == item)
    }

    /// Why the draft cannot be saved yet.
    pub fn blocked(&self, draft: &Draft) -> Option<&'static str> {
        if !self.issues.is_empty() {
            Some("has_issues")
        } else if self.outside.iter().any(|spot| !draft.decisions.contains_key(&spot.id)) {
            Some("undecided_points")
        } else if !self.outside.is_empty() && reason(&draft.reason).is_err() {
            Some("invalid_reason")
        } else {
            None
        }
    }
}

pub fn reason(value: &str) -> Result<&str, &'static str> {
    let value = value.trim();
    let is_control = |c: char| c.is_control() && c != '\n';
    let valid = !value.is_empty() && value.chars().count() <= 1_000 && !value.chars().any(is_control);
    if valid { Ok(value) } else { Err("invalid_reason") }
}

/// Reads a draft over what is saved. `new_id` names the blocks added on their own.
pub fn plan(saved: &Territory, draft: &Draft, mut new_id: impl FnMut() -> Uuid) -> Plan {
    let mut plan = Plan::default();
    let mut codes: HashMap<(Kind, String), Uuid> = HashMap::new();
    for area in &saved.areas {
        codes.insert((area.kind, area.code.clone()), area.id);
    }
    for spot in &saved.spots {
        codes.insert((spot.kind, spot.code.clone()), spot.id);
    }
    // Areas as they will be. Those of the draft replace the saved ones.
    let mut areas: Vec<Area> = saved.areas.iter().filter(|area| area.is_active).cloned().collect();
    let items = || {
        // A lost answer leaves things in the draft that were already saved.
        let is_saved =
            |item: &&Item| item.before.is_some() || (saved.area(item.id).is_none() && saved.spot(item.id).is_none());
        draft.items.iter().filter(is_saved)
    };
    let mut changed: HashSet<Uuid> = HashSet::new();
    for kind in [Kind::Quadrant, Kind::Block] {
        for item in items().filter(|item| item.kind == kind) {
            match place_area(saved, &areas, item, &mut codes) {
                Ok(planned) => {
                    changed.insert(item.id);
                    areas.retain(|area| area.id != item.id);
                    areas.push(planned.area.clone());
                    plan.areas.push(planned);
                }
                Err(issue) => plan.issues.push(issue),
            }
        }
    }
    check_blocks(&mut plan, &areas);
    for item in items().filter(|item| !item.kind.is_area()) {
        match place_spot(saved, &mut areas, &mut plan, item, &mut codes, &mut new_id) {
            Ok(planned) => plan.spots.push(planned),
            Err(issue) => plan.issues.push(issue),
        }
    }
    leave_out(&mut plan, saved, &areas, &changed);
    notice(&mut plan, saved, &areas);
    plan
}

fn issue(item: &Item, code: &str) -> Issue {
    Issue { item: item.id, code: code.to_owned(), other: None }
}

fn free_code(item: &Item, codes: &mut HashMap<(Kind, String), Uuid>) -> Result<String, Issue> {
    let code = text::code(&item.code).map_err(|code| issue(item, code))?;
    if codes.get(&(item.kind, code.clone())).is_some_and(|id| *id != item.id) {
        return Err(issue(item, "code_taken"));
    }
    codes.insert((item.kind, code.clone()), item.id);
    Ok(code)
}

fn place_area(
    saved: &Territory,
    areas: &[Area],
    item: &Item,
    codes: &mut HashMap<(Kind, String), Uuid>,
) -> Result<PlannedArea, Issue> {
    let Place::Area(shape) = &item.place else { return Err(issue(item, "invalid_shape")) };
    let shape = shape.rounded();
    shape.check().map_err(|code| issue(item, code))?;
    let quadrant_of = || areas.iter().find(|area| area.kind == Kind::Quadrant && area.shape.covers(&shape)).cloned();
    if let Some(before) = &item.before {
        let current = saved.area(item.id).filter(|area| area.is_active && area.kind == item.kind);
        let current = current.ok_or_else(|| issue(item, "changed_meanwhile"))?;
        if *before != Before::Revision(current.revision) {
            return Err(issue(item, "changed_meanwhile"));
        }
        let quadrant = areas.iter().find(|area| Some(area.id) == current.quadrant_id);
        if quadrant.is_some_and(|quadrant| !quadrant.shape.covers(&shape)) {
            return Err(Issue { other: quadrant.map(|q| q.code.clone()), ..issue(item, "outside_its_quadrant") });
        }
        let area = Area { revision: current.revision + 1, shape, ..current.clone() };
        return Ok(PlannedArea { area, is_new: false });
    }
    let code = free_code(item, codes)?;
    let (center_id, quadrant_id) = if item.kind == Kind::Quadrant {
        (item.center_id.ok_or_else(|| issue(item, "center_required"))?, None)
    } else {
        let quadrant = quadrant_of().ok_or_else(|| issue(item, "outside_quadrant"))?;
        (quadrant.center_id, Some(quadrant.id))
    };
    let area = Area { id: item.id, kind: item.kind, center_id, quadrant_id, code, revision: 1, is_active: true, shape };
    Ok(PlannedArea { area, is_new: true })
}

/// A quadrant cannot leave its own blocks out.
fn check_blocks(plan: &mut Plan, areas: &[Area]) {
    for planned in plan.areas.iter().filter(|planned| planned.area.kind == Kind::Quadrant && !planned.is_new) {
        let quadrant = &planned.area;
        let left = areas.iter().find(|a| a.quadrant_id == Some(quadrant.id) && !quadrant.shape.covers(&a.shape));
        if let Some(block) = left {
            plan.issues.push(Issue {
                item: quadrant.id,
                code: "block_left_out".to_owned(),
                other: Some(block.code.clone()),
            });
        }
    }
}

fn place_spot(
    saved: &Territory,
    areas: &mut Vec<Area>,
    plan: &mut Plan,
    item: &Item,
    codes: &mut HashMap<(Kind, String), Uuid>,
    new_id: &mut impl FnMut() -> Uuid,
) -> Result<PlannedSpot, Issue> {
    let Place::Spot(position) = item.place else { return Err(issue(item, "invalid_shape")) };
    if !is_position(position) {
        return Err(issue(item, "invalid_shape"));
    }
    let position = round(position);
    let current = match &item.before {
        None => None,
        Some(before) => {
            let current = saved.spot(item.id).filter(|spot| spot.is_active && spot.kind == item.kind);
            let same = current.filter(|spot| match before {
                // JSON can change the last digit of a number.
                Before::Position(seen) => round(*seen) == round(spot.position),
                Before::Revision(_) => false,
            });
            Some(same.ok_or_else(|| issue(item, "changed_meanwhile"))?.clone())
        }
    };
    let code = if current.is_none() { free_code(item, codes)? } else { String::new() };
    // The visits of a point belong to its center.
    let center = current.as_ref().map(|spot| spot.center_id);
    let inside = |areas: &[Area], kind| {
        let mut found = areas.iter().filter(|area| area.kind == kind && area.shape.holds(position));
        let first = found.clone().next().cloned();
        found.find(|area| center.is_none_or(|center| center == area.center_id)).cloned().ok_or(first)
    };
    let wanted = if item.kind == Kind::Sampling { Kind::Block } else { Kind::Quadrant };
    let area = match inside(areas, wanted) {
        Ok(area) => Some(area),
        Err(Some(_)) => return Err(issue(item, "other_center")),
        // Listed before there were blocks.
        Err(None) if current.as_ref().is_some_and(|spot| spot.area_id.is_none()) => None,
        Err(None) if wanted == Kind::Quadrant => return Err(issue(item, "outside_quadrant")),
        Err(None) => {
            let quadrant = inside(areas, Kind::Quadrant).ok();
            let quadrant = quadrant.filter(|q| !areas.iter().any(|area| area.quadrant_id == Some(q.id)));
            let block = quadrant.and_then(|quadrant| whole_block(&quadrant, codes, new_id()));
            let block = block.ok_or_else(|| issue(item, "outside_block"))?;
            areas.push(block.clone());
            plan.areas.push(PlannedArea { area: block.clone(), is_new: true });
            Some(block)
        }
    };
    let area_id = area.as_ref().map(|area| area.id);
    Ok(match (current, area) {
        (Some(current), _) => PlannedSpot { spot: Spot { position, area_id, ..current }, is_new: false },
        (None, Some(area)) => PlannedSpot {
            spot: Spot {
                id: item.id,
                kind: item.kind,
                center_id: area.center_id,
                area_id,
                code,
                position,
                is_active: true,
            },
            is_new: true,
        },
        (None, None) => return Err(issue(item, "outside_block")),
    })
}

/// The first point of a quadrant without blocks creates one with its whole shape.
fn whole_block(quadrant: &Area, codes: &mut HashMap<(Kind, String), Uuid>, id: Uuid) -> Option<Area> {
    let taken = |code: &str| codes.contains_key(&(Kind::Block, code.to_owned()));
    let code = text::code(&next_code(&format!("{}-M", quadrant.code), taken)).ok()?;
    codes.insert((Kind::Block, code.clone()), id);
    Some(Area { id, kind: Kind::Block, quadrant_id: Some(quadrant.id), code, revision: 1, ..quadrant.clone() })
}

/// Points that stay where they are while the shape around them changes.
fn leave_out(plan: &mut Plan, saved: &Territory, areas: &[Area], changed: &HashSet<Uuid>) {
    let moved: HashSet<Uuid> = plan.spots.iter().map(|planned| planned.spot.id).collect();
    let by_id: HashMap<Uuid, &Area> = areas.iter().map(|area| (area.id, area)).collect();
    let new_blocks: Vec<&Area> = plan
        .areas
        .iter()
        .filter(|planned| planned.is_new && planned.area.kind == Kind::Block)
        .map(|planned| &planned.area)
        .collect();
    for spot in saved.spots.iter().filter(|spot| spot.is_active && !moved.contains(&spot.id)) {
        let Some(area) = spot.area_id else {
            let mut around =
                new_blocks.iter().filter(|b| b.center_id == spot.center_id && b.shape.holds(spot.position));
            if let Some(block) = around.next().filter(|_| spot.kind == Kind::Sampling) {
                plan.adopted.push((spot.id, block.id));
            }
            continue;
        };
        let around = [Some(area), by_id.get(&area).and_then(|area| area.quadrant_id)];
        let left = around
            .iter()
            .flatten()
            .filter(|id| changed.contains(id))
            .filter_map(|id| by_id.get(id))
            .find(|area| !area.shape.holds(spot.position));
        if let Some(area) = left {
            plan.outside.push(Outside {
                id: spot.id,
                kind: spot.kind,
                code: spot.code.clone(),
                area: area.code.clone(),
            });
        }
    }
}

fn notice(plan: &mut Plan, saved: &Territory, areas: &[Area]) {
    let mut notices = vec![];
    for Area { id, shape, .. } in plan.areas.iter().map(|p| &p.area).filter(|area| area.kind == Kind::Quadrant) {
        let other = areas.iter().find(|a| a.kind == Kind::Quadrant && a.id != *id && a.shape.overlaps(shape));
        if let Some(other) = other {
            notices.push(Issue { item: *id, code: "overlap".to_owned(), other: Some(other.code.clone()) });
        }
    }
    let moved: HashSet<Uuid> = plan.spots.iter().map(|planned| planned.spot.id).collect();
    let still = saved.spots.iter().filter(|spot| spot.is_active && !moved.contains(&spot.id));
    let spots: Vec<&Spot> = still.chain(plan.spots.iter().map(|planned| &planned.spot)).collect();
    for PlannedSpot { spot, .. } in plan.spots.iter().filter(|planned| planned.spot.kind == Kind::Sampling) {
        let near = spots.iter().filter(|other| {
            other.kind == spot.kind && other.id != spot.id && other.area_id == spot.area_id && spot.area_id.is_some()
        });
        let near = near.map(|other| (distance_m(other.position, spot.position), other));
        if let Some((meters, other)) = near.min_by(|a, b| a.0.total_cmp(&b.0)).filter(|(m, _)| *m < SPACING_M) {
            let other = Some(format!("{} ({meters:.0} m)", other.code));
            notices.push(Issue { item: spot.id, code: "too_close".to_owned(), other });
        }
    }
    plan.notices = notices;
}

/// The code of the area where something would go, to name it after.
pub fn around(saved: &Territory, draft: &[Item], kind: Kind, place: &Place) -> Option<String> {
    let drafted = draft.iter().filter_map(|item| match &item.place {
        Place::Area(shape) => Some((item.kind, item.code.as_str(), shape)),
        Place::Spot(_) => None,
    });
    let changing: HashSet<Uuid> = draft.iter().map(|item| item.id).collect();
    let still = saved.areas.iter().filter(|area| area.is_active && !changing.contains(&area.id));
    let areas: Vec<_> = still.map(|area| (area.kind, area.code.as_str(), &area.shape)).chain(drafted).collect();
    let holding = |wanted: Kind| {
        let mut areas = areas.iter().filter(|(kind, _, _)| *kind == wanted);
        let found = areas.find(|(_, _, area)| match place {
            Place::Area(shape) => area.covers(shape),
            Place::Spot(position) => area.holds(*position),
        });
        found.map(|(_, code, _)| (*code).to_owned())
    };
    match kind {
        Kind::Quadrant => None,
        Kind::Block | Kind::Release => holding(Kind::Quadrant),
        Kind::Sampling => holding(Kind::Block).or_else(|| Some(format!("{}-M1", holding(Kind::Quadrant)?))),
    }
}

/// The number after the last one with this prefix.
pub fn next_code(prefix: &str, taken: impl Fn(&str) -> bool) -> String {
    (1_u32..).map(|n| format!("{prefix}{n}")).find(|code| !taken(code)).unwrap_or_default()
}

/// A name for something new, following the ones already used.
pub fn suggest(saved: &Territory, draft: &[Item], kind: Kind, around: Option<&str>) -> String {
    let areas = saved.areas.iter().map(|area| (area.kind, area.code.as_str()));
    let spots = saved.spots.iter().map(|spot| (spot.kind, spot.code.as_str()));
    let codes = areas.chain(spots).chain(draft.iter().map(|item| (item.kind, item.code.as_str())));
    let codes: Vec<&str> = codes.filter(|(k, _)| *k == kind).map(|(_, code)| code).collect();
    let numbered: Vec<(&str, &str)> = codes
        .iter()
        .map(|code| code.split_at(code.trim_end_matches(|c: char| c.is_ascii_digit()).len()))
        .filter(|(_, number)| !number.is_empty() && number.len() < 9)
        .collect();
    let prefix = match (kind, around) {
        (Kind::Quadrant, _) => {
            let mut uses: BTreeMap<&str, usize> = BTreeMap::new();
            for (prefix, _) in &numbered {
                *uses.entry(prefix).or_default() += 1;
            }
            uses.into_iter().max_by_key(|(_, count)| *count).map_or("C-", |(prefix, _)| prefix).to_owned()
        }
        (Kind::Block, Some(quadrant)) => format!("{quadrant}-M"),
        (Kind::Block, None) => "M-".to_owned(),
        (Kind::Sampling, Some(block)) => format!("{block}-P"),
        (Kind::Sampling, None) => "P-".to_owned(),
        (Kind::Release, Some(quadrant)) => format!("{quadrant}-REL-P"),
        (Kind::Release, None) => "REL-P".to_owned(),
    };
    let last = numbered
        .iter()
        .filter(|(p, _)| *p == prefix)
        .filter_map(|(_, number)| Some((number.parse::<u32>().ok()?, number.len())))
        .max();
    let (number, width) = last.map_or((1, 1), |(number, width)| (number + 1, width));
    format!("{prefix}{number:0width$}")
}

/// Whether the draft was saved, and if not, what to fix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveReport {
    pub saved: bool,
    pub issues: Vec<Issue>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Version {
    pub revision: i32,
    pub is_active: bool,
    pub shape: Shape,
    pub reason: Option<String>,
    pub person_name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpotEvent {
    Created,
    Moved,
    /// Left outside its area on purpose.
    Kept,
    Retired,
    Restored,
}

impl SpotEvent {
    const ALL: [(Self, &str); 5] = [
        (Self::Created, "created"),
        (Self::Moved, "moved"),
        (Self::Kept, "kept"),
        (Self::Retired, "retired"),
        (Self::Restored, "restored"),
    ];

    pub fn as_str(self) -> &'static str {
        Self::ALL.iter().find(|(event, _)| *event == self).map_or("", |(_, name)| name)
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.iter().find(|(_, name)| *name == value).map(|(event, _)| *event)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpotChange {
    pub kind: Kind,
    pub code: String,
    pub event: SpotEvent,
    pub reason: Option<String>,
    pub person_name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
}

/// Everything that happened to a quadrant or a block.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AreaHistory {
    pub versions: Vec<Version>,
    pub changes: Vec<SpotChange>,
}

/// Retires something, or brings it back.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StateChange {
    pub is_active: bool,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportedArea {
    pub code: String,
    pub shape: Shape,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AreaImport {
    pub center_id: Uuid,
    pub areas: Vec<ImportedArea>,
}

/// One quadrant of a file: ready, or the code of what is wrong and the other one involved.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub code: String,
    pub shape: Option<Shape>,
    pub problem: Option<(&'static str, Option<String>)>,
}

/// Names of coordinates that are longitude and latitude.
const WGS84: [&str; 4] =
    ["urn:ogc:def:crs:OGC:1.3:CRS84", "urn:ogc:def:crs:OGC::CRS84", "urn:ogc:def:crs:EPSG::4326", "EPSG:4326"];

/// Reads the polygons of a GeoJSON file. `property` has the name of each one.
pub fn read_geojson(file: &str, property: &str) -> Result<Vec<Row>, &'static str> {
    let file: serde_json::Value =
        serde_json::from_str(file.trim_start_matches('\u{feff}')).map_err(|_| "invalid_geojson")?;
    let features = file["features"].as_array().filter(|_| file["type"] == "FeatureCollection");
    let features = features.ok_or("invalid_geojson")?;
    let crs = &file["crs"];
    if !crs.is_null() && !crs["properties"]["name"].as_str().is_some_and(|name| WGS84.contains(&name)) {
        return Err("unknown_coordinates");
    }
    match features.len() {
        0 => return Err("empty_geojson"),
        n if n > MAX_IMPORT => return Err("too_many_areas"),
        _ => {}
    }
    Ok(features
        .iter()
        .map(|feature| {
            let name = &feature["properties"][property];
            let name = name.as_str().map(str::to_owned).or_else(|| name.as_i64().map(|n| n.to_string()));
            let code = name.as_deref().map(text::code);
            let shape = read_shape(&feature["geometry"]);
            let problem = match (&shape, &code) {
                (Err(problem), _) => Some(*problem),
                (_, None) => Some("missing_code"),
                (_, Some(Err(problem))) => Some(*problem),
                _ => None,
            };
            Row {
                code: code.and_then(Result::ok).or(name).unwrap_or_default().chars().take(40).collect(),
                shape: shape.ok(),
                problem: problem.map(|problem| (problem, None)),
            }
        })
        .collect())
}

fn read_shape(geometry: &serde_json::Value) -> Result<Shape, &'static str> {
    let coordinates = &geometry["coordinates"];
    let rings = match geometry["type"].as_str() {
        Some("Polygon") => coordinates,
        Some("MultiPolygon") if coordinates.as_array().is_some_and(|parts| parts.len() == 1) => &coordinates[0],
        Some("MultiPolygon") => return Err("several_parts"),
        _ => return Err("not_an_area"),
    };
    let positions = rings.as_array().into_iter().flatten().filter_map(|ring| ring.as_array()).flatten();
    if positions.filter_map(|position| position.as_array()).any(|position| position.len() > 2) {
        return Err("has_height");
    }
    let shape = Shape::deserialize(rings).map_err(|_| "invalid_shape")?.rounded();
    shape.check()?;
    Ok(shape)
}

/// Finds names already used and areas on top of another one.
pub fn review(saved: &Territory, rows: &mut [Row]) {
    let quadrants: Vec<&Area> = saved.areas.iter().filter(|area| area.kind == Kind::Quadrant).collect();
    let mut codes: HashSet<String> = quadrants.iter().map(|area| area.code.clone()).collect();
    for row in rows.iter_mut().filter(|row| row.problem.is_none()) {
        if !codes.insert(row.code.clone()) {
            row.problem = Some(("code_taken", None));
        }
    }
    // Comparing the corners first keeps a large file fast.
    let shapes: Vec<_> = rows.iter().map(|row| row.shape.clone().map(|shape| (shape.bounds(), shape))).collect();
    let names: Vec<String> = rows.iter().map(|row| row.code.clone()).collect();
    for (index, row) in rows.iter_mut().enumerate().filter(|(_, row)| row.problem.is_none()) {
        let Some(shape) = &row.shape else { continue };
        let bounds = shape.bounds();
        let on_saved = quadrants.iter().find(|area| area.is_active && area.shape.overlaps(shape));
        let on_row = || {
            let mut others = shapes.iter().enumerate().filter(|(other, _)| *other != index);
            others.find(|(_, other)| {
                other.as_ref().is_some_and(|(near, other)| touch(near, &bounds) && other.overlaps(shape))
            })
        };
        let other = on_saved.map(|area| area.code.clone()).or_else(|| on_row().map(|(other, _)| names[other].clone()));
        if let Some(other) = other {
            row.problem = Some(("overlap", Some(other)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes::tests::rectangle;

    const CENTER: Uuid = Uuid::from_u128(1);

    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    fn area(n: u128, kind: Kind, quadrant: Option<u128>, code: &str, shape: Shape) -> Area {
        let quadrant_id = quadrant.map(id);
        Area { id: id(n), kind, center_id: CENTER, quadrant_id, code: code.into(), revision: 1, is_active: true, shape }
    }

    fn at(x: f64, y: f64) -> Position {
        rectangle(x, y, 1.0, 1.0).0[0][0]
    }

    fn spot(n: u128, kind: Kind, area: Option<u128>, code: &str, position: Position) -> Spot {
        Spot { id: id(n), kind, center_id: CENTER, area_id: area.map(id), code: code.into(), position, is_active: true }
    }

    /// One quadrant with a block on its left half and a point of each kind.
    fn saved() -> Territory {
        Territory {
            areas: vec![
                area(10, Kind::Quadrant, None, "C-07", rectangle(0.0, 0.0, 10.0, 10.0)),
                area(11, Kind::Block, Some(10), "C-07-M1", rectangle(0.0, 0.0, 5.0, 10.0)),
            ],
            spots: vec![
                spot(20, Kind::Sampling, Some(11), "C-07-M1-P1", at(1.0, 1.0)),
                spot(21, Kind::Release, Some(10), "C-07-REL-P1", at(9.0, 9.0)),
            ],
        }
    }

    fn new(n: u128, kind: Kind, code: &str, place: Place) -> Item {
        let center_id = (kind == Kind::Quadrant).then_some(CENTER);
        Item { id: id(n), kind, code: code.into(), center_id, place, before: None }
    }

    fn read(saved: &Territory, items: Vec<Item>) -> Plan {
        plan(saved, &Draft { items, ..Draft::default() }, || id(99))
    }

    fn problems(plan: &Plan) -> Vec<&str> {
        plan.issues.iter().map(|issue| issue.code.as_str()).collect()
    }

    #[test]
    fn new_things_find_where_they_belong() {
        let plan = read(
            &saved(),
            vec![
                new(33, Kind::Sampling, "s", Place::Spot(at(7.0, 2.0))),
                new(32, Kind::Block, "c-07-m2", Place::Area(rectangle(5.0, 0.0, 5.0, 5.0))),
                new(34, Kind::Release, "R", Place::Spot(at(7.0, 7.0))),
            ],
        );
        assert_eq!(problems(&plan), Vec::<&str>::new());
        assert_eq!((plan.areas[0].area.code.as_str(), plan.areas[0].area.quadrant_id), ("C-07-M2", Some(id(10))));
        let places: Vec<_> = plan.spots.iter().map(|p| (p.spot.code.as_str(), p.spot.area_id)).collect();
        assert_eq!(places, [("S", Some(id(32))), ("R", Some(id(10)))]);
        assert!(plan.outside.is_empty() && plan.blocked(&Draft::default()).is_none());
    }

    #[test]
    fn each_problem_says_what_to_fix() {
        let outside = at(50.0, 50.0);
        for (item, code) in [
            (new(30, Kind::Quadrant, "", Place::Area(rectangle(20.0, 0.0, 5.0, 5.0))), "invalid_code_format"),
            (new(30, Kind::Quadrant, "c-07", Place::Area(rectangle(20.0, 0.0, 5.0, 5.0))), "code_taken"),
            (new(30, Kind::Quadrant, "C-8", Place::Area(Shape(vec![]))), "invalid_shape"),
            (new(30, Kind::Block, "B", Place::Area(rectangle(8.0, 0.0, 5.0, 5.0))), "outside_quadrant"),
            (new(30, Kind::Sampling, "P", Place::Spot(at(7.0, 7.0))), "outside_block"),
            (new(30, Kind::Release, "R", Place::Spot(outside)), "outside_quadrant"),
            (new(30, Kind::Release, "R", Place::Spot([f64::NAN, 0.0])), "invalid_shape"),
        ] {
            assert_eq!(problems(&read(&saved(), vec![item])), [code]);
        }
        let mut lost = new(30, Kind::Quadrant, "C-8", Place::Area(rectangle(20.0, 0.0, 5.0, 5.0)));
        lost.center_id = None;
        assert_eq!(problems(&read(&saved(), vec![lost.clone()])), ["center_required"]);
        // Codes are unique in the draft too, but each kind has its own.
        lost.center_id = Some(CENTER);
        let twin = Item { id: id(31), ..lost.clone() };
        let release = new(32, Kind::Release, "C-8", Place::Spot(at(9.0, 1.0)));
        assert_eq!(problems(&read(&saved(), vec![lost, twin, release])), ["code_taken"]);
    }

    #[test]
    fn the_first_point_of_an_empty_quadrant_creates_its_block() {
        let quadrant = new(30, Kind::Quadrant, "C-08", Place::Area(rectangle(20.0, 0.0, 10.0, 10.0)));
        let points = [31, 32].map(|n| new(n, Kind::Sampling, &format!("P{n}"), Place::Spot(at(n as f64 - 9.0, 1.0))));
        let plan = read(&saved(), [vec![quadrant], points.to_vec()].concat());
        assert_eq!(problems(&plan), Vec::<&str>::new());
        let codes: Vec<_> = plan.areas.iter().map(|p| p.area.code.as_str()).collect();
        assert_eq!(codes, ["C-08", "C-08-M1"]);
        assert!(plan.spots.iter().all(|p| p.spot.area_id == Some(id(99))));
    }

    #[test]
    fn points_left_out_need_a_decision_and_a_reason() {
        let mut change = new(10, Kind::Quadrant, "C-07", Place::Area(rectangle(0.0, 0.0, 8.0, 10.0)));
        change.before = Some(Before::Revision(1));
        let mut draft = Draft { items: vec![change.clone()], ..Draft::default() };
        let read = |draft: &Draft| plan(&saved(), draft, || id(99));
        let result = read(&draft);
        assert_eq!(result.outside.iter().map(|o| o.code.as_str()).collect::<Vec<_>>(), ["C-07-REL-P1"]);
        assert_eq!((result.areas[0].area.revision, result.areas[0].is_new), (2, false));
        assert_eq!(result.blocked(&draft), Some("undecided_points"));
        draft.decisions.insert(id(21), Decision::Keep);
        assert_eq!(read(&draft).blocked(&draft), Some("invalid_reason"));
        draft.reason = "La calle cambió".into();
        assert_eq!(read(&draft).blocked(&draft), None);
        // Moving it inside also solves it.
        let mut point = new(21, Kind::Release, "", Place::Spot(at(7.0, 7.0)));
        point.before = Some(Before::Position(at(9.0, 9.0)));
        let draft = Draft { items: vec![change, point], ..Draft::default() };
        assert!(read(&draft).outside.is_empty() && read(&draft).blocked(&draft).is_none());
    }

    #[test]
    fn a_shape_keeps_its_blocks_and_notices_who_was_first() {
        let mut change = new(10, Kind::Quadrant, "C-07", Place::Area(rectangle(2.0, 0.0, 8.0, 10.0)));
        change.before = Some(Before::Revision(1));
        let plan = read(&saved(), vec![change.clone()]);
        assert_eq!((problems(&plan), plan.issues[0].other.as_deref()), (vec!["block_left_out"], Some("C-07-M1")));
        change.before = Some(Before::Revision(3));
        assert_eq!(problems(&read(&saved(), vec![change])), ["changed_meanwhile"]);
        let mut block = new(11, Kind::Block, "", Place::Area(rectangle(0.0, 0.0, 12.0, 5.0)));
        block.before = Some(Before::Revision(1));
        assert_eq!(problems(&read(&saved(), vec![block])), ["outside_its_quadrant"]);
        let mut point = new(20, Kind::Sampling, "", Place::Spot(at(2.0, 2.0)));
        point.before = Some(Before::Position(at(3.0, 3.0)));
        assert_eq!(problems(&read(&saved(), vec![point])), ["changed_meanwhile"]);
    }

    #[test]
    fn what_was_already_saved_is_not_saved_twice() {
        let again = new(20, Kind::Sampling, "C-07-M1-P1", Place::Spot(at(1.0, 1.0)));
        let plan = read(&saved(), vec![again]);
        assert!(plan.spots.is_empty() && plan.issues.is_empty());
    }

    #[test]
    fn points_without_a_block_join_the_one_drawn_around_them() {
        let mut territory = saved();
        territory.spots.push(spot(22, Kind::Sampling, None, "P-1", at(7.0, 2.0)));
        territory.spots.push(spot(23, Kind::Sampling, None, "P-2", at(70.0, 2.0)));
        let block = new(32, Kind::Block, "M2", Place::Area(rectangle(5.0, 0.0, 5.0, 5.0)));
        assert_eq!(read(&territory, vec![block]).adopted, [(id(22), id(32))]);
        // Until then they move freely, but not to another center.
        let mut point = new(23, Kind::Sampling, "", Place::Spot(at(60.0, 2.0)));
        point.before = Some(Before::Position(at(70.0, 2.0)));
        assert!(read(&territory, vec![point.clone()]).issues.is_empty());
        territory.spots[3].center_id = id(2);
        point.place = Place::Spot(at(1.0, 5.0));
        assert_eq!(problems(&read(&territory, vec![point])), ["other_center"]);
    }

    #[test]
    fn overlaps_and_close_points_are_only_noticed() {
        let quadrant = new(30, Kind::Quadrant, "C-08", Place::Area(rectangle(9.0, 0.0, 10.0, 10.0)));
        let point = new(31, Kind::Sampling, "P", Place::Spot(at(1.2, 1.0)));
        let plan = read(&saved(), vec![quadrant, point]);
        assert!(plan.issues.is_empty());
        let notices: Vec<_> = plan.notices.iter().map(|n| (n.code.as_str(), n.other.as_deref())).collect();
        assert_eq!(notices, [("overlap", Some("C-07")), ("too_close", Some("C-07-M1-P1 (21 m)"))]);
    }

    #[test]
    fn suggested_names_follow_the_ones_in_use() {
        let mut territory = saved();
        assert_eq!(suggest(&territory, &[], Kind::Quadrant, None), "C-08");
        assert_eq!(suggest(&territory, &[], Kind::Block, Some("C-07")), "C-07-M2");
        assert_eq!(suggest(&territory, &[], Kind::Sampling, Some("C-07-M1")), "C-07-M1-P2");
        assert_eq!(suggest(&territory, &[], Kind::Release, Some("C-09")), "C-09-REL-P1");
        let draft = [new(30, Kind::Quadrant, "C-08", Place::Area(Shape(vec![])))];
        assert_eq!(suggest(&territory, &draft, Kind::Quadrant, None), "C-09");
        for (kind, place, name) in [
            (Kind::Block, Place::Area(rectangle(6.0, 1.0, 2.0, 2.0)), Some("C-07")),
            (Kind::Sampling, Place::Spot(at(1.0, 1.0)), Some("C-07-M1")),
            (Kind::Sampling, Place::Spot(at(7.0, 1.0)), Some("C-07-M1")),
            (Kind::Release, Place::Spot(at(7.0, 1.0)), Some("C-07")),
            (Kind::Release, Place::Spot(at(70.0, 1.0)), None),
        ] {
            assert_eq!(around(&territory, &draft, kind, &place).as_deref(), name);
        }
        territory.areas.clear();
        assert_eq!(suggest(&territory, &[], Kind::Quadrant, None), "C-1");
    }

    #[test]
    fn a_file_says_what_is_wrong_with_each_area() {
        let feature = |code: serde_json::Value, geometry: serde_json::Value| serde_json::json!({ "type": "Feature", "properties": { "name": code }, "geometry": geometry });
        let polygon = |x: f64| serde_json::json!({ "type": "Polygon", "coordinates": rectangle(x, 0.0, 5.0, 5.0) });
        let one = |parts: usize| serde_json::json!({ "type": "MultiPolygon", "coordinates": vec![rectangle(80.0, 0.0, 5.0, 5.0); parts] });
        let mut high = polygon(90.0);
        high["coordinates"][0][0] = serde_json::json!([1, 2, 3]);
        let file = serde_json::json!({ "type": "FeatureCollection", "features": [
            feature("c-20".into(), polygon(20.0)),
            feature(21.into(), one(1)),
            feature("C-20".into(), polygon(40.0)),
            feature("C-22".into(), polygon(9.0)),
            feature("C-23".into(), polygon(22.0)),
            feature(serde_json::Value::Null, polygon(60.0)),
            feature("C-25".into(), one(2)),
            feature("C-26".into(), high),
            feature("C-27".into(), serde_json::json!({ "type": "Point", "coordinates": [1, 2] })),
        ] });
        let mut rows = read_geojson(&file.to_string(), "name").unwrap_or_else(|e| panic!("{e}"));
        review(&saved(), &mut rows);
        let problems: Vec<_> = rows.iter().map(|row| row.problem.as_ref().map_or("", |(code, _)| *code)).collect();
        assert_eq!(
            problems,
            [
                "overlap",
                "",
                "code_taken",
                "overlap",
                "overlap",
                "missing_code",
                "several_parts",
                "has_height",
                "not_an_area"
            ]
        );
        assert_eq!(rows[3].problem, Some(("overlap", Some("C-07".into()))));
        for (text, code) in [
            ("{", "invalid_geojson"),
            (r#"{"type":"FeatureCollection","features":[]}"#, "empty_geojson"),
            (
                r#"{"type":"FeatureCollection","crs":{"properties":{"name":"EPSG:32614"}},"features":[{}]}"#,
                "unknown_coordinates",
            ),
        ] {
            assert_eq!(read_geojson(text, "name"), Err(code));
        }
    }
}
