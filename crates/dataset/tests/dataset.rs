//! The library through its public interface, on real picture files.

use std::collections::BTreeSet;
use std::error::Error;
use std::path::PathBuf;

use dataset::{Dataset, DatasetError, Filter, LabelBox, Source};
use image::{GrayImage, Luma, RgbImage};
use tool_api::{Point, Rect};

type Test = Result<(), Box<dyn Error>>;

fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("dataset-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    path
}

fn png(value: u8) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    GrayImage::from_pixel(8, 6, Luma([value])).write_to(&mut bytes, image::ImageFormat::Png)?;
    Ok(bytes.into_inner())
}

fn camera() -> Source {
    Source::Camera {
        camera: "cam".to_owned(),
        runtime: Some("line 1".to_owned()),
        scan: Some(7),
    }
}

#[test]
fn an_image_keeps_its_metadata_and_the_same_bytes_are_one_image() -> Test {
    let root = folder("meta");
    let mut library = Dataset::open(&root)?;
    let bytes = png(40)?;
    let id = library.add(&bytes, camera(), "good", 1_000)?;
    assert_eq!(
        library.add(&bytes, camera(), "bad", 2_000)?,
        id,
        "same bytes, same id"
    );
    assert_eq!(library.len(), 1);
    let meta = library.meta(id).ok_or("meta")?;
    assert_eq!((meta.width, meta.height), (8, 6));
    assert_eq!(meta.format, "L8");
    assert_eq!(meta.bytes, bytes.len() as u64);
    assert_eq!(meta.folder, "good", "the first folder stays");
    assert_eq!(meta.source, camera());
    assert_eq!(library.bytes(id)?, bytes);
    // The id is the SHA-256 of the file.
    assert_eq!(id.to_string(), package::hash_bytes(&bytes).to_string());
    std::fs::remove_dir_all(&root)?;
    Ok(())
}

#[test]
fn the_library_is_still_there_after_it_is_opened_again() -> Test {
    let root = folder("reopen");
    let id = {
        let mut library = Dataset::open(&root)?;
        let id = library.add(&png(10)?, Source::Import("a.png".to_owned()), "", 5)?;
        library.tag(id, "ok")?;
        id
    };
    let library = Dataset::open(&root)?;
    assert_eq!(library.len(), 1);
    let meta = library.meta(id).ok_or("meta")?;
    assert_eq!(meta.tags, BTreeSet::from(["ok".to_owned()]));
    assert_eq!(meta.added_unix, 5);
    std::fs::remove_dir_all(&root)?;
    Ok(())
}

#[test]
fn a_text_file_is_not_a_picture_and_leaves_nothing_behind() -> Test {
    let root = folder("text");
    let mut library = Dataset::open(&root)?;
    let result = library.add(b"hello", Source::Import("x.txt".to_owned()), "", 0);
    assert!(matches!(result, Err(DatasetError::NotAPicture(_))));
    assert!(library.is_empty());
    assert!(!root.join("images").exists());
    Ok(())
}

#[test]
fn images_are_listed_by_folder_and_tags_and_tags_and_folders_are_counted() -> Test {
    let root = folder("list");
    let mut library = Dataset::open(&root)?;
    let a = library.add(&png(1)?, camera(), "good/morning", 1)?;
    let b = library.add(&png(2)?, camera(), "good", 2)?;
    let c = library.add(&png(3)?, camera(), "bad", 3)?;
    library.tag(a, "scratch")?;
    library.tag(a, "night")?;
    library.tag(c, "scratch")?;
    let all = library.list(&Filter::default());
    assert_eq!(all, [a, b, c], "oldest first");
    let below_good = Filter {
        folder: Some("good".to_owned()),
        ..Filter::default()
    };
    assert_eq!(
        library.list(&below_good),
        [a, b],
        "a folder holds the folders below it"
    );
    let scratched = Filter {
        tags: BTreeSet::from(["scratch".to_owned()]),
        ..Filter::default()
    };
    assert_eq!(library.list(&scratched), [a, c]);
    let both = Filter {
        folder: Some("good".to_owned()),
        tags: BTreeSet::from(["scratch".to_owned(), "night".to_owned()]),
    };
    assert_eq!(library.list(&both), [a]);
    assert_eq!(library.tags().get("scratch"), Some(&2));
    assert_eq!(
        library.folders(),
        BTreeSet::from([
            "good".to_owned(),
            "good/morning".to_owned(),
            "bad".to_owned()
        ])
    );
    library.untag(a, "night")?;
    library.move_to(b, "bad")?;
    assert_eq!(library.meta(b).ok_or("b")?.folder, "bad");
    assert!(matches!(library.tag(a, "  "), Err(DatasetError::EmptyName)));
    library.remove(c)?;
    assert_eq!(library.len(), 2);
    assert!(matches!(library.bytes(c), Err(DatasetError::Unknown(_))));
    std::fs::remove_dir_all(&root)?;
    Ok(())
}

