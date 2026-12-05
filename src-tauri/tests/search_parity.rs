//! Parity checks against fixtures generated from the Python implementation.

use clipsoon_lib::model::{ClipItem, ClipKind, HistoryFilter};
use clipsoon_lib::search::{rank_items, score_text, SearchEngine};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    cases: Vec<ScoreCase>,
    rank: Vec<RankCase>,
}

#[derive(Deserialize)]
struct ScoreCase {
    query: String,
    content: String,
    score: Option<f64>,
}

#[derive(Deserialize)]
struct RankCase {
    query: String,
    kind: String,
    ids: Vec<String>,
    scores: Vec<f64>,
}

fn fixture() -> Fixture {
    let payload = include_str!("fixtures/search_cases.json");
    serde_json::from_str(payload).expect("search fixture must parse")
}

#[test]
fn scores_match_python_implementation() {
    let fixture = fixture();
    assert!(fixture.cases.len() > 300, "fixture should be substantial");
    let mut mismatches = Vec::new();
    for case in &fixture.cases {
        let actual = score_text(&case.query, &case.content);
        let matches = match (actual, case.score) {
            (None, None) => true,
            (Some(left), Some(right)) => (left - right).abs() <= 1e-9 * right.abs().max(1.0),
            _ => false,
        };
        if !matches {
            mismatches.push(format!(
                "query={:?} content={:?} expected={:?} actual={:?}",
                case.query, case.content, case.score, actual
            ));
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} score mismatches:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

fn fixture_items() -> Vec<ClipItem> {
    let text = |id: &str, body: &str, favorite: bool, updated: f64, source: &str| ClipItem {
        id: id.to_string(),
        kind: ClipKind::Text,
        content_hash: format!("h{id}"),
        created_at: updated,
        updated_at: updated,
        text: body.to_string(),
        files: Vec::new(),
        image_path: String::new(),
        mime_type: "text/plain".into(),
        width: 0,
        height: 0,
        byte_size: 0,
        source_app: source.to_string(),
        is_favorite: favorite,
        use_count: 0,
        last_used_at: 0.0,
        revision: 0,
        title: String::new(),
        detail: String::new(),
    };
    let mut favorites = text("id3", "clip", true, 1.0, "");
    favorites.refresh_display();
    let mut unrelated_favorite = text("id7", "unrelated", true, 8.0, "Notes");
    unrelated_favorite.refresh_display();
    let mut image = text("id5", "image", false, 3.0, "");
    image.kind = ClipKind::Image;
    image.width = 10;
    image.height = 10;
    image.refresh_display();
    let mut files = text("id6", "", false, 4.0, "");
    files.kind = ClipKind::Files;
    files.files = vec!["/tmp/a.txt".into(), "/tmp/b.txt".into()];
    files.refresh_display();
    let mut first = text("id1", "clipboard manager", false, 5.0, "");
    first.refresh_display();
    let mut second = text("id2", "CLIPBOARD manager", false, 9.0, "");
    second.refresh_display();
    let mut fourth = text("id4", "another clip text", false, 7.0, "");
    fourth.refresh_display();
    let mut editor = text("id8", "note from the editor", false, 2.0, "VS Code");
    editor.refresh_display();
    vec![
        first,
        second,
        favorites,
        fourth,
        image,
        files,
        unrelated_favorite,
        editor,
    ]
}

#[test]
fn ranking_matches_python_implementation() {
    let fixture = fixture();
    let items = fixture_items();
    let engine = SearchEngine::new(&items);
    let mut mismatches = Vec::new();
    for case in &fixture.rank {
        let filter = match case.kind.as_str() {
            "text" => HistoryFilter::Text,
            "image" => HistoryFilter::Image,
            "files" => HistoryFilter::Files,
            "favorites" => HistoryFilter::Favorites,
            _ => HistoryFilter::All,
        };
        let ranked = engine.rank(&case.query, filter, None);
        let ids: Vec<String> = ranked.iter().map(|result| result.item.id.clone()).collect();
        if ids != case.ids {
            mismatches.push(format!(
                "query={:?} kind={:?} expected={:?} actual={:?}",
                case.query, case.kind, case.ids, ids
            ));
            continue;
        }
        for (result, expected) in ranked.iter().zip(case.scores.iter()) {
            if (result.score - expected).abs() > 1e-9 * expected.abs().max(1.0) {
                mismatches.push(format!(
                    "query={:?} id={} expected score {:?} actual {:?}",
                    case.query, result.item.id, expected, result.score
                ));
            }
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} ranking mismatches:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

#[test]
fn rank_items_helper_matches_engine() {
    let items = fixture_items();
    let direct = rank_items(&items, "clip", HistoryFilter::All);
    let engine = SearchEngine::new(&items).rank("clip", HistoryFilter::All, None);
    let direct_ids: Vec<&str> = direct
        .iter()
        .map(|result| result.item.id.as_str())
        .collect();
    let engine_ids: Vec<&str> = engine
        .iter()
        .map(|result| result.item.id.as_str())
        .collect();
    assert_eq!(direct_ids, engine_ids);
}
