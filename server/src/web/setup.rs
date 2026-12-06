//! 처음 설정 화면 + 설정 비밀번호 (한줄설치 결정 2026-12-06).
//! 비밀번호는 설정을 바꿀 때만 묻는다 — 화면 보기·촬영 시작·정지는 안 묻는다.

use std::path::Path;

use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

use super::{ApiError, App, Done, Reply, blocking, body, ok};
use crate::auth::set_cookie;
use crate::setup::ScreenJob;

pub const CRSDK_PATH: &str = "/api/setup/crsdk";
// 소니 사이트의 여러 기계용 zip을 통째로 올려도 들어가게
const UPLOAD_MAX_BYTES: u64 = 2 << 30;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/setup", get(status))
        .route("/api/login", post(login))
        .route("/api/setup/password", post(set_password))
        .route("/api/setup/screen", post(set_screen))
        .route(CRSDK_PATH, put(put_crsdk))
}

/// 설정을 바꾸는 요청인가. 와이파이 찾기는 둘러보기라 안 묻는다.
pub fn needs_login(method: &Method, path: &str) -> bool {
    if method == Method::GET {
        return false;
    }
    path == "/api/config"
        || path.starts_with("/api/setup/")
        || (path.starts_with("/api/wifi/") && path != "/api/wifi/scan")
}

pub async fn guard(State(app): State<App>, request: Request, next: Next) -> Response {
    if needs_login(request.method(), request.uri().path()) {
        let cookie = request.headers().get(header::COOKIE).and_then(|v| v.to_str().ok());
        if !app.auth.allows(cookie) {
            // 화면은 401을 보면 비밀번호 창을 띄우고 같은 요청을 다시 보낸다 (web/js/api.js)
            return ApiError(StatusCode::UNAUTHORIZED, "설정 비밀번호를 넣어 주세요".into()).into_response();
        }
    }
    next.run(request).await
}

#[derive(Serialize)]
struct Status {
    /// 처음 설정 화면을 쓰는 기계인가 (파이). 내 컴퓨터에는 없다
    pi: bool,
    password_set: bool,
    /// 이 브라우저가 설정을 바꿀 수 있나
    allowed: bool,
    screen_on: bool,
    screen: ScreenJob,
    crsdk: bool,
    /// 완성본에 소니판 데몬이 들었나 — 없으면 소니 SDK를 넣어도 못 쓴다
    sony_daemon: bool,
    address: Option<String>,
    /// 이 기기 운영체제와 칩 — 어떤 소니 SDK를 받을지 알려 주려고
    os: String,
    arch: &'static str,
    sdk_package: Option<&'static str>,
    /// 정보 화면에 보이는 판
    version: &'static str,
}

async fn status(State(app): State<App>, request: Request) -> Reply<Status> {
    let cookie = request.headers().get(header::COOKIE).and_then(|v| v.to_str().ok()).map(str::to_owned);
    blocking(move || {
        let desktop = app.service.lock().desktop;
        Ok(Json(Status {
            pi: !desktop && cfg!(target_os = "linux"),
            password_set: app.auth.is_set(),
            allowed: app.auth.allows(cookie.as_deref()),
            screen_on: app.setup.screen_on(),
            screen: app.setup.screen_job(),
            crsdk: app.setup.crsdk_installed(),
            sony_daemon: app.setup.sony_daemon().is_file(),
            address: crate::system::lan_ip().map(|ip| format!("http://{ip}")),
            os: crate::setup::os_name(),
            arch: std::env::consts::ARCH,
            sdk_package: crate::setup::sdk_package(),
            version: env!("CARGO_PKG_VERSION"),
        }))
    })
    .await
}

#[derive(Deserialize)]
struct PasswordRequest {
    password: String,
}

fn with_cookie(token: &str) -> Response {
    ([(header::SET_COOKIE, set_cookie(token))], Json(Done { ok: true })).into_response()
}

async fn login(State(app): State<App>, bytes: Bytes) -> Result<Response, ApiError> {
    let request: PasswordRequest = body(&bytes)?;
    let token = blocking(move || Ok(app.auth.login(&request.password)?)).await?;
    Ok(with_cookie(&token))
}

/// 처음 정하기와 바꾸기. 바꾸기는 guard가 들어온 기기만 들여보낸다.
async fn set_password(State(app): State<App>, bytes: Bytes) -> Result<Response, ApiError> {
    let request: PasswordRequest = body(&bytes)?;
    let token = blocking(move || Ok(app.auth.set(&request.password)?)).await?;
    Ok(with_cookie(&token))
}

#[derive(Deserialize)]
struct ScreenRequest {
    on: bool,
}

async fn set_screen(State(app): State<App>, bytes: Bytes) -> Reply<Done> {
    let request: ScreenRequest = body(&bytes)?;
    blocking(move || {
        app.setup.set_screen(request.on)?;
        ok()
    })
    .await
}

/// 소니 SDK zip을 받아 풀고, 서버를 다시 켠다(systemd) — 다시 켜지면 소니판 데몬으로 찍는다.
async fn put_crsdk(State(app): State<App>, upload: Body) -> Reply<Done> {
    let Ok(_one) = app.upload.clone().try_lock_owned() else {
        return Err(ApiError::bad("다른 기기에서 소니 SDK를 올리는 중입니다"));
    };
    if app.service.running() {
        return Err(ApiError::bad("먼저 촬영을 멈추세요 — 소니 SDK를 넣으면 서버가 다시 켜집니다"));
    }
    let path = app.setup.upload_path();
    let saved = save_upload(upload, &path).await;
    let result = match saved {
        Ok(()) => {
            let zip = path.clone();
            blocking(move || {
                app.setup.install_crsdk(&zip)?;
                // 올리는 사이 다른 폰이 촬영을 시작했으면 끊지 않는다 (exit_server가 촬영 중이면 거절한다)
                if app.service.exit_server().is_err() {
                    return Err(ApiError::bad("소니 SDK를 넣었습니다. 촬영 중이라 다음에 파이를 켤 때부터 씁니다"));
                }
                ok()
            })
            .await
        }
        Err(exc) => Err(exc),
    };
    let _ = tokio::fs::remove_file(&path).await;
    result
}

async fn save_upload(upload: Body, path: &Path) -> Result<(), ApiError> {
    let fail = |exc: std::io::Error| ApiError::bad(format!("올린 파일을 못 적었습니다: {exc}"));
    let mut file = tokio::fs::File::create(path).await.map_err(fail)?;
    let mut stream = upload.into_data_stream();
    let mut total = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|exc| ApiError::bad(format!("올리다 끊겼습니다: {exc}")))?;
        total += chunk.len() as u64;
        if total > UPLOAD_MAX_BYTES {
            return Err(ApiError::bad("파일이 너무 큽니다 — 소니 사이트에서 받은 zip을 그대로 올려 주세요"));
        }
        file.write_all(&chunk).await.map_err(fail)?;
    }
    file.flush().await.map_err(fail)
}
