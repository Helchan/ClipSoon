//! The rewrite must open data written by the previous (Python) application.

use clipsoon_lib::model::ClipKind;
use clipsoon_lib::repo::HistoryRepository;
use clipsoon_lib::search::{rank_items, SearchEngine};
use clipsoon_lib::settings::SettingsStore;
use std::path::{Path, PathBuf};

fn copy_fixture() -> (tempfile::TempDir, PathBuf) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/legacy-history");
    let directory = tempfile::tempdir().expect("temp dir");
    let destination = directory.path().join("data");
    copy_tree(&source, &destination);
    (directory, destination)
}

fn copy_tree(source: &Path, destination: &Path) {
    std::fs::create_dir_all(destination).unwrap();
    for entry in std::fs::read_dir(source).unwrap().flatten() {
        let from = entry.path();
        let to = destination.join(entry.file_name());
        if from.is_dir() {
            copy_tree(&from, &to);
        } else {
            std::fs::copy(&from, &to).unwrap();
        }
    }
}

#[test]
fn existing_history_is_readable() {
    let (_temp, data) = copy_fixture();
    let repository = HistoryRepository::new(data).expect("legacy database opens");
    let items = repository.list_items(None).unwrap();
    assert_eq!(items.len(), 4);

    let image = items
        .iter()
        .find(|item| item.kind == ClipKind::Image)
        .expect("image row");
    assert_eq!(image.title, "图片 580 × 650");
    assert_eq!((image.width, image.height), (580, 650));
    assert!(Path::new(&image.image_path).is_file());
    assert_eq!(image.mime_type, "image/png");
    assert!(image.use_count >= 1);

    let files = items
        .iter()
        .find(|item| item.kind == ClipKind::Files)
        .expect("files row");
    assert_eq!(files.files, vec!["/tmp/report.csv".to_string()]);
    assert_eq!(files.title, "report.csv");

    let spreadsheet = items
        .iter()
        .find(|item| item.text.contains("设计评审"))
        .expect("spreadsheet row");
    assert!(spreadsheet.is_favorite);
    assert_eq!(spreadsheet.source_app, "Numbers");
    assert_eq!(spreadsheet.title, "项目\t数量\t金额");
    // Tab separated cells and newlines are preserved verbatim.
    assert!(spreadsheet.text.contains("设计评审\t3\t¥12,800"));

    let favorites = repository
        .list_items(None)
        .unwrap()
        .into_iter()
        .filter(|item| item.is_favorite)
        .count();
    assert_eq!(favorites, 2);
}

#[test]
fn legacy_settings_file_is_understood() {
    let (_temp, data) = copy_fixture();
    let settings = SettingsStore::load(data.join("settings.json")).get();
    assert_eq!(settings.hotkey, "combo:ctrl+shift+space");
    assert_eq!(settings.max_history_items, 800);
    assert_eq!(settings.retention_days, 30);
    assert_eq!(settings.theme, "dark");
    assert_eq!(settings.paste_delay_ms, 240);
    assert_eq!(settings.image_batch_interval_ms, 150);
    assert!(settings.remember_selection);
    assert!(settings.plain_text_compat_enabled);
    assert_eq!(
        settings.plain_text_target_apps,
        vec![r"C:\Tools\wecom.exe".to_string()]
    );
}

#[test]
fn legacy_text_can_be_deduped_again() {
    let (_temp, data) = copy_fixture();
    let repository = HistoryRepository::new(data).unwrap();
    let before = repository.list_items(None).unwrap();
    let spreadsheet = before
        .iter()
        .find(|item| item.text.contains("设计评审"))
        .unwrap()
        .clone();
    let again = repository
        .add_text(&spreadsheet.text, "Excel")
        .expect("dedupe write");
    assert_eq!(
        again.id, spreadsheet.id,
        "content hash must match the legacy row"
    );
    assert_eq!(repository.list_items(None).unwrap().len(), before.len());
    assert_eq!(again.source_app, "Excel");
}

#[test]
fn legacy_rows_are_searchable() {
    let (_temp, data) = copy_fixture();
    let repository = HistoryRepository::new(data).unwrap();
    let items = repository.list_items(None).unwrap();
    let ranked = rank_items(&items, "设计", clipsoon_lib::model::HistoryFilter::All);
    assert_eq!(ranked.len(), 1);
    assert!(ranked[0].item.text.contains("设计评审"));

    let engine = SearchEngine::new(&items);
    let images = engine.rank("图片", clipsoon_lib::model::HistoryFilter::Image, None);
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].item.kind, ClipKind::Image);
}

#[test]
fn writing_into_a_legacy_database_keeps_the_old_rows() {
    let (_temp, data) = copy_fixture();
    let repository = HistoryRepository::new(data).unwrap();
    repository.add_text("brand new clip", "Test").unwrap();
    let items = repository.list_items(None).unwrap();
    assert_eq!(items.len(), 5);
    assert!(items.iter().any(|item| item.text == "brand new clip"));
    assert!(items.iter().any(|item| item.text.contains("设计评审")));
}
