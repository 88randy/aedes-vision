//! Marks on the photo of a paddle, with the mouse, a finger or the keyboard.

use aedes_domain::lab::{Mark, Photo};
use leptos::{ev, html, prelude::*};

/// The photo grows inside its frame, which scrolls as usual.
const ZOOMS: [f64; 7] = [1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0];

#[derive(Clone, Copy)]
pub struct Marks {
    pub list: RwSignal<Vec<Mark>>,
    pub changed: Callback<()>,
}

impl Marks {
    /// Removes the mark that is there, or adds one.
    fn toggle(self, at: Mark, reach: f64) {
        self.list.update(|list| {
            let distance = |m: &Mark| f64::from(m.x - at.x).hypot(f64::from(m.y - at.y));
            let near = list.iter().enumerate().map(|(i, m)| (i, distance(m))).filter(|(_, d)| *d <= reach);
            match near.min_by(|a, b| a.1.total_cmp(&b.1)) {
                Some((i, _)) => _ = list.remove(i),
                None => list.push(at),
            }
        });
        self.changed.run(());
    }

    pub fn undo(self) {
        self.list.update(|list| _ = list.pop());
        self.changed.run(());
    }
}

#[component]
pub fn PhotoMarks(photo: Photo, marks: Marks, can_change: bool) -> impl IntoView {
    let frame = NodeRef::<html::Div>::new();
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
        let Some(frame) = frame.get_untracked().filter(|_| can_change) else { return };
        let area = frame.get_bounding_client_rect();
        let scale = scale();
        let x = (f64::from(event.client_x()) - area.left() + f64::from(frame.scroll_left())) * scale;
        let y = (f64::from(event.client_y()) - area.top() + f64::from(frame.scroll_top())) * scale;
        if (0.0..=width).contains(&x) && (0.0..=height).contains(&y) {
            cursor.set(None);
            marks.toggle(Mark { x: x.round() as i32, y: y.round() as i32 }, 10.0 * scale);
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
                    marks.toggle(at, 10.0 * scale);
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
                    viewBox=format!("0 0 {} {}", photo.width, photo.height)
                    style:width=move || format!("{}%", ZOOMS[zoom.get()] * 100.0)
                >
                    <image href=format!("/api/lab/photos/{}", photo.id) width=photo.width height=photo.height />
                    {circles}
                    {cross}
                </svg>
            </div>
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
