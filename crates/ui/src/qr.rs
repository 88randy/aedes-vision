use leptos::prelude::*;
use qrcode::{Color, QrCode};

/// A QR code as one SVG path, with the quiet margin given by its container.
#[component]
pub fn Qr(text: String, #[prop(into)] label: String) -> impl IntoView {
    let code = QrCode::new(text.as_bytes()).ok()?;
    let width = code.width();
    let path: String = code
        .to_colors()
        .iter()
        .enumerate()
        .filter(|(_, color)| **color == Color::Dark)
        .map(|(i, _)| format!("M{} {}h1v1h-1z", i % width, i / width))
        .collect();
    Some(view! {
        <svg viewBox=format!("0 0 {width} {width}") role="img" aria-label=label shape-rendering="crispEdges">
            <path d=path></path>
        </svg>
    })
}
