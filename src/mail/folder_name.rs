//! Folder names on IMAP servers, which write everything but ASCII in a variant of UTF-7.

use base64::{
    Engine, alphabet,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
};

use super::remote::FolderKind;

const BASE64: GeneralPurpose = GeneralPurpose::new(
    &alphabet::IMAP_MUTF7,
    GeneralPurposeConfig::new()
        .with_encode_padding(false)
        .with_decode_padding_mode(DecodePaddingMode::RequireNone)
        .with_decode_allow_trailing_bits(true),
);

/// What common mail programs call the folders that every mailbox has.
const KNOWN_NAMES: [(FolderKind, &[&str]); 6] = [
    (FolderKind::Inbox, &["inbox"]),
    (
        FolderKind::Sent,
        &[
            "sent",
            "sent items",
            "sent mail",
            "sent messages",
            "발신 메시지",
            "보낸 편지함",
            "보냄",
        ],
    ),
    (FolderKind::Drafts, &["draft", "drafts", "임시 보관함", "초안"]),
    (
        FolderKind::Trash,
        &[
            "bin",
            "deleted",
            "deleted items",
            "deleted messages",
            "trash",
            "지운 편지함",
            "휴지통",
        ],
    ),
    (
        FolderKind::Spam,
        &[
            "bulk mail",
            "junk",
            "junk e-mail",
            "junk email",
            "junk mail",
            "spam",
            "스팸",
            "스팸 편지함",
            "정크",
            "정크 메일",
        ],
    ),
    (
        FolderKind::Archive,
        &["archive", "archives", "보관 편지함", "보관함", "저장 편지함"],
    ),
];
/// Parts of paths that reveal the kind of a folder whose name is not known.
const REVEALING_PARTS: [(FolderKind, &str); 7] = [
    (FolderKind::Sent, "sent"),
    (FolderKind::Drafts, "draft"),
    (FolderKind::Trash, "trash"),
    (FolderKind::Trash, "deleted"),
    (FolderKind::Spam, "spam"),
    (FolderKind::Spam, "junk"),
    (FolderKind::Archive, "archive"),
];

pub fn encode(name: &str) -> String {
    let mut encoded = String::with_capacity(name.len());
    let mut shifted: Vec<u8> = Vec::new();
    for char in name.chars() {
        if matches!(char, ' '..='~') {
            shift(&mut encoded, &mut shifted);
            encoded.push(char);
            if char == '&' {
                encoded.push('-');
            }
        } else {
            let mut units = [0; 2];
            shifted.extend(char.encode_utf16(&mut units).iter().flat_map(|unit| unit.to_be_bytes()));
        }
    }
    shift(&mut encoded, &mut shifted);
    encoded
}

fn shift(encoded: &mut String, pending: &mut Vec<u8>) {
    if !pending.is_empty() {
        encoded.push('&');
        BASE64.encode_string(&*pending, encoded);
        encoded.push('-');
        pending.clear();
    }
}

/// Reads an encoded name. Names that are not encoded correctly are returned as they are.
pub fn decode(name: &str) -> String {
    try_decode(name).unwrap_or_else(|| name.to_owned())
}

fn try_decode(name: &str) -> Option<String> {
    let mut decoded = String::with_capacity(name.len());
    let mut rest = name;
    while let Some((plain, shifted)) = rest.split_once('&') {
        let (shifted, after) = shifted.split_once('-')?;
        decoded.push_str(plain);
        if shifted.is_empty() {
            decoded.push('&');
        } else {
            let bytes = BASE64.decode(shifted).ok()?;
            let units: Vec<_> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                .collect();
            decoded.push_str(&String::from_utf16(&units).ok()?);
        }
        rest = after;
    }
    decoded.push_str(rest);
    Some(decoded)
}

/// Guesses what a folder is for when the server does not tell.
pub fn kind(path: &str, name: &str) -> FolderKind {
    let name = name.trim().to_lowercase();
    if let Some((kind, _)) = KNOWN_NAMES.iter().find(|(_, names)| names.contains(&name.as_str())) {
        return *kind;
    }
    let path = path.to_lowercase();
    REVEALING_PARTS
        .iter()
        .find(|(_, part)| path.contains(part))
        .map_or(FolderKind::Custom, |(kind, _)| *kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_names() {
        for (name, encoded) in [
            ("INBOX", "INBOX"),
            ("A & B", "A &- B"),
            ("내게쓴메일함", "&sLSsjMT0ulTHfNVo-"),
            ("편지/2026 📮!", "&07jJwA-/2026 &2D3c7g-!"),
        ] {
            assert_eq!(encode(name), encoded);
            assert_eq!(decode(encoded), name);
        }
        for damaged in ["&", "&abc", "&!!-"] {
            assert_eq!(decode(damaged), damaged);
        }
    }

    #[test]
    fn recognizes_common_folders() {
        for (path, name, expected) in [
            ("Sent Messages", "Sent Messages", FolderKind::Sent),
            ("Mail/휴지통", "휴지통", FolderKind::Trash),
            ("INBOX.Junk", "Junk", FolderKind::Spam),
            ("old-drafts", "old-drafts", FolderKind::Drafts),
            ("프로젝트", "프로젝트", FolderKind::Custom),
        ] {
            assert_eq!(kind(path, name), expected, "{path}");
        }
    }
}
