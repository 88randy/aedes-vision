//! Photos of paddles: cleaned before they are stored, in any S3-compatible service or a folder.
//! The versions of the phone app are kept in the same place.

use std::{io::Cursor, sync::Arc, time::Duration};

use aedes_domain::lab::{MAX_PHOTO_BYTES, Photo};
use axum::body::{Body, Bytes, to_bytes};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, codecs::jpeg::JpegEncoder};
use object_store::{GetOptions, GetRange, ObjectStore, ObjectStoreExt, PutPayload, path::Path};
use tokio::sync::{Semaphore, SemaphorePermit};
use uuid::Uuid;

use crate::error::{ApiError, Result};

/// Enough for the usual setting of any phone, and for a server with little memory.
const MAX_PIXELS: u64 = 50_000_000;
/// Four bytes for each pixel.
const MAX_MEMORY: u64 = MAX_PIXELS * 4;
/// Uploads that can wait in memory at once.
const UPLOADS: usize = 4;
const LONGEST_UPLOAD: Duration = Duration::from_secs(120);
/// Eggs are half a millimeter long, so the detail matters more than the space.
const QUALITY: u8 = 92;

#[derive(Clone)]
pub struct Photos {
    store: Arc<dyn ObjectStore>,
    folder: Path,
    /// An open photo needs hundreds of megabytes.
    turns: Arc<Semaphore>,
    uploads: Arc<Semaphore>,
}

impl Photos {
    pub fn new(store: Arc<dyn ObjectStore>, folder: Path) -> Self {
        Self { store, folder, turns: Arc::new(Semaphore::new(1)), uploads: Arc::new(Semaphore::new(UPLOADS)) }
    }

    /// `s3://bucket`, with the usual AWS variables, or `file:///folder`.
    pub fn from_url(url: &str) -> std::result::Result<Self, String> {
        let url = url.parse().map_err(|_| "PHOTOS_URL is not a URL")?;
        let options = std::env::vars().filter(|(name, _)| name.starts_with("AWS_"));
        let (store, folder) = object_store::parse_url_opts(&url, options.map(|(k, v)| (k.to_lowercase(), v)))
            .map_err(|error| format!("PHOTOS_URL: {error}"))?;
        Ok(Self::new(store.into(), folder))
    }

    fn path(&self, organization: Uuid, photo: Uuid) -> Path {
        self.folder.clone().join(organization.to_string()).join(format!("{photo}.jpg"))
    }

    /// A turn for something large to wait in memory.
    pub fn room(&self) -> Result<SemaphorePermit<'_>> {
        self.uploads.try_acquire().map_err(|_| ApiError::Conflict("busy"))
    }

    pub async fn save(&self, organization: Uuid, upload: Body) -> Result<Photo> {
        let _room = self.room()?;
        let original = receive(upload).await?;
        self.save_photo(organization, original).await
    }

    /// A PDF as it came, or a photo of a paper. Says whether it is a PDF.
    pub async fn save_paper(&self, organization: Uuid, upload: Body) -> Result<(Uuid, bool)> {
        let _room = self.room()?;
        let original = receive(upload).await?;
        if !original.starts_with(b"%PDF-") {
            let photo = self.save_photo(organization, original).await.map_err(|error| match error {
                ApiError::Invalid("invalid_photo") => ApiError::Invalid("invalid_paper"),
                other => other,
            })?;
            return Ok((photo.id, false));
        }
        let id = Uuid::now_v7();
        self.store.put(&self.pdf_path(organization, id), PutPayload::from(original)).await.map_err(unavailable)?;
        Ok((id, true))
    }

    pub async fn read_paper(&self, organization: Uuid, id: Uuid, is_pdf: bool) -> Result<Bytes> {
        if !is_pdf {
            return self.read(organization, id).await;
        }
        let found = self.store.get(&self.pdf_path(organization, id)).await.map_err(unavailable)?;
        found.bytes().await.map_err(unavailable)
    }

    /// For a paper that no record points to.
    pub async fn forget_paper(&self, organization: Uuid, id: Uuid, is_pdf: bool) {
        if !is_pdf {
            return self.forget(organization, id).await;
        }
        if let Err(error) = self.store.delete(&self.pdf_path(organization, id)).await {
            tracing::error!(%error, %id, "paper without a record");
        }
    }

    fn pdf_path(&self, organization: Uuid, id: Uuid) -> Path {
        self.folder.clone().join(organization.to_string()).join(format!("{id}.pdf"))
    }

    async fn save_photo(&self, organization: Uuid, original: Bytes) -> Result<Photo> {
        let turn = self.turns.clone().acquire_owned().await.map_err(|_| ApiError::Internal("closed"))?;
        let cleaned = tokio::task::spawn_blocking(move || {
            let _turn = turn;
            clean(&original)
        });
        let (jpeg, width, height) =
            cleaned.await.map_err(|_| ApiError::Internal("photo"))?.map_err(ApiError::Invalid)?;
        let id = Uuid::now_v7();
        self.put(organization, id, jpeg).await?;
        Ok(Photo { id, width, height })
    }

    /// Keeps a picture that is already clean.
    pub(crate) async fn put(&self, organization: Uuid, id: Uuid, jpeg: Vec<u8>) -> Result<()> {
        self.store.put(&self.path(organization, id), PutPayload::from(jpeg)).await.map_err(unavailable)?;
        Ok(())
    }

    /// For a photo that no record points to.
    pub async fn forget(&self, organization: Uuid, photo: Uuid) {
        if let Err(error) = self.store.delete(&self.path(organization, photo)).await {
            tracing::error!(%error, %photo, "photo without a record");
        }
    }

    pub async fn read(&self, organization: Uuid, photo: Uuid) -> Result<Bytes> {
        let found = self.store.get(&self.path(organization, photo)).await.map_err(unavailable)?;
        found.bytes().await.map_err(unavailable)
    }

    fn app_path(&self, version: Uuid) -> Path {
        self.folder.clone().join("app").join(format!("{version}.apk"))
    }

    pub async fn save_app(&self, version: Uuid, file: Bytes) -> Result<()> {
        self.store.put(&self.app_path(version), PutPayload::from(file)).await.map_err(unavailable)?;
        Ok(())
    }

    /// For one that was not accepted.
    pub async fn forget_app(&self, version: Uuid) {
        if let Err(error) = self.store.delete(&self.app_path(version)).await {
            tracing::error!(%error, %version, "application without a version");
        }
    }

    /// The whole size and the file from there on, or nothing when it is not that long.
    pub async fn read_app(&self, version: Uuid, from: u64) -> Result<Option<(u64, Body)>> {
        let path = self.app_path(version);
        let size = self.store.head(&path).await.map_err(unavailable)?.size;
        if from >= size {
            return Ok(None);
        }
        let options = GetOptions { range: Some(GetRange::Offset(from)), ..GetOptions::default() };
        let found = self.store.get_opts(&path, options).await.map_err(unavailable)?;
        Ok(Some((size, Body::from_stream(found.into_stream()))))
    }
}

