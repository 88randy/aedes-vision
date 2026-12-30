//! The photo and its marks on a canvas, with the mouse, the fingers or the keyboard.

use crate::words::t;
use aedes_domain::lab::{Mark, Photo};
use leptos::{ev, html, prelude::*};
use serde::{Deserialize, Serialize};
use wasm_bindgen::{JsCast, prelude::Closure};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

use super::marks::{Place, Steps, View, centered, corners, find, find_corner, frame, middle, point, shift};

/// On the screen, how near the pointer has to be, and how far it moves to be a drag.
const REACH: f64 = 12.0;
const DRAG: f64 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Select,
    Frame,
    Point,
    Hand,
}

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Self::Select => t!("Seleccionar"),
            Self::Frame => t!("Caja"),
            Self::Point => t!("Punto"),
            Self::Hand => t!("Mover vista"),
        }
    }
}

pub fn colors() -> [(&'static str, &'static str); 5] {
    [
        (t!("Azul"), "#1d5cf0"),
        (t!("Verde"), "#0b7a41"),
        (t!("Rojo"), "#c2202e"),
        (t!("Ámbar"), "#985100"),
        (t!("Gris"), "#475069"),
    ]
}

/// What each person prefers, kept in the browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub has_grid: bool,
    pub grid: i32,
    pub width: i32,
    pub height: i32,
    pub color: usize,
    pub knows_guide: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self { has_grid: false, grid: 310, width: 12, height: 24, color: 0, knows_guide: false }
    }
}

impl Look {
    fn color(&self) -> &'static str {
        colors().get(self.color).unwrap_or(&colors()[0]).1
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loading {
    Waiting,
    Ready,
    Failed,
}

/// What the canvas asks from the page.
#[derive(Clone, Copy)]
pub enum Wish {
    Settings,
    Help,
}

#[derive(Clone, Copy)]
enum Gesture {
    /// With the right button, a click without moving removes a mark.
    Pan {
        from: Place,
        view: View,
        removes: bool,
        moved: bool,
    },
    Draw {
        from: Place,
    },
    Move {
        from: Place,
        index: usize,
        mark: Mark,
    },
    Resize {
        from: Place,
        index: usize,
        fixed: Place,
    },
}

/// Everything about one photo on screen.
#[derive(Clone, Copy)]
pub struct Desk {
    pub photo: StoredValue<Photo>,
    pub steps: RwSignal<Steps>,
    pub tool: RwSignal<Tool>,
    pub selected: RwSignal<Option<usize>>,
    pub view: RwSignal<View>,
    pub look: RwSignal<Look>,
    pub loading: RwSignal<Loading>,
    pub can_change: bool,
    size: RwSignal<Place>,
    cursor: RwSignal<Option<Place>>,
    preview: RwSignal<Option<(Option<usize>, Mark)>>,
    gesture: RwSignal<Option<Gesture>>,
    fingers: StoredValue<Vec<(i32, Place)>>,
    has_space: RwSignal<bool>,
    canvas: NodeRef<html::Canvas>,
}

impl Desk {
    pub fn new(photo: Photo, marks: Vec<Mark>, look: RwSignal<Look>, can_change: bool) -> Self {
        Self {
            photo: StoredValue::new(photo),
            steps: RwSignal::new(Steps::new(marks)),
            tool: RwSignal::new(if can_change { Tool::Frame } else { Tool::Hand }),
            selected: RwSignal::new(None),
            view: RwSignal::new(View { scale: 1.0, x: 0.0, y: 0.0 }),
            look,
            loading: RwSignal::new(Loading::Waiting),
            can_change,
            size: RwSignal::new((0.0, 0.0)),
            cursor: RwSignal::new(None),
            preview: RwSignal::new(None),
            gesture: RwSignal::new(None),
            fingers: StoredValue::new(Vec::new()),
            has_space: RwSignal::new(false),
            canvas: NodeRef::new(),
        }
    }

    pub fn focus(self) {
        if let Some(canvas) = self.canvas.get_untracked() {
            let _ = canvas.focus();
        }
    }

    pub fn fit(self) {
        self.view.set(self.photo.with_value(|photo| View::whole(photo, self.size.get_untracked())));
    }

    pub fn zoom(self, by: f64) {
        let (width, height) = self.size.get_untracked();
        self.view.update(|view| *view = view.zoomed(view.scale * by, (width / 2.0, height / 2.0)));
    }

