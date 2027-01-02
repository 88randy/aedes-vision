//! Who did what, for the admins of the organization.

use aedes_domain::{
    deeds::{Area, Deed, Done},
    filters::NONE,
};
use leptos::prelude::*;
use uuid::Uuid;

use crate::{
    dates,
    filters::{Few, Filter, FilterBar, Filters, Pages, Period, Search},
    parts::{Nothing, Remote, remote, work},
    picker::{Choice, Picker},
    words::t,
};

fn area_name(area: Area) -> &'static str {
    match area {
        Area::People => t!("Personas y teléfonos"),
        Area::Settings => t!("Organización"),
        Area::Plan => t!("Plan"),
        Area::Visits => t!("Visitas y liberaciones"),
        Area::Incidents => t!("Incidencias y mensajes"),
        Area::Laboratory => t!("Laboratorio"),
        Area::Inventory => t!("Inventario"),
        Area::Motorcycles => t!("Motos"),
        Area::Territory => t!("Territorio"),
        Area::Downloads => t!("Descargas"),
    }
}

fn says(deed: Deed) -> &'static str {
    match deed {
        Deed::Entered => t!("Eligió esta organización al entrar"),
        Deed::PersonInvited => t!("Invitó a una persona"),
        Deed::InvitationCancelled => t!("Canceló una invitación"),
        Deed::PersonJoined => t!("Aceptó su invitación"),
        Deed::PersonChanged => t!("Cambió los permisos de una persona"),
        Deed::PhaseSet => t!("Cambió la fase de monitoreo de un cuadrante"),
        Deed::RecoveryLinkCreated => t!("Creó un enlace para recuperar una cuenta"),
        Deed::AccountRecovered => t!("Recuperó su cuenta con un enlace"),
        Deed::DeviceCodeCreated => t!("Registró un teléfono"),
        Deed::DeviceConnected => t!("Conectó su teléfono"),
        Deed::DeviceChanged => t!("Cambió la ubicación de un teléfono"),
        Deed::DeviceRevoked => t!("Quitó el acceso a un teléfono"),
        Deed::OrganizationCreated => t!("Creó la organización"),
        Deed::OrganizationChanged => t!("Cambió los datos generales"),
        Deed::OrganizationSuspended => t!("Suspendió la organización"),
        Deed::OrganizationResumed => t!("Reactivó la organización"),
        Deed::LogoChanged => t!("Cambió el logotipo"),
        Deed::LogoRemoved => t!("Quitó el logotipo"),
        Deed::SettingsChanged => t!("Cambió los ajustes"),
        Deed::CenterCreated => t!("Creó un centro"),
        Deed::CenterChanged => t!("Cambió un centro"),
        Deed::ExampleDataCreated => t!("Creó los datos de ejemplo"),
        Deed::VisitsAssigned => t!("Asignó visitas"),
        Deed::VisitCancelled => t!("Quitó una visita del plan"),
        Deed::ReleasesPlanned => t!("Asignó liberaciones"),
        Deed::ReleaseCancelled => t!("Quitó una liberación del plan"),
        Deed::PlanMoved => t!("Movió el plan de la semana"),
        Deed::PlanUndone => t!("Deshizo un cambio del plan"),
        Deed::WeekCopied => t!("Copió una semana"),
        Deed::AbsenceAdded => t!("Registró una ausencia"),
        Deed::AbsenceCancelled => t!("Canceló una ausencia"),
        Deed::ProblemAccepted => t!("Aprobó una visita por revisar"),
        Deed::VisitVoided => t!("Anuló una visita"),
        Deed::ReleaseVoided => t!("Anuló una liberación"),
        Deed::TrapNoted => t!("Anotó un cambio de ovitrampa"),
        Deed::IncidentReported => t!("Reportó una incidencia"),
        Deed::IncidentAssigned => t!("Asignó una incidencia"),
        Deed::IncidentCommented => t!("Comentó en una incidencia"),
        Deed::IncidentChanged => t!("Cambió la urgencia de una incidencia"),
        Deed::IncidentClosed => t!("Resolvió una incidencia"),
        Deed::IncidentReopened => t!("Volvió a abrir una incidencia"),
        Deed::MessageSent => t!("Envió un mensaje"),
        Deed::MessageVoided => t!("Retiró un mensaje"),
        Deed::BagReturned => t!("Deshizo la recepción de una bolsa"),
        Deed::CountSaved => t!("Guardó un conteo de huevos"),
        Deed::CountCorrected => t!("Corrigió un conteo de huevos"),
        Deed::SampleAdded => t!("Registró una muestra de mosquitos"),
        Deed::SampleVoided => t!("Anuló una muestra de mosquitos"),
        Deed::SamplesSent => t!("Envió muestras a PCR"),
        Deed::ShipmentReceived => t!("Cambió la llegada de un envío"),
        Deed::ShipmentVoided => t!("Anuló un envío"),
        Deed::ResultsSaved => t!("Guardó resultados de PCR"),
        Deed::ResultUndone => t!("Deshizo un resultado de PCR"),
        Deed::PaperAdded => t!("Agregó un documento a un envío"),
        Deed::PaperRemoved => t!("Quitó un documento de un envío"),
        Deed::DengueSaved => t!("Guardó casos de dengue"),
        Deed::DengueImported => t!("Importó casos de dengue del archivo nacional"),
        Deed::HatchingSaved => t!("Guardó cuántos huevos eclosionaron"),
        Deed::AdultTrapSaved => t!("Agregó una trampa de adultos"),
        Deed::CatchSaved => t!("Registró una colecta de adultos"),
        Deed::CatchVoided => t!("Anuló una colecta de adultos"),
        Deed::MaleReleaseSaved => t!("Registró una liberación de machos"),
        Deed::MaleReleaseVoided => t!("Anuló una liberación de machos"),
        Deed::GoodsMoved => t!("Registró un movimiento de inventario"),
        Deed::SupplyCreated => t!("Creó un insumo"),
        Deed::SupplyChanged => t!("Cambió un insumo"),
        Deed::WarehouseCreated => t!("Creó un almacén"),
        Deed::WarehouseChanged => t!("Cambió un almacén"),
        Deed::CapsuleLotAdded => t!("Registró un lote de cápsulas"),
        Deed::CapsuleLotEggsSet => t!("Cambió los huevos por cápsula de un lote"),
        Deed::CapsuleLotClosed => t!("Cerró un lote de cápsulas"),
        Deed::MotorcycleAdded => t!("Registró una moto"),
        Deed::MotorcycleChanged => t!("Cambió una moto"),
        Deed::MotorcycleRetired => t!("Dio de baja una moto"),
        Deed::MotorcycleLent => t!("Entregó una moto"),
        Deed::MotorcycleReturned => t!("Recibió una moto"),
        Deed::ServiceAdded => t!("Registró un servicio de moto"),
        Deed::ServiceVoided => t!("Anuló un servicio de moto"),
        Deed::FuelLoadVoided => t!("Anuló una carga de gasolina"),
        Deed::TerritoryChanged => t!("Guardó cambios en el mapa"),
        Deed::AreaRetired => t!("Retiró una zona del mapa"),
        Deed::StudyAreaSet => t!("Cambió el papel de un cuadrante en el estudio"),
        Deed::PeopleSet => t!("Cambió los habitantes de una zona"),
        Deed::AreaRestored => t!("Reactivó una zona del mapa"),
        Deed::SpotChanged => t!("Retiró o reactivó un punto"),
        Deed::QuadrantsImported => t!("Importó cuadrantes"),
        Deed::PointCreated => t!("Creó un punto"),
        Deed::PointChanged => t!("Cambió un punto"),
        Deed::PointsImported => t!("Importó puntos"),
        Deed::LabelsCreated => t!("Creó etiquetas"),
        Deed::ResultsExported => t!("Descargó los resultados"),
        Deed::PaddlesExported => t!("Descargó las papeletas"),
        Deed::ProgrammeExported => t!("Descargó los indicadores del programa"),
        Deed::MovementsDownloaded => t!("Descargó los movimientos de inventario"),
    }
}

