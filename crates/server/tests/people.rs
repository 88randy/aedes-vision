//! Centers, invitations, roles and account recovery.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::{Center, Me, Role, SecondFactor},
    people::{LinkDetails, NewLink, People, Person},
    region::Region,
};
use axum::http::StatusCode;
use common::{Client, PASSWORD, admin, blocked, join, person};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const OTHER_PASSWORD: &str = "otra frase larga de prueba";

async fn center(client: &mut Client, code: &str) -> Uuid {
    client.post("/api/centers", json!({ "code": code, "name": format!("Centro {code}") })).await.read::<Center>().id
}

async fn invite(client: &mut Client, email: &str, role: &str, centers: &[Uuid]) -> String {
    let body = json!({ "email": email, "display_name": "Luz", "role": role, "center_ids": centers });
    client.post("/api/people/invitations", body).await.read::<NewLink>().token
}

async fn find(client: &mut Client, email: &str) -> Person {
    let people: People = client.get("/api/people").await.read();
    people.members.into_iter().find(|p| p.email == email).unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_invited_person_chooses_a_password_and_starts(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "Norte", "jefa@example.test").await;
    let north = center(&mut boss, "N1").await;
    center(&mut boss, "N2").await;
    let token = invite(&mut boss, " Luz@Example.test", "field", &[north]).await;
    assert_eq!(boss.get("/api/people").await.read::<People>().invitations.len(), 1);

    let mut luz = Client::new(&pool).await;
    let details: LinkDetails = luz.post("/api/links/inspect", json!({ "token": token })).await.read();
    assert_eq!((details.email.as_str(), details.organization.as_str()), ("luz@example.test", "Norte"));
    assert!(!details.has_account);
    luz.post("/api/links/accept", json!({ "token": token, "password": "corta" }))
        .await
        .fails(StatusCode::UNPROCESSABLE_ENTITY, "weak_password");
    let me: Me = luz.post("/api/links/accept", json!({ "token": token, "password": PASSWORD })).await.read();
    assert_eq!(me.active_organization, Some(organization));
    assert_eq!(luz.get("/api/centers").await.read::<Vec<Center>>().len(), 1);

    // One use only.
    luz.post("/api/links/accept", json!({ "token": token, "password": OTHER_PASSWORD }))
        .await
        .fails(StatusCode::NOT_FOUND, "invalid_link");
    let people: People = boss.get("/api/people").await.read();
    assert!(people.invitations.is_empty());
    assert_eq!(people.members.len(), 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn expired_cancelled_and_altered_links_do_nothing(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "Norte", "jefa@example.test").await;
    let (_, other) = admin(&pool, "Sur", "jefe@example.test").await;
    let mut anyone = Client::new(&pool).await;

    let token = invite(&mut boss, "luz@example.test", "admin", &[]).await;
    let moved = token.replace(&organization.simple().to_string(), &other.simple().to_string());
    assert_ne!(moved, token);
    for bad in ["", "x", moved.as_str(), "é.é"] {
        anyone
            .post("/api/links/accept", json!({ "token": bad, "password": PASSWORD }))
            .await
            .fails(StatusCode::NOT_FOUND, "invalid_link");
    }

    let id = boss.get("/api/people").await.read::<People>().invitations[0].id;
    boss.post(&format!("/api/people/invitations/{id}/cancel"), json!({})).await.read::<Value>();
    anyone.post("/api/links/inspect", json!({ "token": token })).await.fails(StatusCode::NOT_FOUND, "invalid_link");

    let token = invite(&mut boss, "luz@example.test", "admin", &[]).await;
    sqlx::query("update access_link set expires_at = now()").execute(&pool).await.unwrap();
    anyone.post("/api/links/inspect", json!({ "token": token })).await.fails(StatusCode::NOT_FOUND, "invalid_link");
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_existing_account_joins_only_by_signing_in(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "Norte", "jefa@example.test").await;
    let north = center(&mut boss, "N1").await;
    person(&pool, "Sur", "ana@example.test", "lab").await;
    let token = invite(&mut boss, "ana@example.test", "supervisor", &[north]).await;

    let mut stranger = Client::new(&pool).await;
    let details: LinkDetails = stranger.post("/api/links/inspect", json!({ "token": token })).await.read();
    assert!(details.has_account);
    // The link must not become a way to replace the password of an existing account.
    stranger
        .post("/api/links/accept", json!({ "token": token, "password": OTHER_PASSWORD }))
        .await
        .fails(StatusCode::UNAUTHORIZED, "unauthenticated");
    boss.post("/api/links/accept", json!({ "token": token })).await.fails(StatusCode::FORBIDDEN, "other_account");

    stranger.login("ana@example.test", PASSWORD).await.read::<Me>();
    let me: Me = stranger.post("/api/links/accept", json!({ "token": token })).await.read();
    assert_eq!(me.organizations.len(), 2);
    assert_eq!(me.active_organization, Some(organization));
}

#[sqlx::test(migrations = "../../migrations")]
async fn recovery_replaces_password_and_second_factor_and_closes_sessions(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "Norte", "jefa@example.test").await;
    let token = invite(&mut boss, "luz@example.test", "admin", &[]).await;
    let mut old = Client::new(&pool).await;
    let me: Me = old.post("/api/links/accept", json!({ "token": token, "password": PASSWORD })).await.read();
    assert_eq!(me.second_factor, SecondFactor::Enroll);

    let luz = find(&mut boss, "luz@example.test").await;
    let path = format!("/api/people/{}/recovery", luz.id);
    let link: NewLink = boss.post(&path, json!({})).await.read();
    let mut new = Client::new(&pool).await;
    new.post("/api/links/accept", json!({ "token": link.token, "password": OTHER_PASSWORD })).await.read::<Me>();
    old.get("/api/me").await.fails(StatusCode::UNAUTHORIZED, "unauthenticated");
    old.login("luz@example.test", PASSWORD).await.fails(StatusCode::UNAUTHORIZED, "invalid_credentials");
    old.login("luz@example.test", OTHER_PASSWORD).await.read::<Me>();

    // An organization cannot take over an account that also belongs to another one,
    // not even with a link created before the person joined it.
    let link: NewLink = boss.post(&path, json!({})).await.read();
    let south = person(&pool, "Sur", "leo@example.test", "field").await;
    join(&pool, south, "luz@example.test", "lab").await;
    new.post("/api/links/accept", json!({ "token": link.token, "password": PASSWORD }))
        .await
        .fails(StatusCode::CONFLICT, "belongs_elsewhere");
    boss.post(&path, json!({})).await.fails(StatusCode::CONFLICT, "belongs_elsewhere");
    assert_ne!(organization, south);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_last_admin_stays(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "Norte", "jefa@example.test").await;
    let north = center(&mut boss, "N1").await;
    let me = find(&mut boss, "jefa@example.test").await;
    let path = format!("/api/people/{}", me.id);
    for change in [
        json!({ "role": "lab", "center_ids": [north], "is_active": true }),
        json!({ "role": "admin", "center_ids": [], "is_active": false }),
    ] {
        boss.put(&path, change).await.fails(StatusCode::CONFLICT, "last_admin");
    }
    let token = invite(&mut boss, "luz@example.test", "admin", &[]).await;
    Client::new(&pool)
        .await
        .post("/api/links/accept", json!({ "token": token, "password": PASSWORD }))
        .await
        .read::<Me>();
    boss.put(&path, json!({ "role": "lab", "center_ids": [north], "is_active": true })).await.read::<Value>();
    boss.get("/api/people").await.fails(StatusCode::FORBIDDEN, "forbidden");
}

