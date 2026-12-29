//! Reads an Android package: what it is, and that its signature is genuine.
//!
//! Android checks the same before installing. Here it is known before anybody receives a file that no phone accepts.
//! The format is in <https://source.android.com/docs/security/features/apksigning/v2>.

use std::io::{Cursor, Read};

use ring::signature::{self, UnparsedPublicKey, VerificationAlgorithm};
use sha2::{Digest, Sha256, Sha512};

const PACKAGE: &str = "mx.aedesvision.field";
const V2: u32 = 0x7109_871a;
const V3: u32 = 0xf053_68c0;
const CHUNK: usize = 1024 * 1024;
/// The real one has a few kilobytes.
const LARGEST_MANIFEST: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Apk {
    /// `1.2.0`
    pub name: String,
    /// Android only installs a higher one over what the phone has.
    pub code: i64,
    /// SHA-256 of the certificate it is signed with.
    pub certificate: Vec<u8>,
}

/// Every problem is the code of what the screen explains.
pub fn read(file: &[u8]) -> Result<Apk, &'static str> {
    let certificate = certificate(file).ok_or("unsigned_app")?;
    let manifest = manifest(file).ok_or("not_an_app")?;
    if manifest.package != PACKAGE {
        return Err("other_app");
    }
    // A development version accepts servers without encryption and can be opened with a cable.
    if manifest.is_debuggable {
        return Err("development_app");
    }
    Ok(Apk { name: manifest.name, code: manifest.code, certificate })
}

// ---- Signature

/// A little-endian reader that never goes past the end.
#[derive(Clone, Copy)]
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, size: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(size)?;
        self.0 = rest;
        Some(taken)
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    /// What follows its own size.
    fn part(&mut self) -> Option<Bytes<'a>> {
        let size = self.u32()? as usize;
        self.take(size).map(Bytes)
    }
}

/// The parts of a signed file, in order.
struct Layout<'a> {
    entries: &'a [u8],
    signatures: &'a [u8],
    directory: &'a [u8],
    /// The end of the zip, as it was before the signatures were put in.
    end: Vec<u8>,
}

impl<'a> Layout<'a> {
    fn of(file: &'a [u8]) -> Option<Self> {
        // The end has 22 bytes and a comment, which Android builds leave empty.
        let end_at = file.len().checked_sub(22)?;
        let mut end = file[end_at..].to_vec();
        if end[..4] != *b"PK\x05\x06" {
            return None;
        }
        let directory_at = u32::from_le_bytes(end[16..20].try_into().ok()?) as usize;
        let directory = file.get(directory_at..end_at)?;
        let mut footer = Bytes(file.get(directory_at.checked_sub(24)?..directory_at)?);
        let size = usize::try_from(footer.u64()?).ok()?;
        if footer.0 != b"APK Sig Block 42" {
            return None;
        }
        let block_at = directory_at.checked_sub(size.checked_add(8)?)?;
        let mut block = Bytes(file.get(block_at..directory_at - 24)?);
        if usize::try_from(block.u64()?).ok()? != size {
            return None;
        }
        end[16..20].copy_from_slice(&u32::try_from(block_at).ok()?.to_le_bytes());
        Some(Self { entries: &file[..block_at], signatures: block.0, directory, end })
    }

    fn find(&self, wanted: u32) -> Option<Bytes<'a>> {
        let mut pairs = Bytes(self.signatures);
        while !pairs.0.is_empty() {
            let size = usize::try_from(pairs.u64()?).ok()?;
            let mut pair = Bytes(pairs.take(size)?);
            if pair.u32()? == wanted {
                return Some(pair);
            }
        }
        None
    }

    /// The digest of each megabyte, and then the digest of all of them.
    fn digest<D: Digest>(&self) -> Vec<u8> {
        let chunks: Vec<&[u8]> =
            [self.entries, self.directory, &self.end].into_iter().flat_map(|part| part.chunks(CHUNK)).collect();
        let size = |n: usize| u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes();
        let mut all = D::new_with_prefix([0x5a]);
        all.update(size(chunks.len()));
        for chunk in chunks {
            let mut one = D::new_with_prefix([0xa5]);
            one.update(size(chunk.len()));
            one.update(chunk);
            all.update(one.finalize());
        }
        all.finalize().to_vec()
    }
}

struct Method {
    algorithm: &'static dyn VerificationAlgorithm,
    is_512: bool,
}