/// The page of what it was done to, when its code is enough to find it.
fn place(deed: Deed, about: &str) -> Option<String> {
    match deed {
        Deed::GoodsMoved => about.strip_prefix("F-")?.parse::<i32>().ok().map(|folio| format!("/movimientos/{folio}")),
        Deed::MessageSent | Deed::MessageVoided => None,
        _ if deed.area() == Area::Incidents => Some(format!("/incidencias/{about}")),
        _ => None,
    }
}

#[component]
pub fn Deeds() -> impl IntoView {
    let work = work();
    let (text, from, to) = (Filter::new("text"), Filter::new("from"), Filter::new("to"));
    let (area, person) = (Filter::new("area"), Filter::new("person"));
    let filters = Filters::new([text, from, to, area, person]);
    let list: Pages<Done> = Pages::new(work, move || Some(format!("/api/deeds?{}", filters.query())));
    let people: Remote<Vec<(Uuid, String)>> = remote(work.state, || Some("/api/deeds/people".to_owned()));
    let choices = Signal::derive(move || {
        let people = people.value().unwrap_or_default();
        let outside = Choice::new(NONE, t!("Equipo de desarrollo"));
        people.into_iter().map(|(id, name)| Choice::new(id, name)).chain([outside]).collect::<Vec<_>>()
    });
    let areas = Area::ALL.map(|area| (area.as_str(), area_name(area)));
    view! {
        <header class="title">
            <div class="two">
                <h1>{t!("Actividad")}</h1>
                <span class="soft">
                    {t!("Quién hizo qué en la página. Lo que se hace en campo está en Visitas y en Historial.")}
                </span>
            </div>
        </header>
        <FilterBar filters>
            <Search filter=text label=t!("Buscar en la actividad") placeholder=t!("Buscar persona o código") />
            <Period from to />
            <Few label=t!("De qué se trata") filter=area options=areas />
            <Picker label=t!("Persona") choices value=person.value() pick=Callback::new(move |id: String| person.set(id)) empty=t!("Todas") clears=true />
        </FilterBar>
        {list
            .show(move |shown| {
                if shown.is_empty() {
                    return view! { <Nothing text=t!("Nada coincide con lo que buscas.") /> }.into_any();
                }
                let rows = shown.into_iter().map(|done| view! { <Row done /> }).collect_view();
                view! {
                    <div class="table-box">
                        <table class="ledger">
                            <thead>
                                <tr>
                                    <th>{t!("Cuándo")}</th>
                                    <th>{t!("Quién")}</th>
                                    <th>{t!("Qué hizo")}</th>
                                    <th>{t!("Detalle")}</th>
                                </tr>
                            </thead>
                            <tbody>{rows}</tbody>
                        </table>
                    </div>
                }
                    .into_any()
            })}
    }
}

#[component]
fn Row(done: Done) -> impl IntoView {
    let Done { at, person, deed, about, .. } = done;
    let about = about.map(|about| match place(deed, &about) {
        Some(href) => view! { <a href=href>{about}</a> }.into_any(),
        None => about.into_any(),
    });
    view! {
        <tr>
            <td class="soft">{dates::moment(at)}</td>
            <td>{person.unwrap_or_else(|| t!("Equipo de desarrollo").to_owned())}</td>
            <td>{says(deed)}</td>
            <td>{about}</td>
        </tr>
    }
}
