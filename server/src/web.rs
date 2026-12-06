//! 웹 API + 화면 (계획 Phase 4-2, 웹화면 계획). 컨트롤러에는 인터넷이 없다 — 화면 파일은 전부 web 폴더 안에 있다.
//!
//! 서비스 호출은 데몬을 기다리느라 수십 초 막힐 수 있다 — 전부 막혀도 되는 스레드(spawn_blocking)에서 부른다.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{ConnectInfo, Path as UrlPath, Query, Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tower_http::CompressionLevel;
use tower_http::compression::CompressionLayer;
use tower_http::services::{ServeDir, ServeFile};

use crate::Invalid;
use crate::auth::Auth;
use crate::config::Config;
use crate::exposure_table::{Param, PerParam};
use crate::ipc_control::PropValue;
use crate::service::{Service, ServiceError};
use crate::setup::Setup;
use crate::wifi::{WifiError, WifiRemote};

// 폰 데이터로 볼 때 상태(글자)가 1/7~1/10로 준다. 사진(JPEG)은 알아서 건너뛴다. 9는 파이 일만 늘고 거의 안 준다
const GZIP_LEVEL: i32 = 5;

mod setup;

#[derive(Clone)]
struct App {
    service: Arc<Service>,
    wifi: Arc<WifiRemote>,
    auth: Arc<Auth>,
    setup: Arc<Setup>,
    // 소니 SDK zip은 한 번에 하나만 받는다 — 같은 자리에 적는다
    upload: Arc<tokio::sync::Mutex<()>>,
}

/// 화면에 띄울 실패 — {"error": 글}. 화면은 이 글을 그대로 띄운다.
struct ApiError(StatusCode, String);

impl ApiError {
    fn bad(text: impl Into<String>) -> Self {
        ApiError(StatusCode::BAD_REQUEST, text.into())
    }
}

impl From<ServiceError> for ApiError {
    fn from(exc: ServiceError) -> Self {
        ApiError::bad(exc.0)
    }
}

impl From<Invalid> for ApiError {
    fn from(exc: Invalid) -> Self {
        ApiError::bad(exc.0)
    }
}

impl From<WifiError> for ApiError {
    fn from(exc: WifiError) -> Self {
        ApiError::bad(exc.to_string())
    }
}

impl From<QueryRejection> for ApiError {
    fn from(exc: QueryRejection) -> Self {
        ApiError::bad(exc.body_text())
    }
}

impl From<PathRejection> for ApiError {
    fn from(exc: PathRejection) -> Self {
        ApiError::bad(exc.body_text())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

type Reply<T = Value> = Result<Json<T>, ApiError>;

/// 할 일을 했다 — {"ok": true}.
#[derive(Serialize)]
struct Done {
    ok: bool,
}

fn ok() -> Reply<Done> {
    Ok(Json(Done { ok: true }))
}

/// 막혀도 되는 스레드에서 돌린다.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result,
        Err(exc) => {
            ::log::error!("handler failed: {exc}");
            Err(ApiError(StatusCode::INTERNAL_SERVER_ERROR, "서버 오류".into()))
        }
    }
}

fn body<T: DeserializeOwned>(bytes: &Bytes) -> Result<T, ApiError> {
    let raw: &[u8] = if bytes.iter().all(u8::is_ascii_whitespace) { b"{}" } else { bytes };
    serde_json::from_slice(raw).map_err(|exc| ApiError::bad(exc.to_string()))
}

/// 다른 사이트가 폰 브라우저로 몰래 보내는 단순 요청(form·text/plain·본문 없음)을 막는다.
/// JSON 요청은 브라우저가 사전 확인(CORS)을 먼저 하고, 여기엔 CORS 허용이 없어 거기서 막힌다
async fn json_only(request: Request, next: Next) -> Response {
    let content_type = request.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let sends = request.method() == Method::POST || request.method() == Method::PUT;
    // 소니 SDK zip도 JSON과 같이 사전 확인을 거치는 모양이라 다른 사이트가 몰래 못 보낸다
    let zip = request.uri().path() == setup::CRSDK_PATH && content_type == "application/zip";
    if sends && !zip && !content_type.starts_with("application/json") {
        return (StatusCode::UNSUPPORTED_MEDIA_TYPE, Json(json!({"error": "JSON 요청만 받습니다"}))).into_response();
    }
    next.run(request).await
}

