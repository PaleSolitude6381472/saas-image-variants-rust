use axum::{extract::{Path, State}, http::StatusCode, response::{IntoResponse, Response}, routing::post, Json, Router};
use saas_image_variants::{
    infrai::{InfraiClient, InfraiError},
    tenant_images::{BeginUpload, BuildVariant, ChangeAccountStatus, OnboardTenant, ServiceError, TenantImageService},
};
use serde_json::json;

#[tokio::main]
async fn main() {
    let service = TenantImageService::new(InfraiClient::from_env().expect("INFRAI_API_KEY must be set"));
    let app = Router::new()
        .route("/tenants", post(onboard))
        .route("/tenants/:tenant_id/status", post(change_status))
        .route("/tenants/:tenant_id/uploads", post(begin_upload))
        .route("/tenants/:tenant_id/variants", post(build_variant))
        .with_state(service);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await.expect("bind port 3000");
    axum::serve(listener, app).await.expect("serve HTTP API");
}

async fn onboard(State(service): State<TenantImageService>, Json(input): Json<OnboardTenant>) -> Result<impl IntoResponse, ApiResponseError> {
    Ok((StatusCode::CREATED, Json(service.onboard(input).await?)))
}

async fn change_status(Path(tenant_id): Path<String>, State(service): State<TenantImageService>, Json(input): Json<ChangeAccountStatus>) -> Result<impl IntoResponse, ApiResponseError> {
    Ok(Json(service.change_status(&tenant_id, input).await?))
}

async fn begin_upload(Path(tenant_id): Path<String>, State(service): State<TenantImageService>, Json(input): Json<BeginUpload>) -> Result<impl IntoResponse, ApiResponseError> {
    Ok((StatusCode::CREATED, Json(service.begin_upload(&tenant_id, input).await?)))
}

async fn build_variant(Path(tenant_id): Path<String>, State(service): State<TenantImageService>, Json(input): Json<BuildVariant>) -> Result<impl IntoResponse, ApiResponseError> {
    Ok((StatusCode::CREATED, Json(service.build_variant(&tenant_id, input).await?)))
}

struct ApiResponseError(ServiceError);

impl From<ServiceError> for ApiResponseError {
    fn from(value: ServiceError) -> Self { Self(value) }
}

impl IntoResponse for ApiResponseError {
    fn into_response(self) -> Response {
        let status = match &self.0 {
            ServiceError::InvalidName | ServiceError::InvalidContentType | ServiceError::InvalidSize | ServiceError::InvalidDimensions => StatusCode::BAD_REQUEST,
            ServiceError::TenantNotFound => StatusCode::NOT_FOUND,
            ServiceError::AccountInactive => StatusCode::CONFLICT,
            ServiceError::Infrai(InfraiError::Rejected { status, .. }) if (400..500).contains(status) => StatusCode::from_u16(*status).unwrap_or(StatusCode::BAD_REQUEST),
            ServiceError::Infrai(_) => StatusCode::BAD_GATEWAY,
        };
        (status, Json(json!({ "error": self.0.to_string() }))).into_response()
    }
}

