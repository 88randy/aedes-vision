//! What makes the application of one organization its own: its country, its units and its logo.

use aedes_domain::{
    access::Me,
    region::{AreaUnit, Country, Language, Organization, OrganizationChange, Progress, Region, Units, time_zone},
    week::WeekStart,
};
use leptos::prelude::*;
use leptos_router::components::A;
use wasm_bindgen::{JsCast, JsValue, prelude::wasm_bindgen};
use web_sys::{Blob, File, HtmlInputElement};

use crate::picker::{Choice, Picker};
use crate::words::{languages, t};
use crate::{
    State, api,
    feedback::tell,
    parts::{Form, Remote, Sending, Shape, TextField, remote, work},
    region::{self, zone_name},
};

#[wasm_bindgen(module = "/src/logo.js")]
extern "C" {
    #[wasm_bindgen(js_name = asLogo, catch)]
    async fn as_logo(file: File) -> Result<JsValue, JsValue>;
}

/// In the menu and on what is printed. Without one there is nothing in its place.
#[component]
pub fn Logo() -> impl IntoView {
    let organization = work().organization;
    let version = StoredValue::new(0_u32);
    move || {
        version.update_value(|n| *n += 1);
        // Another address each time it changes, or the browser would keep the old one on screen.
        let source = || format!("/api/organization/logo?{}", version.get_value());
        organization.value()?.has_logo.then(|| view! { <img class="logo" src=source() alt="" /> })
    }
}

/// What a form has while it is being filled in.
#[derive(Clone, Copy)]
pub struct Fields {
    name: RwSignal<String>,
    region: RwSignal<Region>,
}

impl Fields {
    fn new(name: String, region: Region) -> Self {
        Self { name: RwSignal::new(name), region: RwSignal::new(region) }
    }

    /// It starts with what this device says about where it is.
    pub fn of_this_device() -> Self {
        let device = time_zone(&region::device_zone()).to_owned();
        let country = aedes_domain::region::COUNTRIES.iter().find(|country| zones_of(country.code).contains(&device));
        let fields = Self::new(String::new(), Region::default());
        if let Some(country) = country {
            fields.move_to(country.code);
        }
        fields
    }

    pub fn read(self) -> OrganizationChange {
        OrganizationChange { name: self.name.get_untracked(), region: self.region.get_untracked() }
    }

    /// The country fills in the rest, and each thing can still be changed.
    fn move_to(self, code: &str) {
        let Some(country) = Country::find(code) else { return };
        self.region.update(|region| {
            region.country = country.code.to_owned();
            region.currency = country.currency.to_owned();
            region.language = country.language();
            region.units = country.units();
            region.week_start = country.week_start();
            let zones = zones_of(country.code);
            if !zones.is_empty() && !zones.contains(&region.time_zone) {
                // The one of the device when it is there, because whoever fills this in usually is too.
                let device = time_zone(&region::device_zone()).to_owned();
                let main = country.main_zone().map(str::to_owned).filter(|zone| zones.contains(zone));
                region.time_zone =
                    if zones.contains(&device) { device } else { main.unwrap_or_else(|| zones[0].clone()) };
            }
        });
    }
}

pub fn zones_of(country: &str) -> Vec<String> {
    region::zones_of(country).iter().map(|zone| time_zone(zone).to_owned()).collect()
}

#[component]
fn Short(
    id: &'static str,
    label: &'static str,
    options: Vec<(String, String)>,
    #[prop(into)] value: Signal<String>,
    change: Callback<String>,
) -> impl IntoView {
    let options = options
        .into_iter()
        .map(|(code, name)| {
            let own = code.clone();
            view! { <option value=code prop:selected=move || value.with(|v| *v == own)>{name}</option> }
        })
        .collect_view();
    view! {
        <div class="field">
            <label for=id>{label}</label>
            <select id=id on:change=move |e| change.run(event_target_value(&e))>{options}</select>
        </div>
    }
}