    pub fn real_size(self) {
        self.zoom(1.0 / self.view.get_untracked().scale);
    }

    pub fn toggle_grid(self) {
        self.look.update(|look| look.has_grid = !look.has_grid);
    }

    fn change(self, change: impl FnOnce(&mut Vec<Mark>)) {
        if self.can_change {
            self.steps.try_update(|steps| steps.change(change));
        }
    }

    pub fn undo(self) {
        self.selected.set(None);
        self.steps.update(Steps::undo);
    }

    pub fn redo(self) {
        self.selected.set(None);
        self.steps.update(Steps::redo);
    }

    fn add(self, mark: Mark) {
        self.change(|marks| marks.push(mark));
        self.selected.set(self.steps.with_untracked(|steps| steps.marks.len().checked_sub(1)));
    }

    fn remove(self, index: usize) {
        self.selected.set(None);
        self.change(|marks| {
            marks.remove(index);
        });
    }

    /// What one click leaves.
    fn stamp(self, at: Place) -> Option<Mark> {
        let size = self.look.with_untracked(|look| (look.width, look.height));
        self.photo.with_value(|photo| match self.tool.get_untracked() {
            Tool::Point => Some(point(at, photo)),
            Tool::Frame => Some(centered(at, size, photo)),
            Tool::Select | Tool::Hand => None,
        })
    }

    fn begin(self, from: Place, is_right: bool) -> Option<Gesture> {
        let view = self.view.get_untracked();
        let tool = self.tool.get_untracked();
        if is_right || !self.can_change || tool == Tool::Hand || self.has_space.get_untracked() {
            return Some(Gesture::Pan { from, view, removes: is_right && self.can_change, moved: false });
        }
        let at = view.to_photo(from);
        if tool != Tool::Select {
            let is_inside = self.photo.with_value(|photo| {
                (0.0..=f64::from(photo.width)).contains(&at.0) && (0.0..=f64::from(photo.height)).contains(&at.1)
            });
            return is_inside.then_some(Gesture::Draw { from });
        }
        let reach = REACH / view.scale;
        self.steps.with_untracked(|steps| {
            let selected = self.selected.get_untracked().and_then(|i| Some((i, steps.marks.get(i)?)));
            if let Some((index, fixed)) = selected.and_then(|(i, mark)| Some((i, find_corner(mark, at, reach)?))) {
                return Some(Gesture::Resize { from, index, fixed });
            }
            let found = find(&steps.marks, at, reach);
            self.selected.set(found);
            found.map(|index| Gesture::Move { from, index, mark: steps.marks[index] })
        })
    }

    /// How the mark would be if the pointer were released here.
    fn draw(self, gesture: Gesture, to: Place) -> Option<(Option<usize>, Mark)> {
        let view = self.view.get_untracked();
        let to = view.to_photo(to);
        self.photo.with_value(|photo| match gesture {
            Gesture::Pan { .. } => None,
            Gesture::Draw { from } => match self.tool.get_untracked() {
                Tool::Point => Some((None, point(to, photo))),
                _ => Some((None, frame(view.to_photo(from), to, photo))),
            },
            Gesture::Move { from, index, mark } => {
                let from = view.to_photo(from);
                Some((Some(index), shift(&mark, (to.0 - from.0, to.1 - from.1), photo)))
            }
            Gesture::Resize { index, fixed, .. } => Some((Some(index), frame(fixed, to, photo))),
        })
    }

    fn end(self, gesture: Gesture, to: Place) {
        let view = self.view.get_untracked();
        match gesture {
            Gesture::Pan { from, removes: true, moved: false, .. } => {
                let found =
                    self.steps.with_untracked(|steps| find(&steps.marks, view.to_photo(from), REACH / view.scale));
                if let Some(index) = found {
                    self.remove(index);
                }
            }
            Gesture::Pan { .. } => {}
            Gesture::Draw { from } if !is_drag(from, to) => {
                if let Some(mark) = self.stamp(view.to_photo(from)) {
                    self.add(mark);
                }
            }
            Gesture::Move { from, .. } | Gesture::Resize { from, .. } if !is_drag(from, to) => {}
            _ => match self.draw(gesture, to) {
                Some((Some(index), mark)) => self.change(|marks| marks[index] = mark),
                Some((None, mark)) => self.add(mark),
                None => {}
            },
        }
    }

