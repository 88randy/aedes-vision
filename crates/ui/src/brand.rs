//! The logo of the product. The one of each organization is in `organization`.

use leptos::prelude::*;

/// The symbol over the name, or next to it when it is `wide`. The colors follow the theme.
#[component]
pub fn Brand(#[prop(optional)] wide: bool) -> impl IntoView {
    view! {
        <div class="product" class:wide=wide role="img" aria-label="Aedes Vision" inner_html=include_str!("brand.svg")></div>
    }
}
