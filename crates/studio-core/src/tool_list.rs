//! The tool list: what the palette shows and how a search finds a tool.

use std::collections::BTreeMap;

/// One tool as the list shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolEntry {
    /// The tool's stable id.
    pub id: String,
    /// The name the studio shows.
    pub name: String,
    /// The group the tool is in.
    pub category: String,
    /// Extra search words, such as the names other vendors use.
    pub keywords: Vec<String>,
}

impl ToolEntry {
    /// The name with its category, the label a search result shows.
    pub fn label(&self) -> String {
        format!("{}  ({})", self.name, self.category)
    }

    /// True when every word of `query` is part of the name, the category or a keyword. The
    /// match ignores case, and an empty query matches every tool.
    pub fn matches(&self, query: &str) -> bool {
        let haystack = std::iter::once(&self.name)
            .chain(std::iter::once(&self.category))
            .chain(&self.keywords)
            .map(|text| text.to_lowercase())
            .collect::<Vec<_>>();
        query
            .to_lowercase()
            .split_whitespace()
            .all(|word| haystack.iter().any(|text| text.contains(word)))
    }
}

/// The tools of `entries` that match `query`, in the order given.
pub fn search<'a>(entries: &'a [ToolEntry], query: &str) -> Vec<&'a ToolEntry> {
    entries
        .iter()
        .filter(|entry| entry.matches(query))
        .collect()
}

/// The tools by category, the categories and the tools in each sorted by name.
pub fn by_category(entries: &[ToolEntry]) -> BTreeMap<&str, Vec<&ToolEntry>> {
    let mut groups: BTreeMap<&str, Vec<&ToolEntry>> = BTreeMap::new();
    for entry in entries {
        groups.entry(&entry.category).or_default().push(entry);
    }
    for tools in groups.values_mut() {
        tools.sort_by(|a, b| a.name.cmp(&b.name));
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, category: &str, keywords: &[&str]) -> ToolEntry {
        ToolEntry {
            id: name.to_lowercase(),
            name: name.to_owned(),
            category: category.to_owned(),
            keywords: keywords.iter().map(|word| (*word).to_owned()).collect(),
        }
    }

    fn sample() -> Vec<ToolEntry> {
        vec![
            entry("Blob", "Analysis", &["connected components", "particle"]),
            entry("Threshold", "Filter", &["binarize"]),
            entry("Morphology", "Filter", &["erode", "dilate"]),
        ]
    }

    #[test]
    fn an_empty_search_finds_everything() {
        assert_eq!(search(&sample(), "").len(), 3);
        assert_eq!(search(&sample(), "   ").len(), 3);
    }

    #[test]
    fn a_search_looks_at_the_name_the_category_and_the_keywords() {
        let tools = sample();
        let names = |query: &str| -> Vec<&str> {
            search(&tools, query)
                .into_iter()
                .map(|entry| entry.name.as_str())
                .collect()
        };
        assert_eq!(names("MORPH"), ["Morphology"]);
        assert_eq!(names("filter"), ["Threshold", "Morphology"]);
        assert_eq!(names("erode"), ["Morphology"]);
        assert_eq!(names("binarize"), ["Threshold"]);
    }

    #[test]
    fn every_word_of_a_search_must_match_but_not_in_the_same_place() {
        let tools = sample();
        assert_eq!(search(&tools, "filter erode").len(), 1);
        assert_eq!(search(&tools, "components blob").len(), 1);
        assert!(search(&tools, "filter particle").is_empty());
    }

    #[test]
    fn the_categories_and_their_tools_are_sorted() {
        let tools = sample();
        let groups = by_category(&tools);
        assert_eq!(
            groups.keys().copied().collect::<Vec<_>>(),
            ["Analysis", "Filter"]
        );
        let filter: Vec<_> = groups["Filter"]
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(filter, ["Morphology", "Threshold"]);
    }
}
