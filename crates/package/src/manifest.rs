use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use visioncore::Job;

use crate::error::PackageError;
use crate::hash::{Hash, hash_bytes};

/// The version of the manifest format this build writes and reads.
pub const MANIFEST_VERSION: u32 = 1;

/// The path of the job file in a package.
pub const JOB_PATH: &str = "job.json";

/// What a package holds: a map from file paths to the hashes of their content.
///
/// The hash of the manifest text is the package's identity, so two packages with the same
/// files have the same identity, and a deploy only has to send the files the runtime lacks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// Version of the manifest format.
    pub schema_version: u32,
    /// The files by path, with `/` between folders.
    pub files: BTreeMap<String, Hash>,
}

/// Checks that a path is relative, uses `/`, and does not climb out with `..`.
pub fn check_path(path: &str) -> Result<(), PackageError> {
    let bad = path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains(':')
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..");
    if bad {
        Err(PackageError::BadPath(path.to_owned()))
    } else {
        Ok(())
    }
}

impl Manifest {
    /// The manifest as deterministic JSON.
    pub fn to_json(&self) -> Result<String, PackageError> {
        serde_json::to_string_pretty(self)
            .map(|mut text| {
                text.push('\n');
                text
            })
            .map_err(|error| PackageError::Invalid(error.to_string()))
    }

    /// Reads a manifest and checks its version and its paths.
    pub fn from_json(text: &str) -> Result<Self, PackageError> {
        let invalid = |error: serde_json::Error| PackageError::Invalid(error.to_string());
        let raw: serde_json::Value = serde_json::from_str(text).map_err(invalid)?;
        if let Some(found) = raw
            .get("schema_version")
            .and_then(serde_json::Value::as_u64)
            && found > u64::from(MANIFEST_VERSION)
        {
            return Err(PackageError::TooNew {
                found: u32::try_from(found).unwrap_or(u32::MAX),
                supported: MANIFEST_VERSION,
            });
        }
        let manifest: Self = serde_json::from_value(raw).map_err(invalid)?;
        for path in manifest.files.keys() {
            check_path(path)?;
        }
        Ok(manifest)
    }

    /// The package identity: the hash of the manifest text.
    pub fn id(&self) -> Result<Hash, PackageError> {
        Ok(hash_bytes(self.to_json()?.as_bytes()))
    }
}

/// Collects the files of a package and produces its manifest.
#[derive(Default)]
pub struct PackageBuilder {
    files: BTreeMap<String, Vec<u8>>,
}

impl PackageBuilder {
    /// An empty package.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a file. Fails when the path is not allowed.
    pub fn add_file(&mut self, path: &str, bytes: Vec<u8>) -> Result<&mut Self, PackageError> {
        check_path(path)?;
        self.files.insert(path.to_owned(), bytes);
        Ok(self)
    }

    /// Adds the job as `job.json`.
    pub fn add_job(&mut self, job: &Job) -> Result<&mut Self, PackageError> {
        let text = job
            .to_json()
            .map_err(|error| PackageError::Invalid(error.to_string()))?;
        self.add_file(JOB_PATH, text.into_bytes())
    }

    /// The manifest and the contents by hash.
    pub fn build(self) -> (Manifest, BTreeMap<Hash, Vec<u8>>) {
        let mut files = BTreeMap::new();
        let mut objects = BTreeMap::new();
        for (path, bytes) in self.files {
            let hash = hash_bytes(&bytes);
            files.insert(path, hash);
            objects.insert(hash, bytes);
        }
        (
            Manifest {
                schema_version: MANIFEST_VERSION,
                files,
            },
            objects,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_must_stay_inside_the_package() {
        for good in ["job.json", "models/a.bin", "tools/x86_64/lib.so"] {
            assert!(check_path(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "/etc/passwd",
            "../x",
            "a/../b",
            "a//b",
            "a\\b",
            "C:/x",
            "./x",
            "a/",
        ] {
            assert!(check_path(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_same_files_give_the_same_identity_whatever_the_order() -> Result<(), PackageError> {
        let build = |order: [(&str, &[u8]); 2]| -> Result<Hash, PackageError> {
            let mut builder = PackageBuilder::new();
            for (path, bytes) in order {
                builder.add_file(path, bytes.to_vec())?;
            }
            builder.build().0.id()
        };
        let first = build([("a.txt", b"one"), ("b.txt", b"two")])?;
        let second = build([("b.txt", b"two"), ("a.txt", b"one")])?;
        let changed = build([("a.txt", b"one"), ("b.txt", b"three")])?;
        assert_eq!(first, second);
        assert_ne!(first, changed);
        Ok(())
    }

    #[test]
    fn manifests_round_trip_and_refuse_bad_paths_and_newer_versions() -> Result<(), PackageError> {
        let mut builder = PackageBuilder::new();
        builder.add_file("job.json", b"{}".to_vec())?;
        let (manifest, _) = builder.build();
        assert_eq!(Manifest::from_json(&manifest.to_json()?)?, manifest);
        let newer = r#"{"schema_version": 9, "files": {}}"#;
        assert!(matches!(
            Manifest::from_json(newer),
            Err(PackageError::TooNew { found: 9, .. })
        ));
        let escape = format!(
            r#"{{"schema_version": 1, "files": {{"../x": "{}"}}}}"#,
            hash_bytes(b"x")
        );
        assert!(matches!(
            Manifest::from_json(&escape),
            Err(PackageError::BadPath(_))
        ));
        assert!(PackageBuilder::new().add_file("../x", Vec::new()).is_err());
        Ok(())
    }
}
