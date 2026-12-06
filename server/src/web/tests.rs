//! 웹 주소 시험.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use axum::body::Body;
use axum::extract::connect_info::MockConnectInfo;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;

use super::router;
use crate::config::{self, Config};
use crate::service::Service;
use crate::service::tests::{FakeClient, Rig};
use crate::wifi::{Output, WifiRemote};

const OFFICE: &str = "22222222-2222-2222-2222-222222222222";

fn web_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web")
}

struct Web {
    rig: Rig,
    service: Arc<Service>,
    fake: Arc<FakeClient>,
    app: axum::Router,
}

/// 밖(폰)에서 온 요청으로 보이게 한다 — 컨트롤러에 붙은 화면(127.0.0.1)은 와이파이 확인에 안 센다.
fn phone() -> MockConnectInfo<SocketAddr> {
    MockConnectInfo(SocketAddr::from(([192, 168, 0, 7], 50000)))
}

fn idle_wifi() -> Arc<WifiRemote> {
    Arc::new(WifiRemote::new(std::path::PathBuf::from("/nonexistent/wifi.sh")))
}

fn web() -> Web {
    let rig = Rig::new();
    let config = crate::controller::tests::config(json!({"shutter_max": 15.0, "f_max": 8.0}));
    config::save(&rig.data().join("config.json"), &config).expect("설정");
    rig.cut(0.0);
    let fake = FakeClient::new(rig.caps.clone(), "connected", 2, "M");
    let service = rig.bare(fake.clone(), None, false);
    service.connect_ipc();
    let app = router(service.clone(), idle_wifi(), &web_dir()).layer(phone());
    Web { rig, service, fake, app }
}

struct Reply {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    bytes: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes).unwrap_or(Value::Null)
    }
}

async fn send(app: &axum::Router, request: Request<Body>) -> Reply {
    let response = app.clone().oneshot(request).await.expect("답");
    let (status, headers) = (response.status(), response.headers().clone());
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.expect("본문").to_vec();
    Reply { status, headers, bytes }
}

async fn get(app: &axum::Router, uri: &str) -> Reply {
    send(app, Request::get(uri).body(Body::empty()).expect("요청")).await
}

async fn get_gzip(app: &axum::Router, uri: &str) -> Reply {
    send(app, Request::get(uri).header("accept-encoding", "gzip").body(Body::empty()).expect("요청")).await
}

async fn post(app: &axum::Router, uri: &str, body: Value) -> Reply {
    let request = Request::post(uri).header("content-type", "application/json").body(Body::from(body.to_string()));
    send(app, request.expect("요청")).await
}

async fn put(app: &axum::Router, uri: &str, body: Value) -> Reply {
    let request = Request::put(uri).header("content-type", "application/json").body(Body::from(body.to_string()));
    send(app, request.expect("요청")).await
}

#[tokio::test]
async fn 화면_파일을_준다() {
    let w = web();
    let index = get(&w.app, "/").await;
    assert_eq!(index.status, StatusCode::OK);
    assert!(String::from_utf8_lossy(&index.bytes).contains("LapsePilot"));
    for path in ["/static/style.css", "/static/js/main.js", "/static/manifest.json", "/static/icon-192.png"] {
        assert_eq!(get(&w.app, path).await.status, StatusCode::OK, "{path}");
    }
}

#[tokio::test]
async fn 화면_파일은_쓸_때마다_새_판인지_묻게_한다() {
    let w = web();
    for path in ["/", "/setup", "/static/js/main.js"] {
        let reply = get(&w.app, path).await;
        assert_eq!(reply.headers.get("cache-control").and_then(|v| v.to_str().ok()), Some("no-cache"), "{path}");
    }
    assert!(get(&w.app, "/api/state").await.headers.get("cache-control").is_none());
}

#[tokio::test]
async fn 상태를_준다() {
    let w = web();
    let state = get(&w.app, "/api/state").await.json();
    assert_eq!(state["running"], false);
    assert_eq!(state["camera"]["connection"], "connected");
}

fn keys(value: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = value.as_object().expect("객체").keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys
}

