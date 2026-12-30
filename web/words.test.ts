import { expect, test } from "bun:test";
import { Glob } from "bun";

const root = `${import.meta.dir}/..`;

/** The texts that are the same in every language. */
const NAMES = [
  "Ctrl K",
  "Aedes Vision",
  "Español",
  "English",
  "Open-Meteo.com",
  "Wolbachia",
  "Dengue",
  "Pyrobyte",
  "Zoom",
  "Enter",
  "Tab",
  "Esc",
  "Escape",
];

async function screens() {
  const files: [string, string][] = [];
  for (const path of new Glob("crates/ui/src/**/*.rs").scanSync(root)) {
    const text = await Bun.file(`${root}/${path}`).text();
    // Tests go at the end of each file.
    files.push([
      path,
      text.split("#[cfg(test)]")[0]?.replace(/^\s*\/\/.*$/gm, "") ?? "",
    ]);
  }
  return files;
}

const pairs = (await Bun.file(`${root}/crates/words/en.txt`).text())
  .split("\n")
  .filter((line) => line && !line.startsWith("#"))
  .map((line) => line.split(" = ") as [string, string]);

test("the catalog has each text once, and only texts in use", async () => {
  const code = (await screens()).map(([, text]) => text).join("\n");
  const used = new Set(
    [...code.matchAll(/\bt!\(\s*"((?:[^"\\]|\\.)*)"/g)].map((m) =>
      m[1]?.trim(),
    ),
  );
  const keys = pairs.map(([spanish]) => spanish);
  expect(keys.filter((key, i) => keys.indexOf(key) !== i)).toEqual([]);
  expect(keys.filter((key) => !used.has(key))).toEqual([]);
});

test("a translation has the same values as its text", () => {
  const values = (text = "") =>
    [...text.matchAll(/\{([^}:]*)/g)]
      .map((m) => m[1] ?? "")
      .map((name) => (/^\d*$/.test(name) ? "" : name))
      .sort();
  for (const pair of pairs) {
    expect(pair).toHaveLength(2);
    expect([pair[0], values(pair[1])]).toEqual([pair[0], values(pair[0])]);
  }
});

test("every text on screen can be translated", async () => {
  const loose = (await screens()).flatMap(([path, text]) =>
    [...text.matchAll(/(t!\(\s*)?"((?:[^"\\]|\\.)*)"/g)]
      .filter(([, wrapped, text = ""]) => !wrapped && !NAMES.includes(text))
      .map((m) => m[2] ?? "")
      .filter((text) => /[áéíóúñ¿¡]|^[A-Z][a-z]+( |$)/.test(text))
      .map((text) => `${path}: ${text}`),
  );
  expect(loose).toEqual([]);
});

test("no screen shows the code of a text", async () => {
  // Inside `view!`, only what is between braces runs.
  const shown = (await screens()).flatMap(([path, text]) =>
    [...text.matchAll(/(?:view! \{|(?<![=-])>)\s*t!\(\s*"[^"]*"/g)].map(
      (m) => `${path}: ${m[0]}`,
    ),
  );
  expect(shown).toEqual([]);
});
