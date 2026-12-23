//! The image library of a project (a dataset).
//!
//! A built-in file system for images only. Each image is stored once, under the SHA-256 hash of
//! its bytes, and has metadata (where it came from, when, its size and format), a folder and
//! tags. Adding the same bytes twice gives the same image, so two libraries merge by content hash
//! and an import can be repeated. The library is a folder: `index.json` and `images/<ab>/<hash>`.
//!
//! This is the model only. The dataset node, the gallery type, the gallery pane and the capture
//! toggle build on it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use package::{Hash, hash_bytes};
use serde::{Deserialize, Serialize};

/// What can go wrong with a library.
#[derive(Debug, thiserror::Error)]
pub enum DatasetError {
    /// A file or folder could not be read or written.
    #[error("{0}: {1}")]
    Io(PathBuf, #[source] std::io::Error),
    /// The index is not valid.
    #[error("the index {0} is not valid: {1}")]
    Index(PathBuf, #[source] serde_json::Error),
    /// The bytes are not a picture the library reads.
    #[error("not a picture: {0}")]
    NotAPicture(String),
    /// No image has this id.
    #[error("no image {0}")]
    Unknown(Hash),
    /// A tag or folder name is empty.
    #[error("a name cannot be empty")]
    EmptyName,
}

/// Where an image came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    /// Captured from a camera by a runtime or the studio.
    Camera {
        /// The camera's name in the program.
        camera: String,
        /// The runtime that captured it, when there is one.
        runtime: Option<String>,
        /// The scan the image came from.
        scan: Option<u64>,
    },
    /// Imported from a file; this is the file's name.
    Import(String),
}

/// A box drawn on a picture around one thing, in whole pixels, and what the thing is: a class, or
/// the character of a line of text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelBox {
    /// What is in the box.
    pub label: String,
    /// The first column.
    pub left: u32,
    /// The first row.
    pub top: u32,
    /// The column after the last one.
    pub right: u32,
    /// The row after the last one.
    pub bottom: u32,
}

/// What the library knows about one image. The id is the hash of the file's bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    /// Where it came from.
    pub source: Source,
    /// When it was added, in seconds since 1970-01-01 UTC.
    pub added_unix: u64,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The pixel format, such as `Rgb8` or `L16`.
    pub format: String,
    /// The size of the file in bytes.
    pub bytes: u64,
    /// The folder, `""` for the top. Folders are `/`-separated.
    pub folder: String,
    /// The tags.
    pub tags: BTreeSet<String>,
    /// The boxes drawn on it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub boxes: Vec<LabelBox>,
}

/// Which images to list. A field left empty matches everything.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    /// Only this folder and the folders below it.
    pub folder: Option<String>,
    /// Only images with all of these tags.
    pub tags: BTreeSet<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Index {
    images: BTreeMap<Hash, Meta>,
}

/// An image library kept in a folder.
#[derive(Debug)]
pub struct Dataset {
    folder: PathBuf,
    images: BTreeMap<Hash, Meta>,
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> DatasetError + '_ {
    move |error| DatasetError::Io(path.to_owned(), error)
}

fn clean(name: &str) -> Result<String, DatasetError> {
    let name = name.trim().trim_matches('/').to_owned();
    if name.is_empty() {
        Err(DatasetError::EmptyName)
    } else {
        Ok(name)
    }
}

impl Dataset {
    /// Opens the library in `folder`, or starts an empty one when the folder has none.
    ///
    /// # Errors
    ///
    /// The index cannot be read or is not valid.
    pub fn open(folder: &Path) -> Result<Self, DatasetError> {
        let path = folder.join("index.json");
        let images = match std::fs::read_to_string(&path) {
            Ok(text) => {
                serde_json::from_str::<Index>(&text)
                    .map_err(|error| DatasetError::Index(path, error))?
                    .images
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(error) => return Err(DatasetError::Io(path, error)),
        };
        Ok(Self {
            folder: folder.to_owned(),
            images,
        })
    }

    /// How many images the library holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.images.len()
    }

