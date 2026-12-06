use super::*;
use serde_json::json;

fn config(changes: Value) -> Result<Config, Invalid> {
    from_dict(&changes)
}

fn write(dir: &tempfile::TempDir, text: &str) -> std::path::PathBuf {
    let path = dir.path().join("c.json");
    fs::write(&path, text).expect("쓰기");
    path
}

#[test]
fn 기본값은_검사를_통과한다() {
    assert_eq!(config(json!({})).expect("기본값"), Config::default());
}

#[test]
fn 없는_파일이면_기본값을_준다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    let (config, warning) = load_with_warning(&dir.path().join("none.json"));
    assert_eq!(config.sensitivity, Sensitivity::Normal);
    assert_eq!(config.order, Param::ALL.to_vec());
    assert_eq!(config.overhead_s, 3.0);
    assert_eq!(config.trigger, Trigger::Usb);
    assert_eq!(warning, None);
}

#[test]
fn 망가진_json이면_기본값_주고_경고한다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    let (config, warning) = load_with_warning(&write(&dir, "{not json"));
    assert_eq!(config, Config::default());
    assert!(warning.is_some());
}

#[test]
fn 값이_틀린_파일도_기본값_주고_경고한다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    let (config, warning) = load_with_warning(&write(&dir, r#"{"sensitivity": "extreme"}"#));
    assert_eq!(config, Config::default());
    assert!(warning.expect("경고").contains("extreme"));
}

#[test]
fn 범위_밖_값은_거부한다() {
    for bad in [
        json!({"sensitivity": "extreme"}),
        json!({"iso_min": 6400, "iso_max": 100}),
        json!({"interval_s": 0}),
        json!({"planned_shots": 0}),
        json!({"fps": 0}),
        json!({"planned_shots": 100.5}),
        json!({"trigger": "wifi"}),
        json!({"night_lock_start": "25:00"}),
        json!({"order": ["iso", "iso"]}),
        json!({"order": ["shutter_speed", "focus"]}),
        json!({"order": []}),
        json!({"interval_s": true}),
    ] {
        assert!(config(bad.clone()).is_err(), "{bad}");
    }
}

#[test]
fn 오류_글은_틀린_값을_json으로_보여준다() {
    let text = |v: Value| config(v).expect_err("거부").to_string();
    assert_eq!(text(json!({"interval_s": 0})), "interval_s는 1 이상 정수: 0");
    assert_eq!(text(json!({"trigger": "wifi"})), r#"trigger는 external 또는 usb: "wifi""#);
    assert_eq!(text(json!({"night_lock_start": "25:00"})), r#"night_lock_start는 HH:MM: "25:00""#);
    assert_eq!(text(json!({"iso_min": 6400, "iso_max": 100})), "iso_min가 iso_max보다 크다");
    assert_eq!(text(json!({"order": ["shutter_speed", "focus"]})), r#"모르는 항목: ["focus"]"#);
    assert_eq!(text(json!({"sensitivity": "x"})), r#"민감도는 high·normal·low 중 하나: "x""#);
    assert_eq!(text(json!({"latitude": 91})), "latitude는 -90~+90 사이: 91");
    assert_eq!(text(json!({"target_ev": 11})), "target_ev는 -10~+10 사이: 11");
}

#[test]
fn 순서가_목록이_아니면_바로_거부한다() {
    let text = |v: Value| config(v).expect_err("거부").to_string();
    assert_eq!(text(json!({"order": "iso"})), r#"조정 순서는 이름 목록이어야 한다: "iso""#);
    assert_eq!(text(json!({"order": 3})), "조정 순서는 이름 목록이어야 한다: 3");
}

#[test]
fn 저장한_것을_그대로_읽는다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    let path = dir.path().join("c.json");
    let saved =
        config(json!({"sensitivity": "low", "order": ["shutter_speed", "iso"], "iso_max": 12800, "interval_s": 23}))
            .expect("설정");
    save(&path, &saved).expect("저장");
    assert_eq!(load_with_warning(&path).0, saved);
}

#[test]
fn 일부_키만_있으면_나머지는_기본값() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    let (config, warning) = load_with_warning(&write(&dir, r#"{"iso_max": 3200}"#));
    assert_eq!(warning, None);
    assert_eq!(config.iso_max, 3200.0);
    assert_eq!(config.sensitivity, Sensitivity::Normal);
}

#[test]
fn 램핑_설정을_꺼낸다() {
    assert_eq!(config(json!({"sensitivity": "high"})).expect("설정").ramp_config().ramp(), (3, 0.2, 1));
}

#[test]
fn 한도를_항목별로_꺼낸다() {
    let config = Config::default();
    assert_eq!(config.limits().iso, (config.iso_min, config.iso_max));
}

#[test]
fn 틀린_칸만_버리고_나머지는_살린다() {
    // 한 칸 때문에 전부 기본값이 되면 고른 촬영 방식까지 잃는다 (검토 H5)
    let dir = tempfile::tempdir().expect("임시 폴더");
    let path = write(&dir, r#"{"trigger": "usb", "interval_s": 25, "iso_max": 12800, "jpg_keep": 3}"#);
    let (config, warning) = load_with_warning(&path);
    assert_eq!((config.trigger, config.interval_s, config.iso_max), (Trigger::Usb, 25, 12800.0));
    assert_eq!(config.jpg_keep, 20); // 기본값
    assert!(warning.expect("경고").contains("jpg_keep=3"));
}

#[test]
fn 서로_얽힌_칸도_순서에_안_휘둘린다() {
    // interval_ramp는 trigger=usb일 때만 된다. JSON에 먼저 나와도 살아야 한다
    let dir = tempfile::tempdir().expect("임시 폴더");
    let path = write(&dir, r#"{"trigger": "external", "interval_ramp": true, "sensitivity": "이상한값"}"#);
    let (config, warning) = load_with_warning(&path);
    assert_eq!(config.trigger, Trigger::External);
    assert!(!config.interval_ramp);
    let warning = warning.expect("경고");
    assert!(warning.contains(r#"sensitivity="이상한값""#) && warning.contains("interval_ramp=true"));

    let path = write(&dir, r#"{"interval_ramp": true, "trigger": "usb"}"#);
    let (config, _) = load_with_warning(&path);
    assert!(config.interval_ramp && config.trigger == Trigger::Usb);
}

#[test]
fn 깨진_설정_파일은_따로_남긴다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    let path = write(&dir, "{not json");
    load_with_warning(&path);
    assert_eq!(fs::read_to_string(dir.path().join("c.json.bad")).expect("남긴 파일"), "{not json");
}

// --- 촬영 방식 (촬영방식 검토 6-1장) ---

#[test]
fn 노출을_누가_쥐는지_기본은_컨트롤러() {
    assert_eq!(Config::default().exposure_by, ExposureBy::Controller);
    assert!(!Config::default().camera_exposure());
}

#[test]
fn 카메라에_노출을_맡길_수_있다() {
    assert!(config(json!({"exposure_by": "camera"})).expect("설정").camera_exposure());
    assert!(config(json!({"exposure_by": "release"})).is_err());
}

#[test]
fn 시계를_쓰는_기능() {
    let uses = |v: Value| config(v).expect("설정").uses_clock();
    assert!(!uses(json!({})));
    assert!(uses(json!({"night_lock_scheduled": true})));
    assert!(uses(json!({"reference_ramp": true})));
    assert!(uses(json!({"trigger": "usb", "interval_ramp": true})));
}

#[test]
fn 카메라에_맡기면_야간고정_랩핑은_안_돈다() {
    // 안 쓰는 예약 때문에 "시간 안 맞춤" 경고가 뜨면 안 된다. 간격 랩핑은 그대로 돈다
    let camera = config(json!({"exposure_by": "camera", "night_lock_scheduled": true, "reference_ramp": true}));
    assert!(!camera.expect("설정").uses_clock());
    let ramp = config(json!({"exposure_by": "camera", "trigger": "usb", "interval_ramp": true}));
    assert!(ramp.expect("설정").uses_clock());
}

#[test]
fn 시작_밝기_목표는_숫자여야_한다() {
    // 2차 시뮬레이션 P2: None이 저장되면 시작 제안·시작이 계속 500이 된다
    for value in [json!(null), json!("1"), json!(true), json!(99)] {
        assert!(config(json!({"target_ev": value})).is_err(), "{value}");
    }
}

#[test]
fn 새벽_창은_저녁_창보다_먼저_끝나야_한다() {
    let late = json!({"reference_ramp_dawn_start": "17:00", "reference_ramp_dawn_end": "19:00"});
    assert!(config(late).is_err());
}