#[sqlx::test(migrations = "../../migrations")]
async fn two_admins_cannot_remove_each_other_at_once(pool: PgPool) {
    let (mut one, _) = admin(&pool, "Norte", "uno@example.test").await;
    let token = invite(&mut one, "dos@example.test", "admin", &[]).await;
    Client::new(&pool)
        .await
        .post("/api/links/accept", json!({ "token": token, "password": PASSWORD }))
        .await
        .read::<Me>();
    let ids = [find(&mut one, "uno@example.test").await.id, find(&mut one, "dos@example.test").await.id];
    let mut twin = Client::new(&pool).await;
    twin.cookie = one.cookie.clone();
    let change = json!({ "role": "admin", "center_ids": [], "is_active": false });
    let (path_a, path_b) = (format!("/api/people/{}", ids[0]), format!("/api/people/{}", ids[1]));
    // Both requests are on their way before either can finish.
    let mut hold = pool.begin().await.unwrap();
    sqlx::query("select 1 from membership for update").execute(&mut *hold).await.unwrap();
    let release = async {
        blocked(&pool, 2).await;
        hold.commit().await.unwrap();
    };
    tokio::join!(one.put(&path_a, change.clone()), twin.put(&path_b, change.clone()), release);
    let admins: i64 = sqlx::query_scalar("select count(*) from membership where role = 'admin' and is_active")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(admins, 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn changing_a_person_applies_immediately(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "Norte", "jefa@example.test").await;
    let (north, south) = (center(&mut boss, "N1").await, center(&mut boss, "N2").await);
    let token = invite(&mut boss, "luz@example.test", "field", &[north]).await;
    let mut luz = Client::new(&pool).await;
    luz.post("/api/links/accept", json!({ "token": token, "password": PASSWORD })).await.read::<Me>();

    let id = find(&mut boss, "luz@example.test").await.id;
    boss.put(&format!("/api/people/{id}"), json!({ "role": "supervisor", "center_ids": [south], "is_active": true }))
        .await
        .read::<Value>();
    assert_eq!(luz.get("/api/centers").await.read::<Vec<Center>>()[0].id, south);
    let changed = find(&mut boss, "luz@example.test").await;
    assert_eq!((changed.role, changed.center_ids), (Role::Supervisor, vec![south]));
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_admins_manage_and_only_in_their_organization(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "Norte", "jefa@example.test").await;
    let (mut other, _) = admin(&pool, "Sur", "jefe@example.test").await;
    let foreign_center = center(&mut other, "S1").await;
    let foreign_person = find(&mut other, "jefe@example.test").await.id;

    let body = json!({ "email": "x@example.test", "display_name": "X", "role": "lab", "center_ids": [foreign_center] });
    boss.post("/api/people/invitations", body).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "unknown_center");
    let change = json!({ "role": "lab", "center_ids": [], "is_active": false });
    boss.put(&format!("/api/people/{foreign_person}"), change.clone()).await.fails(StatusCode::NOT_FOUND, "not_found");
    boss.post(&format!("/api/people/{foreign_person}/recovery"), json!({}))
        .await
        .fails(StatusCode::NOT_FOUND, "not_found");
    boss.put(&format!("/api/centers/{foreign_center}"), json!({ "name": "X", "is_active": false, "place": {} }))
        .await
        .fails(StatusCode::NOT_FOUND, "not_found");

    person(&pool, "Este", "ana@example.test", "supervisor").await;
    let mut ana = Client::new(&pool).await;
    ana.login("ana@example.test", PASSWORD).await.read::<Me>();
    let seen: People = ana.get("/api/people").await.read();
    assert_eq!(seen.members.iter().map(|p| p.email.as_str()).collect::<Vec<_>>(), ["ana@example.test"]);
    let own = seen.members[0].id;
    ana.put(&format!("/api/people/{own}"), change).await.fails(StatusCode::FORBIDDEN, "forbidden");
    ana.post(&format!("/api/people/{own}/recovery"), json!({})).await.fails(StatusCode::FORBIDDEN, "forbidden");
    ana.post("/api/centers", json!({ "code": "E1", "name": "E" })).await.fails(StatusCode::FORBIDDEN, "forbidden");
}

