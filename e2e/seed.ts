import type { SQL } from "bun";

type Visit = {
  bag?: string;
  hasEggs?: boolean;
  /** Counted already. */
  eggs?: number;
  /** SQL interval. */
  ago?: string;
  /** Degrees between the visit and its point. */
  away?: number;
};

/** Visits as a phone would have sent them, one for each point of a new center. */
export async function collect(db: SQL, organization: string, visits: Visit[]) {
  const id = () => crypto.randomUUID();
  const [center, device, workday] = [id(), id(), id()];
  const [person] =
    await db`select id, user_id from membership where organization_id = ${organization}`;
  await db`insert into center (id, organization_id, code, name) values (${center}, ${organization}, 'N1', 'Norte')`;
  await db`insert into membership_center (organization_id, membership_id, center_id)
    values (${organization}, ${person.id}, ${center})`;
  await db`insert into device (id, organization_id, membership_id, name, location_mode, code_hash, code_expires_at, created_by)
    values (${device}, ${organization}, ${person.id}, 'Moto', 'full', sha256('x'), now(), ${person.user_id})`;
  await db`insert into workday (id, organization_id, device_id, membership_id, started_at)
    values (${workday}, ${organization}, ${device}, ${person.id}, now())`;
  for (const [i, visit] of visits.entries()) {
    const [point, key] = [id(), id()];
    const latitude = 19.4 + Math.sin(i * 2.4) * 0.01;
    const longitude = -99.1 + Math.cos(i * 2.4) * 0.01;
    await db`insert into sampling_point (id, organization_id, center_id, code, name, latitude, longitude)
      values (${point}, ${organization}, ${center}, ${`P-${i}`}, ${`Casa ${i}`}, ${latitude}, ${longitude})`;
    await db`insert into visit (id, organization_id, center_id, point_id, workday_id, device_id, membership_id, result,
        has_eggs, bag_code, latitude, longitude, device_time, clock_offset_s)
      values (${key}, ${organization}, ${center}, ${point}, ${workday}, ${device}, ${person.id},
        ${visit.bag ? "collected" : "closed"}::visit_result, ${visit.bag ? (visit.hasEggs ?? false) : null},
        ${visit.bag ?? null}, ${latitude + (visit.away ?? 0)}, ${longitude},
        now() - ${visit.ago ?? "3 hours"}::interval, 0)`;
    await db`insert into track_point (organization_id, workday_id, recorded_at, latitude, longitude)
      values (${organization}, ${workday}, now() + ${`${i} minutes`}::interval, ${latitude}, ${longitude})`;
    if (visit.eggs === undefined) continue;
    await db`insert into bag_receipt (visit_id, organization_id, received_by) values (${key}, ${organization}, ${person.id})`;
    await db`insert into photo (id, organization_id, visit_id, width, height, created_by)
      values (${key}, ${organization}, ${key}, 9, 9, ${person.id})`;
    await db`insert into egg_count (id, organization_id, visit_id, photo_id, mark_x, mark_y, counted_by)
      values (${id()}, ${organization}, ${key}, ${key}, array_fill(1, array[${visit.eggs}::int]),
        array_fill(1, array[${visit.eggs}::int]), ${person.id})`;
  }
}
