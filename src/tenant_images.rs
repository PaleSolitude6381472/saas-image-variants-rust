use crate::infrai::{InfraiClient, InfraiError};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc};
use thiserror::Error;
use tokio::sync::RwLock;

const MAX_UPLOAD_BYTES: u64 = 12 * 1024 * 1024;

#[derive(Clone)]
pub struct TenantImageService {
    infrai: InfraiClient,
    accounts: Arc<RwLock<HashMap<String, AccountStatus>>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountStatus {
    Active,
    Suspended,
    Closed,
}

#[derive(Debug, Deserialize)]
pub struct OnboardTenant {
    pub tenant_id: String,
}

#[derive(Debug, Serialize)]
pub struct TenantAccount {
    pub tenant_id: String,
    pub status: AccountStatus,
    pub bucket: String,
}

#[derive(Debug, Deserialize)]
pub struct ChangeAccountStatus {
    pub status: AccountStatusInput,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountStatusInput {
    Active,
    Suspended,
    Closed,
}

#[derive(Debug, Deserialize)]
pub struct BeginUpload {
    pub filename: String,
    pub content_type: String,
    pub bytes: u64,
    pub request_id: String,
}

#[derive(Debug, Serialize)]
pub struct UploadTicket {
    pub object_key: String,
    pub upload_url: String,
    pub method: String,
}

#[derive(Debug, Deserialize)]
pub struct BuildVariant {
    pub object_key: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Serialize)]
pub struct ImageVariant {
    pub source_key: String,
    pub format: &'static str,
    pub result: serde_json::Value,
}

#[derive(Debug, Error)]
pub enum ServiceError {
    #[error("tenant id, filename, and request id must use letters, digits, dot, dash, or underscore")]
    InvalidName,
    #[error("content type must be image/jpeg, image/png, or image/webp")]
    InvalidContentType,
    #[error("upload must contain 1 to {MAX_UPLOAD_BYTES} bytes")]
    InvalidSize,
    #[error("variant dimensions must be between 1 and 4096 pixels")]
    InvalidDimensions,
    #[error("tenant was not found")]
    TenantNotFound,
    #[error("tenant account is not active")]
    AccountInactive,
    #[error(transparent)]
    Infrai(#[from] InfraiError),
}

impl TenantImageService {
    pub fn new(infrai: InfraiClient) -> Self {
        Self { infrai, accounts: Arc::new(RwLock::new(HashMap::new())) }
    }

    pub async fn onboard(&self, input: OnboardTenant) -> Result<TenantAccount, ServiceError> {
        validate_name(&input.tenant_id)?;
        let bucket = tenant_bucket(&input.tenant_id);
        self.infrai.create_bucket(&bucket).await?;
        self.accounts.write().await.insert(input.tenant_id.clone(), AccountStatus::Active);
        Ok(TenantAccount { tenant_id: input.tenant_id, status: AccountStatus::Active, bucket })
    }

    pub async fn change_status(&self, tenant_id: &str, input: ChangeAccountStatus) -> Result<TenantAccount, ServiceError> {
        let mut accounts = self.accounts.write().await;
        let current = accounts.get_mut(tenant_id).ok_or(ServiceError::TenantNotFound)?;
        *current = match input.status {
            AccountStatusInput::Active => AccountStatus::Active,
            AccountStatusInput::Suspended => AccountStatus::Suspended,
            AccountStatusInput::Closed => AccountStatus::Closed,
        };
        Ok(TenantAccount { tenant_id: tenant_id.to_owned(), status: *current, bucket: tenant_bucket(tenant_id) })
    }

    pub async fn begin_upload(&self, tenant_id: &str, input: BeginUpload) -> Result<UploadTicket, ServiceError> {
        self.require_active(tenant_id).await?;
        validate_name(&input.filename)?;
        validate_name(&input.request_id)?;
        validate_upload_policy(&input.content_type, input.bytes)?;
        let object_key = format!("originals/{}-{}", input.request_id, input.filename);
        let signed = self.infrai.presign_upload(
            &tenant_bucket(tenant_id), &object_key, &input.content_type, input.bytes, &input.request_id,
        ).await?;
        Ok(UploadTicket { object_key, upload_url: signed.url, method: signed.method })
    }

    pub async fn build_variant(&self, tenant_id: &str, input: BuildVariant) -> Result<ImageVariant, ServiceError> {
        self.require_active(tenant_id).await?;
        if input.width == 0 || input.height == 0 || input.width > 4096 || input.height > 4096 {
            return Err(ServiceError::InvalidDimensions);
        }
        let source = self.infrai.presign_download(&tenant_bucket(tenant_id), &input.object_key).await?;
        let result = self.infrai.resize(&source.url, input.width, input.height).await?;
        Ok(ImageVariant { source_key: input.object_key, format: "webp", result })
    }

    async fn require_active(&self, tenant_id: &str) -> Result<(), ServiceError> {
        match self.accounts.read().await.get(tenant_id) {
            Some(AccountStatus::Active) => Ok(()),
            Some(_) => Err(ServiceError::AccountInactive),
            None => Err(ServiceError::TenantNotFound),
        }
    }
}

fn tenant_bucket(tenant_id: &str) -> String {
    format!("saas-images-{tenant_id}")
}

fn validate_name(value: &str) -> Result<(), ServiceError> {
    let valid = !value.is_empty() && value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    if valid { Ok(()) } else { Err(ServiceError::InvalidName) }
}

fn validate_upload_policy(content_type: &str, bytes: u64) -> Result<(), ServiceError> {
    if !matches!(content_type, "image/jpeg" | "image/png" | "image/webp") {
        return Err(ServiceError::InvalidContentType);
    }
    if bytes == 0 || bytes > MAX_UPLOAD_BYTES {
        return Err(ServiceError::InvalidSize);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_policy_rejects_oversized_files_before_vendor_io() {
        assert!(matches!(
            validate_upload_policy("image/png", MAX_UPLOAD_BYTES + 1),
            Err(ServiceError::InvalidSize)
        ));
    }

}
