//! `/static`: the files of internal/web/static, embedded as the Go binary embeds them.

use std::path::Path as FilePath;
use std::sync::LazyLock;

use axum::extract::Path;
use axum::http::{StatusCode, header::CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use include_dir::{Dir, File, include_dir};
use sha2::{Digest, Sha256};

static STATIC: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../../../internal/web/static");

/// The fingerprint of `/static` in every asset's URL: the same value as Go's `StaticVersion`.
pub static VERSION: LazyLock<String> = LazyLock::new(|| {
    fn collect<'a>(dir: &'a Dir<'a>, out: &mut Vec<&'a File<'a>>) {
        out.extend(dir.files());
        dir.dirs().for_each(|d| collect(d, out));
    }
    let mut files = Vec::new();
    collect(&STATIC, &mut files);
    files.sort_by_key(|f| f.path()); // by path component, as fs.WalkDir goes
    let mut hash = Sha256::new();
    for f in files {
        let path = f.path().to_str().expect("a UTF-8 path").replace('\\', "/");
        hash.update(path);
        hash.update([0]);
        hash.update(f.contents());
    }
    let hex: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    hex[..12].to_owned()
});

pub async fn serve(Path(path): Path<String>) -> Response {
    let Some(file) = STATIC.get_file(&path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let extension = FilePath::new(&path).extension().and_then(|e| e.to_str());
    let content_type = match extension.unwrap_or_default() {
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "png" => "image/png",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        "wasm" => "application/wasm",
        _ => "text/plain; charset=utf-8",
    };
    ([(CONTENT_TYPE, content_type)], file.contents()).into_response()
}