/// The ones of the country first, and then the rest of the world.
pub fn zone_choices(country: &str, chosen: String) -> Vec<Choice> {
    let near = zones_of(country);
    let mut far: Vec<String> = region::zones().iter().map(|zone| time_zone(zone).to_owned()).collect();
    // The one that is saved is always there, even if this browser does not know it.
    if !chosen.is_empty() && !near.contains(&chosen) && !far.contains(&chosen) {
        far.push(chosen);
    }
    far.retain(|zone| !near.contains(zone));
    let named = |zones: Vec<String>, detail: &str| {
        let mut list: Vec<_> = zones
            .into_iter()
            .map(|zone| Choice { text: zone_name(&zone), value: zone, detail: detail.to_owned() })
            .collect();
        list.sort_by(|a, b| a.text.cmp(&b.text));
        list
    };
    let mut all = named(near, t!("De este país"));
    all.extend(named(far, ""));
    all
}

#[component]
pub fn RegionFields(
    fields: Fields,
    /// What the country already decides stays folded.
    #[prop(optional)]
    is_brief: bool,
) -> impl IntoView {
    let Fields { name, region: chosen } = fields;
    let read = move |what: fn(&Region) -> String| Signal::derive(move || chosen.with(what));
    let set = move |change: fn(&mut Region, String)| Callback::new(move |value| chosen.update(|r| change(r, value)));
    let units = [("metric", t!("Kilómetros, litros y °C")), ("imperial", t!("Millas, galones y °F"))];
    let starts = [("0", t!("Domingo")), ("1", t!("Lunes"))];
    let surfaces =
        [("hectare", t!("Hectáreas (una manzana)")), ("square_kilometer", t!("Kilómetros cuadrados (un cuadrante)"))];
    let named = |options: [(&str, &str); 2]| options.map(|(a, b)| (a.to_owned(), b.to_owned())).to_vec();
    let country = read(|r| r.country.clone());
    let zones = Memo::new(move |_| zone_choices(&country.get(), chosen.with(|r| r.time_zone.clone())));
    let list = |options: Vec<(String, String)>| -> Vec<_> {
        options.into_iter().map(|(code, name)| Choice::new(code, name)).collect()
    };
    let rest = view! {
        <Picker
            label=t!("Zona horaria")
            choices=zones
            value=read(|r| r.time_zone.clone())
            pick=set(|r, value| r.time_zone = value)
        />
        <Short
            id="language"
            label=t!("Idioma")
            options=languages()
            value=read(|r| r.language.as_str().to_owned())
            change=set(|r, value| r.language = Language::parse(&value).unwrap_or(r.language))
        />
        <Picker
            label=t!("Moneda")
            choices=list(region::currencies())
            value=read(|r| r.currency.clone())
            pick=set(|r, value| r.currency = value)
        />
        <Short
            id="units"
            label=t!("Medidas")
            options=named(units)
            value=read(|r| r.units.as_str().to_owned())
            change=set(|r, value| r.units = Units::parse(&value).unwrap_or(r.units))
        />
        <Short
            id="area-unit"
            label=t!("Superficie en los reportes")
            options=named(surfaces)
            value=read(|r| r.area_unit.as_str().to_owned())
            change=set(|r, value| r.area_unit = AreaUnit::parse(&value).unwrap_or(r.area_unit))
        />
        <Short
            id="week-start"
            label=t!("La semana empieza en")
            options=named(starts)
            value=read(|r| r.week_start.number().to_string())
            change=set(|r, value| r.week_start = if value == "1" { WeekStart::Monday } else { WeekStart::Sunday })
        />
    };
    view! {
        <TextField label=t!("Nombre") value=name />
        <Picker
            label=t!("País")
            choices=list(region::countries())
            value=country
            pick=Callback::new(move |code: String| fields.move_to(&code))
        />
        {if is_brief {
            view! { <details class="more"><summary>{t!("Hora, idioma y medidas")}</summary><div class="stack">{rest}</div></details> }
                .into_any()
        } else {
            rest.into_any()
        }}
    }
}

#[component]
pub fn OrganizationPage() -> impl IntoView {
    let organization = work().organization;
    view! {
        <header class="title"><h1>{t!("Datos generales")}</h1></header>
        {organization.show_after(Shape::Text, move |organization| view! { <Change organization /> })}
    }
}

