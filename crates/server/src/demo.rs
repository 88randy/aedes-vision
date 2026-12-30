//! Invented work for an organization, so that someone can try every screen.

use aedes_domain::deeds::Deed;
use std::io::Cursor;

use image::{DynamicImage, Rgb, RgbImage, codecs::jpeg::JpegEncoder};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    admin::new_password,
    db,
    error::{ApiError, Result},
    photos::Photos,
};

const PAPER: Rgb<u8> = Rgb([214, 196, 160]);
const TABLE: Rgb<u8> = Rgb([92, 98, 104]);
const EGG: Rgb<u8> = Rgb([38, 28, 24]);

/// The photo, and the places of its eggs if someone counted them.
type Picture = (Uuid, Option<Vec<i32>>, Option<Vec<i32>>);

/// Fills the organization of this admin. The people it adds enter with this password.
pub async fn create(pool: &PgPool, photos: &Photos, admin: &str, password: &str) -> Result<()> {
    let hash = new_password(password).await?;
    let mut tx = pool.begin().await?;
    let user: Option<Uuid> = sqlx::query_scalar("select id from app_user where email = lower(trim($1))")
        .bind(admin)
        .fetch_optional(&mut *tx)
        .await?;
    let user = user.ok_or(ApiError::Internal("there is no account with that email"))?;
    db::identify(&mut tx, user, None).await?;
    let found: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "select id, organization_id from membership where user_id = $1 and role = 'admin' and is_active",
    )
    .bind(user)
    .fetch_all(&mut *tx)
    .await?;
    let [(member, organization)] = found[..] else {
        return Err(ApiError::Internal("that account has to be the admin of one organization"));
    };
    db::identify(&mut tx, user, Some(organization)).await?;
    let is_taken: bool =
        sqlx::query_scalar("select exists (select 1 from app_user where email = 'carla@example.test')")
            .fetch_one(&mut *tx)
            .await?;
    if is_taken {
        return Err(ApiError::Internal("the example data is already there"));
    }
    sqlx::query("select set_config('demo.admin', $1, true), set_config('demo.password_hash', $2, true)")
        .bind(member.to_string())
        .bind(hash)
        .execute(&mut *tx)
        .await?;
    sqlx::raw_sql(include_str!("demo.sql")).execute(&mut *tx).await?;
    let pictures: Vec<Picture> = sqlx::query_as(
        "select p.id, c.mark_x, c.mark_y
         from photo p join demo_visit v on v.id = p.visit_id left join egg_count c on c.photo_id = p.id",
    )
    .fetch_all(&mut *tx)
    .await?;
    let blank = blank();
    for (id, x, y) in pictures {
        // The ones that nobody counted have eggs too.
        let eggs = match x.zip(y) {
            Some((x, y)) => x.into_iter().zip(y).collect(),
            None => (0..37).map(|i| (70 + i * 257 % 660, 70 + i * 131 % 180)).collect(),
        };
        photos.put(organization, id, paddle(blank.clone(), eggs)?).await?;
    }
    db::audit(&mut tx, organization, user, Deed::ExampleDataCreated, None).await?;
    tx.commit().await?;
    Ok(())
}

/// A strip of paper on a table. The size is also in demo.sql.
fn blank() -> RgbImage {
    RgbImage::from_fn(800, 320, |x, y| {
        let is_paper = (40..760).contains(&x) && (40..280).contains(&y);
        let Rgb(color) = if is_paper { PAPER } else { TABLE };
        // The grain of the paper.
        let grain = (x.wrapping_mul(7919) ^ y.wrapping_mul(104_729)).wrapping_mul(2_654_435_761) >> 28;
        Rgb(color.map(|c| c.saturating_sub(u8::try_from(grain).unwrap_or_default())))
    })
}

/// The same strip with an egg at each place.
fn paddle(mut picture: RgbImage, eggs: Vec<(i32, i32)>) -> Result<Vec<u8>> {
    for (x, y) in eggs {
        for dy in -2..=2_i32 {
            for dx in -5..=5_i32 {
                let is_inside = dx * dx * 4 + dy * dy * 25 <= 100;
                let (Ok(px), Ok(py)) = (u32::try_from(x + dx), u32::try_from(y + dy)) else { continue };
                if is_inside && let Some(pixel) = picture.get_pixel_mut_checked(px, py) {
                    *pixel = EGG;
                }
            }
        }
    }
    let mut jpeg = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(picture)
        .write_with_encoder(JpegEncoder::new_with_quality(&mut jpeg, 75))
        .map_err(|_| ApiError::Internal("the picture could not be drawn"))?;
    Ok(jpeg.into_inner())
}
