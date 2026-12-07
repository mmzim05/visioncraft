use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use visioncore::Job;

use crate::error::PackageError;
use crate::hash::{Hash, hash_bytes};
use crate::manifest::{JOB_PATH, Manifest};

/// How many activated packages a store keeps for rollback.
pub const RETAINED: usize = 5;

/// The largest file a bundle may contain.
const MAX_OBJECT_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// A content-addressed store on disk: every file lives under the hash of its content, and a
/// manifest names the files of a package. The store also remembers which package is active,
/// the last few that were active (for rollback by hand), and a deploy log.
///
/// ```text
/// objects/ab/cdef...   files by hash
/// manifests/<id>.json  manifests by package identity
/// state/active         the active package
/// state/history        recently active packages, newest first
/// state/deploy.log     one line per activation and rollback
/// ```
pub struct Store {
    root: PathBuf,
}

fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), PackageError> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let temporary = path.with_extension(format!("tmp{}", std::process::id()));
    fs::write(&temporary, bytes)?;
    fs::rename(&temporary, path)?;
    Ok(())
}

impl Store {
    /// Opens the store in a folder, creating it when it does not exist.
    pub fn open(root: &Path) -> Result<Self, PackageError> {
        fs::create_dir_all(root.join("objects"))?;
        fs::create_dir_all(root.join("manifests"))?;
        fs::create_dir_all(root.join("state"))?;
        Ok(Self {
            root: root.to_path_buf(),
        })
    }

    fn object_path(&self, hash: &Hash) -> PathBuf {
        self.root
            .join("objects")
            .join(hash.prefix())
            .join(&hash.to_string()[2..])
    }

    fn manifest_path(&self, id: &Hash) -> PathBuf {
        self.root.join("manifests").join(format!("{id}.json"))
    }

    fn state_path(&self, name: &str) -> PathBuf {
        self.root.join("state").join(name)
    }

    /// Stores some content and returns its hash.
    pub fn put(&self, bytes: &[u8]) -> Result<Hash, PackageError> {
        let hash = hash_bytes(bytes);
        if !self.has(&hash) {
            write_atomically(&self.object_path(&hash), bytes)?;
        }
        Ok(hash)
    }

    /// Stores content that arrives with a claimed hash, such as an upload. Fails when the
    /// content does not match.
    pub fn put_verified(&self, hash: Hash, bytes: &[u8]) -> Result<(), PackageError> {
        if hash_bytes(bytes) != hash {
            return Err(PackageError::Corrupt(hash));
        }
        self.put(bytes).map(|_| ())
    }

    /// Whether the store holds this content.
    pub fn has(&self, hash: &Hash) -> bool {
        self.object_path(hash).is_file()
    }