    fn select_next(self, by: isize) {
        let total = self.steps.with_untracked(|steps| steps.marks.len());
        if total == 0 {
            return;
        }
        let index = match self.selected.get_untracked() {
            Some(index) => (index + total).saturating_add_signed(by) % total,
            None if by > 0 => 0,
            None => total - 1,
        };
        self.selected.set(Some(index));
        let at = self.steps.with_untracked(|steps| middle(&steps.marks[index]));
        self.view.update(|view| *view = view.centered(at, self.size.get_untracked()));
    }

    fn arrow(self, by: Place, has_shift: bool) {
        if !self.can_change || self.tool.get_untracked() == Tool::Hand {
            self.view.update(|view| *view = view.moved((-by.0 * 24.0, -by.1 * 24.0)));
            return;
        }
        let selected = self.selected.get_untracked().filter(|_| self.tool.get_untracked() == Tool::Select);
        let photo = self.photo.get_value();
        if let Some(index) = selected {
            self.change(|marks| {
                let mark = marks[index];
                marks[index] = match corners(&mark) {
                    Some([start, _, end, _]) if has_shift => {
                        // Never past the opposite corner.
                        let end = ((end.0 + by.0).max(start.0 + 1.0), (end.1 + by.1).max(start.1 + 1.0));
                        frame(start, end, &photo)
                    }
                    _ => shift(&mark, by, &photo),
                };
            });
            return;
        }
        let step = if has_shift { 10.0 } else { 1.0 };
        let (width, height) = self.size.get_untracked();
        let view = self.view.get_untracked();
        let from = self.cursor.get_untracked().unwrap_or_else(|| view.to_photo((width / 2.0, height / 2.0)));
        let to = (from.0 + by.0 * step, from.1 + by.1 * step);
        let to = (to.0.clamp(0.0, f64::from(photo.width)), to.1.clamp(0.0, f64::from(photo.height)));
        self.cursor.set(Some(to));
        let seen = (to.0 * view.scale + view.x, to.1 * view.scale + view.y);
        if !(0.0..=width).contains(&seen.0) || !(0.0..=height).contains(&seen.1) {
            self.view.set(view.centered(to, (width, height)));
        }
    }

