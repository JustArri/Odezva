//! Where a tool's request goes: a service over HTTP, or, in tests, its
//! router in process.

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{Method, Request, header};
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use std::{future::Future, pin::Pin};

/// A service's answer.
pub struct Response {
    pub status: u16,
    pub content_type: String,
    pub body: Bytes,
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Sends one request: `uri` is the path and query, `/api/…`; a body is JSON.
pub trait Backend: Send + Sync {
    fn send(
        &self,
        method: Method,
        uri: String,
        body: Option<Vec<u8>>,
    ) -> BoxFuture<'_, Result<Response, String>>;

    /// Where it is, for messages.
    fn address(&self) -> &str;
}

/// A service at an HTTP address.
pub struct Http {
    base: String,
    client: Client<HttpConnector, Full<Bytes>>,
}

impl Http {
    pub fn new(base: &str) -> Self {
        Self {
            base: base.trim_end_matches('/').to_owned(),
            client: Client::builder(TokioExecutor::new()).build_http(),
        }
    }
}

impl Backend for Http {
    fn send(
        &self,
        method: Method,
        uri: String,
        body: Option<Vec<u8>>,
    ) -> BoxFuture<'_, Result<Response, String>> {
        Box::pin(async move {
            let request = request(method, format!("{}{uri}", self.base), body)?;
            let response = self
                .client
                .request(request)
                .await
                .map_err(|error| format!("{}: {error}", self.base))?;
            let status = response.status().as_u16();
            let content_type = content_type(response.headers());
            let body = response
                .into_body()
                .collect()
                .await
                .map_err(|error| format!("{}: {error}", self.base))?
                .to_bytes();
            Ok(Response {
                status,
                content_type,
                body,
            })
        })
    }

    fn address(&self) -> &str {
        &self.base
    }
}

/// A request that asks for JSON, with a JSON body if any.
pub fn request(
    method: Method,
    uri: String,
    body: Option<Vec<u8>>,
) -> Result<Request<Full<Bytes>>, String> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::ACCEPT, "application/json");
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    builder
        .body(Full::new(Bytes::from(body.unwrap_or_default())))
        .map_err(|error| error.to_string())
}

pub fn content_type(headers: &header::HeaderMap) -> String {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned()
}
