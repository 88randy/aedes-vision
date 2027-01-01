#![allow(clippy::unwrap_used)]
//! The example data has to be work that the application itself could have saved.

mod common;

use std::sync::Arc;

use aedes_server::{admin, demo, photos::Photos};
use common::PASSWORD;
use object_store::{ObjectStoreExt, memory::InMemory, path::Path};
use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test(migrations = "../../migrations")]
async fn the_example_fills_one_organization_once(pool: PgPool) {
    let mine = admin::create_admin(&pool, "Norte", "ana@example.test", "Ana", PASSWORD).await.unwrap();
    let other = admin::create_admin(&pool, "Sur", "eva@example.test", "Eva", PASSWORD).await.unwrap();
    let store = Arc::new(InMemory::new());
    let photos = Photos::new(store.clone(), Path::default());
    demo::create(&pool, &photos, "ana@example.test", PASSWORD).await.unwrap();

    let count = async |query: &'static str| sqlx::query_scalar::<_, i64>(query).fetch_one(&pool).await.unwrap();
    assert!(count("select count(*) from visit").await > 500);
    assert!(count("select count(*) from egg_count where eggs > 0").await > 300);
    assert_eq!(count("select count(*) from visit where happened_at > now()").await, 0);
    assert_eq!(count("select count(*) from stock_movement where happened_at > now()").await, 0);
    assert_eq!(
        count("select count(*) from stock_now where quantity < 0").await,
        0,
        "nobody gave what they did not have"
    );
    // The dengue screen has a treated zone, a control and the municipality around them.
    assert!(count("select count(*) from dengue_week where area_id is not null").await > 50);
    assert!(count("select count(*) from dengue_week where municipality is not null").await >= 30);
    assert_eq!(count("select count(*) from area where is_control and releases_start_on is not null").await, 0);
    assert!(count("select count(*) from area where releases_start_on is not null").await > 0);
    assert!(count("select count(*) from area where is_control").await > 0, "every center has a control zone");
    assert_eq!(
        count("select count(distinct center_id) from area where is_control").await,
        count("select count(*) from center").await,
        "every center has a control zone"
    );
    // Coverage: ground drawn, plans that were kept and missed, and people with the source they came from.
    assert_eq!(
        count("select count(*) from area where residents is not null and people_source is null").await,
        0,
        "a figure of people always says where it comes from"
    );
    assert!(count("select count(*) from area where households is not null").await > 0);
    assert!(count("select count(*) from release_plan where cancelled_at is null").await > 0);
    assert!(count("select count(*) from release where skipped is not null").await > 0, "some rounds were skipped");
    assert_eq!(count("select count(*) from area_version where area_m2 <= 0").await, 0);
    let empty = "select count(*) from capsule_lot l
                 where l.quantity < (select coalesce(sum(r.quantity), 0) from release r where r.lot_id = l.id)";
    assert_eq!(count(empty).await, 0, "no lot released more capsules than it had");
    let strangers: i64 = sqlx::query_scalar("select count(*) from center where organization_id = $1")
        .bind(other)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(strangers, 0);

    // Every photo can be opened, and every egg is inside.
    let kept: Vec<Uuid> = sqlx::query_scalar("select id from photo").fetch_all(&pool).await.unwrap();
    for id in kept {
        store.head(&Path::from(format!("{mine}/{id}.jpg"))).await.unwrap();
    }
    let outside =
        "select count(*) from egg_count c join photo p on p.id = c.photo_id, unnest(c.mark_x, c.mark_y) m (x, y)
                   where x >= p.width or y >= p.height";
    assert_eq!(count(outside).await, 0);

    // The next bag of the organization does not repeat a code.
    let repeated = "select count(*) from visit v join organization o using (organization_id)
                    where v.bag_code >= 'B-' || lpad(o.next_bag::text, 6, '0')";
    assert_eq!(count(repeated).await, 0);

    assert!(demo::create(&pool, &photos, "ana@example.test", PASSWORD).await.is_err(), "only once");
    assert!(demo::create(&pool, &photos, "nobody@example.test", PASSWORD).await.is_err());
}
