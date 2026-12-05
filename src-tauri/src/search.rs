//! Case-insensitive ordered matching with deterministic relevance scoring.
//!
//! Ported one-to-one from the Python implementation so ranking stays identical:
//!
//! * Empty query: caller order is preserved.
//! * Non-empty query: every normalized query character must occur in order.
//! * Exact field equality always wins.
//! * Other scores combine length coverage, match continuity and compactness.
//! * Recency only breaks ties between equal scores.

use crate::model::{ClipItem, ClipKind, HistoryFilter};
use caseless::default_case_fold_str;
use std::cmp::Ordering;
use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;

pub const EXACT_SCORE: f64 = 1_000_000.0;
pub const LENGTH_WEIGHT: f64 = 5_000.0;
pub const CONTINUITY_WEIGHT: f64 = 3_500.0;
pub const COMPACTNESS_WEIGHT: f64 = 1_500.0;

#[derive(Clone, Debug)]
pub struct SearchResult {
    pub item: ClipItem,
    pub score: f64,
}

struct IndexedClip {
    item: ClipItem,
    fields: Vec<String>,
}

/// Normalized in-memory index; typing never touches SQLite or image files.
pub struct SearchEngine {
    records: Vec<IndexedClip>,
}

impl Default for SearchEngine {
    fn default() -> Self {
        Self::new(&[])
    }
}

impl SearchEngine {
    pub fn new(items: &[ClipItem]) -> Self {
        let mut engine = Self {
            records: Vec::new(),
        };
        engine.replace(items);
        engine
    }

    pub fn replace(&mut self, items: &[ClipItem]) {
        self.records = items.iter().map(index_item).collect();
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn rank(
        &self,
        query: &str,
        filter: HistoryFilter,
        limit: Option<usize>,
    ) -> Vec<SearchResult> {
        let query = normalize(query);
        let kind = filter.kind();
        let favorites_only = filter.favorites_only();
        let records = self.records.iter().filter(|record| {
            (kind.is_none() || record.item.kind == kind.unwrap())
                && (!favorites_only || record.item.is_favorite)
        });

        if query.is_empty() {
            let ranked: Vec<SearchResult> = records
                .map(|record| SearchResult {
                    item: record.item.clone(),
                    score: 0.0,
                })
                .collect();
            return match limit {
                Some(limit) => ranked.into_iter().take(limit).collect(),
                None => ranked,
            };
        }

        let mut ranked: Vec<SearchResult> = records
            .filter_map(|record| score_record(record, &query).map(|score| (record, score)))
            .map(|(record, score)| SearchResult {
                item: record.item.clone(),
                score,
            })
            .collect();
        ranked.sort_by(|left, right| {
            compare_desc(
                (
                    left.score,
                    left.item.updated_at,
                    left.item.created_at,
                    left.item.id.as_str(),
                ),
                (
                    right.score,
                    right.item.updated_at,
                    right.item.created_at,
                    right.item.id.as_str(),
                ),
            )
        });
        match limit {
            Some(limit) => ranked.into_iter().take(limit).collect(),
            None => ranked,
        }
    }
}

type SortKey<'a> = (f64, f64, f64, &'a str);

fn compare_desc(left: SortKey<'_>, right: SortKey<'_>) -> Ordering {
    let order = left
        .0
        .partial_cmp(&right.0)
        .unwrap_or(Ordering::Equal)
        .then(left.1.partial_cmp(&right.1).unwrap_or(Ordering::Equal))
        .then(left.2.partial_cmp(&right.2).unwrap_or(Ordering::Equal))
        .then(left.3.cmp(right.3));
    order.reverse()
}

/// NFKC + case folding gives Unicode-aware, case-insensitive matching.
pub fn normalize(value: &str) -> String {
    let folded: String = value.nfkc().collect();
    default_case_fold_str(&folded)
}

/// Return relevance, or `None` when the query is not an ordered subsequence.
pub fn score_text(query: &str, content: &str) -> Option<f64> {
    let query = normalize(query);
    let content = normalize(content);
    if query.is_empty() || content.is_empty() {
        return None;
    }
    if query == content {
        return Some(EXACT_SCORE);
    }
    let query_chars: Vec<char> = query.chars().collect();
    let content_chars: Vec<char> = content.chars().collect();
    let (adjacent_pairs, span) = best_alignment(&query_chars, &content_chars)?;
    let length_ratio = query_chars.len() as f64 / content_chars.len() as f64;
    let continuity = if query_chars.len() > 1 {
        adjacent_pairs as f64 / (query_chars.len() - 1) as f64
    } else {
        1.0
    };
    let compactness = query_chars.len() as f64 / span as f64;
    Some(
        length_ratio * LENGTH_WEIGHT
            + continuity * CONTINUITY_WEIGHT
            + compactness * COMPACTNESS_WEIGHT,
    )
}