    /// Answers whether the key means something here.
    fn key(self, event: &ev::KeyboardEvent, wish: Callback<Wish>) -> bool {
        // The pointer holds a mark by its place in the list, which these keys would change.
        if self.gesture.with_untracked(|gesture| !matches!(gesture, None | Some(Gesture::Pan { .. }))) {
            return true;
        }
        let key = event.key().to_lowercase();
        if event.ctrl_key() || event.meta_key() {
            let is_ours = self.can_change && (key == "z" || key == "y");
            if is_ours {
                if event.shift_key() || key == "y" { self.redo() } else { self.undo() }
            }
            return is_ours;
        }
        let pick = |tool| {
            if self.can_change {
                self.tool.set(tool);
            }
        };
        match key.as_str() {
            "v" => pick(Tool::Select),
            "b" => pick(Tool::Frame),
            "d" => pick(Tool::Point),
            "h" => pick(Tool::Hand),
            " " => self.has_space.set(true),
            "+" | "=" => self.zoom(1.25),
            "-" => self.zoom(0.8),
            "0" | "r" => self.fit(),
            "1" => self.real_size(),
            "g" => self.toggle_grid(),
            "s" => wish.run(Wish::Settings),
            "?" => wish.run(Wish::Help),
            "[" | "pageup" => self.select_next(-1),
            "]" | "pagedown" => self.select_next(1),
            "arrowleft" => self.arrow((-1.0, 0.0), event.shift_key()),
            "arrowright" => self.arrow((1.0, 0.0), event.shift_key()),
            "arrowup" => self.arrow((0.0, -1.0), event.shift_key()),
            "arrowdown" => self.arrow((0.0, 1.0), event.shift_key()),
            "delete" | "backspace" => {
                if let Some(index) = self.selected.get_untracked().filter(|_| self.can_change) {
                    self.remove(index);
                }
            }
            "enter" => {
                if let Some(mark) = self.cursor.get_untracked().and_then(|at| self.stamp(at)) {
                    self.add(mark);
                }
            }
            _ => return false,
        }
        true
    }
}

fn is_drag(from: Place, to: Place) -> bool {
    (from.0 - to.0).hypot(from.1 - to.1) >= DRAG
}

/// Sharp on any screen: as many pixels as the screen really has.
fn prepare(canvas: &HtmlCanvasElement, size: Place, view: View) -> Option<CanvasRenderingContext2d> {
    let ratio = window().device_pixel_ratio().max(1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let real = |length: f64| (length * ratio).round().max(1.0) as u32;
    let (width, height) = (real(size.0), real(size.1));
    if canvas.width() != width || canvas.height() != height {
        canvas.set_width(width);
        canvas.set_height(height);
    }
    let context: CanvasRenderingContext2d = canvas.get_context("2d").ok()??.dyn_into().ok()?;
    context.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0).ok()?;
    context.clear_rect(0.0, 0.0, f64::from(width), f64::from(height));
    let scale = ratio * view.scale;
    context.set_transform(scale, 0.0, 0.0, scale, ratio * view.x, ratio * view.y).ok()?;
    Some(context)
}

fn dashes(context: &CanvasRenderingContext2d, lengths: &[f64]) {
    let lengths: js_sys::Array = lengths.iter().map(|length| wasm_bindgen::JsValue::from_f64(*length)).collect();
    let _ = context.set_line_dash(&lengths);
}

fn trace(context: &CanvasRenderingContext2d, mark: &Mark, scale: f64) {
    let (x, y) = (f64::from(mark.x), f64::from(mark.y));
    if let Some((width, height)) = mark.size {
        context.rect(x, y, f64::from(width), f64::from(height));
    } else {
        let radius = 4.0 / scale;
        context.move_to(x + radius, y);
        let _ = context.arc(x, y, radius, 0.0, std::f64::consts::TAU);
    }
}

/// A white line under the color, to be seen over any paddle.
fn stroke(context: &CanvasRenderingContext2d, color: &str, scale: f64) {
    for (color, width) in [("#ffffff", 4.0), (color, 2.0)] {
        context.set_stroke_style_str(color);
        context.set_line_width(width / scale);
        context.stroke();
    }
}

fn draw_chosen(context: &CanvasRenderingContext2d, mark: &Mark, color: &str, scale: f64) {
    dashes(context, &[4.0 / scale, 3.0 / scale]);
    context.begin_path();
    trace(context, mark, scale);
    stroke(context, color, scale);
    if mark.size.is_none() {
        // A ring, because the dashes of a point are too small.
        context.begin_path();
        let _ = context.arc(f64::from(mark.x), f64::from(mark.y), 9.0 / scale, 0.0, std::f64::consts::TAU);
        stroke(context, color, scale);
    }
    dashes(context, &[]);
    context.set_fill_style_str(color);
    context.set_stroke_style_str("#ffffff");
    context.set_line_width(1.0 / scale);
    let side = 8.0 / scale;
    for (x, y) in corners(mark).into_iter().flatten() {
        context.fill_rect(x - side / 2.0, y - side / 2.0, side, side);
        context.stroke_rect(x - side / 2.0, y - side / 2.0, side, side);
    }
}

impl Desk {
    fn draw_marks(self, canvas: &HtmlCanvasElement) {
        let view = self.view.get();
        let Some(context) = prepare(canvas, self.size.get(), view) else { return };
        let scale = view.scale;
        let look = self.look.get();
        let color = look.color();
        if look.has_grid {
            let (width, height) = self.photo.with_value(|photo| (photo.width, photo.height));
            context.set_global_alpha(0.7);
            context.set_stroke_style_str(color);
            context.set_line_width(1.0 / scale);
            dashes(&context, &[6.0 / scale, 6.0 / scale]);
            context.begin_path();
            let lines = |limit: i32| (1..).map(move |n| n * look.grid.max(50)).take_while(move |at| *at < limit);
            for x in lines(width) {
                context.move_to(f64::from(x), 0.0);
                context.line_to(f64::from(x), f64::from(height));
            }
            for y in lines(height) {
                context.move_to(0.0, f64::from(y));
                context.line_to(f64::from(width), f64::from(y));
            }
            context.stroke();
            dashes(&context, &[]);
            context.set_global_alpha(1.0);
        }
        let preview = self.preview.get();
        let hidden = preview.and_then(|(index, _)| index);
        self.steps.with(|steps| {
            // All of a kind in one stroke, so thousands stay quick.
            for is_box in [true, false] {
                context.begin_path();
                let shown = steps.marks.iter().enumerate();
                let shown = shown.filter(|(i, mark)| Some(*i) != hidden && mark.size.is_some() == is_box);
                shown.for_each(|(_, mark)| trace(&context, mark, scale));
                stroke(&context, color, scale);
                if !is_box {
                    context.set_fill_style_str(color);
                    context.fill();
                }
            }
            let chosen = self.selected.get().filter(|i| Some(*i) != hidden).and_then(|i| steps.marks.get(i));
            for mark in chosen.into_iter().chain(preview.as_ref().map(|(_, mark)| mark)) {
                draw_chosen(&context, mark, color, scale);
            }
        });
        if let Some((x, y)) = self.cursor.get() {
            let arm = 8.0 / scale;
            context.begin_path();
            context.move_to(x - arm, y);
            context.line_to(x + arm, y);
            context.move_to(x, y - arm);
            context.line_to(x, y + arm);
            stroke(&context, color, scale);
        }
    }
}

fn place(event: &ev::MouseEvent, canvas: &HtmlCanvasElement) -> Place {
    let area = canvas.get_bounding_client_rect();
    (f64::from(event.client_x()) - area.left(), f64::from(event.client_y()) - area.top())
}

#[component]
pub fn DeskCanvas(desk: Desk, wish: Callback<Wish>) -> impl IntoView {
    let picture = NodeRef::<html::Img>::new();
    let below = NodeRef::<html::Canvas>::new();
    let above = desk.canvas;
    let tries = RwSignal::new(0_u32);

    // Follows the size of the window. The first size shows the whole photo.
    Effect::new(move |_| {
        let Some(canvas) = above.get() else { return };
        let watched = canvas.clone();
        let measure = Closure::<dyn FnMut()>::new(move || {
            let size = (f64::from(watched.client_width()), f64::from(watched.client_height()));
            let before = desk.size.get_untracked();
            if size.0 < 1.0 || size == before {
                return;
            }
            let was_whole = desk.photo.with_value(|photo| desk.view.get_untracked() == View::whole(photo, before));
            desk.size.set(size);
            if before.0 < 1.0 || was_whole {
                desk.fit();
            }
        });
        let Ok(observer) = web_sys::ResizeObserver::new(measure.as_ref().unchecked_ref()) else { return };
        observer.observe(&canvas);
        let _ = canvas.focus();
        let kept = StoredValue::new_local(Some((observer, measure)));
        on_cleanup(move || {
            if let Some((observer, _)) = kept.try_update_value(Option::take).flatten() {
                observer.disconnect();
            }
        });
    });
    Effect::new(move |_| {
        let (Some(canvas), Some(picture)) = (below.get(), picture.get()) else { return };
        let view = desk.view.get();
        if let Some(context) = prepare(&canvas, desk.size.get(), view).filter(|_| desk.loading.get() == Loading::Ready)
        {
            let (width, height) = desk.photo.with_value(|photo| (f64::from(photo.width), f64::from(photo.height)));
            let _ = context.draw_image_with_html_image_element_and_dw_and_dh(&picture, 0.0, 0.0, width, height);
        }
    });
    Effect::new(move |_| {
        if let Some(canvas) = above.get() {
            desk.draw_marks(&canvas);
        }
    });

    let down = move |event: ev::PointerEvent| {
        let Some(canvas) = above.get_untracked() else { return };
        let is_right = event.button() == 2 && event.pointer_type() == "mouse";
        if event.button() != 0 && !is_right {
            return;
        }
        event.prevent_default();
        let _ = canvas.focus();
        let _ = canvas.set_pointer_capture(event.pointer_id());
        let at = place(&event, &canvas);
        desk.cursor.set(None);
        desk.fingers.update_value(|fingers| fingers.push((event.pointer_id(), at)));
        // A second finger turns the gesture into a pinch.
        let is_alone = desk.fingers.with_value(Vec::len) == 1;
        desk.preview.set(None);
        desk.gesture.set(is_alone.then(|| desk.begin(at, is_right)).flatten());
    };
    let moving = move |event: ev::PointerEvent| {
        let Some(canvas) = above.get_untracked() else { return };
        let to = place(&event, &canvas);
        let before = desk.fingers.get_value();
        let Some(finger) = before.iter().position(|(id, _)| *id == event.pointer_id()) else { return };
        desk.fingers.update_value(|fingers| fingers[finger].1 = to);
        if let [(_, a), (_, b)] = before[..] {
            let now = desk.fingers.with_value(|fingers| (fingers[0].1, fingers[1].1));
            desk.view.update(|view| *view = view.pinched((a, b), now));
            return;
        }
        match desk.gesture.get_untracked() {
            Some(Gesture::Pan { from, view, removes, moved }) => {
                if moved || !removes || is_drag(from, to) {
                    desk.gesture.set(Some(Gesture::Pan { from, view, removes, moved: true }));
                    desk.view.set(view.moved((to.0 - from.0, to.1 - from.1)));
                }
            }
            Some(gesture) => desk.preview.set(desk.draw(gesture, to)),
            None => {}
        }
    };
    let forget = move |id: i32| {
        desk.fingers.update_value(|fingers| fingers.retain(|(finger, _)| *finger != id));
        desk.preview.set(None);
        desk.gesture.set(None);
    };
    let up = move |event: ev::PointerEvent| {
        let Some(canvas) = above.get_untracked() else { return };
        let gesture = desk.gesture.get_untracked();
        forget(event.pointer_id());
        if let Some(gesture) = gesture {
            desk.end(gesture, place(&event, &canvas));
        }
    };
    let wheel = move |event: ev::WheelEvent| {
        event.prevent_default();
        let Some(canvas) = above.get_untracked() else { return };
        // Some mice count lines instead of pixels.
        let delta = event.delta_y() * if event.delta_mode() == 1 { 16.0 } else { 1.0 };
        let anchor = place(&event, &canvas);
        desk.view.update(|view| *view = view.zoomed(view.scale * (-delta * 0.002).exp(), anchor));
    };
    let keydown = move |event: ev::KeyboardEvent| {
        if !event.alt_key() && desk.key(&event, wish) {
            event.prevent_default();
            event.stop_propagation();
        }
    };
    let look = move || match desk.gesture.get() {
        Some(Gesture::Pan { moved, removes, .. }) if moved || !removes => "grabbing",
        _ if desk.has_space.get() => "grab",
        _ => match desk.tool.get() {
            Tool::Hand => "grab",
            Tool::Select => "default",
            Tool::Frame | Tool::Point => "crosshair",
        },
    };
    let source = move || format!("/api/lab/photos/{}?{}", desk.photo.with_value(|photo| photo.id), tries.get());
    view! {
        <img
            node_ref=picture
            hidden
            alt=""
            src=source
            on:load=move |_| desk.loading.set(Loading::Ready)
            on:error=move |_| desk.loading.set(Loading::Failed)
        />
        <canvas node_ref=below aria-hidden="true"></canvas>
        <canvas
            node_ref=above
            tabindex="0"
            role="application"
            aria-label=t!("Foto de la papeleta y marcas de huevos")
            aria-describedby="desk-help"
            style:cursor=look
            on:pointerdown=down
            on:pointermove=moving
            on:pointerup=up
            on:pointercancel=move |event| forget(event.pointer_id())
            on:contextmenu=|event| event.prevent_default()
            on:wheel=wheel
            on:keydown=keydown
            on:keyup=move |event| {
                if event.key() == " " {
                    desk.has_space.set(false);
                }
            }
            on:blur=move |_| {
                desk.has_space.set(false);
                desk.cursor.set(None);
            }
        ></canvas>
        <p id="desk-help" class="hidden">
            {t!("Las flechas mueven el cursor y Enter agrega una marca. Los corchetes recorren las marcas.")}
        </p>
        {move || match desk.loading.get() {
            Loading::Ready => None,
            Loading::Waiting => Some(view! { <p class="opening" role="status">{t!("Abriendo foto")}</p> }.into_any()),
            Loading::Failed => {
                let again = move |_| {
                    desk.loading.set(Loading::Waiting);
                    tries.update(|n| *n += 1);
                };
                Some(
                    view! {
                        <p class="opening" role="alert">
                            {t!("No se pudo abrir la foto. ")}
                            <button type="button" class="quiet" on:click=again>{t!("Intentar de nuevo")}</button>
                        </p>
                    }
                    .into_any(),
                )
            }
        }}
    }
}