    /// Reads content back and checks it against its hash.
    pub fn get(&self, hash: &Hash) -> Result<Vec<u8>, PackageError> {
        let bytes = fs::read(self.object_path(hash)).map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => PackageError::Missing(*hash),
            _ => PackageError::Io(error),
        })?;
        if hash_bytes(&bytes) == *hash {
            Ok(bytes)
        } else {
            Err(PackageError::Corrupt(*hash))
        }
    }

    /// The files of a manifest that this store does not hold yet: what a deploy has to send.
    pub fn missing(&self, manifest: &Manifest) -> Vec<Hash> {
        let wanted: BTreeSet<Hash> = manifest.files.values().copied().collect();
        wanted.into_iter().filter(|hash| !self.has(hash)).collect()
    }

    /// Stores a manifest and returns the package identity.
    pub fn put_manifest(&self, manifest: &Manifest) -> Result<Hash, PackageError> {
        let id = manifest.id()?;
        write_atomically(&self.manifest_path(&id), manifest.to_json()?.as_bytes())?;
        Ok(id)
    }

    /// Reads a manifest by package identity and checks it is what the identity says.
    pub fn manifest(&self, id: &Hash) -> Result<Manifest, PackageError> {
        let text =
            fs::read_to_string(self.manifest_path(id)).map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => PackageError::Missing(*id),
                _ => PackageError::Io(error),
            })?;
        let manifest = Manifest::from_json(&text)?;
        if manifest.id()? == *id {
            Ok(manifest)
        } else {
            Err(PackageError::Corrupt(*id))
        }
    }

    /// Stores every file and the manifest of a package built locally.
    pub fn add_package(
        &self,
        manifest: &Manifest,
        objects: &std::collections::BTreeMap<Hash, Vec<u8>>,
    ) -> Result<Hash, PackageError> {
        for (hash, bytes) in objects {
            self.put_verified(*hash, bytes)?;
        }
        if let Some(hash) = self.missing(manifest).first() {
            return Err(PackageError::Missing(*hash));
        }
        self.put_manifest(manifest)
    }

    /// The job of a package.
    pub fn job(&self, manifest: &Manifest) -> Result<Job, PackageError> {
        let hash = manifest.files.get(JOB_PATH).ok_or(PackageError::NoJob)?;
        let text = String::from_utf8(self.get(hash)?)
            .map_err(|error| PackageError::Invalid(error.to_string()))?;
        Job::from_json(&text).map_err(|error| PackageError::Invalid(error.to_string()))
    }

    fn append_log(&self, event: &str, id: &Hash) -> Result<(), PackageError> {
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.state_path("deploy.log"))?;
        writeln!(file, "{seconds} {event} {id}")?;
        Ok(())
    }

    /// The deploy log, oldest line first. Each line is the time in seconds since 1970, the
    /// event (`activate` or `rollback`) and the package identity.
    pub fn log(&self) -> Result<Vec<String>, PackageError> {
        match fs::read_to_string(self.state_path("deploy.log")) {
            Ok(text) => Ok(text.lines().map(str::to_owned).collect()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error.into()),
        }
    }

    fn read_hashes(&self, name: &str) -> Result<Vec<Hash>, PackageError> {
        match fs::read_to_string(self.state_path(name)) {
            Ok(text) => text
                .lines()
                .filter(|line| !line.is_empty())
                .map(str::parse)
                .collect(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error.into()),
        }
    }

    /// The active package, if any.
    pub fn active(&self) -> Result<Option<Hash>, PackageError> {
        Ok(self.read_hashes("active")?.first().copied())
    }

    /// The packages that were active recently, newest first, at most [`RETAINED`].
    pub fn history(&self) -> Result<Vec<Hash>, PackageError> {
        self.read_hashes("history")
    }

    fn check_complete(&self, id: &Hash) -> Result<(), PackageError> {
        let manifest = self.manifest(id)?;
        match self.missing(&manifest).first() {
            Some(hash) => Err(PackageError::Missing(*hash)),
            None => Ok(()),
        }
    }

    /// Makes a package the active one. Fails when its manifest or any of its files is not
    /// in the store, so a half-sent package never becomes active.
    pub fn activate(&self, id: &Hash) -> Result<(), PackageError> {
        self.check_complete(id)?;
        let mut history = self.history()?;
        history.retain(|old| old != id);
        history.insert(0, *id);
        history.truncate(RETAINED);
        let text: String = history.iter().map(|hash| format!("{hash}\n")).collect();
        write_atomically(&self.state_path("history"), text.as_bytes())?;
        write_atomically(&self.state_path("active"), format!("{id}\n").as_bytes())?;
        self.append_log("activate", id)
    }

    /// Makes an earlier package the active one again. It must still be among the retained
    /// ones. The studio offers this by hand: a failed activation is never rolled back
    /// automatically.
    pub fn rollback(&self, id: &Hash) -> Result<(), PackageError> {
        if !self.history()?.contains(id) {
            return Err(PackageError::NotRetained(*id));
        }
        self.check_complete(id)?;
        write_atomically(&self.state_path("active"), format!("{id}\n").as_bytes())?;
        self.append_log("rollback", id)
    }

    /// Deletes manifests and files that no retained package needs. Returns how many files
    /// were deleted.
    pub fn prune(&self) -> Result<usize, PackageError> {
        let keep = self.history()?;
        let mut needed = BTreeSet::new();
        for id in &keep {
            needed.extend(self.manifest(id)?.files.values().copied());
        }
        for entry in fs::read_dir(self.root.join("manifests"))? {
            let path = entry?.path();
            let stem = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .and_then(|stem| stem.parse::<Hash>().ok());
            if stem.is_none_or(|id| !keep.contains(&id)) {
                fs::remove_file(&path)?;
            }
        }
        let mut removed = 0;
        for folder in fs::read_dir(self.root.join("objects"))? {
            let folder = folder?.path();
            if !folder.is_dir() {
                continue;
            }
            let prefix = folder
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .to_owned();
            for file in fs::read_dir(&folder)? {
                let path = file?.path();
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or_default();
                let hash = format!("{prefix}{name}").parse::<Hash>().ok();
                if hash.is_none_or(|hash| !needed.contains(&hash)) {
                    fs::remove_file(&path)?;
                    removed += 1;
                }
            }
        }
        Ok(removed)
    }

    /// Writes a package as an offline bundle: a zip file with `manifest.json` and one file
    /// per content under `objects/<hash>`.
    pub fn export_bundle<W: Write + Seek>(&self, id: &Hash, writer: W) -> Result<(), PackageError> {
        let manifest = self.manifest(id)?;
        let invalid = |error: zip::result::ZipError| PackageError::Invalid(error.to_string());
        let mut zip = zip::ZipWriter::new(writer);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("manifest.json", options).map_err(invalid)?;
        zip.write_all(manifest.to_json()?.as_bytes())?;
        let wanted: BTreeSet<Hash> = manifest.files.values().copied().collect();
        for hash in wanted {
            zip.start_file(format!("objects/{hash}"), options)
                .map_err(invalid)?;
            zip.write_all(&self.get(&hash)?)?;
        }
        zip.finish().map_err(invalid)?;
        Ok(())
    }

    /// Reads an offline bundle into the store and returns the package identity. Every file
    /// is checked against its hash, and the bundle must hold every file its manifest names.
    pub fn import_bundle<R: Read + Seek>(&self, reader: R) -> Result<Hash, PackageError> {
        let invalid = |error: zip::result::ZipError| PackageError::Invalid(error.to_string());
        let mut zip = zip::ZipArchive::new(reader).map_err(invalid)?;
        let mut text = String::new();
        zip.by_name("manifest.json")
            .map_err(invalid)?
            .take(1024 * 1024)
            .read_to_string(&mut text)?;
        let manifest = Manifest::from_json(&text)?;
        for index in 0..zip.len() {
            let mut entry = zip.by_index(index).map_err(invalid)?;
            let name = entry.name().map_err(invalid)?.into_owned();
            let Some(hash) = name
                .strip_prefix("objects/")
                .and_then(|name| name.parse::<Hash>().ok())
            else {
                continue;
            };
            let mut bytes = Vec::new();
            (&mut entry)
                .take(MAX_OBJECT_BYTES + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX_OBJECT_BYTES {
                return Err(PackageError::Invalid(
                    "a file in the bundle is too large".to_owned(),
                ));
            }
            self.put_verified(hash, &bytes)?;
        }
        if let Some(hash) = self.missing(&manifest).first() {
            return Err(PackageError::Missing(*hash));
        }
        self.put_manifest(&manifest)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::manifest::PackageBuilder;

    fn temp(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("package-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        path
    }

    fn package(
        files: &[(&str, &str)],
    ) -> Result<(Manifest, std::collections::BTreeMap<Hash, Vec<u8>>), PackageError> {
        let mut builder = PackageBuilder::new();
        builder.add_job(&Job::new("test"))?;
        for (path, content) in files {
            builder.add_file(path, content.as_bytes().to_vec())?;
        }
        Ok(builder.build())
    }

    #[test]
    fn content_is_stored_by_hash_and_checked_on_the_way_back() -> Result<(), PackageError> {
        let root = temp("content");
        let store = Store::open(&root)?;
        let hash = store.put(b"hello")?;
        assert_eq!(store.get(&hash)?, b"hello");
        assert!(store.put_verified(hash_bytes(b"other"), b"hello").is_err());
        fs::write(store.object_path(&hash), b"tampered")?;
        assert!(matches!(store.get(&hash), Err(PackageError::Corrupt(_))));
        assert!(matches!(
            store.get(&hash_bytes(b"never stored")),
            Err(PackageError::Missing(_))
        ));
        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn a_deploy_sends_only_the_files_the_store_lacks() -> Result<(), PackageError> {
        let root = temp("delta");
        let store = Store::open(&root)?;
        let (first, objects) = package(&[("model.bin", "weights one")])?;
        store.add_package(&first, &objects)?;
        let (second, more) = package(&[
            ("model.bin", "weights one"),
            ("template.png", "new picture"),
        ])?;
        let missing = store.missing(&second);
        assert_eq!(missing, vec![hash_bytes(b"new picture")]);
        assert!(
            store
                .add_package(&second, &std::collections::BTreeMap::new())
                .is_err()
        );
        store.add_package(&second, &more)?;
        assert!(store.missing(&second).is_empty());
        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn activation_needs_a_complete_package_and_keeps_a_history_and_a_log()
    -> Result<(), PackageError> {
        let root = temp("activate");
        let store = Store::open(&root)?;
        let mut ids = Vec::new();
        for index in 0..7 {
            let (manifest, objects) = package(&[("data.txt", &format!("version {index}"))])?;
            let id = store.add_package(&manifest, &objects)?;
            store.activate(&id)?;
            ids.push(id);
        }
        assert_eq!(store.active()?, ids.last().copied());
        let history = store.history()?;
        assert_eq!(history.len(), RETAINED);
        assert_eq!(history[0], ids[6]);
        assert_eq!(store.log()?.len(), 7);

        let (half, _) = package(&[("data.txt", "never uploaded")])?;
        let half_id = store.put_manifest(&half)?;
        assert!(matches!(
            store.activate(&half_id),
            Err(PackageError::Missing(_))
        ));
        assert_eq!(
            store.active()?,
            ids.last().copied(),
            "a failed activation changes nothing"
        );
        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn rollback_works_only_for_retained_packages() -> Result<(), PackageError> {
        let root = temp("rollback");
        let store = Store::open(&root)?;
        let mut ids = Vec::new();
        for index in 0..7 {
            let (manifest, objects) = package(&[("data.txt", &format!("v{index}"))])?;
            let id = store.add_package(&manifest, &objects)?;
            store.activate(&id)?;
            ids.push(id);
        }
        store.rollback(&ids[4])?;
        assert_eq!(store.active()?, Some(ids[4]));
        assert!(matches!(
            store.rollback(&ids[0]),
            Err(PackageError::NotRetained(_))
        ));
        assert_eq!(
            store.log()?.last().map(|line| line.contains("rollback")),
            Some(true)
        );
        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn prune_deletes_what_no_retained_package_needs() -> Result<(), PackageError> {
        let root = temp("prune");
        let store = Store::open(&root)?;
        let mut last = None;
        for index in 0..7 {
            let (manifest, objects) = package(&[("data.txt", &format!("v{index}"))])?;
            let id = store.add_package(&manifest, &objects)?;
            store.activate(&id)?;
            last = Some(id);
        }
        let removed = store.prune()?;
        // Two packages fell out of the history; each had its own data file and job is shared.
        assert_eq!(removed, 2);
        let id = last.ok_or(PackageError::NoJob)?;
        assert!(store.missing(&store.manifest(&id)?).is_empty());
        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn a_bundle_moves_a_package_to_another_store() -> Result<(), PackageError> {
        let (from_root, to_root) = (temp("bundle-from"), temp("bundle-to"));
        let (from, to) = (Store::open(&from_root)?, Store::open(&to_root)?);
        let (manifest, objects) =
            package(&[("model.bin", "weights"), ("template.png", "picture")])?;
        let id = from.add_package(&manifest, &objects)?;
        let mut bundle = Cursor::new(Vec::new());
        from.export_bundle(&id, &mut bundle)?;
        let imported = to.import_bundle(Cursor::new(bundle.into_inner()))?;
        assert_eq!(imported, id);
        to.activate(&imported)?;
        assert_eq!(to.job(&to.manifest(&imported)?)?.name, "test");
        let _ = fs::remove_dir_all(&from_root);
        let _ = fs::remove_dir_all(&to_root);
        Ok(())
    }

    #[test]
    fn a_damaged_or_incomplete_bundle_is_refused() -> Result<(), PackageError> {
        let (from_root, to_root) = (temp("bad-from"), temp("bad-to"));
        let (from, to) = (Store::open(&from_root)?, Store::open(&to_root)?);
        let (manifest, objects) = package(&[("model.bin", "weights")])?;
        let id = from.add_package(&manifest, &objects)?;
        // A bundle whose manifest names a file the bundle does not hold.
        let mut incomplete = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut incomplete);
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("manifest.json", options)
                .map_err(|e| PackageError::Invalid(e.to_string()))?;
            zip.write_all(manifest.to_json()?.as_bytes())?;
            zip.finish()
                .map_err(|e| PackageError::Invalid(e.to_string()))?;
        }
        assert!(matches!(
            to.import_bundle(Cursor::new(incomplete.into_inner())),
            Err(PackageError::Missing(_))
        ));
        // A bundle with a file whose content does not match its name.
        let mut forged = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut forged);
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("manifest.json", options)
                .map_err(|e| PackageError::Invalid(e.to_string()))?;
            zip.write_all(manifest.to_json()?.as_bytes())?;
            let hash = hash_bytes(b"weights");
            zip.start_file(format!("objects/{hash}"), options)
                .map_err(|e| PackageError::Invalid(e.to_string()))?;
            zip.write_all(b"not the weights")?;
            zip.finish()
                .map_err(|e| PackageError::Invalid(e.to_string()))?;
        }
        assert!(matches!(
            to.import_bundle(Cursor::new(forged.into_inner())),
            Err(PackageError::Corrupt(_))
        ));
        assert!(to.manifest(&id).is_err(), "nothing was stored");
        let _ = fs::remove_dir_all(&from_root);
        let _ = fs::remove_dir_all(&to_root);
        Ok(())
    }
}
