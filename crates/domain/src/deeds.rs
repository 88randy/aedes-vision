//! What people did in an organization, for whoever has to answer for it.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

/// The part of the work a deed belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    People,
    Settings,
    Plan,
    Visits,
    Incidents,
    Laboratory,
    Inventory,
    Motorcycles,
    Territory,
    Downloads,
}

impl Area {
    pub const ALL: [Self; 10] = [
        Self::People,
        Self::Settings,
        Self::Plan,
        Self::Visits,
        Self::Incidents,
        Self::Laboratory,
        Self::Inventory,
        Self::Motorcycles,
        Self::Territory,
        Self::Downloads,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::People => "people",
            Self::Settings => "settings",
            Self::Plan => "plan",
            Self::Visits => "visits",
            Self::Incidents => "incidents",
            Self::Laboratory => "laboratory",
            Self::Inventory => "inventory",
            Self::Motorcycles => "motorcycles",
            Self::Territory => "territory",
            Self::Downloads => "downloads",
        }
    }
}

macro_rules! deeds {
    ($($area:ident { $($deed:ident $name:literal)* })*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        pub enum Deed {
            $($(#[serde(rename = $name)] $deed,)*)*
        }

        impl Deed {
            pub const ALL: &'static [Self] = &[$($(Self::$deed,)*)*];

            /// How it is saved. Names stay, because old records have them.
            pub fn as_str(self) -> &'static str {
                match self { $($(Self::$deed => $name,)*)* }
            }

            pub fn area(self) -> Area {
                match self { $($(Self::$deed => Area::$area,)*)* }
            }

            pub fn parse(name: &str) -> Option<Self> {
                match name { $($($name => Some(Self::$deed),)*)* _ => None }
            }
        }
    };
}

deeds! {
    People {
        Entered "organization_selected"
        PersonInvited "person_invited"
        InvitationCancelled "invitation_cancelled"
        PersonJoined "person_joined"
        PersonChanged "person_changed"
        RecoveryLinkCreated "recovery_link_created"
        AccountRecovered "account_recovered"
        DeviceCodeCreated "device_code_created"
        DeviceConnected "device_connected"
        DeviceChanged "device_changed"
        DeviceRevoked "device_revoked"
    }
    Settings {
        OrganizationCreated "organization_created"
        OrganizationChanged "organization_changed"
        OrganizationSuspended "organization_suspended"
        OrganizationResumed "organization_resumed"
        LogoChanged "logo_changed"
        LogoRemoved "logo_removed"
        SettingsChanged "settings_changed"
        CenterCreated "center_created"
        CenterChanged "center_changed"
        ExampleDataCreated "example_data_created"
    }
    Plan {
        VisitsAssigned "visits_assigned"
        VisitCancelled "visit_cancelled"
        ReleasesPlanned "releases_planned"
        ReleaseCancelled "release_cancelled"
        PlanMoved "plan_moved"
        PlanUndone "plan_undone"
        WeekCopied "week_copied"
        AbsenceAdded "absence_added"
        AbsenceCancelled "absence_cancelled"
    }
    Visits {
        ProblemAccepted "problem_accepted"
        VisitVoided "visit_voided"
        ReleaseVoided "release_voided"
        TrapNoted "trap_noted"
    }
    Incidents {
        IncidentReported "incident_reported"
        IncidentAssigned "incident_assigned"
        IncidentCommented "incident_commented"
        IncidentChanged "incident_changed"
        IncidentClosed "incident_closed"
        IncidentReopened "incident_reopened"
        MessageSent "message_sent"
        MessageVoided "message_voided"
    }
    Laboratory {
        BagReturned "bag_returned"
        CountSaved "count_saved"
        CountCorrected "count_corrected"
        SampleAdded "pcr_sample_added"
        SampleVoided "pcr_sample_voided"
        SamplesSent "pcr_samples_sent"
        ShipmentReceived "pcr_shipment_received"
        ShipmentVoided "pcr_shipment_voided"
        ResultsSaved "pcr_results_saved"
        ResultUndone "pcr_result_undone"
        PaperAdded "pcr_paper_added"
        PaperRemoved "pcr_paper_removed"
        DengueSaved "dengue_saved"
        DengueImported "dengue_imported"
        HatchingSaved "hatching_saved"
        AdultTrapSaved "adult_trap_saved"
        CatchSaved "catch_saved"
        CatchVoided "catch_voided"
        MaleReleaseSaved "male_release_saved"
        MaleReleaseVoided "male_release_voided"
    }
    Inventory {
        GoodsMoved "goods_moved"
        SupplyCreated "supply_created"
        SupplyChanged "supply_changed"
        WarehouseCreated "warehouse_created"
        WarehouseChanged "warehouse_changed"
        CapsuleLotAdded "capsule_lot_added"
        CapsuleLotEggsSet "capsule_lot_eggs_set"
        CapsuleLotClosed "capsule_lot_closed"
    }
    Motorcycles {
        MotorcycleAdded "motorcycle_added"
        MotorcycleChanged "motorcycle_changed"
        MotorcycleRetired "motorcycle_retired"
        MotorcycleLent "motorcycle_lent"
        MotorcycleReturned "motorcycle_returned"
        ServiceAdded "motorcycle_service_added"
        ServiceVoided "motorcycle_service_voided"
        FuelLoadVoided "fuel_load_voided"
    }
    Territory {
        TerritoryChanged "territory_changed"
        AreaRetired "area_retired"
        StudyAreaSet "study_area_set"
        PeopleSet "people_set"
        PhaseSet "phase_set"
        AreaRestored "area_restored"
        SpotChanged "spot_changed"
        QuadrantsImported "quadrants_imported"
        PointCreated "point_created"
        PointChanged "point_changed"
        PointsImported "points_imported"
        LabelsCreated "labels_created"
    }
    Downloads {
        ResultsExported "results_exported"
        PaddlesExported "paddles_exported"
        MovementsDownloaded "movements_downloaded"
        ProgrammeExported "programme_exported"
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Done {
    pub id: Uuid,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    /// Nothing for the development team, who are not members.
    pub person: Option<String>,
    pub deed: Deed,
    /// The code or the name of what it was done to, as it was then.
    pub about: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_deed_is_read_as_it_was_saved() {
        for deed in Deed::ALL {
            assert_eq!(Deed::parse(deed.as_str()), Some(*deed));
        }
        assert_eq!(Deed::parse("other"), None);
        assert!(Area::ALL.iter().all(|area| Deed::ALL.iter().any(|deed| deed.area() == *area)));
    }
}