async fn revalidate(mut response: Response) -> Response {
    response.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-cache"));
    response
}

pub fn router(service: Arc<Service>, wifi: Arc<WifiRemote>, web_dir: &Path) -> Router {
    let auth = Arc::new(Auth::new(&service.data_dir));
    let setup = Arc::new(Setup::new(&crate::project_root(), &service.data_dir));
    let app = App { service, wifi, auth, setup, upload: Arc::default() };
    // 새 판을 깔면 화면 파일도 바뀐다 — 캐시 지시가 없으면 브라우저가 옛 파일을 며칠씩 쓴다. 쓸 때마다 ETag로 물어보게 한다
    let pages = Router::new()
        .route_service("/", ServeFile::new(web_dir.join("index.html")))
        .route_service("/setup", ServeFile::new(web_dir.join("setup.html")))
        .nest_service("/static", ServeDir::new(web_dir))
        .layer(middleware::map_response(revalidate));
    Router::new()
        .merge(pages)
        .route("/api/state", get(state))
        .route("/api/check", post(check))
        .route("/api/config", get(get_config).put(put_config))
        .route("/api/config/defaults", get(config_defaults))
        .route("/api/sun", get(sun_times))
        .route("/api/capabilities", get(capabilities))
        .route("/api/start/proposal", post(proposal))
        .route("/api/start", post(start))
        .route("/api/stop", post(stop))
        .route("/api/night_lock", post(night_lock))
        .route("/api/exposure", get(exposure_choices).post(exposure))
        .route("/api/reference", post(reference))
        .route("/api/time", post(sync_time))
        .route("/api/camera_time", post(camera_time))
        .route("/api/capture", post(capture))
        .route("/api/reconnect", post(reconnect))
        .route("/api/system/{action}", post(power))
        .route("/api/app/quit", post(quit_app))
        .route("/api/images/{name}", get(image))
        .merge(wifi_routes())
        .merge(setup::routes())
        .layer(middleware::from_fn_with_state(app.clone(), setup::guard))
        .layer(middleware::from_fn(json_only))
        .layer(CompressionLayer::new().gzip(true).quality(CompressionLevel::Precise(GZIP_LEVEL)))
        .with_state(app)
}

#[derive(Deserialize)]
struct StateQuery {
    h: Option<String>,
}

async fn state(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    q: Result<Query<StateQuery>, QueryRejection>,
) -> Reply<crate::state::Screen> {
    let Query(q) = q?;
    blocking(move || {
        app.wifi.seen(Some(&peer.ip().to_string()));
        Ok(Json(app.service.state(q.h.as_deref())))
    })
    .await
}

async fn check(State(app): State<App>) -> Reply<crate::checks::Report> {
    blocking(move || Ok(Json(app.service.run_checks()))).await
}

async fn get_config(State(app): State<App>) -> Reply<Config> {
    blocking(move || Ok(Json(app.service.config()))).await
}

// 설정 화면의 [모든 설정을 기본값으로] — 칸만 채우고 저장은 사람이 누른다
async fn config_defaults() -> Reply<Config> {
    Ok(Json(Config::default()))
}

async fn put_config(State(app): State<App>, bytes: Bytes) -> Reply<Config> {
    // 고친 칸만 온다 — 칸마다 따로 검사해 틀린 칸 이름을 알려 준다
    let changes: Map<String, Value> = body(&bytes)?;
    blocking(move || Ok(Json(app.service.update_config(&changes)?))).await
}

#[derive(Deserialize)]
struct SunQuery {
    lat: Option<f64>,
    lon: Option<f64>,
}

async fn sun_times(
    State(app): State<App>,
    q: Result<Query<SunQuery>, QueryRejection>,
) -> Reply<crate::service::SunTimes> {
    let Query(q) = q?;
    blocking(move || Ok(Json(app.service.sun_times(q.lat, q.lon)?))).await
}

