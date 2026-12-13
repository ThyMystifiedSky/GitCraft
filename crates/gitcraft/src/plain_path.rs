/// A canonical path in the form people and settings use: on Windows without the
/// extended-length prefix canonicalize adds (`\\?\C:\x` is `C:\x`, `\\?\UNC\s\x` is `\\s\x`).
pub(crate) fn plain_path(path: &str) -> String {
    if !cfg!(windows) {
        return path.to_owned();
    }
    match path.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => path.strip_prefix(r"\\?\").unwrap_or(path).to_owned(),
    }
}
