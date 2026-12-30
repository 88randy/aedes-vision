# aedes-vision specification

## Goal

Let a vector control program know what happened to every ovitrap paddle: who collected it, when, where, and how many eggs it had. Five steps: assign, visit, receive, count, see results.

Out of scope for the first version: storage temperatures of supplies, community work, public portal, and automatic egg counting.

## Roles

| Role       | Can do                                                                                                          |
| ---------- | --------------------------------------------------------------------------------------------------------------- |
| Field      | See own work, record visits and releases, report incidents, start and end the workday                           |
| Lab        | Receive bags, count eggs, send mosquito samples, save PCR results                                               |
| Supervisor | Assign visits and releases, follow progress, resolve exceptions and incidents, void records, keep the inventory |
| Admin      | Manage centers, users, devices, settings and imports                                                            |

Roles are fixed. A membership joins a user, an organization, a role and one or more centers. Admin covers every center. A user may belong to several organizations and works in one at a time.

## Countries

- Each organization chooses its country, time zone, units, currency and the day its weeks start. The country fills in the rest, and each thing can be changed. Its logo goes in the menu and on every printed paper.
- Each center can have its own time zone, work days and place where its map opens.
- **Language.** Spanish and English. On the web it is the one of the organization, unless the person chooses another in Mi cuenta, and that choice stays in that browser. Before signing in it is the one of the browser. The phone uses its own language when the application has it, and otherwise the one of the organization. Printed papers and downloaded files come in the language on screen. What people write is never translated.
- **Days** are the ones of the center: what is due today, what is late and which week a count belongs to follow the clock of the center, not the one of the server or of the computer. The phone uses its own clock, because it is where the points are.
- **Quantities** are stored in metric units and hundredths of the currency, and converted when they are shown or written. Changing the units or the country changes no record.
- **Weeks** start on Sunday in the Americas and on Monday elsewhere until the organization says otherwise. This is an assumption to confirm with each program.
- **Maps** open where the points are. Without points, at the place of the center, and without one, at the country.
- Only the **development team** creates organizations, in its own panel (`/desarrollo`), with an invitation for the first admin. Creating one gives no access to it. The team sees names, counts and admins, never the work inside. It can invite another admin, recover the account of one, and pause an organization: nobody enters and its phones keep what they record until it is resumed. What it does in an organization is in the audit of that organization. Its accounts always use the second factor, and no organization can recover them.
- The app is not in any store. The development team uploads each **version** and sends it to one phone, to an organization or to everyone. The server only accepts a genuine package with the usual signature and a higher number. Sending can be stopped, and a version can be required. An organization sees which version its phones have.
- A phone installs its version outside the workday: by itself when everything was sent, or when the person presses the button. A required one goes before the next workday, but only once it is downloaded and if it did not fail, so nobody is left without working.
- A list of first steps guides admins until there are visits to do.

## Flows

1. **Set up.** An admin creates centers and users, and imports sampling points from Excel or CSV. The browser reads the file, the server checks each row, and all rows are saved or none. People join through a one-time link that the admin sends, and recover their account the same way.
   The map editor draws quadrants, the blocks inside them, and sampling and release points. Everything drawn stays in a draft with undo until it is saved, all or nothing. A block belongs to one quadrant, a sampling point to one block. Quadrants that overlap are pointed out, and a file with overlaps is refused. A new shape that leaves points outside asks what to do with each one. Quadrants can also come from a GeoJSON file. Only admins change the map; supervisors look and measure.
2. **Assign.** A supervisor picks points on the map or list, a person and a date. Assignments can repeat weekly. A point has at most one visit per day. When a person or a point leaves, its future visits become free to assign again.
3. **Visit.** Field staff tap "Iniciar jornada" and see today's points. At a point they scan the ovitrap QR and choose a result: collected, closed house, installed, damaged, lost or removed ovitrap. When collected, they answer whether there are eggs and scan the bag QR. Then they say whether a new paddle stayed, and can scan its label and correct which ovitrap is there. The supplies they used start with what the last visit used. Field staff never enter an egg count. Labels for points, ovitraps, paddles and bags are printed from the web; their numbers are never repeated, and a label of one kind is refused as another.
4. **Receive and count.** The lab scans the bag, which receives it, then uploads the paddle photo and marks each egg with a box or a point. The total is the number of marks. Marks not saved yet stay in that browser for three days. Saving returns to the scanner, so the photo always belongs to the bag in hand. A correction needs a reason and keeps the earlier count.
5. **Results.** By center and epidemiological week: counted ovitraps with eggs, average eggs in those, bags without a count, points without a visit, a map and the last twelve weeks. An ovitrap counts once a week, however many visits it had. Every number filters the visits behind it, and each visit opens its history. A visit belongs to the day it was made, corrected with the error of the phone clock. The definitions are ours: they were not checked against an official guideline.

