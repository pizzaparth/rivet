//! Finds functions by what they do, using TF-IDF over the words they contain.

use std::collections::HashMap;

use crate::analyze::is_test_path;
use crate::graph::{Graph, NodeId};
use crate::model::split_words;

/// The name says more about a function than any single word inside it.
const NAME_WEIGHT: f64 = 4.0;
const MIN_TOKENS: u32 = 8;
/// Tests repeat the words of the code they cover, so they rank a little lower.
const TEST_WEIGHT: f64 = 0.6;

const STOP_WORDS: [&str; 26] = [
    "the", "an", "and", "or", "of", "to", "in", "is", "it", "for", "on", "by", "with", "that",
    "this", "from", "as", "be", "are", "self", "cls", "return", "if", "not", "function", "which",
];

pub struct Search {
    ids: Vec<NodeId>,
    weights: Vec<f64>,
    vectors: Vec<HashMap<String, f64>>,
    rarity: HashMap<String, f64>,
}

/// Cuts common endings, so `parsing`, `parsed` and `parses` all match `parse`.
fn stem(word: &str) -> String {
    let mut word = word.to_string();
    for ending in ["ing", "ed", "es", "s"] {
        if let Some(root) = word.strip_suffix(ending) {
            // Keeps `class` from turning into `clas`.
            let double_s = ending.ends_with('s') && root.ends_with('s');
            if root.len() >= 3 && !double_s {
                word = root.to_string();
                break;
            }
        }
    }
    if word.len() > 3 && word.ends_with('e') {
        word.pop();
    }
    word
}

fn terms(text: &str) -> impl Iterator<Item = String> {
    split_words(text).into_iter().filter(|w| !STOP_WORDS.contains(&w.as_str())).map(|w| stem(&w))
}

fn normalise(vector: &mut HashMap<String, f64>) {
    let length = vector.values().map(|v| v * v).sum::<f64>().sqrt();
    if length > 0.0 {
        vector.values_mut().for_each(|v| *v /= length);
    }
}

fn dot(a: &HashMap<String, f64>, b: &HashMap<String, f64>) -> f64 {
    let (small, large) = if a.len() < b.len() { (a, b) } else { (b, a) };
    small.iter().filter_map(|(word, x)| Some(x * large.get(word)?)).sum()
}

impl Search {
    pub fn new(graph: &Graph) -> Search {
        let mut ids = Vec::new();
        let mut weights = Vec::new();
        let mut vectors: Vec<HashMap<String, f64>> = Vec::new();
        for (id, symbol) in graph.symbols() {
            if !symbol.kind.is_callable() || symbol.tokens < MIN_TOKENS {
                continue;
            }
            let mut counts: HashMap<String, f64> = HashMap::new();
            for (word, count) in &symbol.words {
                for term in terms(word) {
                    *counts.entry(term).or_default() += f64::from(*count);
                }
            }
            counts.values_mut().for_each(|count| *count = 1.0 + count.ln());
            for term in terms(&symbol.name) {
                *counts.entry(term).or_default() += NAME_WEIGHT;
            }
            ids.push(id);
            weights.push(if is_test_path(graph.path(id)) { TEST_WEIGHT } else { 1.0 });
            vectors.push(counts);
        }
        let mut rarity: HashMap<String, f64> = HashMap::new();
        for vector in &vectors {
            for term in vector.keys() {
                *rarity.entry(term.clone()).or_default() += 1.0;
            }
        }
        let total = vectors.len() as f64;
        rarity.values_mut().for_each(|n| *n = (1.0 + total / *n).ln());
        for vector in &mut vectors {
            for (term, value) in vector.iter_mut() {
                *value *= rarity[term];
            }
            normalise(vector);
        }
        Search { ids, weights, vectors, rarity }
    }

    fn rank(&self, target: &HashMap<String, f64>, skip: Option<NodeId>) -> Vec<(NodeId, f64)> {
        let mut found: Vec<(NodeId, f64)> = self
            .ids
            .iter()
            .zip(self.weights.iter().zip(&self.vectors))
            .filter(|(id, _)| Some(**id) != skip)
            .map(|(id, (weight, vector))| (*id, weight * dot(target, vector)))
            .filter(|(_, score)| *score > 0.02)
            .collect();
        found.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        found
    }

    pub fn text(&self, text: &str) -> Vec<(NodeId, f64)> {
        let mut target: HashMap<String, f64> = HashMap::new();
        for term in terms(text) {
            if let Some(rarity) = self.rarity.get(&term) {
                target.insert(term, *rarity);
            }
        }
        normalise(&mut target);
        self.rank(&target, None)
    }

    pub fn similar(&self, id: NodeId) -> Vec<(NodeId, f64)> {
        match self.ids.iter().position(|known| *known == id) {
            Some(i) => self.rank(&self.vectors[i], Some(id)),
            None => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Index;
    use crate::parse::{parse, Lang};

    #[test]
    fn stems_share_a_root() {
        assert_eq!(stem("parsing"), stem("parses"));
        assert_eq!(stem("parsed"), stem("parse"));
        assert_eq!(stem("class"), "class");
    }

    #[test]
    fn finds_functions_by_behaviour() {
        let src = "def f1(path):\n    '''Read settings from disk.'''\n    data = load_file(path)\n    return parse(data)\n\ndef f2(user):\n    '''Send a welcome email.'''\n    message = render(user)\n    return smtp.deliver(message)\n\ndef f3(user):\n    message = render(user)\n    return smtp.deliver(message, user)\n";
        let mut index = Index::default();
        index.files.insert("a.py".into(), parse(src, Lang::Python).unwrap());
        let graph = Graph::build(index);
        let search = Search::new(&graph);
        let name = |hits: Vec<(NodeId, f64)>| graph.nodes[hits[0].0].name.clone();
        assert_eq!(name(search.text("reading the settings")), "f1");
        assert_eq!(name(search.text("emails")), "f2");
        assert_eq!(name(search.similar(graph.find("f2")[0])), "f3");
        assert!(search.text("zebra").is_empty());
    }
}
