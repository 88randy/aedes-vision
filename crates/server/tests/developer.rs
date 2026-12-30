//! The development team: who belongs to it, what it can do and what it never sees.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::{Center, Me, Role, SecondFactor},
    app::{AppUpdate, AppVersion},
    developer::{Client as Organization, ClientDetail, CreatedClient, Joining, Team},
    people::{LinkDetails, LinkKind, NewLink, People},
    region::{Progress, Region},
};
use aedes_server::admin;
use axum::http::StatusCode;
use common::{Client, PASSWORD, admin, connect, developer, field_person, protect};
use serde_json::{Value, json};
use sqlx::PgPool;

const ORGANIZATIONS: &str = "/api/developer/organizations";
const TEAM: &str = "/api/developer/team";

fn contact(email: &str) -> Value {
    json!({ "email": email, "display_name": "Ana" })
}

fn new(name: &str, email: &str) -> Value {
    let region = Region { country: "CO".into(), currency: "COP".into(), ..Region::default() };
    json!({ "organization": { "name": name, "region": region }, "admin": contact(email) })
}

fn with_password(token: &str) -> Value {
    json!({ "token": token, "password": PASSWORD })
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_developer_creates_an_organization_for_someone_else(pool: PgPool) {
    let mut dev = developer(&pool, "dev@taller.test").await;
    let me: Me = dev.get("/api/me").await.read();
    assert!(me.is_developer && me.organizations.is_empty());

    let created: CreatedClient = dev.post(ORGANIZATIONS, new(" Norte ", "Ana@Norte.test")).await.read();
    let detail: ClientDetail = dev.get(&format!("{ORGANIZATIONS}/{}", created.id)).await.read();
    assert_eq!((&*detail.client.name, detail.client.admins, detail.client.people), ("Norte", 0, 0));
    assert_eq!(detail.invitations[0].email, "ana@norte.test");
    // Creating it gives no way in.
    assert!(dev.get("/api/me").await.read::<Me>().organizations.is_empty());
    dev.post("/api/me/organization", json!({ "organization_id": created.id }))
        .await
        .fails(StatusCode::FORBIDDEN, "forbidden");
    dev.get("/api/centers").await.fails(StatusCode::FORBIDDEN, "no_organization");

    let mut ana = Client::new(&pool).await;
    let me: Me = ana.post("/api/links/accept", with_password(&created.link.token)).await.read();
    assert_eq!(me.second_factor, SecondFactor::Enroll);
    let me = protect(&mut ana).await;
    assert_eq!((me.organizations[0].role, &*me.organizations[0].region.country), (Role::Admin, "CO"));
    assert!(!me.is_developer);
    assert_eq!(ana.get("/api/organization/progress").await.read::<Progress>(), Progress::default());
    let detail: ClientDetail = dev.get(&format!("{ORGANIZATIONS}/{}", created.id)).await.read();
    assert_eq!((detail.client.admins, detail.admin_list[0].email.as_str()), (1, "ana@norte.test"));
    assert!(detail.invitations.is_empty());

    for (field, value, code) in [
        ("organization", json!({ "name": "", "region": Region::default() }), "invalid_name"),
        ("admin", contact("nada"), "invalid_email"),
    ] {
        let mut wrong = new("Oeste", "x@oeste.test");
        wrong[field] = value;
        dev.post(ORGANIZATIONS, wrong).await.fails(StatusCode::UNPROCESSABLE_ENTITY, code);
    }
    let mut wrong = new("Oeste", "x@oeste.test");
    wrong["organization"]["region"]["time_zone"] = json!("America/Narnia");
    dev.post(ORGANIZATIONS, wrong).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_time_zone");
    assert_eq!(dev.get(ORGANIZATIONS).await.read::<Vec<Organization>>().len(), 1, "nothing is left of the wrong ones");
}

#[sqlx::test(migrations = "../../migrations")]
async fn nobody_else_reaches_the_panel(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "Norte", "jefa@norte.test").await;
    for path in [ORGANIZATIONS, TEAM, &format!("{ORGANIZATIONS}/{organization}")] {
        boss.get(path).await.fails(StatusCode::FORBIDDEN, "forbidden");
    }
    boss.post(ORGANIZATIONS, new("Sur", "x@sur.test")).await.fails(StatusCode::FORBIDDEN, "forbidden");
    // The team needs the second factor, even without belonging to an organization.
    admin::create_developer(&pool, "dev@taller.test", "Dev", PASSWORD).await.unwrap();
    let mut dev = Client::new(&pool).await;
    let me: Me = dev.login("dev@taller.test", PASSWORD).await.read();
    assert_eq!((me.second_factor, me.is_developer), (SecondFactor::Enroll, false));
    dev.get(ORGANIZATIONS).await.fails(StatusCode::FORBIDDEN, "second_factor_required");
}