### Inventory

Supervisors and admins keep it. Field staff do not record anything: whoever hands goods out and closes the day does.

- A **supply** is something the organization uses, with its unit and, if wanted, the quantity below which each center is warned. Its unit and whether it expires never change.
- A **lot** is what arrived together. It gets a code (`L-000001`) printed as a QR for its boxes, and an expiry date when the supply has one. The last day still counts. Thirty days before, it is marked as about to expire; after it, it can only leave as a loss or be corrected by a count.
- A **warehouse** is a place inside a center. Every center starts with one, and while it has only one the screens do not mention it. With several, each operation says which. One closes when it is empty and another stays open.
- A **movement** takes goods from one holder to another: an entry, a transfer to another warehouse or center, a hand-out to a person, a return, a use, a loss, or the difference found by counting the shelf. Losses and counts need a reason. Nothing is edited or erased: undoing adds the opposite movement, once, and both stay.
- What there is, is always the sum of the movements. Goods move one operation at a time in an organization, so nobody takes what someone else just took. An operation with several lots is saved whole or not at all, and sending it twice changes nothing.
- Every operation has a **folio** (`F-000001`), without gaps, and a voucher that is signed and printed.
- **Closing the day** says what a person used, returned and lost. What is not explained stays in their name, and the screen says since when.
- The ledger of a center shows what was left of the supply after each movement. It filters by date, kind and supply, and downloads as CSV.

A code is read with a scanner that types, with the camera of the device, or by hand. Browsers offer the camera only on secure pages.

### Handing out the week

- **Asignación** is a board: a lane for each person with their seven days, and one with the quadrants nobody has that week. Visits and releases share it. The same board turns into a grid of people by days.
- A quadrant is dragged to a day, or to a person, who gets it on their lightest work day. Without a mouse, opening the card offers person, day, how many points and how many capsules. A release never planned before asks for its capsules.
- Each day shows its points, with a bar against the busiest day of the board. There is no limit: how much each person gets is up to who plans. The work days are a setting.
- **Absences** (rest, vacation, sick, other) close those days for any new work. What the person already had is shown, and one button shares it among the others.
- **Share** hands out what is left: first to who had the quadrant before, on the same day when it is open, and the others to the lightest days of everyone. Quadrants stay whole, and work days and absences are respected. What nobody can take stays unassigned, and is said before accepting.
- **Repeat** copies the last week with work to one or more weeks, after showing the result.
- Each change is recorded with its author and can be undone, until part of that work is done or moves again. Moving cancels a plan and creates another that points to it, so nothing is lost. A visit made without signal is matched to the plan that is current when it arrives.
- Past days are read only. **Visitas** and **Liberaciones** remain for choosing point by point on the map.

### Releases

- What is released are capsules with mosquito eggs, so every quantity counts capsules.
- A **lot of capsules** (`M-000001`) says how many arrived, how many eggs each one has, when they were made and, if wanted, the strain. It is written in Inventory, when they arrive. The eggs come mixed, not separated by sex. Closing it needs a reason, which says what happened to the ones left.
- The eggs of a capsule change from lot to lot, and can be corrected later. The correction also applies to what was already released from that lot. The week shows a total of eggs only when every release knows its own, and never an estimate.
- A supervisor **plans** releases like visits: points, person, date, weeks, and capsules for each point. A point has at most one plan per day.
- On the phone, without signal, the person confirms how many and from which lot, or says why it was not possible: no access, weather, damaged capsules or an unsafe place. The planned quantity and the lot used last are already filled in. A plan of yesterday can still be made.
- A release already happened, so one that leaves its lot below zero, or comes from a closed lot, is saved, and the lot says that it does not add up. A void needs a reason, returns the capsules to the lot and opens the plan again.
- The **week** shows capsules released, plans to do and not made, a map, the last twelve weeks and the total of each quadrant.

### Wolbachia

