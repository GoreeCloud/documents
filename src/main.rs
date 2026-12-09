// SPDX-License-Identifier: AGPL-3.0-or-later
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use goreecloud_documents::{Error, LIMIT, Store};
use std::{path::PathBuf, sync::Arc};
use subtle::ConstantTimeEq;
use tower_http::{services::ServeDir, set_header::SetResponseHeaderLayer};
#[derive(Clone)]
struct App {
    store: Arc<Store>,
    token: Arc<str>,
}
fn auth(h: &HeaderMap, a: &App) -> Result<(), StatusCode> {
    let value = h
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    if value.as_bytes().ct_eq(a.token.as_bytes()).into() {
        Ok(())
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}
fn status(e: Error) -> StatusCode {
    match e {
        Error::Invalid => StatusCode::BAD_REQUEST,
        Error::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        Error::Missing => StatusCode::NOT_FOUND,
        Error::Integrity | Error::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}
async fn list(
    State(a): State<App>,
    h: HeaderMap,
) -> Result<Json<Vec<goreecloud_documents::Document>>, StatusCode> {
    auth(&h, &a)?;
    let docs = tokio::task::spawn_blocking(move || a.store.list())
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(status)?;
    Ok(Json(docs))
}
async fn upload(State(a): State<App>, h: HeaderMap, b: Bytes) -> Result<Response, StatusCode> {
    auth(&h, &a)?;
    let title = h
        .get("x-document-title")
        .and_then(|v| v.to_str().ok())
        .ok_or(StatusCode::BAD_REQUEST)?
        .to_owned();
    let (d, new) = tokio::task::spawn_blocking(move || a.store.import(&title, &b))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(status)?;
    Ok((
        if new {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        Json(d),
    )
        .into_response())
}
async fn verify(
    State(a): State<App>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<goreecloud_documents::Document>, StatusCode> {
    auth(&h, &a)?;
    Ok(Json(
        tokio::task::spawn_blocking(move || a.store.verify(&id))
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .map_err(status)?,
    ))
}
async fn guard(State(a): State<App>, req: Request, next: Next) -> Result<Response, StatusCode> {
    auth(req.headers(), &a)?;
    Ok(next.run(req).await)
}
fn api(a: App) -> Router {
    Router::new()
        .route("/api/v1/documents", get(list))
        .route("/api/v1/documents/import", post(upload))
        .route("/api/v1/documents/{id}/verify", post(verify))
        .layer(DefaultBodyLimit::max(LIMIT))
        .route_layer(middleware::from_fn_with_state(a.clone(), guard))
        .route(
            "/api/v1/health",
            get(|| async {
                Json(serde_json::json!({"status":"development","network":"loopback"}))
            }),
        )
        .with_state(a)
}
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::var_os("DOCUMENTS_DATA").ok_or("DOCUMENTS_DATA is required")?;
    let token = std::env::var("DOCUMENTS_TOKEN").map_err(|_| "DOCUMENTS_TOKEN is required")?;
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("use a 32-byte randomly generated hex development token".into());
    }
    let port = std::env::var("DOCUMENTS_PORT")
        .unwrap_or("8787".into())
        .parse::<u16>()?;
    let root = PathBuf::from(root);
    let store = Store::open(&root).map_err(|_| "private data root required (0700)")?;
    let a = App {
        store: Arc::new(store),
        token: token.into(),
    };
    let web =
        std::env::var_os("DOCUMENTS_WEB").ok_or("DOCUMENTS_WEB (built web directory) required")?;
    let web = PathBuf::from(web).canonicalize()?;
    let data = root.canonicalize()?;
    if web.starts_with(&data) || data.starts_with(&web) {
        return Err("web and data roots must be disjoint".into());
    }
    let app=api(a).fallback_service(ServeDir::new(web)).layer(SetResponseHeaderLayer::overriding(header::CACHE_CONTROL,HeaderValue::from_static("no-store"))).layer(SetResponseHeaderLayer::overriding(header::X_CONTENT_TYPE_OPTIONS,HeaderValue::from_static("nosniff"))).layer(SetResponseHeaderLayer::overriding(header::CONTENT_SECURITY_POLICY,HeaderValue::from_static("default-src 'self'; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'")));
    let l = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    println!("Documents development preview on {}", l.local_addr()?);
    axum::serve(l, app).await?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;
    #[tokio::test]
    async fn api_auth_and_import() {
        let t = tempfile::tempdir().unwrap();
        let app = api(App {
            store: Arc::new(Store::open(t.path().join("library")).unwrap()),
            token: "test-token".into(),
        });
        let request = |method: &str, uri: &str, body: &'static str, authorized: bool| {
            let mut r = Request::builder()
                .method(method)
                .uri(uri)
                .header("x-document-title", "synthetic.txt");
            if authorized {
                r = r.header("authorization", "Bearer test-token")
            }
            r.body(Body::from(body)).unwrap()
        };
        assert_eq!(
            app.clone()
                .oneshot(request("GET", "/api/v1/documents", "", false))
                .await
                .unwrap()
                .status(),
            401
        );
        assert_eq!(
            app.clone()
                .oneshot(request(
                    "POST",
                    "/api/v1/documents/import",
                    "synthetic",
                    false
                ))
                .await
                .unwrap()
                .status(),
            401
        );
        assert_eq!(
            app.clone()
                .oneshot(request(
                    "POST",
                    "/api/v1/documents/import",
                    "synthetic",
                    true
                ))
                .await
                .unwrap()
                .status(),
            201
        );
        assert_eq!(
            app.clone()
                .oneshot(request(
                    "POST",
                    "/api/v1/documents/import",
                    "synthetic",
                    true
                ))
                .await
                .unwrap()
                .status(),
            200
        );
        assert_eq!(
            app.oneshot(request("GET", "/api/v1/documents", "", true))
                .await
                .unwrap()
                .status(),
            200
        );
    }
}
