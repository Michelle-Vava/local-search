//! Turning text into search terms.

/// Split text into lowercase search terms: runs of letters and digits.
///
/// Anything else (spaces, punctuation, underscores) separates terms, so
/// `fn parse_HTTP(x)` becomes `fn`, `parse`, `http`, `x`.
pub fn tokenize(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| word.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_code_and_punctuation() {
        let words: Vec<String> = tokenize("fn parse_HTTP(x: i32) -> Ok").collect();
        assert_eq!(words, ["fn", "parse", "http", "x", "i32", "ok"]);
    }

    #[test]
    fn handles_accents_and_empty_text() {
        let words: Vec<String> = tokenize("El Niño, 1997!").collect();
        assert_eq!(words, ["el", "niño", "1997"]);
        assert_eq!(tokenize("  ...  ").count(), 0);
    }
}
