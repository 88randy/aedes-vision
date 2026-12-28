//! What is drawn but not saved, and how to undo it.

use std::collections::BTreeMap;

use aedes_domain::territory::{Before, Decision, Draft, Item, Kind, Place, Plan, Territory, around, plan, suggest};
use leptos::prelude::*;
use uuid::Uuid;

const STEPS: usize = 100;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct History {
    past: Vec<Vec<Item>>,
    pub items: Vec<Item>,
    future: Vec<Vec<Item>>,
}

impl History {
    /// A step that can be undone.
    pub fn commit(&mut self, change: impl FnOnce(&mut Vec<Item>)) {
        self.past.push(self.items.clone());
        if self.past.len() > STEPS {
            self.past.remove(0);
        }
        self.future.clear();
        change(&mut self.items);
    }

    /// Things that are not a step of their own, like typing a name.
    pub fn amend(&mut self, change: impl FnOnce(&mut Vec<Item>)) {
        change(&mut self.items);
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub fn undo(&mut self) {
        if let Some(items) = self.past.pop() {
            self.future.push(std::mem::replace(&mut self.items, items));
        }
    }

    pub fn redo(&mut self) {
        if let Some(items) = self.future.pop() {
            self.past.push(std::mem::replace(&mut self.items, items));
        }
    }

    pub fn item(&self, id: Uuid) -> Option<&Item> {
        self.items.iter().find(|item| item.id == id)
    }
}

/// A saved thing, ready to be changed.
pub fn saved_item(saved: &Territory, id: Uuid) -> Option<Item> {
    if let Some(area) = saved.area(id).filter(|area| area.is_active) {
        return Some(Item {
            id,
            kind: area.kind,
            code: area.code.clone(),
            center_id: Some(area.center_id),
            place: Place::Area(area.shape.clone()),
            before: Some(Before::Revision(area.revision)),
        });
    }
    let spot = saved.spot(id).filter(|spot| spot.is_active)?;
    Some(Item {
        id,
        kind: spot.kind,
        code: spot.code.clone(),
        center_id: Some(spot.center_id),
        place: Place::Spot(spot.position),
        before: Some(Before::Position(spot.position)),
    })
}

/// Selecting something saved puts it in the draft, but it is not a change until it moves.
fn is_change(saved: &Territory, item: &Item) -> bool {
    item.before.is_none() || saved_item(saved, item.id).is_none_or(|now| now != *item)
}

pub fn changes(saved: &Territory, items: &[Item]) -> Vec<Item> {
    items.iter().filter(|item| is_change(saved, item)).cloned().collect()
}

/// Something new, named after where it is.
pub fn new_item(saved: &Territory, items: &[Item], id: Uuid, kind: Kind, place: Place, center: Option<Uuid>) -> Item {
    let around = around(saved, items, kind, &place);
    let code = suggest(saved, items, kind, around.as_deref());
    Item { id, kind, code, center_id: center.filter(|_| kind == Kind::Quadrant), place, before: None }
}

/// The draft with everything that depends on it.
#[derive(Clone, Copy)]
pub struct Drafting {
    pub history: RwSignal<History>,
    pub decisions: RwSignal<BTreeMap<Uuid, Decision>>,
    pub reason: RwSignal<String>,
    pub draft: Memo<Draft>,
    pub plan: Memo<Plan>,
}

impl Drafting {
    pub fn new(saved: Memo<Territory>) -> Self {
        let history = RwSignal::new(History::default());
        let decisions = RwSignal::new(BTreeMap::new());
        let reason = RwSignal::new(String::new());
        let items = Memo::new(move |_| saved.with(|saved| history.with(|history| changes(saved, &history.items))));
        // The reason does not change where things are, so typing it does not check the map again.
        let plan = Memo::new(move |_| {
            let mut block = 0;
            let draft = Draft { items: items.get(), ..Draft::default() };
            // The server names the blocks it adds. Here they only need to be different.
            saved.with(|saved| {
                plan(saved, &draft, || {
                    block += 1;
                    Uuid::from_u128(block)
                })
            })
        });
        let draft = Memo::new(move |_| {
            // Only about points that are still outside.
            let outside: Vec<Uuid> = plan.with(|plan| plan.outside.iter().map(|spot| spot.id).collect());
            let decisions = decisions.get().into_iter().filter(|(id, _)| outside.contains(id)).collect();
            let reason = if outside.is_empty() { String::new() } else { reason.get().trim().to_owned() };
            Draft { items: items.get(), decisions, reason }
        });
        Self { history, decisions, reason, draft, plan }
    }

    pub fn is_dirty(self) -> bool {
        self.draft.with(|draft| !draft.items.is_empty())
    }

    pub fn clear(self) {
        self.history.set(History::default());
        self.decisions.update(BTreeMap::clear);
        self.reason.set(String::new());
    }
}

#[cfg(test)]
mod tests {
    use aedes_domain::territory::Spot;

    use super::*;

    fn saved() -> Territory {
        let spot = Spot {
            id: Uuid::from_u128(1),
            kind: Kind::Sampling,
            center_id: Uuid::from_u128(9),
            area_id: None,
            code: "P-1".to_owned(),
            position: [-99.0, 19.0],
            is_active: true,
        };
        Territory { spots: vec![spot], ..Territory::default() }
    }

    #[test]
    fn each_step_can_be_undone_and_done_again() {
        let saved = saved();
        let mut history = History::default();
        let add = |history: &mut History, n: u128| {
            let item =
                new_item(&saved, &history.items, Uuid::from_u128(n), Kind::Sampling, Place::Spot([0.0; 2]), None);
            history.commit(|items| items.push(item));
        };
        add(&mut history, 2);
        add(&mut history, 3);
        assert_eq!(history.items.iter().map(|i| i.code.as_str()).collect::<Vec<_>>(), ["P-2", "P-3"]);
        history.undo();
        assert_eq!((history.items.len(), history.can_redo()), (1, true));
        history.redo();
        assert_eq!(history.items.len(), 2);
        history.undo();
        add(&mut history, 4);
        assert!(!history.can_redo());
        (0..200).for_each(|_| history.commit(|_| {}));
        assert_eq!(history.past.len(), STEPS);
    }

    #[test]
    fn selecting_is_not_changing() {
        let saved = saved();
        let mut items: Vec<Item> = saved_item(&saved, Uuid::from_u128(1)).into_iter().collect();
        assert!(changes(&saved, &items).is_empty());
        items[0].place = Place::Spot([-99.1, 19.0]);
        assert_eq!(changes(&saved, &items).len(), 1);
    }
}