fn method(id: u32) -> Option<Method> {
    let (algorithm, is_512): (&'static dyn VerificationAlgorithm, bool) = match id {
        0x0101 => (&signature::RSA_PSS_2048_8192_SHA256, false),
        0x0102 => (&signature::RSA_PSS_2048_8192_SHA512, true),
        0x0103 => (&signature::RSA_PKCS1_2048_8192_SHA256, false),
        0x0104 => (&signature::RSA_PKCS1_2048_8192_SHA512, true),
        0x0201 => (&signature::ECDSA_P256_SHA256_ASN1, false),
        _ => return None,
    };
    Some(Method { algorithm, is_512 })
}

/// The SHA-256 of the certificate, only when the signature covers the whole file.
fn certificate(file: &[u8]) -> Option<Vec<u8>> {
    let layout = Layout::of(file)?;
    // The newest scheme is the one that phones obey.
    let (mut block, is_v3) = match layout.find(V3) {
        Some(block) => (block, true),
        None => (layout.find(V2)?, false),
    };
    let mut signers = block.part()?;
    let mut signer = signers.part()?;
    // Several signers are for applications shared by several companies.
    if !signers.0.is_empty() {
        return None;
    }
    let signed = signer.part()?;
    if is_v3 {
        signer.take(8)?;
    }
    let mut signatures = signer.part()?;
    let public_key = signer.part()?.0;

    let mut content = signed;
    let mut digests = content.part()?;
    let certificate = content.part()?.part()?.0;
    // The key that signs has to be the one of the certificate.
    if public_key.is_empty() || !certificate.windows(public_key.len()).any(|part| part == public_key) {
        return None;
    }
    let mut is_genuine = false;
    while !signatures.0.is_empty() {
        let mut one = signatures.part()?;
        let id = one.u32()?;
        let Some(method) = method(id) else { continue };
        let key = UnparsedPublicKey::new(method.algorithm, key_bits(public_key)?);
        key.verify(signed.0, one.part()?.0).ok()?;
        let expected = loop {
            let mut digest = digests.part()?;
            if digest.u32()? == id {
                break digest.part()?.0;
            }
        };
        let found = if method.is_512 { layout.digest::<Sha512>() } else { layout.digest::<Sha256>() };
        if found != expected {
            return None;
        }
        is_genuine = true;
        break;
    }
    is_genuine.then(|| Sha256::digest(certificate).to_vec())
}

/// The key alone, out of the DER structure that says what kind it is: `SEQUENCE { SEQUENCE {..}, BIT STRING }`.
fn key_bits(info: &[u8]) -> Option<&[u8]> {
    fn open<'a>(bytes: &mut Bytes<'a>, tag: u8) -> Option<Bytes<'a>> {
        if bytes.take(1)? != [tag] {
            return None;
        }
        let first = usize::from(bytes.take(1)?[0]);
        let size = match first {
            0..=0x7f => first,
            0x81..=0x83 => bytes.take(first - 0x80)?.iter().fold(0, |size, byte| size << 8 | usize::from(*byte)),
            _ => return None,
        };
        bytes.take(size).map(Bytes)
    }
    let mut info = open(&mut Bytes(info), 0x30)?;
    open(&mut info, 0x30)?;
    // The first byte says how many bits of the last one are not used: none.
    open(&mut info, 0x03)?.0.strip_prefix(&[0])
}

// ---- Manifest

#[derive(Default)]
struct Manifest {
    package: String,
    name: String,
    code: i64,
    is_debuggable: bool,
}

const TEXT: u16 = 0x0001;
const RESOURCES: u16 = 0x0180;
const OPENING: u16 = 0x0102;
const VERSION_CODE: u32 = 0x0101_021b;
const VERSION_NAME: u32 = 0x0101_021c;
const DEBUGGABLE: u32 = 0x0101_000f;

fn manifest(file: &[u8]) -> Option<Manifest> {
    let mut zip = zip::ZipArchive::new(Cursor::new(file)).ok()?;
    let mut binary = Vec::new();
    zip.by_name("AndroidManifest.xml").ok()?.take(LARGEST_MANIFEST).read_to_end(&mut binary).ok()?;
    parse(&binary)
}

/// The compiled XML of Android: pieces that say their kind and size.
fn parse(binary: &[u8]) -> Option<Manifest> {
    let mut texts = Vec::new();
    let mut resources = Vec::new();
    let mut found = Manifest::default();
    let mut rest = binary.get(8..)?;
    while rest.len() >= 8 {
        let mut head = Bytes(rest);
        let (kind, _, size) = (head.u16()?, head.u16()?, head.u32()? as usize);
        let piece = rest.get(..size).filter(|piece| piece.len() >= 8)?;
        match kind {
            TEXT => texts = read_texts(piece)?,
            RESOURCES => {
                let mut ids = Bytes(&piece[8..]);
                while let Some(id) = ids.u32() {
                    resources.push(id);
                }
            }
            OPENING => read_element(piece, &texts, &resources, &mut found)?,
            _ => {}
        }
        rest = &rest[size..];
    }
    (!found.package.is_empty() && !found.name.is_empty() && found.code > 0).then_some(found)
}

