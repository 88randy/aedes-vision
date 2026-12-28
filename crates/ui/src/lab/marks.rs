//! Marks on the photo of a paddle, with the mouse, a finger or the keyboard.

use aedes_domain::lab::{Mark, Photo};
use leptos::{ev, html, prelude::*, svg};

/// The photo grows inside its frame, which scrolls as usual.
const ZOOMS: [f64; 7] = [1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0];

/// How near, on the screen, a click has to be to remove a mark. Small, because eggs lie side by side.
const REACH: f64 = 5.0;

#[derive(Clone, Copy)]
enum Change {
    Added,
    Removed(usize, Mark),
}

#[derive(Clone, Copy)]
pub struct Marks {
    pub list: RwSignal<Vec<Mark>>,
    changes: RwSignal<Vec<Change>>,
}

impl Marks {
    pub fn new(list: Vec<Mark>) -> Self {
        Self { list: RwSignal::new(list), changes: RwSignal::new(Vec::new()) }
    }

    /// Removes the mark that is there, or adds one.
    fn toggle(self, at: Mark, reach: f64) {
        let distance = |m: &Mark| f64::from(m.x - at.x).hypot(f64::from(m.y - at.y));
        let near = self.list.with_untracked(|list| {
            let near = list.iter().enumerate().map(|(i, m)| (i, distance(m))).filter(|(_, d)| *d <= reach);
            near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
        });
        let change = match near {
            Some(i) => Change::Removed(i, self.list.try_update(|list| list.remove(i)).unwrap_or(at)),
            None => {
                self.list.update(|list| list.push(at));
                Change::Added
            }
        };
        self.changes.update(|changes| changes.push(change));
    }

    pub fn can_undo(self) -> bool {
        self.changes.with(|changes| !changes.is_empty())
    }

    pub fn undo(self) {
        match self.changes.try_update(Vec::pop).flatten() {
            Some(Change::Added) => self.list.update(|list| _ = list.pop()),
            Some(Change::Removed(i, mark)) => self.list.update(|list| list.insert(i, mark)),
            None => {}
        }
    }