#[component]
fn Change(organization: Organization) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let fields = Fields::new(organization.name, organization.region);
    let submit = move || {
        let body = fields.read();
        let request = async move {
            api::put::<()>("/api/organization", &body).await?;
            api::get::<Me>("/api/me").await
        };
        // Everything on screen is written again, now for this country.
        sending.run(request, move |me| {
            work.state.set(State::In(me));
            tell(t!("Datos guardados"));
        });
    };
    view! {
        <ChangeLogo has_logo=organization.has_logo />
        <div class="form-page">
            <Form sending action=t!("Guardar datos") submit>
                <RegionFields fields />
                <p class="soft">{t!("Lo que ya se registró no cambia, solo cómo se muestra. Cada centro puede tener su propia zona horaria.")}</p>
            </Form>
        </div>
    }
}

#[component]
fn ChangeLogo(has_logo: bool) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let send = move |file: Option<File>| {
        let request = async move {
            let png = match file {
                Some(file) => {
                    let png = as_logo(file).await.map_err(|_| api::Failure::Code("invalid_logo".to_owned()))?;
                    Some(png.unchecked_into::<Blob>())
                }
                None => None,
            };
            let is_new = png.is_some();
            api::send_logo(png).await.map(|()| is_new)
        };
        sending.run(request, move |is_new| {
            work.organization.reload();
            tell(if is_new { t!("Logotipo guardado") } else { t!("Logotipo quitado") });
        });
    };
    let choose = move |event| {
        let input: HtmlInputElement = event_target(&event);
        if let Some(file) = input.files().and_then(|files| files.get(0)) {
            send(Some(file));
        }
        // The same file can be chosen again after a problem.
        input.set_value("");
    };
    view! {
        <section class="card logo-box">
            <Logo />
            <div class="two">
                <strong>{t!("Logotipo")}</strong>
                <span class="soft">{t!("Sale en el menú, los vales, las cartas y los reportes.")}</span>
            </div>
            <label class="offer plain">
                <input type="file" accept="image/png,image/jpeg,image/webp" disabled=sending.busy on:change=choose />
                <span>{if has_logo { t!("Cambiar") } else { t!("Elegir imagen") }}</span>
            </label>
            {has_logo
                .then(|| {
                    view! {
                        <button type="button" class="quiet" disabled=sending.busy on:click=move |_| send(None)>{t!("Quitar")}</button>
                    }
                })}
            <Show when=move || !sending.message.get().is_empty()>
                <p class="message" role="alert">{sending.message}</p>
            </Show>
        </section>
    }
}

/// What a new organization needs before the first visit, one thing at a time. It leaves once everything is there.
#[component]
pub fn FirstSteps() -> impl IntoView {
    let work = work();
    let progress: Remote<Progress> =
        remote(work.state, move || work.is_admin().then(|| "/api/organization/progress".to_owned()));
    move || {
        let progress = progress.value()?;
        let steps = [
            (progress.centers, t!("Un centro de trabajo"), "/centros", t!("Ir a Centros")),
            (progress.points, t!("Los puntos donde van las ovitrampas"), "/puntos", t!("Agregar los puntos")),
            (progress.field_people, t!("Quién sale a campo"), "/personas", t!("Invitar a alguien")),
            (progress.phones, t!("Un teléfono conectado"), "/telefonos", t!("Conectar un teléfono")),
            (progress.plans, t!("Las visitas de la semana"), "/asignacion", t!("Repartir el trabajo")),
        ];
        let next = steps.iter().position(|(ready, ..)| *ready == 0)?;
        let rows = steps
            .into_iter()
            .enumerate()
            .map(|(n, (ready, what, href, link))| {
                let is_done = ready > 0;
                view! {
                    <li class="row" aria-current=(n == next).then_some("step")>
                        <span>
                            <i class="step" class:done=is_done aria-hidden="true">{if is_done { "✓".to_owned() } else { (n + 1).to_string() }}</i>
                            {what}
                            {is_done.then(|| view! { <span class="hidden">{t!(", listo")}</span> })}
                        </span>
                        {(n == next).then(|| view! { <A href=href attr:class="primary">{link}</A> })}
                    </li>
                }
            })
            .collect_view();
        Some(view! {
            <section class="stack first-steps">
                <h2>{t!("Primeros pasos")}</h2>
                <ol class="rows">{rows}</ol>
            </section>
        })
    }
}
