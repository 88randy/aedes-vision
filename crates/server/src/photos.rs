//! Photos of paddles: cleaned before they are stored, in any S3-compatible service or a folder.

use std::{io::Cursor, sync::Arc};

use aedes_domain::lab::Photo;
use axum::body::Bytes;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, codecs::jpeg::JpegEncoder};
use object_store::{ObjectStore, ObjectStoreExt, PutPayload, path::Path};
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::error::{ApiError, Result};

const MAX_SIDE: u32 = 12_000;
const MAX_MEMORY: u64 = 400 * 1024 * 1024;
/// Eggs are half a millimeter long, so the detail matters more than the space.
const QUALITY: u8 = 92;

#[derive(Clone)]
pub struct Photos {
    store: Arc<dyn ObjectStore>,
    folder: Path,
    /// An open photo needs hundreds of megabytes.
    turns: Arc<Semaphore>,
}

impl Photos {
    pub fn new(store: Arc<dyn ObjectStore>, folder: Path) -> Self {
        Self { store, folder, turns: Arc::new(Semaphore::new(2)) }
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

    pub async fn save(&self, organization: Uuid, original: Bytes) -> Result<Photo> {
        let turn = self.turns.clone().acquire_owned().await.map_err(|_| ApiError::Internal("closed"))?;
        let cleaned = tokio::task::spawn_blocking(move || {
            let _turn = turn;
            clean(&original)
        });
        let (jpeg, width, height) =
            cleaned.await.map_err(|_| ApiError::Internal("photo"))?.ok_or(ApiError::Invalid("invalid_photo"))?;
        let id = Uuid::now_v7();
        self.store.put(&self.path(organization, id), PutPayload::from(jpeg)).await.map_err(unavailable)?;
        Ok(Photo { id, width, height })
    }

    pub async fn read(&self, organization: Uuid, photo: Uuid) -> Result<Bytes> {
        let found = self.store.get(&self.path(organization, photo)).await.map_err(unavailable)?;
        found.bytes().await.map_err(unavailable)
    }
}

fn unavailable(error: object_store::Error) -> ApiError {
    tracing::error!(%error, "photo storage");
    ApiError::Internal("photo storage")
}

/// Draws the photo again, upright and without the place, date and device it carried.
fn clean(original: &[u8]) -> Option<(Vec<u8>, i32, i32)> {
    let mut reader = ImageReader::new(Cursor::new(original)).with_guessed_format().ok()?;
    if !matches!(reader.format()?, ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP) {
        return None;
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_MEMORY);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().ok()?;
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    let image = image.into_rgb8();
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, QUALITY).encode_image(&image).ok()?;
    Some((jpeg, image.width().try_into().ok()?, image.height().try_into().ok()?))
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
        assert!(clean(b"<svg xmlns='http://www.w3.org/2000/svg'/>").is_none());
        assert!(clean(&with_exif()[..60]).is_none());
        // A small file that says it is enormous.
        let mut png = Vec::new();
        DynamicImage::new_luma8(MAX_SIDE + 1, 1).write_to(&mut Cursor::new(&mut png), ImageFormat::Png).unwrap();
        assert!(clean(&png).is_none());
    }
}
