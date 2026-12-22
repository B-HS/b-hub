use include_dir::{Dir, include_dir};

/// Files that are served as they are.
static PUBLIC: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/public");

/// Finds a file by its path, such as `icon/docker.svg`.
pub fn find(path: &str) -> Option<&'static [u8]> {
    PUBLIC.get_file(path).map(include_dir::File::contents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_public_files() {
        assert!(find("favicon.ico").is_some());
        assert!(find("icon/docker.svg").is_some());
        for path in ["", "icon", "../Cargo.toml", "icon/../favicon.ico", "/favicon.ico"] {
            assert!(find(path).is_none(), "{path}");
        }
    }
}
