use crate::error::{message, Result};
use crate::sync;
use std::collections::{HashMap, HashSet};

pub const MODEL: &str = "nomic-embed-text:v1.5";
pub(super) const MAX_PASSAGES: usize = 4096;
const BATCH: usize = 24;
const DIMENSIONS: usize = 768;
const MIN_SCORE: f32 = 0.48;

pub type EmbedBatch<'a> = dyn FnMut(&[String]) -> Result<Vec<Vec<f32>>> + 'a;

pub struct SemanticRequest<'a> {
    pub model_identity: &'a str,
    pub embed: &'a mut EmbedBatch<'a>,
}

pub(super) struct Passage {
    pub row: i64,
    pub asset: String,
    pub text: String,
    pub key: String,
}

impl Passage {
    pub fn key(title: &str, text: &str) -> String {
        sync::hash(format!("{title}\n\n{text}").as_bytes())
    }
}

#[derive(Default)]
pub(super) struct Embeddings {
    model_identity: String,
    vectors: HashMap<String, Vec<f32>>,
}

impl Embeddings {
    pub fn rank(
        &mut self,
        passages: &[Passage],
        question: &str,
        request: &mut SemanticRequest<'_>,
    ) -> Result<Vec<(i64, String)>> {
        if request.model_identity != self.model_identity {
            self.vectors.clear();
            self.model_identity = request.model_identity.to_owned();
        }
        let mut seen = HashSet::new();
        let missing: Vec<_> = passages
            .iter()
            .filter(|item| !self.vectors.contains_key(&item.key) && seen.insert(&item.key))
            .collect();
        let retained: HashSet<_> = passages.iter().map(|item| &item.key).collect();
        self.vectors.retain(|key, _| retained.contains(key));
        for batch in missing.chunks(BATCH) {
            let texts: Vec<_> = batch
                .iter()
                .map(|item| format!("search_document: {}", item.text))
                .collect();
            for (item, vector) in batch.iter().zip(embed(request, &texts)?) {
                self.vectors.insert(item.key.clone(), vector);
            }
        }
        if passages.is_empty() {
            return Ok(Vec::new());
        }
        let query = embed(request, &[format!("search_query: {question}")])?
            .pop()
            .expect("validated query embedding count");
        let mut scores: Vec<_> = passages
            .iter()
            .filter_map(|item| {
                let vector = self.vectors.get(&item.key)?;
                let score: f32 = vector.iter().zip(&query).map(|(a, b)| a * b).sum();
                (score >= MIN_SCORE).then_some((item, score))
            })
            .collect();
        scores.sort_by(|(a, a_score), (b, b_score)| {
            b_score.total_cmp(a_score).then_with(|| a.row.cmp(&b.row))
        });
        let mut seen_assets = HashSet::new();
        Ok(scores
            .into_iter()
            .filter(|(item, _)| seen_assets.insert(&item.asset))
            .take(24)
            .map(|(item, _)| (item.row, item.key.clone()))
            .collect())
    }
}

fn embed(request: &mut SemanticRequest<'_>, texts: &[String]) -> Result<Vec<Vec<f32>>> {
    let mut vectors = (request.embed)(texts)?;
    if vectors.len() != texts.len() {
        return Err(message("Ollama returned the wrong number of embeddings."));
    }
    for vector in &mut vectors {
        if vector.len() != DIMENSIONS || vector.iter().any(|value| !value.is_finite()) {
            return Err(message("Ollama returned an invalid embedding."));
        }
        let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
        if !norm.is_finite() || norm <= f32::EPSILON {
            return Err(message("Ollama returned an empty embedding."));
        }
        vector.iter_mut().for_each(|value| *value /= norm);
    }
    Ok(vectors)
}