/// web/js가 읽는 이름들 — 파이썬판 때부터의 모양. 바꾸면 화면도 같이 고쳐야 한다.
#[tokio::test]
async fn 상태의_모양이_정해져_있다() {
    let w = web();
    w.service.controller().expect("컨트롤러").on_image(&w.rig.cut(0.0), false);
    post(&w.app, "/api/start", json!({"brightness": "none", "keep_shutter": true})).await;
    w.service.controller().expect("컨트롤러").on_image(&w.rig.cut(0.0), false);
    post(&w.app, "/api/night_lock", json!({"on": true})).await;
    let state = get(&w.app, "/api/state").await.json();
    let mut want = vec![
        "running",
        "exposure_by",
        "resumed",
        "missed_cuts",
        "blurred",
        "started_at",
        "last_cut_at",
        "now",
        "cut",
        "trigger",
        "interval_s",
        "interval_ramp",
        "measured_interval_s",
        "last_cut_s",
        "next_cut_in_s",
        "planned_shots",
        "exposure",
        "order",
        "reference",
        "deviation",
        "threshold",
        "next_action",
        "night_lock",
        "reference_ramp",
        "reference_nudge_ev",
        "last_image",
        "last_verify",
        "graph",
        "limits",
        "history",
        "log",
        "warnings",
        "camera",
        "notices",
        "time_sync",
        "config",
        "usb_warning",
        "system",
        "uses_clock",
        "desktop",
        "lan_ip",
        "verdict",
    ];
    want.sort_unstable();
    assert_eq!(keys(&state), want);
    let camera = ["battery_remain", "connection", "exposure_program_mode", "media_slot1_remaining_number"];
    let camera_rest = ["media_slot2_remaining_number", "model", "overheating_state", "priority_key_settings"];
    assert_eq!(keys(&state["camera"]), [camera, camera_rest].concat());
    assert_eq!(keys(&state["exposure"]["iso"]), ["count", "display", "index", "max", "min"]);
    assert_eq!(keys(&state["last_image"]), ["brightness", "exposure", "name", "path", "t"]);
    assert_eq!(keys(&state["night_lock"]), ["active", "end", "manual", "released", "scheduled", "start"]);
    assert_eq!(keys(&state["limits"]), ["all", "blocked"]);
    assert_eq!(keys(&state["verdict"]), ["level", "reasons"]);
    assert_eq!(keys(&state["graph"][0]), ["brightness", "cut", "reference", "smoothed", "t"]);
    let night = state["log"].as_array().expect("기록").last().expect("줄").clone();
    assert_eq!(
        night,
        json!({"t": night["t"], "cut": 1, "kind": "night_lock", "text": "야간 고정 켬",
                             "on": true, "manual": true, "released": false})
    );
}

#[tokio::test]
async fn 카메라를_모르면_그래프와_기록은_빈_목록이다() {
    let rig = Rig::new();
    let fake = FakeClient::new(rig.caps.clone(), "connected", 2, "M");
    fake.fail_connect.store(true, Ordering::SeqCst);
    let service = rig.bare(fake, None, false);
    service.connect_ipc();
    let app = router(service, idle_wifi(), &web_dir()).layer(phone());
    let state = get(&app, "/api/state").await.json();
    assert_eq!(
        (state["graph"].clone(), state["log"].clone(), state["warnings"].clone()),
        (json!([]), json!([]), json!([]))
    );
    assert!(state.get("history").is_none() && state.get("cut").is_none());
    assert_eq!(state["camera"]["connection"], "daemon_down");
}

#[tokio::test]
async fn 설정_바꾸기와_거부() {
    let w = web();
    assert_eq!(put(&w.app, "/api/config", json!({"sensitivity": "high"})).await.json()["sensitivity"], "high");
    let res = put(&w.app, "/api/config", json!({"sensitivity": "extreme"})).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    assert!(res.json()["error"].as_str().is_some_and(|e| e.contains("설정 값")));
}

#[tokio::test]
async fn 기본_설정값을_준다_저장값은_그대로() {
    let w = web();
    let defaults = get(&w.app, "/api/config/defaults").await.json();
    assert_eq!(defaults["shutter_max"], json!(Config::default().shutter_max));
    assert_eq!(defaults["latitude"], json!(Config::default().latitude));
    assert_eq!(w.service.config().shutter_max, 15.0);
}

