# UI rules

Based on "How to unslop your UI", parts 1 to 3, by @gkurttech. The users are not technical: a screen should be usable without training.

## Content

- Delete every sentence people can act without, then look again and delete more.
- Name things for what they are. No slogans, no marketing words.
- Buttons name the action: "Guardar conteo", not "Aceptar".
- No labels above headlines. No unusual characters or long dashes.
- Write dates and numbers one way: `4 ene 2027`, `1,250`.
- Show only real numbers. An empty state is `Nothing`, and says what to do next.

### Languages

- Write the text in Spanish inside `t!`: `t!("Guardar")`, `t!("{} de {total}", done)`. Add its line to `crates/words/en.txt` as `Spanish = English`. Without it the build fails, and `bun test web` finds texts outside `t!` and lines nobody uses.
- When one word needs two translations, add a hint after a bar, which is never shown: `t!("mar|month")`.
- To add a language: a variant in `Language`, a catalog in `crates/words`, its name in `words.rs`, and the texts the compiler asks for. The few texts of the maps are in `web/words.ts`, and the notice of the phone in `values-*/strings.xml`.

## Layout

- Every page has the same width and the same left edge, maps and tables included. Align everything exactly. Only the photo count uses the whole window.
- `Trail` says where a page is, in every page. It comes from `sections()`. The page of a record calls `name_page` with its name.
- What a page cannot say with its own buttons goes in `help.rs`, in four short steps at most. They open with "¿Cómo se usa?", and Ayuda has all of them. A page without steps fails a test. The phone has its own in `field/help.rs`.
- A form that is a page goes in `.form-page`, with its fields in columns. Any other form opens in a `Panel`. Both have one width.
- What has a time shows it: `dates::moment` for what happened, with its year, and `dates::day` for a plan inside the week on screen.
- Sections live in a side bar with an icon each: what is looked at every day first, then the week, then what the work needs. On a narrow screen they open from the menu.
- The account and leaving are behind the name, at the end of the bar.
- `Ctrl K` finds any page, person, point or code. A new page is found on its own once it is in `sections()`.
- On the phone the closest stop goes first, with the way to get there. What is done moves to the end.
- A row that opens something ends in an arrow. In a table, its first column is a link.
- A table has the columns of daily work. The rest is one click away. On a phone each row becomes a list of names and values.
- Surfaces: white on `--page`, or near black at night, with one hair line (`--edge`) and `--radius` corners. No shadows, except on what floats over the page (`--float`), which is also glass.
- Prefer space over more borders: a card never goes inside a card. No colored left borders.
- Numbers that summarize a page go in a board beside what they summarize.
- Geist for text and Geist Mono for codes. Sizes: `--title`, `--large`, `--body` and `--small`, and three of them per view at most. Titles are tight, and figures in columns have the same width.
- Reserve space for content that loads. Use the one `Skeleton`, with the `Shape` of the result.
- Slim scrollbar that does not push the page.

## Color and icons

- The colors are the ones of the brand: blue and cyan over slate grays, and navy at night. Main text is `--ink` and details are `--ink-soft`. `--action` is for what can be pressed and for what is chosen. `--chart` is for the bars of what was measured.
- Color only carries meaning, and always with text or an icon. No gradients or glows.
- Badges are for exceptions, not for every row.
- A pulsing dot means it is happening now.
- One icon set. No emoji, no sparkles. Use real photos, not drawn ones.

## Interaction

- One primary button per screen.
- The full row is clickable and highlights on hover.
- Never open a dialog from a dialog.
- `feedback::tell` says what was done, in the words of the button: "Guardar firma" answers "Firma guardada". Problems are said beside the button instead, and stay.
- A number with decimals uses `TextField` with its `step`, which keeps the point while it is typed.
- A button with only an icon has an `aria-label`, and the tooltip shows it. `data-tip` adds the shortcut.
- Changes of color take `--quick`. Nothing moves for who asked for less motion.
- One component per job: every yes/no uses the same control.
- Follow patterns people already know from other apps.

## Accessibility

- Text contrast of at least 4.5:1 in light and dark themes, visible focus, full keyboard use on the web.
- `--tap` is the height of what is pressed: 40 px with a mouse, 48 px with a finger.
- The border of a field has a contrast of 3:1, so it is seen as a field.
- Field app targets are at least 48 px, usable with one hand and in sunlight.

## Paper

What is printed is a `Document` (`document.rs`): who it is from, its folio, its facts and its content. It is the same sheet on screen and on paper, and its button is `PrintButton`. The rules for paper are the last ones of `style.css`; those for small screens and the dark theme are only for screens. The browser tests call `print` to check that a page fits, and with `SCREENSHOTS` they leave the PDF.

## Lists and filters

A list that can grow comes in parts (`Page` in the server, `Pages` on screen) and is searched in SQL, never only among what the browser has. Its filters are `Filter`s in a `FilterBar`: they work together, live in the address of the page, and stay when someone opens a record and goes back. Choosing among people, quadrants, points, supplies or lots uses `Picker`, which can be searched; `Few` and `select` are for short lists that never grow.

A quadrant is also chosen by looking: `QuadrantMap` goes with its `Picker`, below it in a form and behind a button in a filter. A card of the board shows its quadrant among the ones around it before it is assigned.
