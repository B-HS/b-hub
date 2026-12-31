//! What files are about. Browsers do not know the type of every file, so the ending of the name decides where the type says nothing.

use std::{fmt::Write as _, sync::LazyLock};

use serde::Deserialize;
use strum::IntoEnumIterator;

const UNKNOWN_TYPE: &str = "application/octet-stream";

/// Lists can be limited to one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, strum::EnumIter, strum::IntoStaticStr)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum Kind {
    Image,
    Document,
    Video,
    Audio,
    Archive,
    Other,
}

impl Kind {
    pub fn name(self) -> &'static str {
        self.into()
    }
}

/// All types with these beginnings are of one kind.
const FAMILIES: [(&str, Kind); 4] = [
    ("image/", Kind::Image),
    ("text/", Kind::Document),
    ("video/", Kind::Video),
    ("audio/", Kind::Audio),
];

/// Types with the endings of their files. The first type with an ending is the one that files without a type are given.
const TYPES: &[(&str, Kind, &[&str])] = &[
    ("image/avif", Kind::Image, &["avif"]),
    ("image/bmp", Kind::Image, &["bmp"]),
    ("image/gif", Kind::Image, &["gif"]),
    ("image/heic", Kind::Image, &["heic"]),
    ("image/heif", Kind::Image, &["heif"]),
    ("image/jpeg", Kind::Image, &["jpg", "jpeg", "jfif"]),
    ("image/png", Kind::Image, &["png"]),
    ("image/svg+xml", Kind::Image, &["svg"]),
    ("image/tiff", Kind::Image, &["tif", "tiff"]),
    ("image/vnd.adobe.photoshop", Kind::Image, &["psd"]),
    ("image/webp", Kind::Image, &["webp"]),
    ("image/x-icon", Kind::Image, &["ico"]),
    ("video/mp4", Kind::Video, &["mp4", "m4v"]),
    ("video/mpeg", Kind::Video, &["mpg", "mpeg"]),
    ("video/quicktime", Kind::Video, &["mov"]),
    ("video/webm", Kind::Video, &["webm"]),
    ("video/x-matroska", Kind::Video, &["mkv"]),
    ("video/x-ms-wmv", Kind::Video, &["wmv"]),
    ("video/x-msvideo", Kind::Video, &["avi"]),
    ("audio/aac", Kind::Audio, &["aac"]),
    ("audio/flac", Kind::Audio, &["flac"]),
    ("audio/midi", Kind::Audio, &["mid", "midi"]),
    ("audio/mp4", Kind::Audio, &["m4a"]),
    ("audio/mpeg", Kind::Audio, &["mp3"]),
    ("audio/ogg", Kind::Audio, &["ogg", "oga", "opus"]),
    ("audio/wav", Kind::Audio, &["wav"]),
    ("audio/x-ms-wma", Kind::Audio, &["wma"]),
    ("application/ogg", Kind::Audio, &[]),
    ("text/plain", Kind::Document, &["txt", "log", "ini", "conf"]),
    ("text/css", Kind::Document, &["css"]),
    ("text/csv", Kind::Document, &["csv"]),
    // Pages can carry scripts. They are refused, also when the browser does not know what they are.
    ("text/html", Kind::Document, &["html", "htm", "xhtml"]),
    ("text/markdown", Kind::Document, &["md", "markdown"]),
    ("text/tab-separated-values", Kind::Document, &["tsv"]),
    ("application/epub+zip", Kind::Document, &["epub"]),
    ("application/json", Kind::Document, &["json"]),
    ("application/haansoftcell", Kind::Document, &["cell"]),
    ("application/haansoftshow", Kind::Document, &["show"]),
    ("application/msword", Kind::Document, &["doc", "dot"]),
    ("application/pdf", Kind::Document, &["pdf"]),
    ("application/rtf", Kind::Document, &["rtf"]),
    ("application/toml", Kind::Document, &["toml"]),
    ("application/vnd.hancom.hwpx", Kind::Document, &["hwpx"]),
    ("application/vnd.ms-excel", Kind::Document, &["xls", "xlt"]),
    ("application/vnd.ms-excel.sheet.binary.macroEnabled.12", Kind::Document, &["xlsb"]),
    ("application/vnd.ms-excel.sheet.macroEnabled.12", Kind::Document, &["xlsm"]),
    ("application/vnd.ms-excel.template.macroEnabled.12", Kind::Document, &["xltm"]),
    ("application/vnd.ms-powerpoint", Kind::Document, &["ppt", "pps", "pot"]),
    (
        "application/vnd.ms-powerpoint.presentation.macroEnabled.12",
        Kind::Document,
        &["pptm"],
    ),
    ("application/vnd.ms-powerpoint.slideshow.macroEnabled.12", Kind::Document, &["ppsm"]),
    ("application/vnd.ms-powerpoint.template.macroEnabled.12", Kind::Document, &["potm"]),
    ("application/vnd.ms-word.document.macroEnabled.12", Kind::Document, &["docm"]),
    ("application/vnd.ms-word.template.macroEnabled.12", Kind::Document, &["dotm"]),
    ("application/vnd.oasis.opendocument.presentation", Kind::Document, &["odp"]),
    ("application/vnd.oasis.opendocument.spreadsheet", Kind::Document, &["ods"]),
    ("application/vnd.oasis.opendocument.text", Kind::Document, &["odt"]),
    (
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        Kind::Document,
        &["pptx"],
    ),
    (
        "application/vnd.openxmlformats-officedocument.presentationml.slideshow",
        Kind::Document,
        &["ppsx"],
    ),
    (
        "application/vnd.openxmlformats-officedocument.presentationml.template",
        Kind::Document,
        &["potx"],
    ),
    (
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        Kind::Document,
        &["xlsx"],
    ),
    (
        "application/vnd.openxmlformats-officedocument.spreadsheetml.template",
        Kind::Document,
        &["xltx"],
    ),
    (
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        Kind::Document,
        &["docx"],
    ),
    (
        "application/vnd.openxmlformats-officedocument.wordprocessingml.template",
        Kind::Document,
        &["dotx"],
    ),
    ("application/x-hwp", Kind::Document, &["hwp"]),
    ("application/x-iwork-keynote-sffkey", Kind::Document, &["key"]),
    ("application/x-iwork-numbers-sffnumbers", Kind::Document, &["numbers"]),
    ("application/x-iwork-pages-sffpages", Kind::Document, &["pages"]),
    ("application/xml", Kind::Document, &["xml"]),
    ("application/yaml", Kind::Document, &["yaml", "yml"]),
    ("application/haansofthwp", Kind::Document, &[]),
    ("application/haansofthwpx", Kind::Document, &[]),
    ("application/hwp+zip", Kind::Document, &[]),
    ("application/vnd.apple.keynote", Kind::Document, &[]),
    ("application/vnd.apple.numbers", Kind::Document, &[]),
    ("application/vnd.apple.pages", Kind::Document, &[]),
    ("application/vnd.hancom.hwp", Kind::Document, &[]),
    ("application/x-yaml", Kind::Document, &[]),
    ("application/xhtml+xml", Kind::Document, &[]),
    ("application/gzip", Kind::Archive, &["gz", "tgz"]),
    ("application/vnd.rar", Kind::Archive, &["rar"]),
    ("application/x-7z-compressed", Kind::Archive, &["7z"]),
    ("application/x-bzip2", Kind::Archive, &["bz2"]),
    ("application/x-tar", Kind::Archive, &["tar"]),
    ("application/x-xz", Kind::Archive, &["xz"]),
    ("application/zip", Kind::Archive, &["zip"]),
    ("application/zstd", Kind::Archive, &["zst"]),
    ("application/x-bzip", Kind::Archive, &["bz"]),
    ("application/x-compressed", Kind::Archive, &[]),
    ("application/x-gtar", Kind::Archive, &[]),
    ("application/x-gzip", Kind::Archive, &[]),
    ("application/x-lzh-compressed", Kind::Archive, &["lzh"]),
    ("application/x-rar", Kind::Archive, &[]),
    ("application/x-rar-compressed", Kind::Archive, &[]),
    ("application/x-zip", Kind::Archive, &[]),
    ("application/x-zip-compressed", Kind::Archive, &[]),
    ("application/x-alz-compressed", Kind::Archive, &["alz"]),
    ("application/x-egg-compressed", Kind::Archive, &["egg"]),
];

