//! How to count, the keys, and the settings of the photo.

use crate::measures::number;
use leptos::prelude::*;

use super::desk::{COLORS, Desk, Tool};
use crate::parts::{Ask, Panel};

const GUIDE: [(&str, &[&str]); 3] = [
    (
        "Reconoce los huevos",
        &[
            "Márcalos: óvalos oscuros y alargados, de 0.5 a 0.8 mm. En un grupo, cada huevo por separado.",
            "No los marques: polvo, fibras, moho, sombras y cascarones vacíos.",
        ],
    ),
    (
        "Cajas o puntos",
        &[
            "Caja: haz clic o arrastra sobre el huevo para enmarcarlo.",
            "Punto: un clic por huevo, para ir más rápido. Puedes combinar cajas y puntos.",
            "Clic derecho borra una marca. Clic derecho y arrastrar mueve la foto.",
        ],
    ),
    (
        "Recorre toda la papeleta",
        &[
            "Activa la cuadrícula y avanza de izquierda a derecha, de arriba abajo.",
            "Revisa las orillas al final: ahí quedan huevos cortados.",
            "¿Te equivocaste? Deshaz, o elige la marca y bórrala con Supr.",
        ],
    ),
];

#[component]
pub fn Guide(close: Callback<()>, keys: Callback<()>) -> impl IntoView {
    let step = RwSignal::new(0_usize);
    let last = GUIDE.len() - 1;
    let dots = (0..GUIDE.len()).map(|i| view! { <i class:now=move || step.get() == i></i> }).collect_view();
    let lines = move || GUIDE[step.get()].1.iter().map(|line| view! { <li>{*line}</li> }).collect_view();
    let next = move |_| if step.get_untracked() == last { close.run(()) } else { step.update(|step| *step += 1) };
    view! {
        <Ask title="Cuenta los huevos en tres pasos" close>
            <p class="soft">"Una marca por huevo. Revisa la foto completa antes de terminar."</p>
            <div class="dots" aria-hidden="true">{dots}</div>
            <section class="guide" aria-live="polite">
                <h3>{move || GUIDE[step.get()].0}</h3>
                <Show when=move || step.get() == 0>
                    <svg viewBox="0 0 240 56" role="img" aria-label="Huevos separados y en grupo">
                        <g>
                            <ellipse cx="34" cy="28" rx="11" ry="4" transform="rotate(-24 34 28)" />
                            <ellipse cx="84" cy="30" rx="11" ry="4" transform="rotate(60 84 30)" />
                            <ellipse cx="150" cy="24" rx="11" ry="4" transform="rotate(12 150 24)" />
                            <ellipse cx="170" cy="32" rx="11" ry="4" transform="rotate(-38 170 32)" />
                            <ellipse cx="192" cy="25" rx="11" ry="4" transform="rotate(74 192 25)" />
                        </g>
                    </svg>
                </Show>
                <ul>{lines}</ul>
            </section>
            <div class="actions">
                <button class="quiet" on:click=move |_| close.run(())>"Omitir"</button>
                <button class="quiet" on:click=move |_| keys.run(())>"Ver atajos"</button>
                <button class="button" disabled=move || step.get() == 0 on:click=move |_| step.update(|step| *step -= 1)>
                    "Anterior"
                </button>
                <button class="primary" autofocus on:click=next>
                    {move || if step.get() == last { "Entendido" } else { "Siguiente" }}
                </button>
            </div>
        </Ask>
    }
}

const KEYS: [(&str, &str); 20] = [
    ("Seleccionar", "V"),
    ("Caja", "B"),
    ("Punto", "D"),
    ("Mover vista", "H"),
    ("Mover mientras se mantiene", "Espacio"),
    ("Mover con clic derecho", "Arrastrar"),
    ("Acercar o alejar", "+ / −"),
    ("Ajustar foto", "R / 0"),
    ("Tamaño real", "1"),
    ("Cuadrícula", "G"),
    ("Panel", "S"),
    ("Agregar marca en el cursor", "Enter"),
    ("Marca anterior o siguiente", "[ ] / RePág AvPág"),
    ("Mover cursor o marca elegida", "↑ ↓ ← →"),
    ("Cambiar tamaño de la caja elegida", "Mayús + ↑ ↓ ← →"),
    ("Eliminar marca elegida", "Supr"),
    ("Eliminar marca bajo el cursor", "Clic derecho"),
    ("Deshacer", "Ctrl+Z"),
    ("Rehacer", "Ctrl+Mayús+Z"),
    ("Ver atajos", "?"),
];

#[component]
fn KeyList() -> impl IntoView {
    let rows = KEYS.map(|(what, key)| view! { <li><span>{what}</span><kbd>{key}</kbd></li> });
    view! { <ul class="key-list">{rows.collect_view()}</ul> }
}

#[component]
pub fn Keys(close: Callback<()>) -> impl IntoView {
    view! {
        <Ask title="Atajos del teclado" close>
            <p class="soft">"Funcionan cuando la foto está activa, después de hacer clic en ella."</p>
            <KeyList />
            <div class="actions"><button class="primary" autofocus on:click=move |_| close.run(())>"Entendido"</button></div>
        </Ask>
    }
}

