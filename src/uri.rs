use percent_encoding::{AsciiSet, NON_ALPHANUMERIC};

/// The characters that `encodeURIComponent` escapes, which is what clients expect in addresses and file names.
pub const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');
