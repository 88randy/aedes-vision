//! Which mosquitoes carry Wolbachia: the samples of the lab, and what they say about each quadrant.

mod prevalence;
mod results;
mod sample;
mod samples;
mod shipment;
mod shipments;

use aedes_domain::{
    access::Role,
    wolbachia::{Sample, SampleState, Stage, Tested},
};

pub use prevalence::Wolbachia;
pub use sample::SamplePage;
pub use samples::SamplesPage;
pub use shipment::{ShipmentPage, ShipmentPaper};
pub use shipments::ShipmentsPage;

use crate::{
    measures::{count, short, whole},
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

/// `80 %, 8 de 10`
fn result(tested: Tested) -> Option<String> {
    let share = tested.prevalence()?;
    Some(t!("{} %, {} de {}", short(share), whole(tested.positive), whole(tested.total())))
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
