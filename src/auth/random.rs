const ALPHANUMERIC: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
const URL_SAFE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const ID_LENGTH: usize = 32;

/// Creates an identifier for a database row or a session.
pub fn id() -> String {
    string(ALPHANUMERIC, ID_LENGTH)
}

/// Creates a secret that can be part of a URL.
pub fn url_safe(length: usize) -> String {
    string(URL_SAFE, length)
}

/// Picks characters uniformly by discarding random values that would favor some of them.
fn string(alphabet: &[u8], length: usize) -> String {
    let mask = u8::try_from(alphabet.len().next_power_of_two() - 1).expect("alphabets are short");
    let mut text = String::with_capacity(length);
    let mut bytes = [0; 64];
    while text.len() < length {
        getrandom::fill(&mut bytes).expect("the operating system provides randomness");
        let characters = bytes.iter().filter_map(|byte| alphabet.get(usize::from(byte & mask)));
        text.extend(characters.take(length - text.len()).map(|character| char::from(*character)));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_strings_of_the_requested_shape() {
        assert_eq!(id().len(), ID_LENGTH);
        assert!(id().chars().all(|character| character.is_ascii_alphanumeric()));
        assert_eq!(url_safe(128).len(), 128);
        assert_ne!(id(), id());
    }
}
