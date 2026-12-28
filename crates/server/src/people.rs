//! Who works in the organization, with which role and in which centers. Admins only.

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

async fn list(State(app): State<App>, member: Member) -> Result<Json<People>> {
    member.require(&[Role::Admin])?;
    let mut tx = member.begin(&app).await?;
    let members: Vec<(Uuid, String, String, String, bool, Vec<Uuid>)> = sqlx::query_as(
        "select m.id, u.email, u.display_name, m.role::text, m.is_active,
                array(select center_id from membership_center mc where mc.membership_id = m.id)
         from membership m join app_user u on u.id = m.user_id
         where m.organization_id = $1
         order by m.is_active desc, u.display_name",
    )
    .bind(member.organization)
    .fetch_all(&mut *tx)
    .await?;
    let invitations: Vec<(Uuid, String, String, String)> = sqlx::query_as(
        "select id, email, display_name, role::text from access_link
         where kind = 'invitation' and used_at is null and cancelled_at is null and expires_at > now()
         order by created_at desc",
    )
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
    let email = text::email(&new.email).map_err(ApiError::Invalid)?;
    let display_name = text::name(&new.display_name).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    let center_ids = check_centers(&mut tx, new.role, &new.center_ids).await?;
    let already: bool = sqlx::query_scalar(
        "select exists (select 1 from membership m join app_user u on u.id = m.user_id
                        where m.organization_id = $1 and m.is_active and u.email = $2)",
    )
    .bind(member.organization)
    .bind(&email)
    .fetch_one(&mut *tx)
    .await?;
    if already {
        return Err(ApiError::Conflict("already_member"));
    }
    // Inviting again replaces the previous link.
    sqlx::query(
        "update access_link set cancelled_at = now()
         where kind = 'invitation' and email = $1 and used_at is null and cancelled_at is null",
    )
    .bind(&email)
    .execute(&mut *tx)
    .await?;
    let person = links::Person { email, display_name, role: new.role, center_ids, user: None };
    let token = links::create(&mut tx, &member, LinkKind::Invitation, person).await?;
    db::audit(&mut tx, Some(member.organization), member.user, "person_invited").await?;
    tx.commit().await?;
    Ok(Json(NewLink { token }))
}

async fn cancel(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<Json<()>> {
    member.require(&[Role::Admin])?;
    let mut tx = member.begin(&app).await?;
    let updated = sqlx::query(
        "update access_link set cancelled_at = now() where id = $1 and used_at is null and cancelled_at is null",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    db::audit(&mut tx, Some(member.organization), member.user, "invitation_cancelled").await?;
    tx.commit().await?;
    Ok(Json(()))
}

async fn change(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(change): Json<PersonChange>,
) -> Result<Json<()>> {
    member.require(&[Role::Admin])?;
    let mut tx = member.begin(&app).await?;
    // Changes to people of one organization happen one at a time, so an admin always remains.
    sqlx::query("select pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(member.organization.to_string())
        .execute(&mut *tx)
        .await?;
    let center_ids = check_centers(&mut tx, change.role, &change.center_ids).await;
    // A person who leaves keeps no centers and needs none.
    let center_ids = if change.is_active { center_ids? } else { Vec::new() };
    let updated = sqlx::query(
        "update membership set role = $2::member_role, is_active = $3 where id = $1 and organization_id = $4",
    )
    .bind(id)
    .bind(change.role.as_str())
    .bind(change.is_active)
    .bind(member.organization)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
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
    // Visits the person can no longer make become free to assign again.
    sqlx::query(
        "update assignment set cancelled_at = now()
         where membership_id = $1 and cancelled_at is null and due_on >= app_today()
           and not ($2 and center_id = any($3))",
    )
    .bind(id)
    .bind(change.is_active && change.role == Role::Field)
    .bind(&center_ids)
    .execute(&mut *tx)
    .await?;
    db::audit(&mut tx, Some(member.organization), member.user, "person_changed").await?;
    tx.commit().await?;
    Ok(Json(()))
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
    let (user, email, display_name, r): (Uuid, String, String, String) = sqlx::query_as(
        "select u.id, u.email, u.display_name, m.role::text
         from membership m join app_user u on u.id = m.user_id
         where m.id = $1 and m.organization_id = $2 and m.is_active",
    )
    .bind(id)
    .bind(member.organization)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    if links::belongs_elsewhere(&mut tx, user, member.organization).await? {
        return Err(ApiError::Conflict("belongs_elsewhere"));
    }
    db::identify(&mut tx, member.user, Some(member.organization)).await?;
    let person = links::Person { email, display_name, role: role(&r)?, center_ids: Vec::new(), user: Some(user) };
    let token = links::create(&mut tx, &member, LinkKind::Recovery, person).await?;
    db::audit(&mut tx, Some(member.organization), member.user, "recovery_link_created").await?;
    tx.commit().await?;
    Ok(Json(NewLink { token }))
}
