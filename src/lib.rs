// SPDX-License-Identifier: AGPL-3.0-or-later
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};
pub const LIMIT: usize = 16 * 1024 * 1024;
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Document {
    pub id: String,
    pub title: String,
    pub bytes: u64,
    pub media_type: String,
    pub status: String,
}
#[derive(Debug)]
pub enum Error {
    Invalid,
    TooLarge,
    Missing,
    Integrity,
    Io(io::Error),
}
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
pub type Result<T> = std::result::Result<T, Error>;
pub struct Store {
    root: PathBuf,
}
fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn valid_id(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn media(data: &[u8]) -> Result<&'static str> {
    if data.starts_with(b"%PDF-") {
        Ok("application/pdf")
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Ok("image/png")
    } else if data.starts_with(&[0xff, 0xd8, 0xff]) {
        Ok("image/jpeg")
    } else if !data.is_empty() && std::str::from_utf8(data).is_ok() && !data.contains(&0) {
        Ok("text/plain")
    } else {
        Err(Error::Invalid)
    }
}
fn private_dir(path: &Path) -> Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    let m = fs::symlink_metadata(path)?;
    if !m.is_dir() || m.permissions().mode() & 0o077 != 0 {
        return Err(Error::Invalid);
    }
    Ok(())
}
fn write(path: &Path, data: &[u8]) -> Result<()> {
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(data)?;
    f.sync_all()?;
    Ok(())
}
fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let m = fs::symlink_metadata(path).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            Error::Missing
        } else {
            e.into()
        }
    })?;
    if !m.is_file() || m.len() > limit as u64 {
        return Err(Error::Integrity);
    }
    let mut b = Vec::new();
    File::open(path)?
        .take((limit + 1) as u64)
        .read_to_end(&mut b)?;
    if b.len() > limit {
        return Err(Error::Integrity);
    }
    Ok(b)
}
impl Store {
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref();
        private_dir(root)?;
        let root = root.canonicalize()?;
        private_dir(&root.join("objects"))?;
        private_dir(&root.join("staging"))?;
        Ok(Self { root })
    }
    fn object(&self, id: &str) -> Result<PathBuf> {
        if !valid_id(id) {
            return Err(Error::Invalid);
        }
        let p = self.root.join("objects").join(id);
        let m = fs::symlink_metadata(&p).map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                Error::Missing
            } else {
                e.into()
            }
        })?;
        if !m.is_dir() {
            return Err(Error::Integrity);
        }
        Ok(p)
    }
    pub fn import(&self, title: &str, data: &[u8]) -> Result<(Document, bool)> {
        if data.len() > LIMIT {
            return Err(Error::TooLarge);
        }
        if title.trim().is_empty()
            || title.len() > 255
            || title
                .chars()
                .any(|c| c.is_control() || c == '/' || c == '\\')
        {
            return Err(Error::Invalid);
        }
        let media_type = media(data)?;
        let id = hash(data);
        let doc = Document {
            id: id.clone(),
            title: title.to_owned(),
            bytes: data.len() as u64,
            media_type: media_type.to_owned(),
            status: "unreviewed".into(),
        };
        let dest = self.root.join("objects").join(&id);
        match self.verify(&id) {
            Ok(existing) => return Ok((existing, false)),
            Err(Error::Missing) if !dest.exists() => {}
            Err(e) => return Err(e),
        }
        let stage = tempfile::Builder::new()
            .prefix("ingest-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(self.root.join("staging"))?;
        write(&stage.path().join("original"), data)?;
        write(
            &stage.path().join("metadata.json"),
            &serde_json::to_vec(&doc).map_err(|_| Error::Integrity)?,
        )?;
        File::open(stage.path())?.sync_all()?;
        match fs::rename(stage.path(), &dest) {
            Ok(()) => {
                File::open(self.root.join("objects"))?.sync_all()?;
                File::open(self.root.join("staging"))?.sync_all()?;
                Ok((doc, true))
            }
            Err(e) => {
                if dest.exists() {
                    Ok((self.verify(&id)?, false))
                } else {
                    Err(e.into())
                }
            }
        }
    }
    pub fn get(&self, id: &str) -> Result<Document> {
        let p = self.object(id)?;
        let b = read_bounded(&p.join("metadata.json"), 4096)?;
        let d: Document = serde_json::from_slice(&b).map_err(|_| Error::Integrity)?;
        if d.id != id || d.bytes > LIMIT as u64 || d.status != "unreviewed" {
            return Err(Error::Integrity);
        }
        Ok(d)
    }
    pub fn verify(&self, id: &str) -> Result<Document> {
        let d = self.get(id)?;
        let b = read_bounded(&self.object(id)?.join("original"), LIMIT)?;
        if hash(&b) != id
            || b.len() as u64 != d.bytes
            || media(&b).map_err(|_| Error::Integrity)? != d.media_type
        {
            return Err(Error::Integrity);
        }
        Ok(d)
    }
    pub fn list(&self) -> Result<Vec<Document>> {
        let mut docs = Vec::new();
        for e in fs::read_dir(self.root.join("objects"))? {
            let e = e?;
            let id = e.file_name().into_string().map_err(|_| Error::Integrity)?;
            docs.push(self.get(&id)?);
        }
        docs.sort_by(|a, b| a.title.cmp(&b.title).then(a.id.cmp(&b.id)));
        Ok(docs)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_nonprivate_root() {
        let t = tempfile::tempdir().unwrap();
        fs::set_permissions(t.path(), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(Store::open(t.path()), Err(Error::Invalid)));
    }
    #[test]
    fn persistence_and_dedup() {
        let t = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let s = Store::open(t.path()).unwrap();
        let (d, new) = s.import("record.txt", b"synthetic record").unwrap();
        assert!(new);
        assert!(!s.import("other.txt", b"synthetic record").unwrap().1);
        assert_eq!(Store::open(t.path()).unwrap().verify(&d.id).unwrap(), d);
        assert_eq!(s.list().unwrap().len(), 1)
    }
    #[test]
    fn corruption_detected() {
        let t = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let s = Store::open(t.path()).unwrap();
        let (d, _) = s.import("record.txt", b"synthetic").unwrap();
        fs::write(s.object(&d.id).unwrap().join("original"), b"changed").unwrap();
        assert!(matches!(s.verify(&d.id), Err(Error::Integrity)));
        assert!(s.import("record.txt", b"synthetic").is_err());
    }
    #[test]
    fn bounds_and_names() {
        let t = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let s = Store::open(t.path()).unwrap();
        for name in ["", "../file", "x\\y", "bad\nname"] {
            assert!(s.import(name, b"abc").is_err())
        }
        assert!(matches!(
            s.import("large", &vec![0; LIMIT + 1]),
            Err(Error::TooLarge)
        ));
        assert!(s.get("../file").is_err());
        assert!(s.import("bad", &[0, 255]).is_err());
        assert!(s.list().unwrap().is_empty())
    }
    #[test]
    fn concurrent_dedup() {
        let t = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let root = t.path().to_owned();
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let root = root.clone();
                std::thread::spawn(move || {
                    Store::open(root)
                        .unwrap()
                        .import("same.txt", b"same")
                        .unwrap()
                        .1
                })
            })
            .collect();
        assert_eq!(
            handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .filter(|x| *x)
                .count(),
            1
        );
        assert_eq!(Store::open(t.path()).unwrap().list().unwrap().len(), 1)
    }
}
