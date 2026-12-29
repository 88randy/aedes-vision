//! The same week over the quadrants themselves, for whoever knows the place and not its code.

use aedes_domain::board::{Board, Group, Source, Work};
use leptos::prelude::*;
use uuid::Uuid;

use super::{Desk, card, is_shown, points};
use crate::{
    dates,
    map::{AreaMap, AreaMark, small},
    parts::Nothing,
    words::t,
};

/// What there is to do in a quadrant this week.
struct Here {
    free: Vec<(Source, i32)>,
    taken: Vec<Group>,
}

impl Here {
    fn of(desk: Desk, board: &Board, id: Uuid) -> Self {
        let fits = |source: Source| source.quadrant_id == Some(id) && desk.only.get().is_none_or(|w| w == source.work);
        let free = board.free.iter().filter(|f| fits(f.source())).map(|f| (f.source(), f.points)).collect();
        Self { free, taken: board.groups.iter().filter(|g| fits(g.source)).cloned().collect() }
    }

    /// Who goes, once each.
    fn names(&self, board: &Board) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for slot in self.taken.iter().filter_map(|g| g.source.slot) {
            let name = board.person(slot.person_id).map(|p| p.name.clone()).unwrap_or_default();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }
}

#[component]
pub fn OnMap(desk: Desk) -> impl IntoView {
    let chosen = RwSignal::new(String::new());
    let areas = Signal::derive(move || {
        let map = desk.map.value().unwrap_or_default();
        let chosen = chosen.get();
        desk.board.with(|board| {
            let Some(board) = board else { return Vec::new() };
            let shown =
                map.quadrants.iter().filter(|o| is_shown(desk, desk.only.get().unwrap_or(Work::Visit), Some(&o.code)));
            let marks = shown.map(|outline| {
                let here = Here::of(desk, board, outline.id);
                let (look, note) = match (here.free.is_empty(), here.names(board)) {
                    (true, names) if names.is_empty() => ("far", t!("Sin puntos").to_owned()),
                    (true, names) => ("taken", names.join(", ")),
                    (false, names) if names.is_empty() => ("free", t!("Sin asignar").to_owned()),
                    (false, _) => ("free", t!("Falta una parte").to_owned()),
                };
                AreaMark::new(outline, if outline.id.to_string() == chosen { "chosen" } else { look }, note)
            });
            marks.collect()
        })
    });
    let dots = Signal::derive(move || {
        let chosen = chosen.get();
        let only = desk.only.get();
        let points = desk.map.value().map(|map| map.points).unwrap_or_default();
        let inside = points.iter().filter(|p| p.quadrant_id.is_some_and(|id| id.to_string() == chosen));
        inside
            .filter(|p| only.is_none_or(|only| (only == Work::Release) == p.is_release))
            .map(small)
            .collect::<Vec<_>>()
    });
    let cards = move || {
        let Ok(id) = chosen.get().parse::<Uuid>() else {
            return view! { <p class="soft">{t!("Toca un cuadrante para ver su trabajo de la semana y asignarlo.")}</p> }.into_any();
        };
        desk.board.with(|board| {
            let Some(board) = board else { return ().into_any() };
            let here = Here::of(desk, board, id);
            let code = desk.map.value().and_then(|m| m.quadrants.into_iter().find(|o| o.id == id)).map(|o| o.code);
            let free = here.free.iter().map(|(source, total)| {
                let note = view! { <span class="badge warn">{t!("Sin asignar")}</span> }.into_any();
                card(desk, *source, code.as_deref(), points(*total), true, note)
            });
            let taken = here.taken.iter().map(|group| {
                let slot = group.source.slot;
                let name = slot.and_then(|s| board.person(s.person_id)).map(|p| p.name.clone()).unwrap_or_default();
                let day = slot.map(|s| dates::day(s.due_on)).unwrap_or_default();
                let note = view! { <span class="soft">{format!("{name}, {day}")}</span> }.into_any();
                card(desk, group.source, code.as_deref(), points(group.points), group.pending() > 0, note)
            });
            let cards: Vec<_> = free.map(IntoAny::into_any).chain(taken.map(IntoAny::into_any)).collect();
            if cards.is_empty() {
                return view! { <p class="soft">{t!("Este cuadrante no tiene puntos.")}</p> }.into_any();
            }
            view! { <ul>{cards}</ul> }.into_any()
        })
    };
    let cards = StoredValue::new(cards);
    desk.map.show(move |map| {
        if map.quadrants.is_empty() {
            return view! { <Nothing text=t!("Este centro todavía no tiene cuadrantes en el mapa.") /> }.into_any();
        }
        view! {
            <div class="on-map">
                <AreaMap areas points=dots focus=chosen pick=Callback::new(move |id| chosen.set(id)) />
                <section class="lane" aria-label=t!("Trabajo del cuadrante")>{move || cards.with_value(|cards| cards())}</section>
            </div>
        }
        .into_any()
    })
}

/// Where the points of a card are, among the quadrants around it.
#[component]
pub fn Where(desk: Desk, source: Source) -> impl IntoView {
    let map = move || desk.map.value();
    let own = source.quadrant_id;
    let is_release = source.work == Work::Release;
    let dots = Signal::derive(move || {
        let points = map().map(|map| map.points).unwrap_or_default();
        points.iter().filter(|p| p.quadrant_id == own && p.is_release == is_release).map(small).collect::<Vec<_>>()
    });
    let areas = Signal::derive(move || {
        // Without a quadrant only its points say where it is.
        let quadrants = own.and(map()).map(|map| map.quadrants).unwrap_or_default();
        let look = |id| if Some(id) == own { "chosen" } else { "far" };
        quadrants.iter().map(|o| AreaMark::new(o, look(o.id), String::new())).collect::<Vec<_>>()
    });
    let focus = Signal::stored(own.map(|id| id.to_string()).unwrap_or_default());
    view! {
        <Show when=move || dots.with(|dots| !dots.is_empty())>
            <AreaMap areas points=dots focus />
        </Show>
    }
}
