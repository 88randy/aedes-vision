//! One place to enter a code: with a reader that types, with the camera, or by hand.

use std::time::Duration;

use leptos::{ev::SubmitEvent, html, prelude::*, task::spawn_local};
use wasm_bindgen::{JsCast, JsValue, prelude::wasm_bindgen};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlVideoElement, MediaStream, MediaStreamTrack};

use crate::parts::{Icon, Modal};
use crate::words::t;

#[wasm_bindgen(module = "/src/camera.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = openCamera)]
    async fn open_camera(chosen: Option<String>) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = nextCamera)]
    async fn next_camera() -> Result<JsValue, JsValue>;
}

const CAMERA: &str = "M4 8V5a1 1 0 0 1 1-1h3M16 4h3a1 1 0 0 1 1 1v3M20 16v3a1 1 0 0 1-1 1h-3M8 20H5a1 1 0 0 1-1-1v-3M8 8h3v3H8zM13 13h3v3h-3zM13 8h3M8 13v3";

#[component]
pub fn Scan(
    label: &'static str,
    action: &'static str,
    /// What is typed.
    value: RwSignal<String>,
    found: Callback<String>,
    #[prop(into)] message: Signal<&'static str>,
    #[prop(optional, into)] busy: Signal<bool>,
    /// Readers type into the field that has the focus.
    #[prop(optional)]
    focus: bool,
) -> impl IntoView {
    let input = NodeRef::<html::Input>::new();
    let is_open = RwSignal::new(false);
    let take_focus = move || {
        if let Some(input) = input.get_untracked().filter(|_| focus) {
            let _ = input.focus();
        }
    };
    Effect::new(move |_| {
        input.track();
        take_focus();
    });
    let submit = move |event: SubmitEvent| {
        event.prevent_default();
        found.run(value.get_untracked().trim().to_owned());
    };
    let seen = Callback::new(move |code: String| {
        is_open.set(false);
        value.set(code.clone());
        found.run(code);
        // Once the camera is gone.
        request_animation_frame(take_focus);
    });
    view! {
        <form class="scan" on:submit=submit>
            <label for="scan">{label}</label>
            <div>
                <input id="scan" node_ref=input class="code" required autocomplete="off" bind:value=value />
                {has_camera()
                    .then(|| {
                        view! {
                            <button
                                type="button"
                                class="button square"
                                title=t!("Usar la cámara")
                                aria-label=t!("Usar la cámara")
                                on:click=move |_| is_open.set(true)
                            >
                                <Icon path=CAMERA />
                            </button>
                        }
                    })}
                <button class="primary" disabled=busy>{action}</button>
            </div>
            <p class="message" role="alert">{message}</p>
        </form>
        <Show when=move || is_open.get()>
            <Camera seen close=Callback::new(move |()| is_open.set(false)) />
        </Show>
    }
}

/// Browsers only offer it on secure pages.
fn has_camera() -> bool {
    js_sys::Reflect::get(&window().navigator(), &"mediaDevices".into()).is_ok_and(|devices| devices.is_object())
}

