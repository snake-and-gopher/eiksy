use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

/// Keep remote path components out of the local destination and never replace a file.
pub fn save(directory: &Path, remote: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let name = remote.rsplit('/').next().unwrap_or_default();
    if matches!(name, "" | "." | "..")
        || name.contains(['\\', ':'])
        || name.chars().any(char::is_control)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid remote filename",
        ));
    }
    fs::create_dir_all(directory)?;
    let mut temp = tempfile::NamedTempFile::new_in(directory)?;
    temp.write_all(bytes)?;
    temp.flush()?;
    for number in 0..100 {
        let path = directory.join(if number == 0 {
            format!("Eiksy-{name}")
        } else {
            format!("Eiksy-{number}-{name}")
        });
        match temp.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => temp = e.file,
            Err(e) => return Err(e.error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "Too many copies of this download",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saves_only_in_downloads_without_overwriting() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("Downloads");
        let first = save(&dir, "../remote/data.bin", &[0, 255]).unwrap();
        let second = save(&dir, "data.bin", b"new").unwrap();
        assert_eq!(first, dir.join("Eiksy-data.bin"));
        assert_eq!(fs::read(first).unwrap(), [0, 255]);
        assert_eq!(fs::read(second).unwrap(), b"new");
        for invalid in ["..", "a/", r"..\x", "x:stream", "a\nb"] {
            assert!(save(&dir, invalid, b"").is_err());
        }
    }
}