#[sqlx::test(migrations = "../../migrations")]
async fn admins_get_help_when_nobody_can_enter(pool: PgPool) {
    let mut dev = developer(&pool, "dev@taller.test").await;
    let (_, id) = admin(&pool, "Norte", "jefa@norte.test").await;
    let path = format!("{ORGANIZATIONS}/{id}");
    let person = dev.get(&path).await.read::<ClientDetail>().admin_list[0].id;
    let link: NewLink = dev.post(&format!("{path}/admins/{person}/recovery"), json!({})).await.read();
    let details: LinkDetails =
        Client::new(&pool).await.post("/api/links/inspect", json!({ "token": link.token })).await.read();
    assert_eq!(details.kind, LinkKind::Recovery);
    let mut boss = Client::new(&pool).await;
    boss.post("/api/links/accept", with_password(&link.token)).await.read::<Me>();
    protect(&mut boss).await;

    let second: NewLink = dev.post(&format!("{path}/admins"), contact("eva@norte.test")).await.read();
    let waiting = dev.get(&path).await.read::<ClientDetail>().invitations[0].id;
    assert_eq!(boss.get("/api/people").await.read::<People>().invitations.len(), 1, "the organization sees it");
    dev.post(&format!("{path}/invitations/{waiting}/cancel"), json!({})).await.read::<()>();
    boss.post("/api/links/inspect", json!({ "token": second.token }))
        .await
        .fails(StatusCode::NOT_FOUND, "invalid_link");

    // Only admins: the rest ask theirs.
    let center = boss.post("/api/centers", json!({ "code": "N1", "name": "N" })).await.read::<Center>().id;
    let leo = field_person(&pool, &mut boss, "norte", center).await;
    dev.post(&format!("{path}/admins/{leo}/recovery"), json!({})).await.fails(StatusCode::NOT_FOUND, "not_found");
    let nowhere = format!("{ORGANIZATIONS}/{leo}");
    dev.get(&nowhere).await.fails(StatusCode::NOT_FOUND, "not_found");
    dev.post(&format!("{nowhere}/admins"), contact("x@x.test")).await.fails(StatusCode::NOT_FOUND, "not_found");

    let done: Vec<String> = sqlx::query_scalar(
        "select action from audit_event where organization_id = $1 and actor_id <> all (select user_id from membership)
         order by created_at",
    )
    .bind(id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(done, ["recovery_link_created", "person_invited", "invitation_cancelled"]);
}

/// Or the admin of an organization could take the account, and with it every other organization.
#[sqlx::test(migrations = "../../migrations")]
async fn an_organization_cannot_take_the_account_of_a_developer(pool: PgPool) {
    let (mut boss, id) = admin(&pool, "Norte", "jefa@norte.test").await;
    let token = boss
        .post(
            "/api/people/invitations",
            json!({ "email": "eva@norte.test", "display_name": "Eva", "role": "admin", "center_ids": [] }),
        )
        .await
        .read::<NewLink>()
        .token;
    let mut eva = Client::new(&pool).await;
    eva.post("/api/links/accept", with_password(&token)).await.read::<Me>();
    let people: People = boss.get("/api/people").await.read();
    let person = people.members.iter().find(|p| p.email == "eva@norte.test").unwrap().id;
    let path = format!("/api/people/{person}/recovery");
    let older: NewLink = boss.post(&path, json!({})).await.read();

    admin::set_developer(&pool, "Eva@Norte.test", true).await.unwrap();
    let written = "select count(*) from audit_event where action = 'developer_allowed_by_operator'";
    assert_eq!(sqlx::query_scalar::<_, i64>(written).fetch_one(&pool).await.unwrap(), 1);
    boss.post(&path, json!({})).await.fails(StatusCode::CONFLICT, "developer_account");
    boss.post("/api/links/accept", with_password(&older.token)).await.fails(StatusCode::CONFLICT, "developer_account");
    let mut dev = developer(&pool, "dev@taller.test").await;
    dev.post(&format!("{ORGANIZATIONS}/{id}/admins/{person}/recovery"), json!({}))
        .await
        .fails(StatusCode::CONFLICT, "developer_account");
    assert!(admin::set_developer(&pool, "nadie@norte.test", true).await.is_err());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_suspended_organization_waits_and_loses_nothing(pool: PgPool) {
    let mut dev = developer(&pool, "dev@taller.test").await;
    let (mut boss, id) = admin(&pool, "norte", "jefa@norte.test").await;
    let (mut other, _) = admin(&pool, "sur", "jefe@sur.test").await;
    let center = boss.post("/api/centers", json!({ "code": "N1", "name": "N" })).await.read::<Center>().id;
    let leo = field_person(&pool, &mut boss, "norte", center).await;
    let (mut phone, _) = connect(&pool, &mut boss, leo, "full").await;
    let body = json!({ "email": "eva@norte.test", "display_name": "Eva", "role": "admin", "center_ids": [] });
    let invited: NewLink = boss.post("/api/people/invitations", body).await.read();

    for _ in 0..2 {
        dev.post(&format!("{ORGANIZATIONS}/{id}/suspend"), json!({})).await.read::<()>();
    }
    let organizations: Vec<Organization> = dev.get(ORGANIZATIONS).await.read();
    assert_eq!(organizations.iter().filter(|o| o.suspended_at.is_some()).map(|o| o.id).collect::<Vec<_>>(), [id]);
    assert_eq!(organizations[0].phones, 1);
    boss.get("/api/centers").await.fails(StatusCode::FORBIDDEN, "no_organization");
    let me: Me = boss.get("/api/me").await.read();
    assert!(me.organizations.is_empty() && me.active_organization.is_none());
    assert_eq!(me.suspended_organizations, ["norte"]);
    boss.post("/api/me/organization", json!({ "organization_id": id })).await.fails(StatusCode::FORBIDDEN, "forbidden");
    // Not "unauthenticated", which would make the phone forget who it belongs to.
    phone.get("/api/field/snapshot").await.fails(StatusCode::CONFLICT, "organization_suspended");
    Client::new(&pool)
        .await
        .post("/api/links/inspect", json!({ "token": invited.token }))
        .await
        .fails(StatusCode::NOT_FOUND, "invalid_link");
    other.get("/api/centers").await.read::<Vec<Center>>();

    dev.post(&format!("{ORGANIZATIONS}/{id}/resume"), json!({})).await.read::<()>();
    assert_eq!(boss.get("/api/centers").await.read::<Vec<Center>>().len(), 1);
    assert_eq!(phone.get("/api/field/snapshot").await.status, StatusCode::OK);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_team_grows_and_shrinks(pool: PgPool) {
    let mut dev = developer(&pool, "dev@taller.test").await;
    let (mut boss, _) = admin(&pool, "Norte", "jefa@norte.test").await;

    let token = dev.post(TEAM, contact("Luz@Taller.test")).await.read::<Joining>().link.unwrap().token;
    let mut luz = Client::new(&pool).await;
    let details: LinkDetails = luz.post("/api/links/inspect", json!({ "token": token })).await.read();
    assert_eq!((details.kind, details.has_account, &*details.email), (LinkKind::Developer, false, "luz@taller.test"));
    luz.post("/api/links/accept", json!({ "token": token, "password": "corta" }))
        .await
        .fails(StatusCode::UNPROCESSABLE_ENTITY, "weak_password");
    let me: Me = luz.post("/api/links/accept", with_password(&token)).await.read();
    assert_eq!(me.second_factor, SecondFactor::Enroll);
    assert!(protect(&mut luz).await.is_developer);
    luz.post("/api/links/accept", with_password(&token)).await.fails(StatusCode::NOT_FOUND, "invalid_link");

    // Someone with an account joins at once, and keeps their organization.
    assert!(dev.post(TEAM, contact("jefa@norte.test")).await.read::<Joining>().link.is_none());
    let me: Me = boss.get("/api/me").await.read();
    assert!(me.is_developer && me.organizations.len() == 1);
    dev.post(TEAM, contact("jefa@norte.test")).await.fails(StatusCode::CONFLICT, "already_developer");

    let first = dev.post(TEAM, contact("leo@taller.test")).await.read::<Joining>().link.unwrap().token;
    let from_luz = luz.post(TEAM, contact("mar@taller.test")).await.read::<Joining>().link.unwrap().token;
    let team: Team = dev.get(TEAM).await.read();
    assert_eq!((team.people.len(), team.invitations.len()), (3, 2));
    let id = |email: &str| team.people.iter().chain(&team.invitations).find(|p| p.email == email).unwrap().id;
    dev.post(&format!("{TEAM}/invitations/{}/cancel", id("leo@taller.test")), json!({})).await.read::<()>();
    dev.post("/api/links/inspect", json!({ "token": first })).await.fails(StatusCode::NOT_FOUND, "invalid_link");

    dev.post(&format!("{TEAM}/{}/remove", id("dev@taller.test")), json!({}))
        .await
        .fails(StatusCode::CONFLICT, "last_developer");
    let remove_luz = format!("{TEAM}/{}/remove", id("luz@taller.test"));
    dev.post(&remove_luz, json!({})).await.read::<()>();
    dev.post(&remove_luz, json!({})).await.fails(StatusCode::NOT_FOUND, "not_found");
    luz.get(TEAM).await.fails(StatusCode::FORBIDDEN, "forbidden");
    dev.post("/api/links/inspect", json!({ "token": from_luz })).await.fails(StatusCode::NOT_FOUND, "invalid_link");
}

/// Whoever creates the account first, the link never gives the team to another person.
#[sqlx::test(migrations = "../../migrations")]
async fn an_invitation_to_the_team_is_for_one_account(pool: PgPool) {
    let mut dev = developer(&pool, "dev@taller.test").await;
    let token = dev.post(TEAM, contact("luz@norte.test")).await.read::<Joining>().link.unwrap().token;
    let (mut other, _) = admin(&pool, "Sur", "jefe@sur.test").await;
    let (mut luz, _) = admin(&pool, "Norte", "luz@norte.test").await;
    let accept = json!({ "token": token });
    other.post("/api/links/accept", accept.clone()).await.fails(StatusCode::FORBIDDEN, "other_account");
    Client::new(&pool)
        .await
        .post("/api/links/accept", with_password(&token))
        .await
        .fails(StatusCode::UNAUTHORIZED, "unauthenticated");
    let me: Me = luz.post("/api/links/accept", accept).await.read();
    assert!(me.is_developer && me.organizations.len() == 1);
}

/// Everywhere else the tests own the database as a superuser, who skips every policy. A managed database does not
/// give that, and there the functions that run as the owner obey the policies.
#[sqlx::test(migrations = "../../migrations")]
async fn it_works_when_the_owner_is_not_a_superuser(pool: PgPool) {
    sqlx::raw_sql(
        "do $$
         declare c record; plain text := current_database() || '_owner';
         begin
             execute format('create role %I nologin', plain);
             execute format('grant usage, create on schema public to %I', plain);
             for c in select oid::regclass as name from pg_class
                      where relnamespace = 'public'::regnamespace and relkind = 'r' loop
                 execute format('alter table %s owner to %I', c.name, plain);
             end loop;
             for c in select p.oid::regprocedure as name from pg_proc p
                      where p.pronamespace = 'public'::regnamespace
                        and not exists (select 1 from pg_depend d where d.objid = p.oid and d.deptype = 'e') loop
                 execute format('alter function %s owner to %I', c.name, plain);
             end loop;
         end $$",
    )
    .execute(&pool)
    .await
    .unwrap();

    let mut dev = developer(&pool, "dev@taller.test").await;
    let created: CreatedClient = dev.post(ORGANIZATIONS, new("Norte", "ana@norte.test")).await.read();
    let mut ana = Client::new(&pool).await;
    ana.post("/api/links/accept", with_password(&created.link.token)).await.read::<Me>();
    protect(&mut ana).await;
    let center = ana.post("/api/centers", json!({ "code": "N1", "name": "N" })).await.read::<Center>().id;
    let leo = field_person(&pool, &mut ana, "norte", center).await;
    let (mut phone, _) = connect(&pool, &mut ana, leo, "full").await;
    let path = format!("{ORGANIZATIONS}/{}", created.id);
    let detail: ClientDetail = dev.get(&path).await.read();
    assert_eq!((detail.client.admins, detail.client.people, detail.client.phones), (1, 2, 1));
    dev.post(&format!("{path}/suspend"), json!({})).await.read::<()>();
    phone.get("/api/field/snapshot").await.fails(StatusCode::CONFLICT, "organization_suspended");
    dev.post(&format!("{path}/resume"), json!({})).await.read::<()>();
    assert_eq!(phone.get("/api/field/snapshot").await.status, StatusCode::OK);

    let version: uuid::Uuid = dev.upload("/api/developer/apps", include_bytes!("apk/v1.apk")).await.read();
    dev.post(&format!("/api/developer/apps/{version}/send"), json!({ "to": "client", "id": created.id }))
        .await
        .read::<()>();
    let next = json!({ "name": "0.1.0", "code": 1, "problem": null });
    assert_eq!(phone.post("/api/field/app", next).await.read::<AppUpdate>().id, version);
    assert_eq!(dev.get("/api/developer/apps").await.read::<Vec<AppVersion>>()[0].sent, 1);

    let token = dev.post(TEAM, contact("luz@taller.test")).await.read::<Joining>().link.unwrap().token;
    let mut luz = Client::new(&pool).await;
    luz.post("/api/links/accept", with_password(&token)).await.read::<Me>();
    assert!(protect(&mut luz).await.is_developer);
    assert_eq!(luz.get(TEAM).await.read::<Team>().people.len(), 2);

    let owner = "select format('drop owned by %I cascade; drop role %I', o, o)
                 from (select current_database() || '_owner' as o)";
    let drop: String = sqlx::query_scalar(owner).fetch_one(&pool).await.unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(drop)).execute(&pool).await.unwrap();
}