/// Reads the request, for who already has room for it.
async fn receive(upload: Body) -> Result<Bytes> {
    tokio::time::timeout(LONGEST_UPLOAD, to_bytes(upload, MAX_PHOTO_BYTES))
        .await
        .map_err(|_| ApiError::Invalid("slow_upload"))?
        .map_err(|_| ApiError::Invalid("photo_too_large"))
}

fn unavailable(error: object_store::Error) -> ApiError {
    tracing::error!(%error, "photo storage");
    ApiError::Internal("photo storage")
}

/// Draws the photo again, upright and without the place, date and device it carried.
fn clean(original: &[u8]) -> std::result::Result<(Vec<u8>, i32, i32), &'static str> {
    let unreadable = |_| "invalid_photo";
    let mut reader = ImageReader::new(Cursor::new(original)).with_guessed_format().map_err(|_| "invalid_photo")?;
    if !matches!(reader.format(), Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP)) {
        return Err("invalid_photo");
    }
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_MEMORY);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(unreadable)?;
    // The limits above do not count the image itself.
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS || decoder.total_bytes() > MAX_MEMORY {
        return Err("photo_too_large");
    }
    let orientation = decoder.orientation().map_err(unreadable)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(unreadable)?;
    image.apply_orientation(orientation);
    let image = image.into_rgb8();
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, QUALITY).encode_image(&image).map_err(unreadable)?;
    // Neither side reaches the limit of the number.
    Ok((jpeg, image.width().cast_signed(), image.height().cast_signed()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// A JPEG of 8 by 4 that says: turn me a quarter, and I was taken here.
    fn with_exif() -> Vec<u8> {
        let mut jpeg = Vec::new();
        DynamicImage::new_rgb8(8, 4).write_to(&mut Cursor::new(&mut jpeg), ImageFormat::Jpeg).unwrap();
        let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x02\0".to_vec();
        exif.extend(b"\x12\x01\x03\0\x01\0\0\0\x06\0\0\0"); // orientation: 6
        exif.extend(b"\x0f\x01\x02\0\x04\0\0\0GPS\0"); // maker
        exif.extend([0; 4]);
        let length = u16::try_from(exif.len() + 2).unwrap().to_be_bytes();
        [&jpeg[..2], &[0xff, 0xe1], &length, &exif, &jpeg[2..]].concat()
    }

    #[test]
    fn photos_are_turned_upright_and_lose_their_metadata() {
        let original = with_exif();
        assert!(original.windows(4).any(|w| w == b"Exif"));
        let (jpeg, width, height) = clean(&original).unwrap();
        assert_eq!((width, height), (4, 8));
        assert!(!jpeg.windows(4).any(|w| w == b"Exif" || w == b"GPS\0"));
    }

    #[test]
    fn what_is_not_a_photo_is_refused() {
        for wrong in [&b"<svg xmlns='http://www.w3.org/2000/svg'/>"[..], &with_exif()[..60]] {
            assert_eq!(clean(wrong), Err("invalid_photo"));
        }
        // A small file that says it is enormous.
        let mut png = Vec::new();
        DynamicImage::new_luma8(10_000, 5_001).write_to(&mut Cursor::new(&mut png), ImageFormat::Png).unwrap();
        assert_eq!(clean(&png), Err("photo_too_large"));
    }
}