/// 항목마다 고를 수 있는 값. 아직 카메라를 모르면 빈 객체.
async fn capabilities(State(app): State<App>) -> Reply<BTreeMap<Param, Vec<PropValue>>> {
    blocking(move || {
        let caps = app.service.lock().capabilities.clone().unwrap_or_default();
        let values = caps.iter().filter_map(|(p, c)| Some((p, c.as_ref()?.values.clone()))).collect();
        Ok(Json(values))
    })
    .await
}

#[derive(Deserialize)]
struct ProposalRequest {
    #[serde(default)]
    custom_ev: f64,
}

async fn proposal(State(app): State<App>, bytes: Bytes) -> Reply<crate::service::Proposal> {
    let request: ProposalRequest = body(&bytes)?;
    blocking(move || Ok(Json(app.service.start_proposal(request.custom_ev)?))).await
}

fn standard() -> String {
    "standard".into()
}

#[derive(Deserialize)]
struct StartRequest {
    #[serde(default = "standard")]
    brightness: String,
    #[serde(default)]
    keep_shutter: bool,
    #[serde(default)]
    custom_ev: f64, // brightness가 "custom"일 때만 쓴다
}

async fn start(State(app): State<App>, bytes: Bytes) -> Reply<crate::service::Started> {
    let r: StartRequest = body(&bytes)?;
    blocking(move || Ok(Json(app.service.start_shooting(&r.brightness, r.keep_shutter, r.custom_ev)?))).await
}

async fn stop(State(app): State<App>) -> Reply<Done> {
    blocking(move || {
        app.service.stop_shooting()?;
        ok()
    })
    .await
}

#[derive(Deserialize)]
struct NightLockRequest {
    on: bool,
}

async fn night_lock(State(app): State<App>, bytes: Bytes) -> Reply<Done> {
    let request: NightLockRequest = body(&bytes)?;
    blocking(move || {
        app.service.set_night_lock(request.on)?;
        ok()
    })
    .await
}

async fn exposure_choices(State(app): State<App>) -> Reply<PerParam<crate::controller::Choice>> {
    blocking(move || Ok(Json(app.service.exposure_choices()?))).await
}

/// 사다리 칸 번호. 안 바꾸는 항목은 빼고 보낸다
#[derive(Deserialize)]
struct ExposureRequest {
    shutter_speed: Option<i64>,
    f_number: Option<i64>,
    iso: Option<i64>,
}

async fn exposure(State(app): State<App>, bytes: Bytes) -> Reply<Done> {
    let r: ExposureRequest = body(&bytes)?;
    let targets: Vec<(Param, i64)> =
        [(Param::ShutterSpeed, r.shutter_speed), (Param::FNumber, r.f_number), (Param::Iso, r.iso)]
            .into_iter()
            .filter_map(|(p, i)| i.map(|i| (p, i)))
            .collect();
    blocking(move || {
        app.service.request_exposure(&targets)?;
        ok()
    })
    .await
}

#[derive(Deserialize)]
struct ReferenceRequest {
    ev: f64,
}

async fn reference(State(app): State<App>, bytes: Bytes) -> Reply<Done> {
    let request: ReferenceRequest = body(&bytes)?;
    blocking(move || {
        app.service.set_reference_nudge(request.ev)?;
        ok()
    })
    .await
}

#[derive(Deserialize)]
struct TimeRequest {
    epoch_ms: f64,
    tz_offset_min: Option<i64>, // 브라우저의 -getTimezoneOffset(). 컨트롤러 시간대와 비교한다
}

async fn sync_time(State(app): State<App>, bytes: Bytes) -> Reply<crate::timesync::TimeSync> {
    let r: TimeRequest = body(&bytes)?;
    blocking(move || Ok(Json(app.service.sync_time(r.epoch_ms, r.tz_offset_min)))).await
}

async fn camera_time(State(app): State<App>) -> Reply<Done> {
    blocking(move || {
        app.service.push_camera_time()?;
        ok()
    })
    .await
}

async fn capture(State(app): State<App>) -> Reply<Done> {
    blocking(move || {
        app.service.test_capture()?;
        ok()
    })
    .await
}

