//! The tools over the map, what to do next, and the keys.

use aedes_domain::territory::Kind;
use leptos::prelude::*;

use super::{Tool, editor, order};
use crate::parts::{Icon, Panel};
use crate::words::t;

pub const LOCATE: &str = "M12 5a7 7 0 1 0 0 14 7 7 0 0 0 0-14ZM12 2v3M12 19v3M2 12h3M19 12h3";
pub const REMOVE: &str = "M6 6l12 12M18 6 6 18";
pub const UNDO: &str = "M8 5 4 9l4 4M4 9h10a6 6 0 0 1 0 12h-3";
pub const REDO: &str = "M16 5l4 4-4 4M20 9H10a6 6 0 0 0 0 12h3";
const TRASH: &str = "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v5M14 11v5";
pub const FIT: &str = "M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5";

pub fn kind_icon(kind: Kind) -> &'static str {
    match kind {
        Kind::Quadrant => "M5 5h14v14H5zM3 3h4v4H3zM17 3h4v4h-4zM17 17h4v4h-4zM3 17h4v4H3z",
        Kind::Block => "M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z",
        Kind::Sampling => {
            "M12 21s7-6.5 7-11.5a7 7 0 0 0-14 0C5 14.5 12 21 12 21ZM12 7.500a2 2 0 1 0 0 4 2 2 0 0 0 0-4Z"
        }
        Kind::Release => {
            "M12 12h.01M8.5 8.500a5 5 0 0 0 0 7M15.5 8.500a5 5 0 0 1 0 7M5.5 5.500a9 9 0 0 0 0 13M18.5 5.500a9 9 0 0 1 0 13"
        }
    }
}

fn tool_look(tool: Tool) -> (&'static str, &'static str, &'static str) {
    match tool {
        Tool::Select => (t!("Seleccionar"), t!("Seleccionar y editar"), "M5 3l6 17 2.5-7L20 10.500z"),
        Tool::Draw(kind) => {
            let (short, long) = match kind {
                Kind::Quadrant => (t!("Cuadrante"), t!("Dibujar cuadrante")),
                Kind::Block => (t!("Manzana"), t!("Dibujar manzana")),
                Kind::Sampling => (t!("Muestreo"), t!("Colocar punto de muestreo")),
                Kind::Release => (t!("Liberación"), t!("Colocar punto de liberación")),
            };
            (short, long, kind_icon(kind))
        }
        Tool::Measure => (t!("Medir"), t!("Medir distancias"), "M3 15 15 3l6 6L9 21zM7 11l2 2M10 8l3 3M13 5l2 2"),
    }
}

#[component]
pub fn Toolbar() -> impl IntoView {
    let editor = editor();
    let history = editor.drafting.history;
    let is_busy = move || editor.sending.busy.get();
    let tools = Tool::ALL
        .into_iter()
        .filter(|tool| editor.can_use(*tool))
        .map(|tool| {
            let (short, long, path) = tool_look(tool);
            let pressed = move || (editor.tool.get() == tool).to_string();
            view! {
                <button
                    data-tip=format!("{long} ({})", tool.key())
                    aria-label=long
                    aria-pressed=pressed
                    disabled=move || is_busy() && tool != Tool::Measure
                    on:click=move |_| editor.tool.set(tool)
                >
                    <Icon path />
                    <span>{short}</span>
                </button>
            }
        })
        .collect_view();
    let is_new = move || {
        let item = editor.selected.get().and_then(|id| history.with(|history| history.item(id).cloned()));
        item.is_some_and(|item| item.before.is_none())
    };
    let is_drawing = move || editor.corners.get() > 0;
    let changes = editor.work.is_admin().then(|| {
        view! {
            <button
                data-tip=t!("Deshacer (Ctrl+Z)")
                aria-label=t!("Deshacer")
                disabled=move || is_busy() || !(is_drawing() || history.with(super::History::can_undo))
                on:click=move |_| editor.back()
            >
                <Icon path=UNDO />
            </button>
            <button
                data-tip=t!("Rehacer (Ctrl+Mayús+Z)")
                aria-label=t!("Rehacer")
                disabled=move || is_busy() || !(is_drawing() || history.with(super::History::can_redo))
                on:click=move |_| editor.forward()
            >
                <Icon path=REDO />
            </button>
            <button
                data-tip=t!("Quitar lo elegido (Supr)")
                aria-label=t!("Quitar")
                disabled=move || is_busy() || !is_new()
                on:click=move |_| editor.drop_selected()
            >
                <Icon path=TRASH />
            </button>
        }
    });
    view! {
        <div class="tools" role="toolbar" aria-label=t!("Herramientas del mapa")>
            <div role="group" aria-label=t!("Herramientas")>{tools}</div>
            <div role="group" aria-label=t!("Acciones")>
                {changes}
                <button
                    data-tip=t!("Ver todo (F)")
                    aria-label=t!("Ver todo")
                    on:click=move |_| {
                        order("fit", None);
                    }
                >
                    <Icon path=FIT />
                </button>
            </div>
            <button class="keys" data-tip=t!("Atajos del teclado (?)") on:click=move |_| editor.help.set(true)>
                {t!("Atajos")}
            </button>
        </div>
    }
}