#[test]
fn a_folder_of_pictures_is_imported_with_its_structure_and_importing_again_adds_nothing() -> Test {
    let source = folder("import-source");
    std::fs::create_dir_all(source.join("batch1"))?;
    std::fs::write(source.join("one.png"), png(11)?)?;
    std::fs::write(source.join("batch1").join("two.png"), png(22)?)?;
    std::fs::write(source.join("notes.txt"), "not a picture")?;
    let rgb = RgbImage::from_pixel(4, 4, image::Rgb([9, 8, 7]));
    rgb.save(source.join("batch1").join("three.jpg"))?;
    let root = folder("import");
    let mut library = Dataset::open(&root)?;
    let ids = library.import_folder(&source, 100)?;
    assert_eq!(ids.len(), 3, "the text file is skipped");
    assert_eq!(library.len(), 3);
    let in_batch = library.list(&Filter {
        folder: Some("batch1".to_owned()),
        ..Filter::default()
    });
    assert_eq!(in_batch.len(), 2);
    let top = library
        .list(&Filter::default())
        .into_iter()
        .filter(|id| library.meta(*id).is_some_and(|meta| meta.folder.is_empty()))
        .count();
    assert_eq!(top, 1);
    assert!(library.list(&Filter::default()).iter().any(|id| {
        library
            .meta(*id)
            .is_some_and(|meta| meta.source == Source::Import("one.png".to_owned()))
    }));
    library.import_folder(&source, 200)?;
    assert_eq!(library.len(), 3);
    std::fs::remove_dir_all(&source)?;
    std::fs::remove_dir_all(&root)?;
    Ok(())
}

#[test]
fn boxes_are_kept_when_the_library_is_opened_again_and_a_box_beside_the_picture_is_dropped() -> Test
{
    let root = folder("boxes");
    let mut library = Dataset::open(&root)?;
    let id = library.add(&png(10)?, camera(), "", 5)?;
    let boxed = |label: &str, [x, y, width, height, angle_deg]: [f64; 5]| LabelBox {
        label: label.to_owned(),
        place: Rect {
            center: Point::new(x, y),
            width,
            height,
            angle_deg,
        },
    };
    // The picture is 8 by 6. A turned box may reach over its edge.
    let kept = [
        boxed("nut", [2.5, 3.0, 3.0, 4.0, 0.0]),
        boxed("bolt", [7.0, 4.0, 9.0, 2.0, 30.0]),
    ];
    let mut all = kept.to_vec();
    all.push(boxed("gone", [10.5, 2.0, 3.0, 4.0, 0.0]));
    all.push(boxed("empty", [3.0, 4.0, 0.0, 2.0, 0.0]));
    library.set_boxes(id, all)?;
    let again = Dataset::open(&root)?;
    assert_eq!(again.meta(id).ok_or("meta")?.boxes, kept);
    // A library that has the picture without boxes takes them over; its own boxes stay.
    let other_root = folder("boxes-other");
    let mut other = Dataset::open(&other_root)?;
    other.add(&png(10)?, camera(), "", 5)?;
    other.merge(&again)?;
    assert_eq!(other.meta(id).ok_or("meta")?.boxes, kept);
    other.set_boxes(id, vec![boxed("own", [1.0, 1.0, 2.0, 2.0, 0.0])])?;
    other.merge(&again)?;
    assert_eq!(
        other.meta(id).ok_or("meta")?.boxes,
        [boxed("own", [1.0, 1.0, 2.0, 2.0, 0.0])]
    );
    std::fs::remove_dir_all(&root)?;
    std::fs::remove_dir_all(&other_root)?;
    Ok(())
}

#[test]
fn two_libraries_merge_by_content_and_keep_the_tags_of_both() -> Test {
    let (one, two) = (folder("merge-a"), folder("merge-b"));
    let mut first = Dataset::open(&one)?;
    let mut second = Dataset::open(&two)?;
    let shared = first.add(&png(1)?, camera(), "x", 1)?;
    assert_eq!(second.add(&png(1)?, camera(), "y", 1)?, shared);
    let only_second = second.add(&png(2)?, camera(), "y", 2)?;
    first.tag(shared, "from-first")?;
    second.tag(shared, "from-second")?;
    second.tag(only_second, "new")?;
    assert_eq!(first.merge(&second)?, 1);
    assert_eq!(first.len(), 2);
    let meta = first.meta(shared).ok_or("shared")?;
    assert_eq!(meta.folder, "x", "an image both have keeps its folder");
    assert_eq!(meta.tags.len(), 2);
    assert_eq!(first.bytes(only_second)?, png(2)?);
    assert_eq!(first.merge(&second)?, 0, "merging again adds nothing");
    std::fs::remove_dir_all(&one)?;
    std::fs::remove_dir_all(&two)?;
    Ok(())
}
