//! Who works in the organization, with which role and in which centers. Only admins change it.

use aedes_domain::{
    access::Role,
    people::{Invitation, LinkKind, NewInvitation, NewLink, People, Person, PersonChange},
    text,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post, put},
};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    db,
    error::{ApiError, Result},
    links,
};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/people", get(list))
        .route("/people/{id}", put(change))
        .route("/people/{id}/recovery", post(recover))
        .route("/people/invitations", post(invite))
        .route("/people/invitations/{id}/cancel", post(cancel))
}

fn role(value: &str) -> Result<Role> {
    Role::parse(value).ok_or(ApiError::Internal("unknown role"))
}

/// Supervisors see the people of their centers, without invitations.
async fn list(State(app): State<App>, member: Member) -> Result<Json<People>> {
    member.require(&[Role::Supervisor, Role::Admin])?;
    let is_admin = member.role.covers_every_center();
    let mut tx = member.begin(&app).await?;
    let members: Vec<(Uuid, String, String, String, bool, Vec<Uuid>)> = sqlx::query_as(
        "select m.id, u.email, u.display_name, m.role::text, m.is_active,
                array(select center_id from membership_center mc where mc.membership_id = m.id)
         from membership m join app_user u on u.id = m.user_id
         where m.organization_id = $1
           and ($2 or exists (select 1 from membership_center theirs join membership_center mine using (center_id)
                              where theirs.membership_id = m.id and mine.membership_id = $3))
         order by m.is_active desc, u.display_name",
    )
    .bind(member.organization)
    .bind(is_admin)
    .bind(member.membership)
    .fetch_all(&mut *tx)
    .await?;
    let invitations: Vec<(Uuid, String, String, String)> = sqlx::query_as(
        "select id, email, display_name, role::text from access_link
         where $1 and kind = 'invitation' and used_at is null and cancelled_at is null and expires_at > now()
         order by created_at desc",
    )
    .bind(is_admin)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(People {
        members: members
            .into_iter()
            .map(|(id, email, display_name, r, is_active, center_ids)| {
                Ok(Person { id, email, display_name, role: role(&r)?, is_active, center_ids })
            })
            .collect::<Result<_>>()?,
        invitations: invitations
            .into_iter()
            .map(|(id, email, display_name, r)| Ok(Invitation { id, email, display_name, role: role(&r)? }))
            .collect::<Result<_>>()?,
    }))
}

/// Everyone but admins needs a center, or would see an empty application.
async fn check_centers(conn: &mut PgConnection, role: Role, centers: &[Uuid]) -> Result<Vec<Uuid>> {
    if role.covers_every_center() {
        return Ok(Vec::new());
    }
    let mut centers = centers.to_vec();
    centers.sort_unstable();
    centers.dedup();
    let known: i64 =
        sqlx::query_scalar("select count(*) from center where id = any($1)").bind(&centers).fetch_one(conn).await?;
    if usize::try_from(known) != Ok(centers.len()) {
        return Err(ApiError::Invalid("unknown_center"));
    }
    if centers.is_empty() { Err(ApiError::Invalid("center_required")) } else { Ok(centers) }
}

async fn invite(State(app): State<App>, member: Member, Json(new): Json<NewInvitation>) -> Result<Json<NewLink>> {
    member.require(&[Role::Admin])?;
    let mut tx = member.begin(&app).await?;
    let token = invite_to(&mut tx, member.organization, member.user, new).await?;
    tx.commit().await?;
    Ok(Json(NewLink { token }))
}

pub async fn invite_to(conn: &mut PgConnection, organization: Uuid, by: Uuid, new: NewInvitation) -> Result<String> {
    let email = text::email(&new.email).map_err(ApiError::Invalid)?;
    let display_name = text::name(&new.display_name).map_err(ApiError::Invalid)?;
    db::lock_people(conn, organization).await?;
    let center_ids = check_centers(conn, new.role, &new.center_ids).await?;
    let already: bool = sqlx::query_scalar(
        "select exists (select 1 from membership m join app_user u on u.id = m.user_id
                        where m.organization_id = $1 and m.is_active and u.email = $2)",
    )
    .bind(organization)
    .bind(&email)
    .fetch_one(&mut *conn)
    .await?;
    if already {
        return Err(ApiError::Conflict("already_member"));
    }
    // Inviting again replaces the previous link.
    cancel_links(conn, LinkKind::Invitation, &email).await?;
    db::audit_person(conn, organization, by, "person_invited", &email).await?;
    let person = links::Person { email, display_name, role: new.role, center_ids, user: None };
    links::create(conn, organization, by, person).await
}