async fn reconnect(State(app): State<App>) -> Reply<Done> {
    blocking(move || {
        app.service.reconnect()?;
        ok()
    })
    .await
}

async fn power(State(app): State<App>, action: Result<UrlPath<String>, PathRejection>) -> Reply<Done> {
    let UrlPath(action) = action?;
    if action != "shutdown" && action != "reboot" {
        return Err(ApiError(StatusCode::NOT_FOUND, format!("모르는 동작: {action}")));
    }
    blocking(move || {
        app.service.power(&action)?;
        ok()
    })
    .await
}

async fn quit_app(State(app): State<App>) -> Reply<Done> {
    blocking(move || {
        app.service.quit()?;
        ok()
    })
    .await
}

#[derive(Deserialize)]
struct ImageQuery {
    small: Option<bool>,
}

fn jpeg(data: Vec<u8>) -> Response {
    ([(header::CONTENT_TYPE, "image/jpeg")], Body::from(data)).into_response()
}

async fn image(
    State(app): State<App>,
    name: Result<UrlPath<String>, PathRejection>,
    q: Result<Query<ImageQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let (UrlPath(name), Query(q)) = (name?, q?);
    let small = q.small.unwrap_or(false);
    blocking(move || {
        if small && let Some(data) = app.service.small_image(&name)? {
            return Ok(jpeg(data.to_vec()));
        }
        let path: PathBuf = app.service.image_path(&name)?;
        let data = std::fs::read(&path).map_err(|exc| ApiError(StatusCode::NOT_FOUND, exc.to_string()))?;
        Ok(jpeg(data))
    })
    .await
}

// --- 와이파이 (와이파이 질문지 1·2차). 바꾸기·다시 찾기는 폰이 끊기므로 뒤에서 돌리고 바로 답한다 ---

fn wifi_routes() -> Router<App> {
    Router::new()
        .route("/api/wifi", get(wifi_status))
        .route("/api/wifi/scan", post(|s, b| wifi_call(s, b, "scan", false)))
        .route("/api/wifi/save", post(|s, b| wifi_call(s, b, "save", true)))
        .route("/api/wifi/ap", post(|s, b| wifi_call(s, b, "ap", true)))
        .route("/api/wifi/remove", post(|s, b| wifi_call(s, b, "remove", true)))
        .route("/api/wifi/order", post(|s, b| wifi_call(s, b, "order", true)))
        .route("/api/wifi/mode", post(|s, b| wifi_call(s, b, "mode", true)))
        .route("/api/wifi/connect", post(|s, b| wifi_start(s, b, "connect", true)))
        .route("/api/wifi/retry", post(|s, b| wifi_start(s, b, "retry", false)))
}

async fn wifi_status(State(app): State<App>) -> Reply {
    blocking(move || {
        let mut status = app.wifi.call("status", None)?;
        status.insert("busy".into(), json!(app.wifi.busy()));
        status.insert("last_error".into(), json!(app.wifi.last_error()));
        Ok(Json(Value::Object(status)))
    })
    .await
}

/// 본문 칸을 그대로 넘긴다. 모양 검사는 root 쪽 명령이 한다.
fn wifi_body(bytes: &Bytes, wants_body: bool) -> Result<Option<Map<String, Value>>, ApiError> {
    if !wants_body {
        return Ok(None);
    }
    body::<Map<String, Value>>(bytes).map(Some)
}

async fn wifi_call(State(app): State<App>, bytes: Bytes, cmd: &'static str, wants_body: bool) -> Reply {
    let payload = wifi_body(&bytes, wants_body)?;
    blocking(move || Ok(Json(Value::Object(app.wifi.call(cmd, payload.as_ref())?)))).await
}

async fn wifi_start(State(app): State<App>, bytes: Bytes, cmd: &'static str, wants_body: bool) -> Reply<Done> {
    let payload = wifi_body(&bytes, wants_body)?;
    blocking(move || {
        app.wifi.start(cmd, payload)?;
        ok()
    })
    .await
}

#[cfg(test)]
mod tests;