#[sqlx::test(migrations = "../../migrations")]
async fn bad_input_names_the_problem(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "Norte", "jefa@example.test").await;
    center(&mut boss, "N1").await;
    boss.post("/api/centers", json!({ "code": "n1", "name": "Otro" })).await.fails(StatusCode::CONFLICT, "code_taken");
    boss.post("/api/centers", json!({ "code": "ñ 1", "name": "Otro" }))
        .await
        .fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_code_format");
    boss.post("/api/centers", json!({ "code": "N2", "name": "  " }))
        .await
        .fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_name");
    let mut body = json!({ "email": "nada", "display_name": "X", "role": "lab", "center_ids": [] });
    boss.post("/api/people/invitations", body.clone()).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_email");
    body["email"] = "x@example.test".into();
    boss.post("/api/people/invitations", body.clone()).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "center_required");
    body["email"] = "jefa@example.test".into();
    body["role"] = "admin".into();
    boss.post("/api/people/invitations", body).await.fails(StatusCode::CONFLICT, "already_member");
}

async fn accept(pool: &PgPool, token: &str, password: &str) -> common::Reply {
    Client::new(pool).await.post("/api/links/accept", json!({ "token": token, "password": password })).await
}

#[sqlx::test(migrations = "../../migrations")]
async fn links_die_with_the_access_of_who_made_them(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "Norte", "jefa@example.test").await;
    let token = invite(&mut boss, "dos@example.test", "admin", &[]).await;
    let mut two = Client::new(&pool).await;
    two.post("/api/links/accept", json!({ "token": token, "password": PASSWORD })).await.read::<Me>();
    let enrollment = two.post("/api/auth/totp/enroll", json!({})).await.read();
    two.post("/api/auth/totp", json!({ "code": common::code(&enrollment, 0) })).await.read::<Value>();

    let jefa = find(&mut boss, "jefa@example.test").await.id;
    let recovery: NewLink = two.post(&format!("/api/people/{jefa}/recovery"), json!({})).await.read();
    let invitation = invite(&mut two, "amigo@example.test", "admin", &[]).await;
    let id = find(&mut boss, "dos@example.test").await.id;
    let gone = json!({ "role": "admin", "center_ids": [], "is_active": false });
    boss.put(&format!("/api/people/{id}"), gone).await.read::<Value>();
    for token in [recovery.token, invitation] {
        accept(&pool, &token, OTHER_PASSWORD).await.fails(StatusCode::NOT_FOUND, "invalid_link");
    }
    boss.get("/api/me").await.read::<Me>();
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_the_newest_recovery_link_works(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "Norte", "jefa@example.test").await;
    let north = center(&mut boss, "N1").await;
    let token = invite(&mut boss, "luz@example.test", "field", &[north]).await;
    accept(&pool, &token, PASSWORD).await.read::<Me>();
    let id = find(&mut boss, "luz@example.test").await.id;
    let path = format!("/api/people/{id}/recovery");
    let old: NewLink = boss.post(&path, json!({})).await.read();
    let new: NewLink = boss.post(&path, json!({})).await.read();
    accept(&pool, &old.token, OTHER_PASSWORD).await.fails(StatusCode::NOT_FOUND, "invalid_link");
    // Losing access also ends the link.
    let gone = json!({ "role": "field", "center_ids": [], "is_active": false });
    boss.put(&format!("/api/people/{id}"), gone).await.read::<Value>();
    accept(&pool, &new.token, OTHER_PASSWORD).await.fails(StatusCode::NOT_FOUND, "invalid_link");
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_old_invitation_does_not_undo_later_decisions(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "Norte", "jefa@example.test").await;
    let north = center(&mut boss, "N1").await;
    let token = invite(&mut boss, "luz@example.test", "field", &[north]).await;
    accept(&pool, &token, PASSWORD).await.read::<Me>();
    let path = format!("/api/people/{}", find(&mut boss, "luz@example.test").await.id);
    let access = |active| json!({ "role": "field", "center_ids": [north], "is_active": active });
    boss.put(&path, access(false)).await.read::<Value>();
    let old = invite(&mut boss, "luz@example.test", "admin", &[]).await;
    boss.put(&path, access(true)).await.read::<Value>();
    boss.put(&path, access(false)).await.read::<Value>();
    let mut luz = Client::new(&pool).await;
    luz.login("luz@example.test", PASSWORD).await.read::<Me>();
    luz.post("/api/links/accept", json!({ "token": old })).await.fails(StatusCode::NOT_FOUND, "invalid_link");

    // Even with the link alive, someone inside keeps the role decided there.
    boss.put(&path, access(true)).await.read::<Value>();
    sqlx::query("update access_link set cancelled_at = null").execute(&pool).await.unwrap();
    luz.post("/api/links/accept", json!({ "token": old })).await.fails(StatusCode::CONFLICT, "already_member");
    assert_eq!(find(&mut boss, "luz@example.test").await.role, Role::Field);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_account_suspended_elsewhere_cannot_be_taken(pool: PgPool) {
    let (mut boss, north) = admin(&pool, "Norte", "jefa@example.test").await;
    person(&pool, "Sur", "luz@example.test", "lab").await;
    sqlx::query("update membership set is_active = false where role = 'lab'").execute(&pool).await.unwrap();
    join(&pool, north, "luz@example.test", "field").await;
    let id = find(&mut boss, "luz@example.test").await.id;
    boss.post(&format!("/api/people/{id}/recovery"), json!({})).await.fails(StatusCode::CONFLICT, "belongs_elsewhere");
}