fn read_texts(piece: &[u8]) -> Option<Vec<String>> {
    let mut head = Bytes(&piece[8..]);
    let (count, _, flags, start) = (head.u32()?, head.u32()?, head.u32()?, head.u32()? as usize);
    let is_utf8 = flags & 0x100 != 0;
    let mut offsets = Bytes(piece.get(28..)?);
    // As many as fit, whatever the file says.
    let count = (count as usize).min(piece.len() / 4);
    (0..count)
        .map(|_| {
            let mut text = Bytes(piece.get(start.checked_add(offsets.u32()? as usize)?..)?);
            if is_utf8 {
                short(&mut text)?;
                let size = short(&mut text)?;
                return Some(String::from_utf8_lossy(text.take(size)?).into_owned());
            }
            let size = usize::from(text.u16()?);
            // Longer ones than this are not used here.
            let size = if size & 0x8000 == 0 { size } else { 0 };
            let units: Vec<u16> = text.take(size * 2)?.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            Some(String::from_utf16_lossy(&units))
        })
        .collect()
}

/// A length of one or two bytes.
fn short(bytes: &mut Bytes) -> Option<usize> {
    let first = usize::from(bytes.take(1)?[0]);
    if first & 0x80 == 0 { Some(first) } else { Some((first & 0x7f) << 8 | usize::from(bytes.take(1)?[0])) }
}

fn read_element(piece: &[u8], texts: &[String], resources: &[u32], found: &mut Manifest) -> Option<()> {
    let mut head = Bytes(piece.get(16..)?);
    let text = |index: u32| texts.get(index as usize).cloned();
    let (_, element) = (head.u32()?, text(head.u32()?)?);
    let (start, size, count) = (head.u16()?, head.u16()?, head.u16()?);
    if !matches!(&*element, "manifest" | "application") {
        return Some(());
    }
    for i in 0..usize::from(count) {
        let mut one = Bytes(piece.get(16 + usize::from(start) + i * usize::from(size)..)?);
        let (_, name, raw, _, value) = (one.u32()?, one.u32()?, one.u32()?, one.u32()?, one.u32()?);
        match resources.get(name as usize).copied() {
            Some(VERSION_CODE) => found.code = i64::from(value),
            Some(VERSION_NAME) => found.name = text(raw)?,
            Some(DEBUGGABLE) => found.is_debuggable = value != 0,
            None if text(name)? == "package" => found.package = text(raw)?,
            _ => {}
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const FIRST: &[u8] = include_bytes!("../tests/apk/v1.apk");

    #[test]
    fn a_signed_application_says_what_it_is() {
        let apk = read(FIRST).unwrap();
        assert_eq!((&*apk.name, apk.code), ("1.0.0", 1_000_000));
        // Known value: apksigner verify --print-certs
        let certificate: String = apk.certificate.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(certificate, "bf71a50f683045af42ec12f6246dc27962f07137a5adfe3e37ecf869a920d32f");
        assert_eq!(read(include_bytes!("../tests/apk/v2.apk")).unwrap().certificate, apk.certificate);
        assert_ne!(read(include_bytes!("../tests/apk/stranger.apk")).unwrap().certificate, apk.certificate);
    }

    #[test]
    fn what_no_phone_would_install_is_refused() {
        assert_eq!(read(include_bytes!("../tests/apk/other.apk")), Err("other_app"));
        assert_eq!(read(include_bytes!("../tests/apk/debug.apk")), Err("development_app"));
        for wrong in [&b""[..], b"<html>", &FIRST[..FIRST.len() - 1]] {
            assert_eq!(read(wrong), Err("unsigned_app"));
        }
    }

    /// Whatever byte changes, either the signature notices or the file no longer opens. Nothing panics.
    #[test]
    fn a_changed_file_is_never_accepted_as_genuine() {
        let genuine = read(FIRST).unwrap();
        for at in 0..FIRST.len() {
            let mut changed = FIRST.to_vec();
            changed[at] ^= 0x55;
            // The padding between signatures is not signed, and says nothing.
            if let Ok(read) = read(&changed) {
                assert_eq!(read, genuine, "byte {at}");
            }
        }
        for size in (0..FIRST.len()).step_by(7) {
            assert!(read(&FIRST[..size]).is_err());
        }
    }
}
