//! How to count, the keys, and the settings of the photo.

use crate::measures::number;
use crate::words::t;
use leptos::prelude::*;

use super::desk::{Desk, Tool, colors};
use crate::parts::{Ask, Panel};

fn guide() -> [(&'static str, Vec<&'static str>); 3] {
    [
        (
            t!("Reconoce los huevos"),
            vec![
                t!("Márcalos: óvalos oscuros y alargados, de 0.5 a 0.8 mm. En un grupo, cada huevo por separado."),
                t!("No los marques: polvo, fibras, moho, sombras y cascarones vacíos."),
            ],
        ),
        (
            t!("Cajas o puntos"),
            vec![
                t!("Caja: haz clic o arrastra sobre el huevo para enmarcarlo."),
                t!("Punto: un clic por huevo, para ir más rápido. Puedes combinar cajas y puntos."),
                t!("Clic derecho borra una marca. Clic derecho y arrastrar mueve la foto."),
            ],
        ),
        (
            t!("Recorre toda la papeleta"),
            vec![
                t!("Activa la cuadrícula y avanza de izquierda a derecha, de arriba abajo."),
                t!("Revisa las orillas al final: ahí quedan huevos cortados."),
                t!("¿Te equivocaste? Deshaz, o elige la marca y bórrala con Supr."),
            ],
        ),
    ]
}

#[component]
pub fn Guide(close: Callback<()>, keys: Callback<()>) -> impl IntoView {
    let step = RwSignal::new(0_usize);
    let guide = guide();
    let last = guide.len() - 1;
    let dots = (0..guide.len()).map(|i| view! { <i class:now=move || step.get() == i></i> }).collect_view();
    let titles = guide.each_ref().map(|(title, _)| *title);
    let lines = move || guide[step.get()].1.iter().map(|line| view! { <li>{*line}</li> }).collect_view();
    let next = move |_| if step.get_untracked() == last { close.run(()) } else { step.update(|step| *step += 1) };
    view! {
        <Ask title=t!("Cuenta los huevos en tres pasos") close>
            <p class="soft">{t!("Una marca por huevo. Revisa la foto completa antes de terminar.")}</p>
            <div class="dots" aria-hidden="true">{dots}</div>
            <section class="guide" aria-live="polite">
                <h3>{move || titles[step.get()]}</h3>
                <Show when=move || step.get() == 0>
                    <svg viewBox="0 0 240 56" role="img" aria-label=t!("Huevos separados y en grupo")>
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
                <button class="quiet" on:click=move |_| close.run(())>{t!("Omitir")}</button>
                <button class="quiet" on:click=move |_| keys.run(())>{t!("Ver atajos")}</button>
                <button class="button" disabled=move || step.get() == 0 on:click=move |_| step.update(|step| *step -= 1)>
                    {t!("Anterior")}
                </button>
                <button class="primary" autofocus on:click=next>
                    {move || if step.get() == last { t!("Entendido") } else { t!("Siguiente") }}
                </button>
            </div>
        </Ask>
    }
}

fn keys() -> [(&'static str, &'static str); 20] {
    [
        (t!("Seleccionar"), "V"),
        (t!("Caja"), "B"),
        (t!("Punto"), "D"),
        (t!("Mover vista"), "H"),
        (t!("Mover mientras se mantiene"), t!("Espacio")),
        (t!("Mover con clic derecho"), t!("Arrastrar")),
        (t!("Acercar o alejar"), "+ / −"),
        (t!("Ajustar foto"), "R / 0"),
        (t!("Tamaño real"), "1"),
        (t!("Cuadrícula"), "G"),
        (t!("Panel"), "S"),
        (t!("Agregar marca en el cursor"), "Enter"),
        (t!("Marca anterior o siguiente"), t!("[ ] / RePág AvPág")),
        (t!("Mover cursor o marca elegida"), "↑ ↓ ← →"),
        (t!("Cambiar tamaño de la caja elegida"), t!("Mayús + ↑ ↓ ← →")),
        (t!("Eliminar marca elegida"), t!("Supr")),
        (t!("Eliminar marca bajo el cursor"), t!("Clic derecho")),
        (t!("Deshacer"), "Ctrl+Z"),
        (t!("Rehacer"), t!("Ctrl+Mayús+Z")),
        (t!("Ver atajos"), "?"),
    ]
}

