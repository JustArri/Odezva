//! Resources: context an agent reads, and the answers too large for a
//! tool. `odezva://{service}/{path}` is any GET of a service's API, at
//! `/api/{path}`; `odezva://book/{page}` a page of the book.

use crate::bridge::Bridge;
use hyper::Method;
use rmcp::{
    ErrorData,
    model::{ListResourcesResult, ReadResourceResult},
};
use serde_json::json;
use std::path::{Component, Path};

const SCHEME: &str = "odezva://";

pub fn list(bridge: &Bridge) -> ListResourcesResult {
    let mut resources = Vec::new();
    if bridge.editor().is_some() {
        resources.push(json!({
            "uri": format!("{SCHEME}editor/project-schema"),
            "name": "project-schema",
            "title": "The project file's JSON Schema",
            "mimeType": "application/json",
        }));
    }
    for (_, service) in bridge.job_services() {
        resources.push(json!({
            "uri": format!("{SCHEME}{}/solvers", service.name),
            "name": format!("{}-solvers", service.name),
            "title": format!("The solvers on {}, with their settings and capabilities", service.name),
            "mimeType": "application/json",
        }));
    }
    if let Some(book) = &bridge.book {
        for (page, title) in pages(book) {
            resources.push(json!({
                "uri": format!("{SCHEME}book/{page}"),
                "name": page,
                "title": title,
                "mimeType": "text/markdown",
            }));
        }
    }
    serde_json::from_value(json!({ "resources": resources })).expect("valid resources")
}

pub async fn read(bridge: &Bridge, uri: &str) -> Result<ReadResourceResult, ErrorData> {
    let missing = |why: String| ErrorData::resource_not_found(why, Some(json!({ "uri": uri })));
    let rest = uri
        .strip_prefix(SCHEME)
        .ok_or_else(|| missing(format!("{uri} is not an {SCHEME} resource")))?;
    let (owner, path) = rest.split_once('/').unwrap_or((rest, ""));
    if owner == "book" {
        let book = bridge
            .book
            .as_ref()
            .ok_or_else(|| missing("the book's pages are not at hand".into()))?;
        let file =
            page(book, path).ok_or_else(|| missing(format!("the book has no page {path}")))?;
        let text = std::fs::read_to_string(&file).map_err(|error| missing(error.to_string()))?;
        return Ok(contents(uri, "text/markdown", text));
    }
    let service = bridge
        .services
        .iter()
        .find(|service| service.name == owner)
        .ok_or_else(|| missing(format!("there is no service {owner}")))?;
    let api = format!("/api/{path}");
    let response = service
        .backend
        .send(Method::GET, api, None)
        .await
        .map_err(|error| ErrorData::internal_error(error, None))?;
    let text = String::from_utf8_lossy(&response.body).into_owned();
    if response.status != 200 {
        return Err(missing(format!("HTTP {}: {text}", response.status)));
    }
    let mime = response
        .content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_owned();
    Ok(contents(
        uri,
        if mime.is_empty() {
            "application/json"
        } else {
            &mime
        },
        text,
    ))
}

fn contents(uri: &str, mime: &str, text: String) -> ReadResourceResult {
    serde_json::from_value(json!({
        "contents": [{ "uri": uri, "mimeType": mime, "text": text }],
    }))
    .expect("valid contents")
}

/// The book's pages, by their path from its root, with their titles.
fn pages(book: &Path) -> Vec<(String, String)> {
    let mut pages = Vec::new();
    let mut pending = vec![book.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|extension| extension == "md")
                && let Ok(relative) = path.strip_prefix(book)
            {
                let relative = relative.to_string_lossy().replace('\\', "/");
                if relative == "SUMMARY.md" {
                    continue;
                }
                let title = std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|text| {
                        text.lines().find_map(|line| {
                            line.strip_prefix("# ").map(str::trim).map(str::to_owned)
                        })
                    })
                    .unwrap_or_else(|| relative.clone());
                pages.push((relative, title));
            }
        }
    }
    pages.sort();
    pages
}

/// The file of a page, if `page` is one inside the book.
fn page(book: &Path, page: &str) -> Option<std::path::PathBuf> {
    let relative = Path::new(page);
    let inside = relative
        .components()
        .all(|component| matches!(component, Component::Normal(_)));
    let file = book.join(relative);
    (inside && file.extension().is_some_and(|extension| extension == "md") && file.is_file())
        .then_some(file)
}