- A **sample** (`W-000001`) is a number of mosquitoes caught in a quadrant, or raised from the eggs of a bag, whose point gives the quadrant. Each mosquito is tested on its own, never in pools.
- Samples can be sent together in a **shipment** (`E-000001`) with laboratory, date and tracking number. It is on the way, at the laboratory, done or voided, and keeps its receipt and its report as PDF or photo. One without results can be voided.
- Results are written by hand or taken from the template that the laboratory fills in. Each one keeps the shipment it answers. The last one of a sample can be undone with a reason.
- Supervisors read samples and shipments. Only the lab and admins write.
- For each sample the lab writes how many were positive and negative. The rest was invalid and stays without a result until it is tested again, so no mosquito counts twice.
- The same answer can say whether the sample had **dengue** (negative, positive, DENV-1 to DENV-4 or invalid) and the **Ct** of each positive, the lowest one when there are several. Dengue is about the whole sample, not each mosquito. A sample that is done for Wolbachia can travel again only for dengue. All of this is work of the lab on the web, and the phone never shows it.
- A sample that should not exist is voided with a reason. The timeline of a bag includes its samples and results.
- **Prevalence** is positive over positive and negative, by quadrant and week of collection, with the 95 % interval of Wilson. Mosquitoes without a result are shown apart. Without results it says so instead of zero. The same page counts the samples with dengue.

### Incidents

- Field staff report a problem from the phone, without signal and outside a workday too: what it is about, what happened, whether it is urgent, and where they are. Supervisors and admins can report one on the web.
- An incident has a folio (`I-000001`). One from a phone belongs to the center of the closest sampling point, among the centers of the person.
- A supervisor of the center or an admin is put in charge. Comments, changes of person or urgency, solving and opening again are kept in order and never edited.
- Solving needs to say what was done. Who reported it reads that answer on the phone. A solved incident only takes comments, or is opened again with a reason.
- Open incidents count in the menu together with the visits to review.

### Motorcycles

- A **motorcycle** has a plate, a name, a center and, if wanted, every how many kilometers or days it needs maintenance. Retiring it needs a reason, and nobody can have it at that moment.
- To hand it over, a supervisor picks the person and writes the odometer and its condition. That makes a **paper of responsibility** (`R-000001`) to sign and print. Each organization writes its text in Ajustes, and a paper that was already made keeps the words it had. One person has it at a time, and returning it needs an odometer that is not lower.
- **Services** are maintenance or repairs, with their cost. Only maintenance starts the count to the next one, which comes by distance or by date, whatever happens first. It is announced 300 km or 7 days before.
- **Fuel** is written on the phone by who signed for the motorcycle, without signal nor workday, or by a supervisor on the web. What was loaded before returning it can still arrive later.
- Kilometers per liter are only known from one full tank to the next, adding what was loaded between them. An odometer that goes back, or a trip outside of 15 to 60 km per liter, is saved, pointed out and left out of the average.
- The odometer of a motorcycle is the highest one written on the last day with records. Services and fuel are voided with a reason, never deleted.
- The **month** shows liters, money and kilometers per liter of the center.

### Messages

- Supervisors and admins write to one person, to everyone in a center or to all the field staff they are in charge of. Who receives it is decided when it is sent.
- It appears whole on the first screen of the phone, also in the middle of a workday, until the person presses **Enterado**, with or without signal. The ones of the last 30 days can be read again.
- For each person the web tells whether the message has not arrived, was received by a phone, or was read and when. Someone without a connected phone receives it when they connect one.
- A message can be withdrawn. It leaves the phones and stays on the web with who had read it. An admin sees every message, a supervisor the ones they sent.

### Notices

- The bell of the web tells each person what they should know and did not do themselves: an incident reported in their centers, one that was assigned to them, what happened with one they reported or are in charge of, and what the development team writes. It shows the last 30 days, and opening it is enough to have seen it.
- The development team writes notices to one organization or to all of them. They show behind the bell on the web, and on the first screen of the phone like a message. The team sees how many people saw one, never who, and can withdraw it.

### Signatures

- Vouchers of the inventory and papers of motorcycles, also when the motorcycle comes back, are signed by drawing with a finger, a pen or a mouse. They can be printed at any time: with the signature, or with an empty line to sign by hand.
- Two people sign: who made the paper, only with their own session, and who received or gave back. The second one signs on the screen of a supervisor, whose name stays next to the signature, or on their own phone, without signal nor workday. A transfer is signed by whoever is in charge at the center that receives it.
- A paper has one signature for each side. The first one stays, and none is changed or deleted.
- What is missing is listed in Entregas, in Motos and on the phone for a month. What was undone is not asked for. Nothing stops for a missing signature.
- A signature is kept as lines, not as a picture. It is a drawn signature with its person, time and place where it was made, not a certified electronic signature.