#[component]
fn Slider(
    label: &'static str,
    id: &'static str,
    min: i32,
    max: i32,
    #[prop(default = 1)] step: i32,
    value: Signal<i32>,
    change: Callback<i32>,
) -> impl IntoView {
    let slide = move |event| {
        if let Ok(value) = event_target_value(&event).parse::<i32>() {
            change.run(value.clamp(min, max));
        }
    };
    view! {
        <div class="slider">
            <label for=id>{label}</label>
            <output for=id>{value} " px"</output>
            <input id=id type="range" min=min max=max step=step prop:value=value on:input=slide />
        </div>
    }
}

/// The numbers of this photo and how the marks look.
#[component]
pub fn Settings(desk: Desk, close: Callback<()>, guide: Callback<()>) -> impl IntoView {
    let look = desk.look;
    let boxes = Memo::new(move |_| desk.steps.with(super::marks::Steps::boxes));
    let total = Memo::new(move |_| desk.steps.with(|steps| steps.marks.len()));
    let mode = move || match (boxes.get(), total.get() - boxes.get()) {
        (0, 0) => "Sin marcas",
        (_, 0) => "Cajas",
        (0, _) => "Puntos",
        _ => "Mixto",
    };
    let (width, height) = desk.photo.with_value(|photo| (photo.width, photo.height));
    let megapixels = f64::from(width) * f64::from(height) / 1e6;
    #[allow(clippy::cast_precision_loss)]
    let density = move || format!("{:.2} por Mpx", total.get() as f64 / megapixels);
    let colors = COLORS
        .iter()
        .enumerate()
        .map(|(i, (name, color))| {
            view! {
                <button
                    type="button"
                    data-tip=*name
                    aria-label=*name
                    aria-pressed=move || (look.get().color == i).to_string()
                    style:background=*color
                    on:click=move |_| look.update(|look| look.color = i)
                ></button>
            }
        })
        .collect_view();
    let is_point = move || desk.tool.get() == Tool::Point;
    let switch =
        move |_| desk.tool.set(if desk.tool.get_untracked() == Tool::Point { Tool::Frame } else { Tool::Point });
    view! {
        <Panel title="Panel" close>
            <div class="stack settings">
                <dl class="facts">
                    <dt class="big">{move || number(total.get())}</dt>
                    <dd>{move || if total.get() == 1 { "huevo marcado" } else { "huevos marcados" }}</dd>
                    <dt>"Modo"</dt><dd>{mode}</dd>
                    <dt>"Cajas"</dt><dd>{move || number(boxes.get())}</dd>
                    <dt>"Puntos"</dt><dd>{move || number(total.get() - boxes.get())}</dd>
                    <dt>"Densidad"</dt><dd>{density}</dd>
                    <dt>"Resolución"</dt><dd>{format!("{width} × {height}")}</dd>
                    <dt>"Zoom"</dt><dd>{move || percent(desk)}</dd>
                </dl>
                {desk
                    .can_change
                    .then(|| {
                        view! {
                            <div class="line">
                                <h3>"Herramienta"</h3>
                                <button type="button" class="button" on:click=switch>
                                    {move || if is_point() { "Cambiar a cajas" } else { "Cambiar a puntos" }}
                                </button>
                            </div>
                            <h3>"Caja con un clic"</h3>
                            <p class="soft">"Tamaño de la caja que se pone con un solo clic. Arrastrando dibujas cualquier tamaño."</p>
                            <Slider
                                label="Ancho"
                                id="box-width"
                                min=1
                                max=200
                                value=Signal::derive(move || look.get().width)
                                change=Callback::new(move |width| look.update(|look| look.width = width))
                            />
                            <Slider
                                label="Alto"
                                id="box-height"
                                min=1
                                max=200
                                value=Signal::derive(move || look.get().height)
                                change=Callback::new(move |height| look.update(|look| look.height = height))
                            />
                        }
                    })}
                <h3>"Color de las marcas"</h3>
                <div class="colors" role="group" aria-label="Color de las marcas">{colors}</div>
                <label class="check">
                    <input type="checkbox" prop:checked=move || look.get().has_grid on:change=move |_| desk.toggle_grid() />
                    <span>"Cuadrícula"</span>
                </label>
                <Slider
                    label="Tamaño de la cuadrícula"
                    id="grid-size"
                    min=50
                    max=1000
                    step=10
                    value=Signal::derive(move || look.get().grid)
                    change=Callback::new(move |grid| look.update(|look| look.grid = grid))
                />
                <h3>"Atajos del teclado"</h3>
                <KeyList />
                <button type="button" class="button" on:click=move |_| guide.run(())>"Ver guía para contar"</button>
            </div>
        </Panel>
    }
}

pub fn percent(desk: Desk) -> String {
    format!("{:.0}%", desk.view.get().scale * 100.0)
}