#[tokio::test]
async fn 촬영_시작부터_야간고정까지() {
    let w = web();
    w.service.controller().expect("컨트롤러").on_image(&w.rig.cut(0.0), false);
    assert_eq!(post(&w.app, "/api/start/proposal", json!({})).await.status, StatusCode::OK);
    assert_eq!(
        post(&w.app, "/api/start", json!({"brightness": "none", "keep_shutter": true})).await.json()["started"],
        true
    );
    assert_eq!(post(&w.app, "/api/night_lock", json!({"on": true})).await.status, StatusCode::OK);
    assert_eq!(post(&w.app, "/api/reference", json!({"ev": -0.5})).await.status, StatusCode::OK);
    let state = get(&w.app, "/api/state").await.json();
    assert!(state["running"] == true && state["night_lock"]["manual"] == true);
    let choices = get(&w.app, "/api/exposure").await.json();
    assert!(!choices["iso"]["values"].as_array().expect("값").is_empty() && !choices["iso"]["current"].is_null());
    assert_eq!(post(&w.app, "/api/exposure", json!({"iso": 0})).await.status, StatusCode::OK);
    assert_eq!(post(&w.app, "/api/exposure", json!({"iso": 9999})).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(post(&w.app, "/api/stop", json!({})).await.status, StatusCode::OK);
}

#[tokio::test]
async fn 사진_파일() {
    let w = web();
    let names = w.service.latest_images();
    assert!(!names.is_empty());
    let image = get(&w.app, &format!("/api/images/{}", names[0])).await;
    assert_eq!(image.headers["content-type"], "image/jpeg");
    let sneaky = get(&w.app, "/api/images/..%2Fdata%2Fconfig.json").await.status;
    assert!(sneaky == StatusCode::BAD_REQUEST || sneaky == StatusCode::NOT_FOUND, "{sneaky}");
}

#[tokio::test]
async fn 점검() {
    let w = web();
    let result = post(&w.app, "/api/check", json!({})).await.json();
    assert!(!result["items"].as_array().expect("항목").is_empty() && result["note"].is_string());
}

#[tokio::test]
async fn 시간_맞추기() {
    let w = web();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("시각").as_secs_f64();
    assert_eq!(post(&w.app, "/api/time", json!({"epoch_ms": now * 1000.0})).await.json()["synced"], true);
}

#[tokio::test]
async fn 컨트롤러_끄기_주소() {
    let w = web();
    w.rig.machine.pi.store(false, Ordering::SeqCst);
    for action in ["shutdown", "reboot"] {
        let res = post(&w.app, &format!("/api/system/{action}"), json!({})).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST);
        assert!(res.json()["error"].as_str().is_some_and(|e| e.contains("라즈베리파이에서만")));
    }
    assert_eq!(post(&w.app, "/api/system/format", json!({})).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn 프로그램_끄기_주소() {
    let w = web();
    assert_eq!(get(&w.app, "/api/state").await.json()["desktop"], false);
    assert_eq!(post(&w.app, "/api/app/quit", json!({})).await.status, StatusCode::BAD_REQUEST);
    w.service.lock().desktop = true;
    let calls = Arc::new(parking_lot::Mutex::new(0));
    let sink = calls.clone();
    w.service.set_on_quit(Box::new(move || *sink.lock() += 1));
    let state = get(&w.app, "/api/state").await.json();
    assert!(state["desktop"] == true && state.get("lan_ip").is_some());
    assert_eq!(post(&w.app, "/api/app/quit", json!({})).await.json(), json!({"ok": true}));
    assert_eq!(*calls.lock(), 1);
}

#[tokio::test]
async fn 상태에_판정이_실린다() {
    let w = web();
    let state = get(&w.app, "/api/state").await.json();
    assert_eq!(state["verdict"]["level"], "idle");
    assert!(state.get("system").is_some() && state.get("warnings").is_some());
}

#[tokio::test]
async fn 모양이_틀린_요청은_모두_400_error() {
    let w = web();
    let errors = [
        post(&w.app, "/api/night_lock", json!({"on": "yes"})).await,
        post(&w.app, "/api/reference", json!({})).await,
        get(&w.app, "/api/sun?lat=north").await,
        get(&w.app, "/api/images/x.jpg?small=1").await,
    ];
    for res in errors {
        assert_eq!(res.status, StatusCode::BAD_REQUEST);
        assert!(res.json()["error"].as_str().is_some_and(|e| !e.is_empty()), "{:?}", res.json());
        assert!(res.json().get("detail").is_none());
    }
    let unknown = post(&w.app, "/api/system/format", json!({})).await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    assert!(unknown.json()["error"].is_string());
}

#[tokio::test]
async fn json이_아닌_요청은_거부한다() {
    // 다른 사이트가 몰래 보내는 단순 요청(form, text/plain)으로 컨트롤러를 끄거나 촬영을 멈추지 못하게
    let w = web();
    for path in ["/api/system/shutdown", "/api/stop", "/api/night_lock"] {
        let plain = Request::post(path).header("content-type", "text/plain").body(Body::from("x")).expect("요청");
        assert_eq!(send(&w.app, plain).await.status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{path}");
        let empty = Request::post(path).body(Body::empty()).expect("요청"); // 본문 없는 요청도
        assert_eq!(send(&w.app, empty).await.status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{path}");
    }
    let form = Request::put("/api/config")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from("sensitivity=high"))
        .expect("요청");
    assert_eq!(send(&w.app, form).await.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(get(&w.app, "/api/state").await.status, StatusCode::OK); // 읽기는 그대로
}

#[tokio::test]
async fn 카메라_시계_맞추기() {
    let w = web();
    assert_eq!(post(&w.app, "/api/camera_time", json!({})).await.status, StatusCode::OK);
    assert!(w.fake.commands().iter().any(|c| c == "set_camera_time"));
}

#[tokio::test]
async fn 카메라를_찾는_중이면_버튼이_바로_그렇게_알린다() {
    let w = web();
    w.service.controller().expect("컨트롤러").on_image(&w.rig.cut(0.0), false);
    w.fake.searching.store(true, Ordering::SeqCst);
    let res = post(&w.app, "/api/start/proposal", json!({"custom_ev": 0})).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    assert!(res.json()["error"].as_str().is_some_and(|e| e.contains("카메라를 찾는 중")));
}

#[tokio::test]
async fn 상태와_화면_파일은_압축해서_보낸다_사진은_그대로() {
    // 폰 데이터로 보면 상태(1초마다 수십 KB)가 데이터를 거의 다 쓴다
    let w = web();
    w.service.controller().expect("컨트롤러").on_image(&w.rig.cut(0.0), false);
    let encoding =
        |reply: &Reply| reply.headers.get("content-encoding").map(|v| v.to_str().unwrap_or_default().to_string());
    assert_eq!(encoding(&get_gzip(&w.app, "/api/state").await).as_deref(), Some("gzip"));
    assert_eq!(encoding(&get_gzip(&w.app, "/static/js/main.js").await).as_deref(), Some("gzip"));
    let name = w.service.latest_images()[0].clone();
    assert_eq!(encoding(&get_gzip(&w.app, &format!("/api/images/{name}")).await), None);
}

#[tokio::test]
async fn 가진_판_번호를_주면_그래프와_기록을_빼고_준다() {
    let w = web();
    w.service.controller().expect("컨트롤러").on_image(&w.rig.cut(0.0), false);
    let full = get(&w.app, "/api/state").await.json();
    let tag = full["history"].as_str().expect("판 번호").to_string();
    let light = get(&w.app, &format!("/api/state?h={tag}")).await.json();
    assert!(full.get("graph").is_some() && light.get("graph").is_none() && light["history"] == full["history"]);
}

#[tokio::test]
async fn 화면용으로_줄인_사진을_준다_못_줄이면_원본() {
    let w = web();
    let path = w.rig.cut(0.0);
    let noise = image::RgbImage::from_fn(1616, 1080, |x, y| {
        let v = ((x.wrapping_mul(2654435761) ^ y.wrapping_mul(40503)) >> 7) as u8;
        image::Rgb([v, v.wrapping_mul(3), v.wrapping_mul(7)])
    });
    crate::testkit::save_jpeg(&path, &image::DynamicImage::ImageRgb8(noise), 95, None);
    let name = path.file_name().expect("이름").to_string_lossy().into_owned();
    let full = get(&w.app, &format!("/api/images/{name}")).await.bytes;
    let small = get(&w.app, &format!("/api/images/{name}?small=true")).await.bytes;
    assert!(small.len() < full.len() / 2, "{} {}", small.len(), full.len());
    std::fs::write(&path, b"not a jpeg").expect("쓰기"); // 카메라가 아직 쓰는 중인 파일 등
    assert_eq!(get(&w.app, &format!("/api/images/{name}?small=true")).await.bytes, b"not a jpeg");
}

// --- 와이파이 ---

#[tokio::test]
async fn 웹_와이파이_주소() {
    let rig = Rig::new();
    config::save(&rig.data().join("config.json"), &Config::default()).expect("설정");
    let calls = Arc::new(parking_lot::Mutex::new(Vec::<Vec<String>>::new()));
    let sink = calls.clone();
    let run: crate::wifi::Run = Box::new(move |command, _stdin, _timeout| {
        sink.lock().push(command.to_vec());
        Ok(Output { code: 0, stdout: "{\"mode\": \"list\", \"saved\": []}\n".into(), stderr: String::new() })
    });
    let remote = Arc::new(WifiRemote::with("/opt/lapsepilot/deploy/wifi.sh".into(), run, Box::new(|job| job())));
    let service = rig.bare(FakeClient::new(json!({}), "connected", 2, "M"), None, false);
    let app = router(service, remote.clone(), &web_dir()).layer(phone());
    assert_eq!(get(&app, "/api/wifi").await.json()["busy"], "");
    assert_eq!(post(&app, "/api/wifi/save", json!({"ssid": "a", "psk": "12345678"})).await.status, StatusCode::OK);
    assert_eq!(post(&app, "/api/wifi/connect", json!({"uuid": OFFICE})).await.json(), json!({"ok": true}));
    assert!(remote.awaiting());
    get(&app, "/api/state").await; // 시험 손님은 밖에서 온 요청이다
    assert!(!remote.awaiting());
    assert_eq!(calls.lock().last().and_then(|c| c.last()).map(String::as_str), Some("confirm"));
}

fn with_cookie(request: axum::http::request::Builder, cookie: &str) -> axum::http::request::Builder {
    request.header("cookie", cookie).header("content-type", "application/json")
}

#[tokio::test]
async fn 설정_비밀번호를_정하면_설정_바꾸기만_막는다() {
    let w = web();
    assert_eq!(get(&w.app, "/api/setup").await.json()["password_set"], false);
    assert_eq!(
        put(&w.app, "/api/config", json!({"interval_s": 12})).await.status,
        StatusCode::OK,
        "정하기 전엔 누구나"
    );

    let set = post(&w.app, "/api/setup/password", json!({"password": "abcd"})).await;
    assert_eq!(set.status, StatusCode::OK);
    let cookie = set.headers["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_owned();

    let blocked = put(&w.app, "/api/config", json!({"interval_s": 13})).await;
    assert_eq!(blocked.status, StatusCode::UNAUTHORIZED);
    assert_eq!(post(&w.app, "/api/wifi/save", json!({"ssid": "x"})).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(post(&w.app, "/api/setup/password", json!({"password": "efgh"})).await.status, StatusCode::UNAUTHORIZED);
    // 보기·촬영은 안 묻는다
    assert_eq!(get(&w.app, "/api/config").await.status, StatusCode::OK);
    assert_ne!(post(&w.app, "/api/stop", json!({})).await.status, StatusCode::UNAUTHORIZED);

    let request =
        with_cookie(Request::put("/api/config"), &cookie).body(Body::from(json!({"interval_s": 14}).to_string()));
    assert_eq!(send(&w.app, request.unwrap()).await.status, StatusCode::OK);
    let status = send(&w.app, with_cookie(Request::get("/api/setup"), &cookie).body(Body::empty()).unwrap()).await;
    assert_eq!(status.json()["allowed"], true);
}

#[tokio::test]
async fn 비밀번호로_들어오면_표를_준다() {
    let w = web();
    post(&w.app, "/api/setup/password", json!({"password": "abcd"})).await;
    assert_eq!(post(&w.app, "/api/login", json!({"password": "nope"})).await.status, StatusCode::BAD_REQUEST);
    let login = post(&w.app, "/api/login", json!({"password": "abcd"})).await;
    assert_eq!(login.status, StatusCode::OK);
    let cookie = login.headers["set-cookie"].to_str().unwrap();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"), "{cookie}");
}

#[tokio::test]
async fn 소니_sdk는_zip으로만_받는다() {
    let w = web();
    let text = Request::put("/api/setup/crsdk").header("content-type", "text/plain").body(Body::from("x"));
    assert_eq!(send(&w.app, text.unwrap()).await.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    let zip = Request::put("/api/setup/crsdk").header("content-type", "application/zip").body(Body::from("x"));
    let reply = send(&w.app, zip.unwrap()).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{:?}", reply.json());
    assert!(!w.rig.data().join("crsdk-upload.zip").exists(), "올린 파일은 지운다");
}