### Report

- A sheet for each center, of a week or a month, to print or to keep as a PDF from the print window. It opens with the last period that ended.
- It has the visits, the ovitraps with eggs, the capsules, the mosquitoes with Wolbachia, the incidents, the fuel and the weather, each beside the period before, and then the work by quadrant and by person, and what happened to the supplies.
- It is calculated from the same rows as the pages when someone opens it. A count that arrives later changes it, and the sheet says so. An ovitrap counts once a week, also in a month.

### People

- Each person has a record: the work of the last 30 days, the supplies and motorcycles they answer for, their papers and which ones still need a signature, their last visits, centers and phone.
- Admins see every record and are the only ones who change access. Supervisors see the people of their own centers, and only what happened in those centers.
- Everyone has "Mi cuenta", with their own record. There they change the password, which needs the current one and closes the other sessions, turn on the second factor if their role does not already require it, and close the sessions left open elsewhere.

### Weather

- The server brings the temperature, rain and wind of each day by itself, from a service that speaks like Open-Meteo. It asks for the corners of a grid of a twentieth of a degree (about 5 km) around the active points, and for a rectangle around them that fills the map (up to 200 corners, farther apart in a large center). The exact place of a house never leaves the server.
- The first time it brings the last 92 days, which is the most that the service gives. After that it asks every 6 hours, and keeps every day. Today and the next six days are a forecast.
- The **map** covers the land with the temperature, the rain or the wind, with the ovitraps of the week on top. Wind also moves as thin lines, which stay still for people who ask for less motion. The scale of colors is always the same, so a color means the same value in any week and center. A button plays the week day by day.
- The values come from models, not from stations. The averages of a center use only the corners around its points, never the rest of the map.
- Each day shows its weather, the releases that were done, and the ones that someone stopped because of the weather.
- **Relation with results.** Half of the weeks had more heat, rain or wind, and half had less. The page compares the eggs for each ovitrap, the releases done or the mosquitoes with Wolbachia in both halves, in the same week or up to 4 weeks later. It needs 8 weeks.
- It says that there is a relation only when the Spearman correlation is at least 2/√n, for n weeks. By chance, about one of every twenty comparisons passes that limit, and passing it does not prove a cause.

### Exceptions

One inbox for the supervisor. An item appears for two months when a visit is too far from its point or has no precise location, the phone clock differs too much from the server, eggs were reported but none counted (or the opposite), or a bag has not reached the lab in time. Someone accepts the item, or voids the visit with a reason. Problems are calculated when they are read, so correcting a record also clears its problem. The distance is measured when the visit arrives, so moving a point later does not reopen anything. Thresholds have defaults and admins can change them.

### Traceability

Each bag, paddle, ovitrap and point has a timeline: assigned, visited, received, counted, corrected. Each entry shows the person, time and place.

- An **ovitrap** (`T-000001`, or any code of the organization) is at one point at a time. Seeing it at another point moves it. Its stays are calculated from the visits by the time they happened, so a visit that arrives late or is voided puts everything in its place.
- A supervisor can write what no phone recorded: an ovitrap that was already there, or one that is gone. Nothing is erased.
- A **paddle** (`PA-000001`) stays at its point until the next visit that finds the house open. Its label is optional, because the point, the ovitrap and the dates already identify it. Its days at the point, bag and eggs are known from there. Paddles from before this existed have no first day, and nothing is made up for them.
- A point and an ovitrap have a card: positivity, eggs for each counted paddle, days for each paddle, every ovitrap or place it had, and the supplies used there. The list of paddles can be downloaded.
- **Supplies used in a visit** do not move the stock by themselves. They fill in what the person used when their day is closed, and undoing that closing leaves them open again.

## Architecture

Cargo workspace:

| Crate    | Purpose                                                       |
| -------- | ------------------------------------------------------------- |
| `domain` | Types, validation and rules. No I/O. Shared by all the others |
| `server` | Axum API, SQLx, authentication, jobs. Serves the web app      |
| `ui`     | Leptos components and screens for web and phone               |
| `field`  | What the phone does without signal: encrypted SQLite and sync |
| `mobile` | Tauri Android shell: camera, location, Keystore               |

