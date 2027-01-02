//! Which mosquitoes carry Wolbachia: the samples of the lab, and what they say about each quadrant.

mod prevalence;
mod results;
mod sample;
mod samples;
mod shipment;
mod shipments;

use aedes_domain::{
    access::Role,
    wolbachia::{Dengue, Found, Method, Sample, SampleState, Stage, Tested},
};

pub use prevalence::{Wolbachia, standing_name};
pub use sample::SamplePage;
pub use samples::SamplesPage;
pub use shipment::{ShipmentPage, ShipmentPaper};
pub use shipments::ShipmentsPage;

use crate::{
    measures::{count, decimals, short, whole},
    parts::Work,
    words::t,
};

/// Supervisors only read.
fn can_write(work: Work) -> bool {
    matches!(work.role, Role::Lab | Role::Admin)
}

fn stage_name(stage: Stage) -> &'static str {
    match stage {
        Stage::Adult => t!("Adultos"),
        Stage::Larva => t!("Larvas"),
    }
}

fn method_name(method: Method) -> &'static str {
    match method {
        Method::RearedEggs => t!("Criados de huevos de ovitrampa"),
        Method::TrappedAdults => t!("Adultos de trampa"),
        Method::HabitatLarvae => t!("Larvas de criadero"),
    }
}

/// `80 %, 8 de 10`
fn result(tested: Tested) -> Option<String> {
    let share = tested.prevalence()?;
    Some(t!("{} %, {} de {}", short(share), whole(tested.positive), whole(tested.total())))
}

fn dengue_name(dengue: Dengue) -> &'static str {
    match dengue {
        Dengue::Negative => t!("Negativo"),
        Dengue::Positive => t!("Positivo"),
        Dengue::Denv1 => "DENV-1",
        Dengue::Denv2 => "DENV-2",
        Dengue::Denv3 => "DENV-3",
        Dengue::Denv4 => "DENV-4",
        Dengue::Invalid => t!("Inválido"),
    }
}

/// The class and the words of what is known about dengue.
fn dengue_text(dengue: Option<Dengue>) -> (&'static str, &'static str) {
    match dengue {
        None => ("", "–"),
        Some(dengue) if dengue.is_positive() => ("badge bad", dengue_name(dengue)),
        Some(Dengue::Invalid) => ("badge warn", t!("Repetir")),
        Some(dengue) => ("", dengue_name(dengue)),
    }
}

/// `28 con Wolbachia, 9 sin Wolbachia, 3 inválidos, Ct 24.5. Dengue: DENV-2, Ct 30.1`
pub fn found_text(found: Found) -> String {
    let ct = |ct: Option<i32>| ct.map_or_else(String::new, |ct| format!(", Ct {}", decimals(f64::from(ct) / 100.0, 2)));
    let wolbachia = (found.mosquitoes() > 0).then(|| {
        let mosquitoes = t!(
            "{} con Wolbachia, {} sin Wolbachia, {}",
            whole(found.positive),
            whole(found.negative),
            invalid(found.invalid)
        );
        mosquitoes + &ct(found.ct)
    });
    let dengue = found.dengue.map(|dengue| t!("Dengue: {}", dengue_name(dengue)) + &ct(found.dengue_ct));
    wolbachia.into_iter().chain(dengue).collect::<Vec<_>>().join(". ")
}

fn invalid(quantity: i32) -> String {
    count(usize::try_from(quantity).unwrap_or(0), t!("inválido"), t!("inválidos"))
}

/// The class and the words of its state.
fn state_text(sample: &Sample) -> (&'static str, String) {
    match sample.state() {
        SampleState::New => ("", t!("Por enviar o analizar").to_owned()),
        SampleState::Sent => {
            let code = sample.shipment.as_ref().map(|(_, code)| code.clone()).unwrap_or_default();
            ("", t!("Enviada, {code}"))
        }
        SampleState::Repeat => ("badge warn", t!("Repetir {}", invalid(sample.pending()))),
        SampleState::Done => ("", t!("Terminada").to_owned()),
    }
}
