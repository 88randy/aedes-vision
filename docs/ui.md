# UI rules

Based on "How to unslop your UI", parts 1 to 3, by @gkurttech. The users are not technical: a screen should be usable without training.

## Content

- Delete every sentence people can act without, then look again and delete more.
- Name things for what they are. No slogans, no marketing words.
- Buttons name the action: "Guardar conteo", not "Aceptar".
- No labels above headlines. No unusual characters or long dashes.
- Write dates and numbers one way: `4 ene 2027`, `1,250`.
- Show only real numbers. An empty state says what to do next.

## Layout

- Every page has the same width and the same left edge. Align everything exactly. The map editor, the photo count and the live map use the whole window, because there the picture is the work. Tables of the inventory are wider.
- Sections live in a side bar with an icon each. On a narrow screen they move to the top.
- A row that opens something ends in an arrow. In a table, its first column is a link.
- A table has the columns of daily work. The rest is one click away. On a phone each row becomes a list of names and values.
- Prefer space over borders. No colored left borders.
- Three font sizes per view at most.
- Reserve space for content that loads. Use one skeleton, shaped like the result.
- Slim scrollbar that does not push the page.

## Color and icons

- Blue is the only brand color. `--action` is for what can be pressed and for what is chosen.
- Color only carries meaning, and always with text or an icon. No gradients or glows.
- Badges are for exceptions, not for every row.
- A pulsing dot means it is happening now.
- One icon set. No emoji, no sparkles. Use real photos, not drawn ones.

## Interaction

- One primary button per screen.
- The full row is clickable and highlights on hover.
- Never open a dialog from a dialog.
- One component per job: every yes/no uses the same control.
- Follow patterns people already know from other apps.

## Accessibility

- Text contrast of at least 4.5:1 in light and dark themes, visible focus, full keyboard use on the web.
- Field app targets are at least 48 px, usable with one hand and in sunlight.