Photos go to S3-compatible storage. MapLibre renders maps through a thin TypeScript module. Streets come from one file extracted from OpenStreetMap that the server hosts. A phone downloads it once and draws it without signal. Without the file, maps show only the points.

Production is one container behind Caddy, with PostgreSQL and photos outside. See [Operate it](operate.md).

## Data model

`organization`, `organization_logo`, `center`, `warehouse`, `app_user`, `user_credential`, `login_attempt`, `password_reset`, `membership`, `membership_center`, `session`, `device`, `access_link`, `area`, `area_version`, `sampling_point`, `release_point`, `spot_change`, `assignment`, `workday`, `visit`, `visit_supply`, `trap_note`, `bag_receipt`, `egg_count`, `photo`, `accepted_problem`, `plan_change`, `absence`, `supply`, `supply_lot`, `stock_movement`, `capsule_lot`, `release_plan`, `release`, `incident`, `incident_event`, `message`, `message_recipient`, `announcement`, `announcement_seen`, `motorcycle`, `motorcycle_loan`, `motorcycle_service`, `fuel_load`, `weather_day`, `pcr_sample`, `pcr_shipment`, `pcr_shipment_sample`, `pcr_test`, `pcr_file`, `track_point`, `signature`, `audit_event`, `developer_invitation`, `app_version`, `app_version_target`.

- An area is a quadrant or a block. Each change of its shape is a new version, and earlier ones are kept.
- A sampling point has at most one ovitrap at a time. The point and the ovitrap have their own QR, and either opens the visit.
- Identifiers are UUIDv7. Records captured on a phone get theirs on the phone.
- Captured records keep `device_time` and `received_at`.
- A void requires a reason. Voided visits and counts leave the results and stay in the history.

## Organization isolation

One database. Every business table has `organization_id` and a forced row-level security policy that compares it with a setting made per transaction. The server connects with a role that cannot bypass policies. Foreign keys include `organization_id`, so records cannot reference another organization. A missing setting returns no rows. Center scope is checked in the server.

## Security

- Argon2id passwords, revocable server sessions in `HttpOnly`, `Secure`, `SameSite` cookies, and CSRF protection on the web.
- Phones use a revocable token per device, stored with the Android Keystore.
- TOTP second factor, required for admins. Attempt limits on login and recovery.
- Validated input, parameterized queries only, strict content security policy.
- Photos are re-encoded to remove metadata, and served by the API, which checks access on every request.
- Sign-ins, permission changes, voids and exports are audited.

## Offline sync

The phone saves locally first and the interface never waits for the network. An outbox sends batches; the server applies each record once by UUID and answers per record. A rejected record stays visible with its reason and can be corrected. Records belong to the person, not to the phone, so a replacement phone finishes sending them. An admin connects a phone with a QR code that works once, for 15 minutes. Photos upload separately and can resume.

When a message or a paper to sign arrives and nobody is looking at the app, the phone shows a notice. It only says that something is waiting, because anyone can see a locked screen. With Firebase, which is optional, the server wakes the phone at once, also with the app closed; without it, the phone finds out the next time it asks. The permission for notices is asked when the workday starts.

## Location

The organization chooses a mode per device: `visits` stores location only when a visit is saved; `full` also records the route during an open workday. Recording never happens outside a workday, and the phone shows when it is on. Full mode uses an Android foreground service, pauses after four hours without a record, and the server deletes anything recorded after the end of the workday. A supervisor sees the route only when every record of the workday is in their centers. Route data has a retention period set by the organization.

The live map shows everyone in the field like a delivery app: where each person is, how many of the day's points are done, and how old the last position is. Choosing a person shows the route, the visits and the pending points in order, and the workday can be replayed. The page asks for news every 15 seconds, but the phone sends about once a minute, so a position can be a minute or two old. After ten minutes without one, the person is drawn as out of date instead of live. Distances to a pending point are straight lines, and there is no arrival time, because nothing here knows the streets a person will take. Long silences in the route are drawn as gaps.

## Milestones

1. Access, organizations and isolation
2. Centers, users, points, import and assignment
3. Field app and sync
4. Lab reception and counting
5. Dashboard, exceptions and timelines
6. Hardening, APK and DigitalOcean deployment files

A milestone is done when its flow works end to end, its tests pass in CI, isolation is proven for its tables, and its screens pass `docs/ui.md`.

## To confirm on real devices

Background location with the screen off, QR scanning in sunlight, and battery use over a full workday.