fn index_item(item: &ClipItem) -> IndexedClip {
    let primary = normalize(&item.searchable_body());
    let source = normalize(&item.source_app);
    let fields = [primary, source]
        .into_iter()
        .filter(|field| !field.is_empty())
        .collect();
    IndexedClip {
        item: item.clone(),
        fields,
    }
}

fn score_record(record: &IndexedClip, query: &str) -> Option<f64> {
    record
        .fields
        .iter()
        .filter_map(|field| score_text(query, field))
        .fold(None, |best: Option<f64>, score| match best {
            Some(current) if current >= score => Some(current),
            _ => Some(score),
        })
}

/// Exact highest-scoring ordered alignment: `(adjacent_pairs, span)`.
///
/// Contiguous substrings take the fast path. Remaining cases use a sparse
/// dynamic program: for each partial query and adjacency count only the latest
/// start is retained, because it strictly dominates an earlier start.
fn best_alignment(query: &[char], content: &[char]) -> Option<(usize, usize)> {
    if query.len() <= content.len() && contains_run(content, query) {
        return Some((query.len().saturating_sub(1), query.len()));
    }
    if query.len() > content.len() {
        return None;
    }
    let mut cursor = 0;
    for character in query {
        match content[cursor..]
            .iter()
            .position(|value| value == character)
        {
            Some(offset) => cursor += offset + 1,
            None => return None,
        }
    }

    let mut query_positions: HashMap<char, Vec<usize>> = HashMap::new();
    for (index, character) in query.iter().enumerate() {
        query_positions.entry(*character).or_default().push(index);
    }

    let size = query.len();
    let mut ending_previous: HashMap<usize, HashMap<usize, usize>> = HashMap::new();
    let mut ended_before_previous: Vec<HashMap<usize, usize>> = vec![HashMap::new(); size];
    let mut best: Option<(f64, usize, usize)> = None;

    for (content_index, character) in content.iter().enumerate() {
        let mut ending_here: HashMap<usize, HashMap<usize, usize>> = HashMap::new();
        if let Some(positions) = query_positions.get(character) {
            for &query_index in positions {
                let mut current: HashMap<usize, usize> = HashMap::new();
                if query_index == 0 {
                    current.insert(0, content_index);
                } else {
                    if let Some(previous) = ending_previous.get(&(query_index - 1)) {
                        for (adjacent, start) in previous {
                            let slot = current.entry(adjacent + 1).or_insert(0);
                            *slot = (*slot).max(*start);
                        }
                    }
                    let prior = &ended_before_previous[query_index - 1];
                    for (adjacent, start) in prior {
                        let slot = current.entry(*adjacent).or_insert(0);
                        *slot = (*slot).max(*start);
                    }
                }
                if !current.is_empty() {
                    ending_here.insert(query_index, current);
                }
            }
        }

        if let Some(states) = ending_here.get(&(size - 1)) {
            for (adjacent, start) in states {
                let span = content_index - start + 1;
                let continuity = *adjacent as f64 / (size - 1).max(1) as f64;
                let compactness = size as f64 / span as f64;
                let quality = continuity * CONTINUITY_WEIGHT + compactness * COMPACTNESS_WEIGHT;
                let better = match best {
                    None => true,
                    Some((best_quality, _, best_span)) => {
                        quality > best_quality || (quality == best_quality && span < best_span)
                    }
                };
                if better {
                    best = Some((quality, *adjacent, span));
                }
            }
        }

        for (query_index, states) in &ending_previous {
            let prior = &mut ended_before_previous[*query_index];
            for (adjacent, start) in states {
                let slot = prior.entry(*adjacent).or_insert(0);
                *slot = (*slot).max(*start);
            }
        }
        ending_previous = ending_here;
    }

    best.map(|(_, adjacent, span)| (adjacent, span))
}

fn contains_run(content: &[char], query: &[char]) -> bool {
    if query.is_empty() {
        return true;
    }
    content.windows(query.len()).any(|window| window == query)
}

/// Convenience wrapper used by tests and callers that do not keep an index.
pub fn rank_items(items: &[ClipItem], query: &str, filter: HistoryFilter) -> Vec<SearchResult> {
    SearchEngine::new(items).rank(query, filter, None)
}

