use reqwest::{Method, StatusCode};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{env, time::Duration};
use thiserror::Error;

pub const DEFAULT_BASE_URL: &str = "https://api.infrai.cc";

#[derive(Clone)]
pub struct InfraiClient {
    http: reqwest::Client,
    api_key: String,
    base_url: String,
}

#[derive(Debug, Deserialize)]
struct Envelope<T> {
    ok: bool,
    data: Option<T>,
    error: Option<ApiErrorBody>,
    #[allow(dead_code)]
    metadata: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ApiErrorBody {
    pub code: String,
    #[serde(default)]
    pub message: String,
    #[serde(flatten)]
    pub details: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Error)]
pub enum InfraiError {
    #[error("INFRAI_API_KEY is not set")]
    MissingKey,
    #[error("request could not be sent: {0}")]
    Transport(#[from] reqwest::Error),
    #[error("Infrai rejected the request ({status}): {error:?}")]
    Rejected { status: u16, error: ApiErrorBody },
    #[error("Infrai returned HTTP {0}")]
    Http(u16),
    #[error("successful response did not contain data")]
    MissingData,
    #[error("response did not contain an error detail")]
    MissingError,
    #[error("path segment is invalid")]
    InvalidPath,
}

#[derive(Debug, Deserialize)]
pub struct PresignedObject {
    pub url: String,
    #[serde(default = "put_method")]
    pub method: String,
}

fn put_method() -> String {
    "PUT".to_owned()
}

#[derive(Debug, Serialize)]
struct CreateBucket<'a> {
    name: &'a str,
}

#[derive(Debug, Serialize)]
struct PresignPut<'a> {
    op: &'static str,
    expires_seconds: u32,
    content_type: &'a str,
    max_bytes: u64,
    idempotency_key: &'a str,
}

#[derive(Debug, Serialize)]
struct ResizeImage<'a> {
    image: &'a str,
    width: u32,
    height: u32,
    fit: &'static str,
    enlarge: bool,
    format: &'static str,
    store: bool,
}

impl InfraiClient {
    pub fn from_env() -> Result<Self, InfraiError> {
        let api_key = env::var("INFRAI_API_KEY").map_err(|_| InfraiError::MissingKey)?;
        Ok(Self {
            http: reqwest::Client::new(),
            api_key,
            base_url: DEFAULT_BASE_URL.to_owned(),
        })
    }

    pub async fn create_bucket(&self, name: &str) -> Result<serde_json::Value, InfraiError> {
        self.call(Method::POST, "/v1/storage/bucket/create", Some(&CreateBucket { name }))
            .await
    }

    pub async fn presign_upload(
        &self,
        bucket: &str,
        key: &str,
        content_type: &str,
        max_bytes: u64,
        idempotency_key: &str,
    ) -> Result<PresignedObject, InfraiError> {
        let path = self.object_path("/v1/storage/object/presign/{bucket}/{key}", bucket, key)?;
        self.call(
            Method::POST,
            &path,
            Some(&PresignPut {
                op: "put",
                expires_seconds: 600,
                content_type,
                max_bytes,
                idempotency_key,
            }),
        )
        .await
    }

    pub async fn presign_download(&self, bucket: &str, key: &str) -> Result<PresignedObject, InfraiError> {
        #[derive(Serialize)]
        struct PresignGet {
            op: &'static str,
            expires_seconds: u32,
        }
        let path = self.object_path("/v1/storage/object/presign/{bucket}/{key}", bucket, key)?;
        self.call(Method::POST, &path, Some(&PresignGet { op: "get", expires_seconds: 600 }))
            .await
    }

    pub async fn resize(
        &self,
        image: &str,
        width: u32,
        height: u32,
    ) -> Result<serde_json::Value, InfraiError> {
        self.call(
            Method::POST,
            "/v1/image/resize",
            Some(&ResizeImage {
                image,
                width,
                height,
                fit: "cover",
                enlarge: false,
                format: "webp",
                store: true,
            }),
        )
        .await
    }

    fn object_path(&self, prefix: &str, bucket: &str, key: &str) -> Result<String, InfraiError> {
        let mut url = reqwest::Url::parse(&self.base_url).map_err(|_| InfraiError::InvalidPath)?;
        {
            let mut segments = url.path_segments_mut().map_err(|_| InfraiError::InvalidPath)?;
            segments.pop_if_empty();
            for segment in prefix.trim_start_matches('/').split('/') {
                match segment {
                    "{bucket}" => { segments.push(bucket); }
                    "{key}" => { segments.push(key); }
                    value => { segments.push(value); }
                }
            }
        }
        Ok(url.path().to_owned())
    }

    async fn call<T, B>(&self, method: Method, path: &str, body: Option<&B>) -> Result<T, InfraiError>
    where
        T: DeserializeOwned,
        B: Serialize + ?Sized,
    {
        for attempt in 0..4 {
            let mut request = self
                .http
                .request(method.clone(), format!("{}{}", self.base_url, path))
                .bearer_auth(&self.api_key);
            if let Some(value) = body {
                request = request.json(value);
            }
            let response = request.send().await?;
            let status = response.status();
            let retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<u64>().ok());
            let envelope: Envelope<T> = response.json().await?;

            if status == StatusCode::TOO_MANY_REQUESTS && attempt < 3 {
                let delay = retry_after.unwrap_or(1_u64 << attempt);
                tokio::time::sleep(Duration::from_secs(delay)).await;
                continue;
            }
            if !envelope.ok {
                return Err(InfraiError::Rejected {
                    status: status.as_u16(),
                    error: envelope.error.ok_or(InfraiError::MissingError)?,
                });
            }
            if status.is_server_error() {
                return Err(InfraiError::Http(status.as_u16()));
            }
            return envelope.data.ok_or(InfraiError::MissingData);
        }
        unreachable!("retry loop returns on its final attempt")
    }
}