/// Looks through the camera until it reads a code.
#[component]
fn Camera(seen: Callback<String>, close: Callback<()>) -> impl IntoView {
    let modal = Modal::new(close);
    let video = NodeRef::<html::Video>::new();
    // A camera can take a while to start, and a black square says nothing.
    let message = RwSignal::new(t!("Abriendo la cámara…"));
    let another = RwSignal::new(None::<String>);
    let stream = StoredValue::new_local(None::<MediaStream>);
    let start = move |chosen: Option<String>| {
        stream.update_value(|stream| {
            if let Some(stream) = stream.take() {
                stop(&stream);
            }
        });
        another.set(None);
        message.set(t!("Abriendo la cámara…"));
        spawn_local(async move {
            let opened = open_camera(chosen).await;
            let next = next_camera().await.ok().and_then(|next| next.as_string());
            let opened: MediaStream = match opened {
                Ok(opened) => opened.unchecked_into(),
                Err(name) => {
                    message.try_set(explain(&name.as_string().unwrap_or_default()));
                    another.try_set(next);
                    return;
                }
            };
            // Someone closed it while the browser asked for permission.
            if stream.try_update_value(|stream| *stream = Some(opened.clone())).is_none() {
                stop(&opened);
                return;
            }
            message.set("");
            another.set(next);
            if let Some(video) = video.get_untracked() {
                video.set_src_object(Some(&opened));
                let _ = video.play();
            }
        });
    };
    start(None);
    let canvas = StoredValue::new_local(None::<HtmlCanvasElement>);
    let look = move || {
        let Some(video) = video.get_untracked() else { return };
        if canvas.with_value(Option::is_none) {
            canvas.set_value(document().create_element("canvas").ok().and_then(|c| c.dyn_into().ok()));
        }
        let code = canvas.with_value(|canvas| read(&video, canvas.as_ref()?));
        if let Some(code) = code {
            seen.run(code);
        }
    };
    let turns = set_interval_with_handle(look, Duration::from_millis(150));
    on_cleanup(move || {
        if let Ok(turns) = turns {
            turns.clear();
        }
        stream.with_value(|stream| {
            if let Some(stream) = stream {
                stop(stream);
            }
        });
    });
    view! {
        <dialog node_ref=modal.node class="ask viewer" aria-labelledby="camera-title" on:close=move |e| modal.closed(&e)>
            <h2 id="camera-title">{t!("Apunta al código QR")}</h2>
            <div class="view-finder">
                <video node_ref=video autoplay playsinline prop:muted=true></video>
            </div>
            <p class="message" role="status">{message}</p>
            <div class="actions">
                {move || {
                    another
                        .get()
                        .map(|next| {
                            view! {
                                <button type="button" class="quiet" on:click=move |_| start(Some(next.clone()))>
                                    {t!("Usar otra cámara")}
                                </button>
                            }
                        })
                }}
                <button type="button" class="button" on:click=move |_| modal.dismiss()>{t!("Cancelar")}</button>
            </div>
        </dialog>
    }
}

fn explain(problem: &str) -> &'static str {
    match problem {
        "NotAllowedError" => {
            t!("Tu navegador no deja usar la cámara. Dale permiso en el candado, junto a la dirección.")
        }
        "SystemDenied" => {
            t!(
                "Tu equipo tiene bloqueada la cámara. En Windows se activa en Configuración, Privacidad y seguridad, Cámara."
            )
        }
        "NotFoundError" | "OverconstrainedError" => t!("Este equipo no tiene una cámara conectada. Escribe el código."),
        // It is there, but it does not start.
        _ => t!(
            "La cámara no responde. Cierra otras apps o pestañas que la usen, como una videollamada, e inténtalo otra vez."
        ),
    }
}

fn stop(stream: &MediaStream) {
    for track in stream.get_tracks().iter() {
        if let Ok(track) = track.dyn_into::<MediaStreamTrack>() {
            track.stop();
        }
    }
}

/// Large enough to read a label from a step away, and small enough to look several times a second.
const WIDTH: f64 = 720.0;

fn read(video: &HtmlVideoElement, canvas: &HtmlCanvasElement) -> Option<String> {
    let (width, height) = (f64::from(video.video_width()), f64::from(video.video_height()));
    if width == 0.0 || height == 0.0 {
        return None;
    }
    let scale = (WIDTH / width).min(1.0);
    let (width, height) = ((width * scale) as u32, (height * scale) as u32);
    if canvas.width() != width || canvas.height() != height {
        canvas.set_width(width);
        canvas.set_height(height);
    }
    let options = js_sys::Object::new();
    js_sys::Reflect::set(&options, &"willReadFrequently".into(), &true.into()).ok()?;
    let context: CanvasRenderingContext2d =
        canvas.get_context_with_context_options("2d", &options).ok()??.dyn_into().ok()?;
    let (w, h) = (f64::from(width), f64::from(height));
    context.draw_image_with_html_video_element_and_dw_and_dh(video, 0.0, 0.0, w, h).ok()?;
    let pixels = context.get_image_data(0.0, 0.0, w, h).ok()?.data();
    let (width, height) = (width as usize, height as usize);
    let mut image = rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| {
        let at = (y * width + x) * 4;
        // Green carries most of the light.
        ((u16::from(pixels[at]) + 2 * u16::from(pixels[at + 1]) + u16::from(pixels[at + 2])) / 4) as u8
    });
    image.detect_grids().iter().find_map(|grid| grid.decode().ok()).map(|(_, text)| text.trim().to_owned())
}
