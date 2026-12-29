const LONGEST_SIDE = 512;

/** The picture as a PNG small enough to print and to load on every page. Fails when it is not a picture. */
export async function asLogo(file) {
  const picture = await createImageBitmap(file);
  const scale = Math.min(
    1,
    LONGEST_SIDE / Math.max(picture.width, picture.height),
  );
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(picture.width * scale));
  canvas.height = Math.max(1, Math.round(picture.height * scale));
  const pencil = canvas.getContext("2d");
  pencil.imageSmoothingQuality = "high";
  pencil.drawImage(picture, 0, 0, canvas.width, canvas.height);
  return new Promise((done, fail) =>
    canvas.toBlob((png) => (png ? done(png) : fail()), "image/png"),
  );
}
