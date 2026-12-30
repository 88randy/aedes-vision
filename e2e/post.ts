// A mail service that keeps what it receives.
export function openPost() {
  const letters: string[] = [];
  const service = Bun.listen<{ said: string; letter: boolean }>({
    hostname: "127.0.0.1",
    port: 0,
    socket: {
      open(socket) {
        socket.data = { said: "", letter: false };
        socket.write("220 ready\r\n");
      },
      data(socket, bytes) {
        const state = socket.data;
        state.said += bytes.toString();
        for (;;) {
          const mark = state.letter ? "\r\n.\r\n" : "\r\n";
          const end = state.said.indexOf(mark);
          if (end < 0) return;
          const part = state.said.slice(0, end);
          state.said = state.said.slice(end + mark.length);
          if (state.letter)
            letters.push(part.replaceAll("=\r\n", "").replaceAll("=3D", "="));
          state.letter = part.startsWith("DATA") && !state.letter;
          socket.write(state.letter ? "354 go on\r\n" : "250 fine\r\n");
        }
      },
    },
  });
  return {
    settings: (site: string) => ({
      MAIL_URL: `smtp://127.0.0.1:${service.port}`,
      MAIL_FROM: "Aedes Vision <avisos@example.test>",
      SITE_URL: site,
    }),
    /** The letter in this place, which can take a moment. */
    async letter(place: number) {
      for (let tries = 0; tries < 200; tries++) {
        const letter = letters[place];
        if (letter !== undefined) return letter;
        await Bun.sleep(25);
      }
      throw new Error("the letter did not arrive");
    },
    close: () => service.stop(true),
  };
}

/** The address of the button, without the place where the site lives. */
export function linkOf(letter: string): string {
  const link = /\/enlace#\S+/.exec(letter)?.[0];
  if (!link) throw new Error("the letter has no link");
  return link;
}

/** The letter as people see it. */
export function pageOf(letter: string): string {
  const html = /<!doctype html>[^]*<\/html>/.exec(letter)?.[0] ?? "";
  const bytes = html.replace(/=([0-9A-F]{2})/g, (_, hex) =>
    String.fromCharCode(Number.parseInt(hex, 16)),
  );
  return Buffer.from(bytes, "latin1").toString("utf8");
}