    /// Whether the library holds no image.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.images.is_empty()
    }

    fn file(&self, id: Hash) -> PathBuf {
        self.folder
            .join("images")
            .join(id.prefix())
            .join(id.to_string())
    }

    fn save_index(&self) -> Result<(), DatasetError> {
        std::fs::create_dir_all(&self.folder).map_err(io(&self.folder))?;
        let path = self.folder.join("index.json");
        let text = serde_json::to_string_pretty(&Index {
            images: self.images.clone(),
        })
        .map_err(|error| DatasetError::Index(path.clone(), error))?;
        let temporary = path.with_extension("tmp");
        std::fs::write(&temporary, text).map_err(io(&temporary))?;
        std::fs::rename(&temporary, &path).map_err(io(&path))
    }

    /// Adds a picture (PNG, JPEG, BMP or TIFF bytes) to `folder`. The same bytes give the same id:
    /// adding them again changes nothing and gives that id.
    ///
    /// # Errors
    ///
    /// The bytes are not a picture, or the files cannot be written.
    pub fn add(
        &mut self,
        bytes: &[u8],
        source: Source,
        folder: &str,
        added_unix: u64,
    ) -> Result<Hash, DatasetError> {
        let id = hash_bytes(bytes);
        if self.images.contains_key(&id) {
            return Ok(id);
        }
        let picture = image::load_from_memory(bytes)
            .map_err(|error| DatasetError::NotAPicture(error.to_string()))?;
        let path = self.file(id);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io(parent))?;
        }
        std::fs::write(&path, bytes).map_err(io(&path))?;
        self.images.insert(
            id,
            Meta {
                source,
                added_unix,
                width: picture.width(),
                height: picture.height(),
                format: format!("{:?}", picture.color()),
                bytes: bytes.len() as u64,
                folder: folder.trim().trim_matches('/').to_owned(),
                tags: BTreeSet::new(),
                boxes: Vec::new(),
            },
        );
        self.save_index()?;
        Ok(id)
    }

    /// Imports every picture file in `folder` and below it. A file that is not a picture is
    /// skipped. The folder's own structure is kept as folders of the library. Gives the ids of
    /// the pictures it read, new or already there.
    ///
    /// # Errors
    ///
    /// A folder or a picture file cannot be read, or the library cannot be written.
    pub fn import_folder(
        &mut self,
        from: &Path,
        added_unix: u64,
    ) -> Result<Vec<Hash>, DatasetError> {
        let mut ids = Vec::new();
        self.import_below(from, "", added_unix, &mut ids)?;
        Ok(ids)
    }

    fn import_below(
        &mut self,
        from: &Path,
        folder: &str,
        added_unix: u64,
        ids: &mut Vec<Hash>,
    ) -> Result<(), DatasetError> {
        let mut entries: Vec<_> = std::fs::read_dir(from)
            .map_err(io(from))?
            .filter_map(Result::ok)
            .collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                let below = if folder.is_empty() {
                    name
                } else {
                    format!("{folder}/{name}")
                };
                self.import_below(&path, &below, added_unix, ids)?;
            } else {
                let bytes = std::fs::read(&path).map_err(io(&path))?;
                match self.add(&bytes, Source::Import(name), folder, added_unix) {
                    Ok(id) => ids.push(id),
                    Err(DatasetError::NotAPicture(_)) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(())
    }

    /// What the library knows about an image.
    #[must_use]
    pub fn meta(&self, id: Hash) -> Option<&Meta> {
        self.images.get(&id)
    }

    /// The bytes of an image file.
    ///
    /// # Errors
    ///
    /// No such image, or its file cannot be read.
    pub fn bytes(&self, id: Hash) -> Result<Vec<u8>, DatasetError> {
        if !self.images.contains_key(&id) {
            return Err(DatasetError::Unknown(id));
        }
        let path = self.file(id);
        std::fs::read(&path).map_err(io(&path))
    }

    /// The ids of the images that match, oldest first and by id among images added together.
    #[must_use]
    pub fn list(&self, filter: &Filter) -> Vec<Hash> {
        let mut found: Vec<(&Hash, &Meta)> = self
            .images
            .iter()
            .filter(|(_, meta)| {
                let in_folder = filter.folder.as_ref().is_none_or(|folder| {
                    let folder = folder.trim_matches('/');
                    folder.is_empty()
                        || meta.folder == folder
                        || meta.folder.starts_with(&format!("{folder}/"))
                });
                in_folder && filter.tags.is_subset(&meta.tags)
            })
            .collect();
        found.sort_by_key(|(id, meta)| (meta.added_unix, **id));
        found.into_iter().map(|(id, _)| *id).collect()
    }

    /// Every folder that holds an image, and every folder above one.
    #[must_use]
    pub fn folders(&self) -> BTreeSet<String> {
        let mut folders = BTreeSet::new();
        for meta in self.images.values() {
            let mut path = String::new();
            for part in meta.folder.split('/').filter(|part| !part.is_empty()) {
                if !path.is_empty() {
                    path.push('/');
                }
                path.push_str(part);
                folders.insert(path.clone());
            }
        }
        folders
    }

    /// Every tag in use, with how many images have it.
    #[must_use]
    pub fn tags(&self) -> BTreeMap<String, usize> {
        let mut counts = BTreeMap::new();
        for meta in self.images.values() {
            for tag in &meta.tags {
                *counts.entry(tag.clone()).or_insert(0) += 1;
            }
        }
        counts
    }

    fn change(&mut self, id: Hash, edit: impl FnOnce(&mut Meta)) -> Result<(), DatasetError> {
        edit(self.images.get_mut(&id).ok_or(DatasetError::Unknown(id))?);
        self.save_index()
    }

    /// Gives an image a tag.
    ///
    /// # Errors
    ///
    /// No such image, an empty tag, or the index cannot be written.
    pub fn tag(&mut self, id: Hash, tag: &str) -> Result<(), DatasetError> {
        let tag = clean(tag)?;
        self.change(id, |meta| {
            meta.tags.insert(tag);
        })
    }

    /// Takes a tag off an image.
    ///
    /// # Errors
    ///
    /// No such image, or the index cannot be written.
    pub fn untag(&mut self, id: Hash, tag: &str) -> Result<(), DatasetError> {
        self.change(id, |meta| {
            meta.tags.remove(tag.trim());
        })
    }

    /// Replaces the boxes drawn on an image. A box is cut off at the edge of the picture, and one
    /// that has nothing left inside is dropped.
    ///
    /// # Errors
    ///
    /// No such image, or the index cannot be written.
    pub fn set_boxes(&mut self, id: Hash, boxes: Vec<LabelBox>) -> Result<(), DatasetError> {
        self.change(id, |meta| {
            meta.boxes = boxes
                .into_iter()
                .map(|mut one| {
                    one.right = one.right.min(meta.width);
                    one.bottom = one.bottom.min(meta.height);
                    one
                })
                .filter(|one| one.left < one.right && one.top < one.bottom)
                .collect();
        })
    }

    /// Moves an image to a folder (`""` is the top).
    ///
    /// # Errors
    ///
    /// No such image, or the index cannot be written.
    pub fn move_to(&mut self, id: Hash, folder: &str) -> Result<(), DatasetError> {
        let folder = folder.trim().trim_matches('/').to_owned();
        self.change(id, |meta| meta.folder = folder)
    }

    /// Deletes an image and its file.
    ///
    /// # Errors
    ///
    /// No such image, or a file cannot be removed.
    pub fn remove(&mut self, id: Hash) -> Result<(), DatasetError> {
        if self.images.remove(&id).is_none() {
            return Err(DatasetError::Unknown(id));
        }
        let path = self.file(id);
        std::fs::remove_file(&path).map_err(io(&path))?;
        self.save_index()
    }

    /// Takes in every image of `other` that this library lacks, with its folder and tags. An
    /// image both have keeps this library's folder and boxes, gains the tags of the other, and the
    /// boxes too when it has none. Gives how many images were new.
    ///
    /// # Errors
    ///
    /// A file cannot be read or written.
    pub fn merge(&mut self, other: &Dataset) -> Result<usize, DatasetError> {
        let mut new = 0;
        for (id, meta) in &other.images {
            if let Some(mine) = self.images.get_mut(id) {
                mine.tags.extend(meta.tags.iter().cloned());
                if mine.boxes.is_empty() {
                    mine.boxes.clone_from(&meta.boxes);
                }
            } else {
                let bytes = other.bytes(*id)?;
                let path = self.file(*id);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(io(parent))?;
                }
                std::fs::write(&path, bytes).map_err(io(&path))?;
                self.images.insert(*id, meta.clone());
                new += 1;
            }
        }
        self.save_index()?;
        Ok(new)
    }
}