/// Kind filter helper kept for symmetry with the Python API.
pub fn rank_by_kind(items: &[ClipItem], query: &str, kind: ClipKind) -> Vec<SearchResult> {
    let filter = match kind {
        ClipKind::Text => HistoryFilter::Text,
        ClipKind::Image => HistoryFilter::Image,
        ClipKind::Files => HistoryFilter::Files,
    };
    SearchEngine::new(items).rank(query, filter, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ClipItem;

    fn item(id: &str, text: &str, updated_at: f64) -> ClipItem {
        ClipItem {
            id: id.into(),
            kind: ClipKind::Text,
            content_hash: format!("text:{id}"),
            created_at: updated_at,
            updated_at,
            text: text.into(),
            files: vec![],
            image_path: String::new(),
            mime_type: "text/plain".into(),
            width: 0,
            height: 0,
            byte_size: 0,
            source_app: String::new(),
            is_favorite: false,
            use_count: 0,
            last_used_at: 0.0,
            revision: 0,
            title: String::new(),
            detail: String::new(),
        }
    }

    #[test]
    fn exact_match_scores_maximum() {
        assert_eq!(score_text("hello", "hello"), Some(EXACT_SCORE));
        assert_eq!(score_text("HELLO", "hello"), Some(EXACT_SCORE));
    }

    #[test]
    fn contiguous_substring_formula() {
        // "clip" in "clipboard": ratio 4/9, continuity 1.0, compactness 1.0
        let expected = 4.0 / 9.0 * LENGTH_WEIGHT + CONTINUITY_WEIGHT + COMPACTNESS_WEIGHT;
        let score = score_text("clip", "clipboard").unwrap();
        assert!((score - expected).abs() < 1e-9, "{score} != {expected}");
    }

    #[test]
    fn non_subsequence_is_rejected() {
        assert_eq!(score_text("xyz", "clipboard"), None);
        assert_eq!(score_text("boz", "clipbxxoardx"), None);
        assert_eq!(score_text("", "clipboard"), None);
        assert_eq!(score_text("a", ""), None);
    }

    #[test]
    fn ordered_subsequence_scores_lower_than_contiguous() {
        let contiguous = score_text("bard", "bard text").unwrap();
        let spread = score_text("bard", "bxxaxxrxxd").unwrap();
        assert!(contiguous > spread, "{contiguous} <= {spread}");
    }

    #[test]
    fn shorter_items_rank_higher_for_same_contiguity() {
        let short = score_text("clip", "clip board").unwrap();
        let long = score_text("clip", "clip board and a lot more text").unwrap();
        assert!(short > long);
    }

    #[test]
    fn unicode_case_folding_matches() {
        // ß case-folds to "ss" in both Python and the caseless crate.
        assert!(score_text("straße", "STRASSE").is_some());
        // Full-width input normalizes through NFKC before comparison.
        assert_eq!(score_text("ｈｅｌｌｏ", "hello"), Some(EXACT_SCORE));
        assert!(score_text("ÇA", "ça va").is_some());
    }

    #[test]
    fn empty_query_preserves_caller_order() {
        let items = vec![item("b", "second", 2.0), item("a", "first", 1.0)];
        let ranked = rank_items(&items, "", HistoryFilter::All);
        assert_eq!(ranked[0].item.id, "b");
        assert_eq!(ranked[1].item.id, "a");
    }

    #[test]
    fn recency_breaks_score_ties() {
        let items = vec![item("old", "same text", 1.0), item("new", "same text", 5.0)];
        let ranked = SearchEngine::new(&items).rank("same", HistoryFilter::All, None);
        assert_eq!(ranked[0].item.id, "new");
    }

    #[test]
    fn favorites_filter_restricts_results() {
        let mut favorite = item("fav", "needle here", 1.0);
        favorite.is_favorite = true;
        let items = vec![favorite, item("other", "needle here too", 2.0)];
        let ranked = SearchEngine::new(&items).rank("needle", HistoryFilter::Favorites, None);
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].item.id, "fav");
        let all = SearchEngine::new(&items).rank("needle", HistoryFilter::All, None);
        assert_eq!(all.len(), 2);
    }

    #[test]
    fn limit_truncates_results() {
        let items: Vec<ClipItem> = (0..10)
            .map(|index| item(&format!("id{index}"), "match me", index as f64))
            .collect();
        let ranked = SearchEngine::new(&items).rank("match", HistoryFilter::All, Some(3));
        assert_eq!(ranked.len(), 3);
    }

    #[test]
    fn source_app_is_searchable() {
        let mut item = item("id", "unrelated body", 1.0);
        item.source_app = "Visual Studio Code".into();
        let ranked = SearchEngine::new(&[item]).rank("code", HistoryFilter::All, None);
        assert_eq!(ranked.len(), 1);
    }
}
