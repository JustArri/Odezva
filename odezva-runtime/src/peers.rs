//! Calls to other job services, for split jobs whose parts run there.
//! Blocking, from any thread: each call runs on a small runtime of its
//! own and is waited for.

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{Method, Request, header};
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    sync::{Mutex, mpsc},
    time::Duration,
};

/// How long a call may take: an array of a part may be large.
const TIMEOUT: Duration = Duration::from_secs(600);

/// How long connecting may take: an address nothing answers at would
/// otherwise wait for the system's own timeout, minutes.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How a request asks for an `.npy` file rather than JSON.
pub const NPY: &str = "application/x-npy";

pub struct Peers {
    runtime: Mutex<Option<tokio::runtime::Runtime>>,
    client: Client<HttpConnector, Full<Bytes>>,
    /// The services it may call; empty: any a client names.
    allowed: Mutex<Vec<String>>,
}

impl Default for Peers {
    fn default() -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("peers")
            .enable_all()
            .build()
            .expect("failed to start the runtime for calls to other job services");
        let client = {
            let _entered = runtime.enter();
            let mut connector = HttpConnector::new();
            connector.set_connect_timeout(Some(CONNECT_TIMEOUT));
            Client::builder(TokioExecutor::new()).build(connector)
        };
        Self {
            runtime: Mutex::new(Some(runtime)),
            client,
            allowed: Mutex::default(),
        }
    }
}

impl Drop for Peers {
    fn drop(&mut self) {
        // Dropping a runtime blocks, which an async context forbids.
        if let Some(runtime) = self.runtime.lock().unwrap().take() {
            runtime.shutdown_background();
        }
    }
}

impl Peers {
    /// Allows calls to `services` only; empty, to any.
    pub fn allow(&self, services: Vec<String>) {
        *self.allowed.lock().unwrap() = services.iter().map(|service| base(service)).collect();
    }

    /// `service` as it is called, checked: an `http://` address, allowed.
    pub fn check(&self, service: &str) -> Result<String, String> {
        let address = base(service);
        if address.starts_with("https://") {
            return Err(format!(
                "{address}: other job services are called over plain http only"
            ));
        }
        if !address.starts_with("http://") {
            return Err(format!(
                "'{service}' is not a job service's address, such as http://host:8082"
            ));
        }
        let allowed = self.allowed.lock().unwrap();
        if !allowed.is_empty() && !allowed.contains(&address) {
            return Err(format!(
                "{address} is not a peer of this job service (--peer)"
            ));
        }
        Ok(address)
    }

    /// Sends a request, returning the status and the body.
    pub fn send(
        &self,
        method: Method,
        url: &str,
        body: Option<Vec<u8>>,
        accept: &str,
    ) -> Result<(u16, Bytes), String> {
        let mut builder = Request::builder()
            .method(method)
            .uri(url)
            .header(header::ACCEPT, accept);
        if body.is_some() {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
        }
        let request = builder
            .body(Full::new(Bytes::from(body.unwrap_or_default())))
            .map_err(|error| format!("{url}: {error}"))?;
        let client = self.client.clone();
        let (sender, receiver) = mpsc::channel();
        let url = url.to_owned();
        let call = async move {
            let answer = async {
                let response = client
                    .request(request)
                    .await
                    .map_err(|error| error.to_string())?;
                let status = response.status().as_u16();
                let body = response
                    .into_body()
                    .collect()
                    .await
                    .map_err(|error| error.to_string())?
                    .to_bytes();
                Ok::<_, String>((status, body))
            };
            let answer = match tokio::time::timeout(TIMEOUT, answer).await {
                Ok(answer) => answer,
                Err(_) => Err("no answer in time".into()),
            };
            let _ = sender.send(answer.map_err(|error| format!("{url}: {error}")));
        };
        match self.runtime.lock().unwrap().as_ref() {
            Some(runtime) => {
                runtime.spawn(call);
            }
            None => return Err("the job service is stopping".into()),
        }
        receiver
            .recv()
            .map_err(|_| "the job service is stopping".to_owned())?
    }

    /// `GET url` as JSON.
    pub fn get<T: DeserializeOwned>(&self, url: &str) -> Result<T, String> {
        let (status, body) = self.send(Method::GET, url, None, "application/json")?;
        answer(url, status, &body, 200)
    }

    /// `POST url` with a JSON body, answered with `expected` and JSON.
    pub fn post<T: DeserializeOwned>(
        &self,
        url: &str,
        body: &impl Serialize,
        expected: u16,
    ) -> Result<T, String> {
        let body = serde_json::to_vec(body).map_err(|error| error.to_string())?;
        let (status, answered) = self.send(Method::POST, url, Some(body), "application/json")?;
        answer(url, status, &answered, expected)
    }

    /// An array as an `.npy` file.
    pub fn npy(&self, url: &str) -> Result<Bytes, String> {
        let (status, body) = self.send(Method::GET, url, None, NPY)?;
        if status != 200 {
            return Err(format!(
                "{url}: HTTP {status}: {}",
                String::from_utf8_lossy(&body)
            ));
        }
        Ok(body)
    }
}

/// A service's address without a trailing slash.
pub fn base(service: &str) -> String {
    service.trim().trim_end_matches('/').to_owned()
}

fn answer<T: DeserializeOwned>(
    url: &str,
    status: u16,
    body: &[u8],
    expected: u16,
) -> Result<T, String> {
    if status != expected {
        // The service's own error message, if it sent one.
        let message = serde_json::from_slice::<serde_json::Value>(body)
            .ok()
            .and_then(|value| value.get("message")?.as_str().map(str::to_owned))
            .unwrap_or_else(|| String::from_utf8_lossy(body).into_owned());
        return Err(format!("{url}: HTTP {status}: {message}"));
    }
    serde_json::from_slice(body).map_err(|error| format!("{url}: {error}"))
}