/// The kind of a row of files as an expression, so that answers and conditions cannot disagree.
pub static KIND: LazyLock<String> = LazyLock::new(|| {
    const TYPE: &str = "TRIM(SUBSTRING_INDEX(mime_type, ';', 1))";
    const ENDING: &str = "IF(LOCATE('.', original_name) > 0, SUBSTRING_INDEX(original_name, '.', -1), '')";
    let mut expression = "CASE".to_owned();
    let mut when = |condition: &str, kind: Kind| write!(expression, " WHEN {condition} THEN '{}'", kind.name()).expect("strings grow");
    for (beginning, kind) in FAMILIES {
        when(&format!("mime_type LIKE '{beginning}%'"), kind);
    }
    let types = |kind| TYPES.iter().filter(move |(_, of, _)| *of == kind);
    for kind in Kind::iter().filter(|kind| *kind != Kind::Other) {
        let names: Vec<_> = types(kind).map(|(name, ..)| *name).collect();
        when(&format!("{TYPE} IN ('{}')", names.join("', '")), kind);
    }
    for kind in Kind::iter().filter(|kind| *kind != Kind::Other) {
        let endings: Vec<_> = types(kind).flat_map(|(.., endings)| *endings).copied().collect();
        when(&format!("{ENDING} IN ('{}')", endings.join("', '")), kind);
    }
    write!(expression, " ELSE '{}' END", Kind::Other.name()).expect("strings grow");
    expression
});

