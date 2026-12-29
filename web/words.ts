/** The few texts the maps write by themselves, in the language on screen. */
export const say = (es: string, en: string) =>
  document.documentElement.lang === "en" ? en : es;