    pub fn replace(self, list: Vec<Mark>) {
        self.changes.set(Vec::new());
        self.list.set(list);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Loading {
    Waiting,
    Ready,
    Failed,
}

#[component]
pub fn PhotoMarks(
    photo: Photo,
    marks: Marks,
    can_change: bool,
    #[prop(default = RwSignal::new(Loading::Waiting))] loading: RwSignal<Loading>,
) -> impl IntoView {
    let frame = NodeRef::<html::Div>::new();
    let drawing = NodeRef::<svg::Svg>::new();
    let tries = RwSignal::new(0_u32);
    let zoom = RwSignal::new(0_usize);
    let (width, height) = (f64::from(photo.width), f64::from(photo.height));
    let cursor = RwSignal::new(None::<Mark>);
    let frame_width = RwSignal::new(1000.0);
    // Pixels of the photo in one pixel of the screen, so marks always look the same size.
    let scale = move || width / (frame_width.get() * ZOOMS[zoom.get()]);

    let measure = move || {
        if let Some(frame) = frame.get_untracked() {
            frame_width.set(f64::from(frame.client_width()).max(1.0));
        }
    };
    Effect::new(move |_| {
        frame.track();
        measure();
    });
    let resized = window_event_listener(ev::resize, move |_| measure());
    on_cleanup(move || resized.remove());

    // Keeps the same place in the middle.
    let change_zoom = move |by: isize| {
        let Some(frame) = frame.get_untracked() else { return };
        let old = zoom.get_untracked();
        let new = old.saturating_add_signed(by).min(ZOOMS.len() - 1);
        let ratio = ZOOMS[new] / ZOOMS[old];
        let middle = |scroll: i32, size: i32| {
            let half = f64::from(size) / 2.0;
            ((f64::from(scroll) + half) * ratio - half) as i32
        };
        let left = middle(frame.scroll_left(), frame.client_width());
        let top = middle(frame.scroll_top(), frame.client_height());
        zoom.set(new);
        request_animation_frame(move || {
            frame.set_scroll_left(left);
            frame.set_scroll_top(top);
        });
    };
    let click = move |event: ev::MouseEvent| {
        // The second click of a double click would undo the first one.
        if !can_change || event.detail() > 1 {
            return;
        }
        let Some(drawing) = drawing.get_untracked() else { return };
        let area = drawing.get_bounding_client_rect();
        let scale = width / area.width();
        let x = (f64::from(event.client_x()) - area.left()) * scale;
        let y = (f64::from(event.client_y()) - area.top()) * scale;
        if (0.0..=width).contains(&x) && (0.0..=height).contains(&y) {
            cursor.set(None);
            marks.toggle(Mark { x: x.round() as i32, y: y.round() as i32 }, REACH * scale);
        }
    };
    let key = move |event: ev::KeyboardEvent| {
        let Some(frame) = frame.get_untracked() else { return };
        let scale = scale();
        let step = scale * if event.shift_key() { 40.0 } else { 8.0 };
        let (dx, dy) = match event.key().as_str() {
            "ArrowLeft" => (-step, 0.0),
            "ArrowRight" => (step, 0.0),
            "ArrowUp" => (0.0, -step),
            "ArrowDown" => (0.0, step),
            "+" => return change_zoom(1),
            "-" => return change_zoom(-1),
            "Enter" | " " if can_change => {
                event.prevent_default();
                if let Some(at) = cursor.get_untracked() {
                    marks.toggle(at, REACH * scale);
                }
                return;
            }
            _ => return,
        };
        event.prevent_default();
        let (view_width, view_height) = (f64::from(frame.client_width()), f64::from(frame.client_height()));
        let (left, top) = (f64::from(frame.scroll_left()), f64::from(frame.scroll_top()));
        let from = cursor
            .get_untracked()
            .map_or(((left + view_width / 2.0) * scale, (top + view_height / 2.0) * scale), |at| {
                (f64::from(at.x), f64::from(at.y))
            });
        let (x, y) = ((from.0 + dx).clamp(0.0, width), (from.1 + dy).clamp(0.0, height));
        cursor.set(Some(Mark { x: x.round() as i32, y: y.round() as i32 }));
        // The frame follows the cursor.
        let follow = |at: f64, scroll: f64, size: f64| at.clamp(scroll + 40.0, scroll + size - 40.0) - at;
        frame.set_scroll_left((left - follow(x / scale, left, view_width)) as i32);
        frame.set_scroll_top((top - follow(y / scale, top, view_height)) as i32);
    };
    let wheel = move |event: ev::WheelEvent| {
        if event.ctrl_key() {
            event.prevent_default();
            change_zoom(if event.delta_y() < 0.0 { 1 } else { -1 });
        }
    };
    let circles = move || {
        let scale = scale();
        marks
            .list
            .get()
            .into_iter()
            .map(|m| view! { <circle cx=m.x cy=m.y r=7.0 * scale stroke-width=2.5 * scale></circle> })
            .collect_view()
    };
    let cross = move || {
        cursor.get().map(|at| {
            let (size, x, y) = (14.0 * scale(), f64::from(at.x), f64::from(at.y));
            let path = format!("M{} {y}h{}M{x} {}v{}", x - size, size * 2.0, y - size, size * 2.0);
            view! { <path class="cross" d=path stroke-width=2.0 * scale()></path> }
        })
    };
    let hint = if can_change {
        "Foto de la papeleta. Mueve la cruz con las flechas y marca con Enter."
    } else {
        "Foto de la papeleta con sus marcas."
    };
    view! {
        <div class="photo">
            <div
                class="frame"
                class:can-change=can_change
                node_ref=frame
                tabindex="0"
                role="application"
                aria-label=hint
                on:click=click
                on:keydown=key
                on:wheel=wheel
            >
                <svg
                    node_ref=drawing
                    viewBox=format!("0 0 {} {}", photo.width, photo.height)
                    style:width=move || format!("{}%", ZOOMS[zoom.get()] * 100.0)
                >
                    <image
                        href=move || format!("/api/lab/photos/{}?{}", photo.id, tries.get())
                        width=photo.width
                        height=photo.height
                        on:load=move |_| loading.set(Loading::Ready)
                        on:error=move |_| loading.set(Loading::Failed)
                    />
                    {circles}
                    {cross}
                </svg>
            </div>
            {move || match loading.get() {
                Loading::Ready => None,
                Loading::Waiting => Some(view! { <p class="loading" role="status">"Abriendo foto"</p> }.into_any()),
                Loading::Failed => {
                    let again = move |_| {
                        loading.set(Loading::Waiting);
                        tries.update(|n| *n += 1);
                    };
                    Some(
                        view! {
                            <p class="loading" role="alert">
                                "No se pudo abrir la foto. "
                                <button type="button" class="quiet" on:click=again>"Intentar de nuevo"</button>
                            </p>
                        }
                        .into_any(),
                    )
                }
            }}
            <div class="zoom">
                <button type="button" aria-label="Alejar" disabled=move || zoom.get() == 0 on:click=move |_| change_zoom(-1)>
                    "−"
                </button>
                <button
                    type="button"
                    aria-label="Acercar"
                    disabled=move || zoom.get() == ZOOMS.len() - 1
                    on:click=move |_| change_zoom(1)
                >
                    "+"
                </button>
            </div>
        </div>
    }
}