/// Goes by the name of a file where the type that came with it says nothing.
pub fn known_type<'a>(name: &str, mime_type: &'a str) -> &'a str {
    if mime_type.is_empty() || mime_type.eq_ignore_ascii_case(UNKNOWN_TYPE) {
        type_of(name)
    } else {
        mime_type
    }
}

/// Finds the type of a file by its name, for browsers that do not know it.
pub fn type_of(name: &str) -> &'static str {
    let ending = name.rsplit_once('.').map_or_default(|(_, ending)| ending.to_ascii_lowercase());
    TYPES
        .iter()
        .find(|(.., endings)| endings.contains(&ending.as_str()))
        .map_or(UNKNOWN_TYPE, |(name, ..)| name)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use sqlx::{Connection, MySqlConnection, QueryBuilder};

    use super::*;

    #[test]
    fn finds_types_by_names() {
        for (name, expected) in [
            ("보고서.hwp", "application/x-hwp"),
            ("server.log", "text/plain"),
            ("Cargo.TOML", "application/toml"),
            ("a.tar.gz", "application/gzip"),
            ("page.html", "text/html"),
            ("unknown.xyz", UNKNOWN_TYPE),
            ("zip", UNKNOWN_TYPE),
            ("a.", UNKNOWN_TYPE),
            ("", UNKNOWN_TYPE),
        ] {
            assert_eq!(type_of(name), expected, "{name}");
        }
    }

    #[test]
    fn names_everything_once() {
        let names: HashSet<_> = TYPES.iter().map(|(name, ..)| name).collect();
        assert_eq!(names.len(), TYPES.len());
        let endings: Vec<_> = TYPES.iter().flat_map(|(.., endings)| *endings).collect();
        assert_eq!(endings.iter().collect::<HashSet<_>>().len(), endings.len());
        for (name, kind, _) in TYPES {
            let family = FAMILIES.iter().find(|(beginning, _)| name.starts_with(beginning));
            assert!(family.is_none_or(|(_, family)| family == kind), "{name}");
        }
    }

    /// Only reads values that it brings along, so it works with the empty database that queries are checked against.
    #[tokio::test]
    async fn tells_the_kind_of_every_file() {
        let address = std::env::var("DATABASE_URL").expect("the hub is built with it as well");
        let mut database = MySqlConnection::connect(&address).await.unwrap();
        for (mime_type, name, expected) in [
            ("text/plain", "a.txt", Kind::Document),
            ("text/markdown", "a.md", Kind::Document),
            ("text/csv", "a.csv", Kind::Document),
            ("application/x-hwp", "a.hwp", Kind::Document),
            (UNKNOWN_TYPE, "a.HWP", Kind::Document),
            ("application/pdf", "a", Kind::Document),
            ("application/vnd.ms-excel.sheet.macroEnabled.12", "a", Kind::Document),
            ("application/vnd.ms-excel.sheet.macroenabled.12", "a", Kind::Document),
            (
                "application/vnd.openxmlformats-officedocument.presentationml.slideshow",
                "a",
                Kind::Document,
            ),
            (UNKNOWN_TYPE, "a.xlsm", Kind::Document),
            (UNKNOWN_TYPE, "a.PPSX", Kind::Document),
            (UNKNOWN_TYPE, "a.cell", Kind::Document),
            ("application/x-iwork-pages-sffpages", "a.pages", Kind::Document),
            ("application/x-iwork-numbers-sffnumbers", "a", Kind::Document),
            ("application/vnd.apple.keynote", "a", Kind::Document),
            (UNKNOWN_TYPE, "a.pages", Kind::Document),
            (UNKNOWN_TYPE, "a.key", Kind::Document),
            (UNKNOWN_TYPE, "a.show", Kind::Document),
            ("application/json; charset=utf-8", "a", Kind::Document),
            ("application/zip", "a", Kind::Archive),
            ("application/x-zip-compressed", "a.docx", Kind::Archive),
            (UNKNOWN_TYPE, "a.b.zip", Kind::Archive),
            ("IMAGE/PNG", "a.zip", Kind::Image),
            ("image/x-unknown", "a", Kind::Image),
            ("video/mp4", "a.mp3", Kind::Video),
            ("audio/mpeg", "a", Kind::Audio),
            ("application/ogg", "a", Kind::Audio),
            ("application/x-unknown", "a.mkv", Kind::Video),
            ("application/x-unknown", "a.bin", Kind::Other),
            (UNKNOWN_TYPE, "zip", Kind::Other),
            (UNKNOWN_TYPE, "a.", Kind::Other),
        ] {
            let mut query = QueryBuilder::new("SELECT ");
            query.push(&*KIND).push(" FROM (SELECT ").push_bind(mime_type);
            query.push(" AS mime_type, ").push_bind(name).push(" AS original_name) AS file");
            let kind: String = query.build_query_scalar().fetch_one(&mut database).await.unwrap();
            assert_eq!(kind, expected.name(), "{mime_type} {name}");
        }
    }
}