/// Every route that changes something, with who may use it. New routes belong here too.
#[sqlx::test(migrations = "../../migrations")]
async fn each_role_only_changes_what_it_should(pool: PgPool) {
    let (_, organization) = admin(&pool, "Norte", "jefa@example.test").await;
    let id = Uuid::now_v7();
    let change = json!({ "role": "admin", "center_ids": [], "is_active": true });
    let raw = json!({ "code": "P-1", "name": "Casa", "latitude": "19", "longitude": "-99" });
    let mut point = raw.clone();
    point["center_id"] = json!(id);
    let place = json!({ "name": "Casa", "latitude": "19", "longitude": "-99", "is_active": true });
    let invitation = json!({ "email": "x@example.test", "display_name": "X", "role": "admin", "center_ids": [] });
    let plan = json!({ "center_id": id, "point_ids": [id], "person_id": id, "due_on": "2030-01-01", "weeks": 1 });
    let moves = json!({ "id": id, "center_id": id, "week": "2030-01-01", "moves": [] });
    let copy = json!({ "id": id, "center_id": id, "from": "2030-01-01", "to": "2030-01-08", "weeks": 1, "save": true });
    let absence = json!({ "person_id": id, "kind": "rest", "from": "2030-01-01", "to": "2030-01-01" });
    let admins: &[&str] = &["admin"];
    let planners: &[&str] = &["admin", "supervisor"];
    let counters: &[&str] = &["admin", "lab"];
    let count = json!({ "visit_id": id, "photo_id": id, "marks": [] });
    let settings = json!({ "max_distance_m": 1, "max_clock_min": 1, "max_bag_hours": 1, "route_days": 1, "release_every_days": 7, "density_gap_percent": 30,
        "reading": { "before_days": 7, "releasing_days": 7, "after_days": 14, "established_days": 28 }, "work_days": [1], "loan_terms": "Cuido la moto.\n\nLa devuelvo.",
        "wolbachia": { "threshold": 60, "periods": 3, "sample_size": 22, "stale_weeks": 8 },
        "heat": { "above_c": null, "weeks_after": 12 } });
    let organization_change = json!({ "name": "Norte", "region": Region::default() });
    let contact = json!({ "email": "x@example.test", "display_name": "X" });
    let new_client = json!({ "organization": organization_change, "admin": contact });
    let routes = [
        ("POST", "/api/problems/accept".to_owned(), json!({ "visit_id": id, "kinds": ["far"] }), planners),
        ("POST", format!("/api/visits/{id}/void"), json!({ "reason": "Prueba" }), planners),
        ("PUT", "/api/settings".to_owned(), settings, admins),
        ("PUT", "/api/organization".to_owned(), organization_change, admins),
        ("PUT", "/api/organization/logo".to_owned(), json!({}), admins),
        ("POST", "/api/developer/organizations".to_owned(), new_client, &[]),
        ("POST", format!("/api/developer/organizations/{organization}/suspend"), json!({}), &[]),
        ("POST", format!("/api/developer/organizations/{organization}/resume"), json!({}), &[]),
        ("POST", format!("/api/developer/organizations/{organization}/admins"), contact.clone(), &[]),
        ("POST", format!("/api/developer/organizations/{organization}/admins/{id}/recovery"), json!({}), &[]),
        ("POST", format!("/api/developer/organizations/{organization}/invitations/{id}/cancel"), json!({}), &[]),
        ("POST", "/api/developer/team".to_owned(), contact, &[]),
        ("POST", format!("/api/developer/team/{id}/remove"), json!({}), &[]),
        ("POST", format!("/api/developer/team/invitations/{id}/cancel"), json!({}), &[]),
        ("POST", "/api/lab/bags/B-1/receive".to_owned(), json!({}), counters),
        ("POST", format!("/api/lab/visits/{id}/photos"), json!({}), counters),
        ("POST", format!("/api/lab/visits/{id}/return"), json!({}), counters),
        ("POST", "/api/lab/counts".to_owned(), count, counters),
        ("POST", "/api/centers".to_owned(), json!({ "code": "", "name": "" }), admins),
        ("PUT", format!("/api/centers/{id}"), json!({ "name": "X", "is_active": true, "place": {} }), admins),
        ("POST", "/api/people/invitations".to_owned(), invitation, admins),
        ("POST", format!("/api/people/invitations/{id}/cancel"), json!({}), admins),
        ("PUT", format!("/api/people/{id}"), change, admins),
        ("POST", format!("/api/people/{id}/recovery"), json!({}), admins),
        ("POST", "/api/points".to_owned(), point, admins),
        ("PUT", format!("/api/points/{id}"), place, admins),
        ("POST", "/api/points/import".to_owned(), json!({ "center_id": id, "rows": [raw], "save": true }), admins),
        ("POST", "/api/devices".to_owned(), json!({ "person_id": id, "name": "", "location_mode": "full" }), admins),
        ("PUT", format!("/api/devices/{id}"), json!({ "location_mode": "full" }), admins),
        ("POST", format!("/api/devices/{id}/revoke"), json!({}), admins),
        ("POST", "/api/labels".to_owned(), json!({ "count": 0 }), planners),
        ("POST", "/api/assignments".to_owned(), plan, planners),
        ("POST", format!("/api/assignments/{id}/cancel"), json!({}), planners),
        ("POST", "/api/board/moves".to_owned(), moves, planners),
        ("POST", "/api/board/copy".to_owned(), copy, planners),
        ("POST", format!("/api/board/changes/{id}/undo"), json!({}), planners),
        ("POST", "/api/absences".to_owned(), absence, planners),
        ("POST", format!("/api/absences/{id}/cancel"), json!({}), planners),
    ];
    for role in ["field", "lab", "supervisor"] {
        let email = format!("{role}@example.test");
        join(&pool, organization, &email, role).await;
        let mut client = Client::new(&pool).await;
        client.login(&email, PASSWORD).await.read::<Me>();
        for (method, path, body, allowed) in &routes {
            let reply = match *method {
                "PUT" => client.put(path, body.clone()).await,
                _ => client.post(path, body.clone()).await,
            };
            assert_eq!(reply.status == StatusCode::FORBIDDEN, !allowed.contains(&role), "{role} {method} {path}");
        }
    }
}
