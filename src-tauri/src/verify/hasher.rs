use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use anyhow::Result;
use crc32fast::Hasher as Crc32Hasher;
use md5::{Digest as Md5Digest, Md5};
use sha1::Sha1;

/// Hashes calculados para un archivo (y opcionalmente su contenido interno si es .zip).
#[derive(Debug, Clone)]
pub struct FileHashes {
    pub size: u64,
    pub crc32: String,
    pub md5: String,
    pub sha1: String,
    pub inner_name: Option<String>,
    pub inner_size: Option<u64>,
    pub inner_crc32: Option<String>,
    pub inner_md5: Option<String>,
    pub inner_sha1: Option<String>,
}

fn hash_reader<R: Read>(mut reader: R) -> Result<(u64, String, String, String)> {
    let mut crc = Crc32Hasher::new();
    let mut md5 = Md5::new();
    let mut sha1 = Sha1::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut total = 0u64;

    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let chunk = &buf[..n];
        crc.update(chunk);
        md5.update(chunk);
        sha1.update(chunk);
        total += n as u64;
    }

    let crc32 = format!("{:08x}", crc.finalize());
    let md5_hex = hex::encode(md5.finalize());
    let sha1_hex = hex::encode(sha1.finalize());
    Ok((total, crc32, md5_hex, sha1_hex))
}

/// Determina si una entrada dentro de un ZIP es archivo auxiliar/basura (ej. `Vimm's Lair.txt`).
pub fn is_archive_junk(name: &str) -> bool {
    let low = name.to_lowercase();
    low.starts_with("__macosx/")
        || low.contains("/__macosx/")
        || low.ends_with(".txt")
        || low.ends_with(".nfo")
        || low.ends_with(".url")
        || low.ends_with(".md")
        || low.ends_with(".diz")
        || low.ends_with(".jpg")
        || low.ends_with(".jpeg")
        || low.ends_with(".png")
}

/// Calcula CRC32, MD5 y SHA1 en una sola pasada de lectura.
/// Si el archivo es `.zip` y contiene exactamente un archivo ROM no-basura, también hashea la ROM descomprimida.
pub fn compute_hashes(path: &Path) -> Result<FileHashes> {
    let file = File::open(path)?;
    let (size, crc32, md5, sha1) = hash_reader(BufReader::with_capacity(256 * 1024, file))?;

    let mut inner_name = None;
    let mut inner_size = None;
    let mut inner_crc32 = None;
    let mut inner_md5 = None;
    let mut inner_sha1 = None;

    let is_zip = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("zip"))
        .unwrap_or(false);

    if is_zip {
        if let Ok(zip_file) = File::open(path) {
            if let Ok(mut archive) = zip::ZipArchive::new(zip_file) {
                let mut candidate_idx = None;
                let mut file_count = 0usize;
                for i in 0..archive.len() {
                    if let Ok(entry) = archive.by_index(i) {
                        if entry.is_file() && !is_archive_junk(entry.name()) {
                            file_count += 1;
                            candidate_idx = Some(i);
                        }
                    }
                }
                if file_count == 1 {
                    if let Some(idx) = candidate_idx {
                        if let Ok(entry) = archive.by_index(idx) {
                            let name = entry.name().to_string();
                            if let Ok((isz, icrc, imd5, isha1)) = hash_reader(entry) {
                                inner_name = Some(name);
                                inner_size = Some(isz);
                                inner_crc32 = Some(icrc);
                                inner_md5 = Some(imd5);
                                inner_sha1 = Some(isha1);
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(FileHashes {
        size,
        crc32,
        md5,
        sha1,
        inner_name,
        inner_size,
        inner_crc32,
        inner_md5,
        inner_sha1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn hashes_archivo_plano() {
        let mut tmp = NamedTempFile::new().unwrap();
        tmp.write_all(b"ROMVault test payload").unwrap();
        let h = compute_hashes(tmp.path()).unwrap();
        assert_eq!(h.size, 21);
        assert_eq!(h.crc32.len(), 8);
        assert_eq!(h.md5.len(), 32);
        assert_eq!(h.sha1.len(), 40);
        assert!(h.inner_crc32.is_none());
    }

    #[test]
    fn hashes_archivo_dentro_de_zip() {
        let tmp = tempfile::Builder::new().suffix(".zip").tempfile().unwrap();
        {
            let mut zw = zip::ZipWriter::new(tmp.reopen().unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("Super Mario World (USA).sfc", opts).unwrap();
            zw.write_all(b"fake snes rom data").unwrap();
            zw.finish().unwrap();
        }
        let h = compute_hashes(tmp.path()).unwrap();
        assert_eq!(h.inner_name.as_deref(), Some("Super Mario World (USA).sfc"));
        assert!(h.inner_sha1.is_some());
        assert_ne!(h.sha1, h.inner_sha1.unwrap());
    }

    #[test]
    fn ignora_txt_basura_dentro_de_zip_al_hashear() {
        let tmp = tempfile::Builder::new().suffix(".zip").tempfile().unwrap();
        {
            let mut zw = zip::ZipWriter::new(tmp.reopen().unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("Mario Kart 64 (Europe).z64", opts).unwrap();
            zw.write_all(b"\x80\x37\x12\x40fake-n64-rom").unwrap();
            zw.start_file("Vimm's Lair.txt", opts).unwrap();
            zw.write_all(b"Downloaded from Vimm's Lair").unwrap();
            zw.finish().unwrap();
        }
        let h = compute_hashes(tmp.path()).unwrap();
        assert_eq!(h.inner_name.as_deref(), Some("Mario Kart 64 (Europe).z64"));
        assert!(h.inner_crc32.is_some());
    }
}
