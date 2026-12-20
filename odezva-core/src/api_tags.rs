//! The tags that group both services' operations: sections in their docs,
//! and the MCP service's toolsets.

use utoipa::openapi::OpenApi;

/// Tags every operation of `api` with `tag`. Each service tags a module's
/// router with the module's name, so an endpoint is tagged by where it is
/// routed, with nothing to remember.
pub fn tag(api: &mut OpenApi, tag: &str) {
    for item in api.paths.paths.values_mut() {
        let operations = [
            &mut item.get,
            &mut item.put,
            &mut item.post,
            &mut item.delete,
            &mut item.patch,
        ];
        for operation in operations.into_iter().flatten() {
            operation.tags = Some(vec![tag.to_owned()]);
        }
    }
}
