//! The week as a board: who does what on which day, and how much fits.

use serde::{Deserialize, Serialize};
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

/// Changes accepted at once.
pub const MAX_MOVES: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Work {
    Visit,
    Release,
}

/// Someone on some day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Slot {
    pub person_id: Uuid,
    pub due_on: Date,
}

/// What can be dragged: the points of one quadrant, handed out or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Source {
    pub work: Work,
    /// Missing for the points outside any quadrant.
    pub quadrant_id: Option<Uuid>,
    /// Missing while nobody has it.
    pub slot: Option<Slot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub source: Source,
    pub code: Option<String>,
    pub points: i32,
    pub done: i32,
    /// Capsules for each point, when they are all the same.
    pub quantity: Option<i32>,
}

impl Group {
    pub fn pending(&self) -> i32 {
        self.points - self.done
    }
}

/// Points of a quadrant without a plan this week.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Free {
    pub work: Work,
    pub quadrant_id: Option<Uuid>,
    pub code: Option<String>,
    pub points: i32,
    /// Planned in the week before, and nobody went.
    pub missed: i32,
    /// Who had it last, and when.
    pub last: Option<Slot>,
    pub quantity: Option<i32>,
}

impl Free {
    pub fn source(&self) -> Source {
        Source { work: self.work, quadrant_id: self.quadrant_id, slot: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbsenceKind {
    Rest,
    Vacation,
    Sick,
    Other,
}

impl AbsenceKind {
    pub const ALL: [Self; 4] = [Self::Rest, Self::Vacation, Self::Sick, Self::Other];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rest => "rest",
            Self::Vacation => "vacation",
            Self::Sick => "sick",
            Self::Other => "other",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Absence {
    pub id: Uuid,
    pub kind: AbsenceKind,
    pub from: Date,
    pub to: Date,
}

impl Absence {
    pub fn covers(&self, day: Date) -> bool {
        (self.from..=self.to).contains(&day)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewAbsence {
    pub person_id: Uuid,
    pub kind: AbsenceKind,
    pub from: Date,
    pub to: Date,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub id: Uuid,
    pub name: String,
    /// Without it, they left the center and only what they still had is here.
    pub is_active: bool,
    /// Of this week and later.
    pub absences: Vec<Absence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Board {
    pub start: Date,
    pub today: Date,
    /// From Sunday, which is 0.
    pub work_days: Vec<i16>,
    pub people: Vec<Member>,
    pub groups: Vec<Group>,
    pub free: Vec<Free>,
    /// The last week before this one with something planned.
    pub previous: Option<Date>,
}

/// Points that go from one place of the board to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Move {
    pub source: Source,
    /// Missing to take them out of the week.
    pub to: Option<Slot>,
    /// Only some of the points, by block.
    pub limit: Option<i32>,
    /// Capsules for each point, when a release had no plan.
    pub quantity: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Moves {
    /// Of the change, so sending it twice does it once.
    pub id: Uuid,
    pub center_id: Uuid,
    /// The first day of the week on screen.
    pub week: Date,
    pub moves: Vec<Move>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    pub moved: i64,
    /// They already had something that day.
    pub skipped: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CopyWeek {
    pub id: Uuid,
    pub center_id: Uuid,
    pub from: Date,
    pub to: Date,
    /// 1 means only that week.
    pub weeks: u8,
    /// Without it, only says what would happen.
    pub save: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopiedWeek {
    pub people: Vec<(String, i64)>,
    /// Days that passed, points that already had a plan, and people who left or are away.
    pub skipped: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Assigned,
    Removed,
    Moved,
    Copied,
}

impl ChangeKind {
    pub const ALL: [Self; 4] = [Self::Assigned, Self::Removed, Self::Moved, Self::Copied];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Assigned => "assigned",
            Self::Removed => "removed",
            Self::Moved => "moved",
            Self::Copied => "copied",
        }
    }
}

/// Where it was or where it went, with the name of the person.
pub type Named = (String, Date);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeLine {
    pub work: Work,
    pub code: Option<String>,
    pub points: i64,
    pub from: Option<Named>,
    pub to: Option<Named>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub id: Uuid,
    pub kind: ChangeKind,
    pub by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub is_undone: bool,
    pub lines: Vec<ChangeLine>,
}

impl Board {
    pub fn days(&self) -> impl Iterator<Item = Date> + use<> {
        let start = self.start;
        (0..7).map(move |n| start + Duration::days(n))
    }

    pub fn is_work_day(&self, day: Date) -> bool {
        self.work_days.contains(&i16::from(day.weekday().number_days_from_sunday()))
    }

    pub fn person(&self, id: Uuid) -> Option<&Member> {
        self.people.iter().find(|p| p.id == id)
    }

    pub fn absence(&self, slot: Slot) -> Option<AbsenceKind> {
        self.person(slot.person_id)?.absences.iter().find(|a| a.covers(slot.due_on)).map(|a| a.kind)
    }

    /// Whether something can be handed to them on that day.
    pub fn accepts(&self, slot: Slot) -> bool {
        slot.due_on >= self.today
            && self.person(slot.person_id).is_some_and(|p| p.is_active)
            && self.absence(slot).is_none()
    }

    pub fn load(&self, slot: Slot) -> i32 {
        self.groups.iter().filter(|g| g.source.slot == Some(slot)).map(|g| g.points).sum()
    }

    /// The day to use when someone is chosen and the day is not: the one it had, or the lightest.
    pub fn best_day(&self, source: Source, person_id: Uuid) -> Option<Date> {
        let last = match source.slot {
            Some(slot) => Some(slot.due_on),
            None => self.find_free(source).and_then(|f| f.last).map(|slot| self.same_weekday(slot.due_on)),
        };
        let slot = |due_on| Slot { person_id, due_on };
        if let Some(day) = last.filter(|day| self.accepts(slot(*day)) && self.days().any(|d| d == *day)) {
            return Some(day);
        }
        let open = || self.days().filter(|day| self.accepts(slot(*day)));
        open().filter(|day| self.is_work_day(*day)).min_by_key(|day| self.load(slot(*day))).or_else(|| open().next())
    }

    fn same_weekday(&self, day: Date) -> Date {
        self.start + Duration::days(i64::from(day.weekday().number_days_from_sunday()))
    }

    fn find_free(&self, source: Source) -> Option<&Free> {
        self.free.iter().find(|f| f.source() == source)
    }

    /// How many points a source can still give.
    pub fn available(&self, source: Source) -> i32 {
        match source.slot {
            None => self.find_free(source).map_or(0, |f| f.points),
            Some(_) => self.groups.iter().find(|g| g.source == source).map_or(0, Group::pending),
        }
    }

    /// The board as it will be, without waiting for the server.
    pub fn apply(&mut self, change: &Move) {
        let Move { source, to, limit, quantity } = *change;
        let amount = self.available(source).min(limit.unwrap_or(i32::MAX));
        if amount <= 0 || source.slot == to {
            return;
        }
        let (code, had, last) = match source.slot {
            None => {
                let Some(free) = self.free.iter_mut().find(|f| f.source() == source) else { return };
                free.points -= amount;
                (free.code.clone(), free.quantity, None)
            }
            Some(slot) => {
                let Some(group) = self.groups.iter_mut().find(|g| g.source == source) else { return };
                group.points -= amount;
                (group.code.clone(), group.quantity, Some(slot))
            }
        };
        let quantity = quantity.or(had);
        self.free.retain(|f| f.points > 0);
        self.groups.retain(|g| g.points > 0);
        let target = Source { slot: to, ..source };
        if to.is_none() {
            match self.free.iter_mut().find(|f| f.source() == target) {
                Some(free) => free.points += amount,
                None => self.free.push(Free {
                    work: source.work,
                    quadrant_id: source.quadrant_id,
                    code,
                    points: amount,
                    missed: 0,
                    last,
                    quantity,
                }),
            }
        } else if let Some(group) = self.groups.iter_mut().find(|g| g.source == target) {
            group.points += amount;
        } else {
            self.groups.push(Group { source: target, code, points: amount, done: 0, quantity });
        }
    }

    /// The most points anyone has in one day, to compare the days with each other.
    pub fn busiest(&self) -> i32 {
        let slots = self.people.iter().flat_map(|p| self.days().map(|due_on| Slot { person_id: p.id, due_on }));
        slots.map(|slot| self.load(slot)).max().unwrap_or(0)
    }

    /// Hands out these sources whole, on work days. Whoever had a quadrant keeps it, on the same day when that
    /// day is open. The others go to the lightest days of everyone. What is left has nobody to take it.
    pub fn share(&self, sources: &[Source], among: &[Uuid]) -> Vec<Move> {
        let last = |source: &Source| match source.slot {
            Some(slot) => Some(slot),
            None => self
                .find_free(*source)
                .and_then(|f| f.last)
                .map(|slot| Slot { due_on: self.same_weekday(slot.due_on), ..slot }),
        };
        let mut board = self.clone();
        let mut sources: Vec<(Source, Option<Slot>)> = sources.iter().map(|s| (*s, last(s))).collect();
        // What someone already does first, so the rest evens out what is left. Large ones are harder to place.
        sources.sort_by_key(|(source, last)| {
            let is_new = !last.is_some_and(|slot| among.contains(&slot.person_id));
            (is_new, std::cmp::Reverse(self.available(*source)))
        });
        let mut moves = Vec::new();
        for (source, last) in sources {
            let quantity = self.find_free(source).and_then(|f| f.quantity);
            // Without knowing how many capsules, someone has to say it.
            if source.work == Work::Release && source.slot.is_none() && quantity.is_none() {
                continue;
            }
            let week =
                |person_id: Uuid| -> i32 { board.days().map(|due_on| board.load(Slot { person_id, due_on })).sum() };
            let best = among
                .iter()
                .flat_map(|person_id| board.days().map(|due_on| Slot { person_id: *person_id, due_on }))
                .filter(|slot| board.is_work_day(slot.due_on) && board.accepts(*slot))
                .min_by_key(|slot| {
                    let is_other = !last.is_some_and(|l| l.person_id == slot.person_id);
                    let is_moved = is_other || !last.is_some_and(|l| l.due_on == slot.due_on);
                    (is_other, is_moved, board.load(*slot), week(slot.person_id))
                });
            let Some(to) = best else { continue };
            let step = Move { source, to: Some(to), limit: None, quantity };
            board.apply(&step);
            moves.push(step);
        }
        moves
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    const ANA: Uuid = Uuid::from_u128(1);
    const LEO: Uuid = Uuid::from_u128(2);

    fn slot(person_id: Uuid, day: u8) -> Slot {
        Slot { person_id, due_on: date!(2026 - 03 - 01) + Duration::days(i64::from(day)) }
    }

    fn free(quadrant: u128, points: i32, last: Option<Slot>) -> Free {
        let code = Some(format!("C-{quadrant}"));
        let quadrant_id = Some(Uuid::from_u128(quadrant));
        Free { work: Work::Visit, quadrant_id, code, points, missed: 0, last, quantity: None }
    }

    /// Monday, with nobody away.
    fn board(free: Vec<Free>) -> Board {
        let person = |id, name: &str| Member { id, name: name.into(), is_active: true, absences: vec![] };
        Board {
            start: date!(2026 - 03 - 01),
            today: date!(2026 - 03 - 02),
            work_days: vec![1, 2, 3, 4, 5],
            people: vec![person(ANA, "Ana"), person(LEO, "Leo")],
            groups: vec![],
            free,
            previous: None,
        }
    }

    fn away(board: &mut Board, index: usize, from: u8, to: u8) {
        let day = |n| slot(ANA, n).due_on;
        let absence = Absence { id: Uuid::nil(), kind: AbsenceKind::Vacation, from: day(from), to: day(to) };
        board.people[index].absences.push(absence);
    }

    #[test]
    fn a_card_goes_and_comes_back() {
        let mut board = board(vec![free(7, 12, None)]);
        let source = board.free[0].source();
        board.apply(&Move { source, to: Some(slot(ANA, 2)), limit: Some(5), quantity: None });
        assert_eq!((board.free[0].points, board.load(slot(ANA, 2))), (7, 5));
        board.apply(&Move { source, to: Some(slot(ANA, 2)), limit: None, quantity: None });
        assert_eq!((board.free.len(), board.groups.len(), board.load(slot(ANA, 2))), (0, 1, 12));
        // What was already visited stays with who did it.
        board.groups[0].done = 4;
        let taken = board.groups[0].source;
        board.apply(&Move { source: taken, to: Some(slot(LEO, 3)), limit: None, quantity: None });
        assert_eq!((board.load(slot(ANA, 2)), board.load(slot(LEO, 3))), (4, 8));
        let taken = Source { slot: Some(slot(LEO, 3)), ..taken };
        board.apply(&Move { source: taken, to: None, limit: None, quantity: None });
        assert_eq!(board.free[0].points, 8);
    }

    #[test]
    fn the_day_is_the_usual_one_or_the_lightest() {
        // The week before it was on Tuesday.
        let mut board = board(vec![free(7, 12, Some(Slot { due_on: date!(2026 - 02 - 24), ..slot(ANA, 0) }))]);
        let source = board.free[0].source();
        assert_eq!(board.best_day(source, LEO), Some(slot(LEO, 2).due_on));
        away(&mut board, 1, 2, 2);
        assert_eq!(board.best_day(source, LEO), Some(slot(LEO, 1).due_on));
        away(&mut board, 1, 1, 6);
        assert_eq!(board.best_day(source, LEO), None);
    }

    fn shared(board: &mut Board, among: &[Uuid]) {
        let sources: Vec<Source> = board.free.iter().map(Free::source).collect();
        for step in board.share(&sources, among) {
            board.apply(&step);
        }
    }

    fn loads(board: &Board, person: Uuid) -> [i32; 7] {
        [0, 1, 2, 3, 4, 5, 6].map(|day| board.load(slot(person, day)))
    }

    #[test]
    fn sharing_keeps_the_habit_whatever_the_load() {
        let before = |person, day: i64| {
            Some(Slot { person_id: person, due_on: slot(person, 0).due_on - Duration::days(7 - day) })
        };
        let mut board =
            board(vec![free(1, 50, before(LEO, 4)), free(2, 40, before(LEO, 4)), free(3, 5, before(LEO, 2))]);
        away(&mut board, 1, 2, 2);
        shared(&mut board, &[ANA, LEO]);
        // Tuesday is closed for Leo, who keeps that one on another day.
        assert_eq!((loads(&board, ANA), loads(&board, LEO)), ([0; 7], [0, 5, 0, 0, 90, 0, 0]));
    }

    #[test]
    fn sharing_evens_out_the_open_days() {
        let mut board = board((1..=8).map(|quadrant| free(quadrant, 10, None)).collect());
        away(&mut board, 0, 3, 5);
        shared(&mut board, &[ANA, LEO]);
        assert!(board.free.is_empty());
        // Whoever rests three days gets less.
        assert_eq!(loads(&board, ANA).iter().sum::<i32>() + loads(&board, LEO).iter().sum::<i32>(), 80);
        assert_eq!(board.busiest(), 20);
        assert!(loads(&board, ANA)[3..].iter().all(|load| *load == 0));
        assert!((2..=3).all(|day| loads(&board, LEO)[day] > 0));
        assert_eq!([loads(&board, ANA), loads(&board, LEO)].map(|l| (l[0], l[6])), [(0, 0); 2]);
        assert_eq!(board.groups.iter().map(|g| g.points).min(), Some(10));
    }

    #[test]
    fn sharing_leaves_what_nobody_can_take() {
        let mut board = board(vec![free(1, 10, None)]);
        away(&mut board, 0, 0, 6);
        shared(&mut board, &[ANA]);
        assert_eq!(board.free[0].points, 10);
    }
}