/// One sentence about what to do next.
#[component]
pub fn Status() -> impl IntoView {
    let editor = editor();
    let kind = move || {
        let id = editor.selected.get()?;
        editor.drafting.history.with(|history| history.item(id).map(|item| item.kind))
    };
    let text = move || {
        match (editor.tool.get(), editor.corners.get()) {
        (Tool::Draw(Kind::Quadrant | Kind::Block), corners) if corners > 0 => {
            t!("Esquinas: {corners}. Doble clic o Enter para terminar. Esc cancela el dibujo.")
        }
        (Tool::Draw(Kind::Quadrant), _) => t!("Haz clic para agregar esquinas. Doble clic o Enter para terminar.").to_owned(),
        (Tool::Draw(Kind::Block), _) => {
            t!("Haz clic dentro de un cuadrante para marcar las esquinas de la manzana. Doble clic o Enter para terminar.")
                .to_owned()
        }
        (Tool::Draw(Kind::Sampling), _) => {
            t!("Haz clic dentro de una manzana para colocar un punto de muestreo. Puedes colocar varios.").to_owned()
        }
        (Tool::Draw(Kind::Release), _) => {
            t!("Haz clic dentro de un cuadrante para colocar un punto de liberación. Puedes colocar varios.").to_owned()
        }
        (Tool::Measure, _) => {
            t!("Haz clic para medir tramo por tramo. Doble clic o Enter termina la línea. Esc borra las mediciones. Nada de esto se guarda.")
                .to_owned()
        }
        (Tool::Select, _) => match kind() {
            Some(kind) if kind.is_area() => {
                t!("Arrastra una esquina para moverla. Haz clic en el punto medio de una línea para agregar una esquina. Clic derecho en una esquina para quitarla.")
            }
            Some(_) => t!("Arrastra el punto para moverlo. Un punto nuevo se quita con la tecla Suprimir."),
            None if editor.work.is_admin() => {
                t!("Haz clic en un cuadrante o en un punto para elegirlo. Luego arrastra sus esquinas o muévelo.")
            }
            None => t!("Haz clic en un cuadrante o en un punto para ver qué es."),
        }
        .to_owned(),
    }
    };
    view! {
        <p class="hint" role="status">
            <Icon path="M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18ZM12 11v5M12 8h.01" />
            <span>{text}</span>
        </p>
    }
}

fn keys() -> [(&'static str, &'static str); 8] {
    [
        (t!("Terminar el dibujo"), "Enter"),
        (t!("Cancelar el dibujo"), "Esc"),
        (t!("Quitar lo elegido (nuevo)"), t!("Supr")),
        (t!("Deshacer"), "Ctrl+Z"),
        (t!("Rehacer"), t!("Ctrl+Mayús+Z")),
        (t!("Guardar cambios"), "Ctrl+S"),
        (t!("Ver todo el mapa"), "F"),
        (t!("Mostrar esta ayuda"), "?"),
    ]
}

#[component]
pub fn Shortcuts() -> impl IntoView {
    let editor = editor();
    let rows = move || {
        let tools = Tool::ALL.into_iter().filter(|tool| editor.can_use(*tool)).map(|t| (tool_look(t).1, t.key()));
        let keys = keys().into_iter().filter(|_| editor.work.is_admin());
        let rows =
            tools.chain(keys).map(|(what, key)| view! { <li class="row"><span>{what}</span><kbd>{key}</kbd></li> });
        rows.collect_view()
    };
    view! {
        <Show when=move || editor.help.get()>
            <Panel title=t!("Cómo se usa el mapa") close=Callback::new(move |()| editor.help.set(false))>
                <div class="stack">
                    {editor
                        .work
                        .is_admin()
                        .then(|| {
                            view! {
                                <ol class="steps">
                                    <li>{t!("Dibuja el cuadrante: un clic en cada esquina y doble clic para terminar.")}</li>
                                    <li>{t!("Dentro del cuadrante, dibuja sus manzanas.")}</li>
                                    <li>{t!("Coloca los puntos de muestreo en las manzanas y los de liberación en el cuadrante.")}</li>
                                    <li>{t!("Guarda. Hasta entonces nada cambia para los demás.")}</li>
                                </ol>
                            }
                        })}
                    <h3>{t!("Atajos del teclado")}</h3>
                    <ul class="rows">{rows()}</ul>
                </div>
            </Panel>
        </Show>
    }
}