async fn cancel(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<Json<()>> {
    member.require(&[Role::Admin])?;
    let mut tx = member.begin(&app).await?;
    cancel_invitation(&mut tx, member.organization, member.user, id).await?;
    tx.commit().await?;
    Ok(Json(()))
}

pub async fn cancel_invitation(conn: &mut PgConnection, organization: Uuid, by: Uuid, id: Uuid) -> Result<()> {
    let updated = sqlx::query(
        "update access_link set cancelled_at = now() where id = $1 and used_at is null and cancelled_at is null",
    )
    .bind(id)
    .execute(&mut *conn)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    db::audit(conn, Some(organization), by, "invitation_cancelled").await?;
    Ok(())
}

async fn change(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(change): Json<PersonChange>,
) -> Result<Json<()>> {
    member.require(&[Role::Admin])?;
    let mut tx = member.begin(&app).await?;
    // One at a time, so an admin always remains.
    db::lock_people(&mut tx, member.organization).await?;
    let center_ids = check_centers(&mut tx, change.role, &change.center_ids).await;
    // A person who leaves keeps no centers and needs none.
    let center_ids = if change.is_active { center_ids? } else { Vec::new() };
    let person: Option<(Uuid, String)> = sqlx::query_as(
        "update membership m set role = $2::member_role, is_active = $3 from app_user u
         where m.id = $1 and m.organization_id = $4 and u.id = m.user_id returning u.id, u.email",
    )
    .bind(id)
    .bind(change.role.as_str())
    .bind(change.is_active)
    .bind(member.organization)
    .fetch_optional(&mut *tx)
    .await?;
    let (user, email) = person.ok_or(ApiError::NotFound)?;
    let admins: i64 = sqlx::query_scalar(
        "select count(*) from membership where organization_id = $1 and role = 'admin' and is_active",
    )
    .bind(member.organization)
    .fetch_one(&mut *tx)
    .await?;
    if admins == 0 {
        return Err(ApiError::Conflict("last_admin"));
    }
    replace_centers(&mut tx, member.organization, id, &center_ids).await?;
    // Visits and releases the person can no longer make become free to assign again.
    for statement in [
        "update assignment set cancelled_at = now()
         where membership_id = $1 and cancelled_at is null and due_on >= app_today(center_id)
           and not ($2 and center_id = any($3))",
        "update release_plan set cancelled_at = now()
         where membership_id = $1 and cancelled_at is null and due_on >= app_today(center_id)
           and not ($2 and center_id = any($3))",
    ] {
        sqlx::query(statement)
            .bind(id)
            .bind(change.is_active && change.role == Role::Field)
            .bind(&center_ids)
            .execute(&mut *tx)
            .await?;
    }
    // This decision replaces older ones: links for the person, and those they made as an admin.
    cancel_links(&mut tx, LinkKind::Invitation, &email).await?;
    if !change.is_active {
        cancel_links(&mut tx, LinkKind::Recovery, &email).await?;
    }
    if !change.is_active || change.role != Role::Admin {
        sqlx::query(
            "update access_link set cancelled_at = now()
             where created_by = $1 and used_at is null and cancelled_at is null",
        )
        .bind(user)
        .execute(&mut *tx)
        .await?;
    }
    db::audit_person(&mut tx, member.organization, member.user, "person_changed", &email).await?;
    tx.commit().await?;
    Ok(Json(()))
}

async fn cancel_links(conn: &mut PgConnection, kind: LinkKind, email: &str) -> Result<()> {
    sqlx::query(
        "update access_link set cancelled_at = now()
         where (user_id is not null) = $1 and email = $2 and used_at is null and cancelled_at is null",
    )
    .bind(kind == LinkKind::Recovery)
    .bind(email)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn replace_centers(
    conn: &mut PgConnection,
    organization: Uuid,
    membership: Uuid,
    center_ids: &[Uuid],
) -> Result<()> {
    sqlx::query("delete from membership_center where membership_id = $1").bind(membership).execute(&mut *conn).await?;
    sqlx::query(
        "insert into membership_center (organization_id, membership_id, center_id) select $1, $2, unnest($3::uuid[])",
    )
    .bind(organization)
    .bind(membership)
    .bind(center_ids)
    .execute(conn)
    .await?;
    Ok(())
}

/// A link that lets the person choose a new password and second factor.
async fn recover(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<Json<NewLink>> {
    member.require(&[Role::Admin])?;
    let mut tx = member.begin(&app).await?;
    let token = recover_in(&mut tx, member.organization, member.user, id).await?;
    tx.commit().await?;
    Ok(Json(NewLink { token }))
}

pub async fn recover_in(conn: &mut PgConnection, organization: Uuid, by: Uuid, id: Uuid) -> Result<String> {
    db::lock_people(conn, organization).await?;
    let (user, email, display_name, r): (Uuid, String, String, String) = sqlx::query_as(
        "select u.id, u.email, u.display_name, m.role::text
         from membership m join app_user u on u.id = m.user_id
         where m.id = $1 and m.organization_id = $2 and m.is_active",
    )
    .bind(id)
    .bind(organization)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(ApiError::NotFound)?;
    links::check_recoverable(conn, user, organization).await?;
    db::identify(conn, by, Some(organization)).await?;
    // Only the newest link works.
    cancel_links(conn, LinkKind::Recovery, &email).await?;
    db::audit_person(conn, organization, by, "recovery_link_created", &email).await?;
    let person = links::Person { email, display_name, role: role(&r)?, center_ids: Vec::new(), user: Some(user) };
    links::create(conn, organization, by, person).await
}
