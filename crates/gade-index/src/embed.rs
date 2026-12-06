//! Lightweight stand-in for a vector embedding.
//!
//! Character trigrams hashed into a fixed bag, compared with cosine similarity.
//! This is not a neural embedding. A local model can replace [`cosine_ngram`]
//! later without changing `index.retrieve`. Enable it with `GADE_EMBEDDINGS=1`
//! or `index.retrieve` param `semantic: true`.

const DIM: usize = 256;

pub fn embed_env_enabled() -> bool {
    matches!(
        std::env::var("GADE_EMBEDDINGS").ok().as_deref(),
        Some("1") | Some("true") | Some("on") | Some("yes")
    )
}

pub fn cosine_ngram(left: &str, right: &str) -> f64 {
    let a = bag(left);
    let b = bag(right);
    let mut dot = 0.0;
    let mut na = 0.0;
    let mut nb = 0.0;
    for i in 0..DIM {
        dot += a[i] * b[i];
        na += a[i] * a[i];
        nb += b[i] * b[i];
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

fn bag(text: &str) -> [f64; DIM] {
    let mut weights = [0.0; DIM];
    let folded: String = text.chars().flat_map(|ch| ch.to_lowercase()).collect();
    let chars: Vec<char> = folded.chars().filter(|ch| !ch.is_whitespace()).collect();
    if chars.len() < 3 {
        return weights;
    }
    for window in chars.windows(3) {
        let mut hash = 2_166_136_261u32;
        for ch in window {
            hash ^= *ch as u32;
            hash = hash.wrapping_mul(16_777_619);
        }
        weights[(hash as usize) % DIM] += 1.0;
    }
    weights
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn similar_text_outranks_unrelated_text() {
        let query = "parse_config_helper";
        let close = cosine_ngram(query, "fn parse_config_helper() {}");
        let far = cosine_ngram(query, "zzzz unrelated muffin protocol");
        assert!(close > far, "close {close} far {far}");
        assert!(close > 0.2, "{close}");
    }
}