#[component]
fn KeyList() -> impl IntoView {
    let rows = keys().map(|(what, key)| view! { <li><span>{what}</span><kbd>{key}</kbd></li> });
    view! { <ul class="key-list">{rows.collect_view()}</ul> }
}

#[component]
pub fn Keys(close: Callback<()>) -> impl IntoView {
    view! {
        <Ask title=t!("Atajos del teclado") close>
            <p class="soft">{t!("Funcionan cuando la foto está activa, después de hacer clic en ella.")}</p>
            <KeyList />
            <div class="actions"><button class="primary" autofocus on:click=move |_| close.run(())>{t!("Entendido")}</button></div>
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
        (0, 0) => t!("Sin marcas"),
        (_, 0) => t!("Cajas"),
        (0, _) => t!("Puntos"),
        _ => t!("Mixto"),
    };
    let (width, height) = desk.photo.with_value(|photo| (photo.width, photo.height));
    let megapixels = f64::from(width) * f64::from(height) / 1e6;
    #[allow(clippy::cast_precision_loss)]
    let density = move || t!("{:.2} por Mpx", total.get() as f64 / megapixels);
    let colors = colors()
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
        <Panel title=t!("Panel") close>
            <div class="stack settings">
                <dl class="facts">
                    <dt class="big">{move || number(total.get())}</dt>
                    <dd>{move || if total.get() == 1 { t!("huevo marcado") } else { t!("huevos marcados") }}</dd>
                    <dt>{t!("Modo")}</dt><dd>{mode}</dd>
                    <dt>{t!("Cajas")}</dt><dd>{move || number(boxes.get())}</dd>
                    <dt>{t!("Puntos")}</dt><dd>{move || number(total.get() - boxes.get())}</dd>
                    <dt>{t!("Densidad")}</dt><dd>{density}</dd>
                    <dt>{t!("Resolución")}</dt><dd>{format!("{width} × {height}")}</dd>
                    <dt>"Zoom"</dt><dd>{move || percent(desk)}</dd>
                </dl>
                {desk
                    .can_change
                    .then(|| {
                        view! {
                            <div class="line">
                                <h3>{t!("Herramienta")}</h3>
                                <button type="button" class="button" on:click=switch>
                                    {move || if is_point() { t!("Cambiar a cajas") } else { t!("Cambiar a puntos") }}
                                </button>
                            </div>
                            <h3>{t!("Caja con un clic")}</h3>
                            <p class="soft">{t!("Tamaño de la caja que se pone con un solo clic. Arrastrando dibujas cualquier tamaño.")}</p>
                            <Slider
                                label=t!("Ancho")
                                id="box-width"
                                min=1
                                max=200
                                value=Signal::derive(move || look.get().width)
                                change=Callback::new(move |width| look.update(|look| look.width = width))
                            />
                            <Slider
                                label=t!("Alto")
                                id="box-height"
                                min=1
                                max=200
                                value=Signal::derive(move || look.get().height)
                                change=Callback::new(move |height| look.update(|look| look.height = height))
                            />
                        }
                    })}
                <h3>{t!("Color de las marcas")}</h3>
                <div class="colors" role="group" aria-label=t!("Color de las marcas")>{colors}</div>
                <label class="check">
                    <input type="checkbox" prop:checked=move || look.get().has_grid on:change=move |_| desk.toggle_grid() />
                    <span>{t!("Cuadrícula")}</span>
                </label>
                <Slider
                    label=t!("Tamaño de la cuadrícula")
                    id="grid-size"
                    min=50
                    max=1000
                    step=10
                    value=Signal::derive(move || look.get().grid)
                    change=Callback::new(move |grid| look.update(|look| look.grid = grid))
                />
                <h3>{t!("Atajos del teclado")}</h3>
                <KeyList />
                <button type="button" class="button" on:click=move |_| guide.run(())>{t!("Ver guía para contar")}</button>
            </div>
        </Panel>
    }
}

pub fn percent(desk: Desk) -> String {
    format!("{:.0}%", desk.view.get().scale * 100.0)
}
