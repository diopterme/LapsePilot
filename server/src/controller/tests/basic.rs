//! 컷 루프 — 사진 한 장 처리: 기준, EXIF 판정, 값 보내기, 야간 고정, 오버헤드, 사진 정리, 경고 합치기, 흐림.

use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use crate::controller::{MAX_LOG_ENTRIES, SHARPNESS_BASE_CUTS, SHARPNESS_STREAK, in_window};
use crate::ramping::Reason;

#[test]
fn 첫_컷은_램핑에_안_쓴다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    ctrl.on_image(&rig.cut(0.0, EXIF), true);
    assert_eq!(ctrl.lock().state.reference, None);
    assert_eq!(ctrl.cut(), 0);
}

#[test]
fn 기준값을_잡는다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    on(&ctrl, &rig.cut(0.0, EXIF));
    assert!(approx(ctrl.lock().state.reference.expect("기준"), 0.0, 0.05));
    assert_eq!(ctrl.cut(), 1);
}

#[test]
fn exif_값을_지금_값으로_쓴다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    on(&ctrl, &rig.cut(0.0, exif(100.0, 1.0, 8.0)));
    assert_eq!(ctrl.current().iso, 100.0);
}

#[test]
fn 어두워지면_셔터를_한_칸_보낸다() {
    let rig = Rig::new();
    let (ctrl, camera) = rig.usb();
    let decision = darken_until_move(&ctrl, &rig);
    assert_eq!(decision.reason, Reason::Move);
    let (cmd, args) = camera.requests.lock().last().cloned().expect("요청");
    assert_eq!(cmd, "set_property");
    assert_eq!(args["property"], "shutter_speed");
    assert_eq!(args["value"], 851978); // 1.3"
    assert_eq!(kinds(&ctrl.lock().log).last(), Some(&Kind::Change));
}

#[test]
fn 보낸_값과_exif가_같으면_경고_없음() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    darken_until_move(&ctrl, &rig); // 셔터 1" -> 1.3" 보냄
    on(&ctrl, &rig.cut(-0.7, exif(200.0, 1.3, 8.0)));
    assert_eq!(ctrl.current().shutter_speed, 1.3);
    assert!(ctrl.warnings().is_empty());
    let inner = ctrl.lock();
    assert_eq!(inner.last_verify.as_ref().expect("판정").ok, Some(true));
    let last = inner.log.last().expect("기록");
    assert_eq!(last.kind, Kind::Change); // 확정은 바꾼 줄에 붙는다
    assert_eq!(last.text, "셔터 1\" -> 1.3\" (+1/3)");
    assert_eq!(last.detail.status.as_deref(), Some("확정"));
}

#[test]
fn 보낸_값과_exif가_다르면_경고만_남긴다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    darken_until_move(&ctrl, &rig);
    on(&ctrl, &rig.cut(-1.0, EXIF)); // 실제로는 안 바뀜
    assert_eq!(last_warning_kind(&ctrl), Some(Kind::ExposureChangeFailed));
    assert_eq!(ctrl.current().shutter_speed, 1.0); // EXIF가 곧 지금 값
    assert_eq!(ctrl.lock().last_verify.as_ref().expect("판정").ok, Some(false));
}

#[test]
fn 카메라가_거부하면_경고를_남긴다() {
    let rig = Rig::new();
    let ctrl = rig.ctrl(FakeCamera::rejecting(), usb(), fixed(1000.0));
    darken_until_move(&ctrl, &rig);
    assert_eq!(last_warning_kind(&ctrl), Some(Kind::SetRejected));
}

#[test]
fn 명령이_실패해도_죽지_않고_경고한다() {
    let rig = Rig::new();
    let ctrl = rig.ctrl(FakeCamera::failing("not_connected"), usb(), fixed(1000.0));
    darken_until_move(&ctrl, &rig);
    assert_eq!(last_warning_kind(&ctrl), Some(Kind::SetFailed));
}

#[test]
fn 야간고정이면_보내지_않는다() {
    let rig = Rig::new();
    let (ctrl, camera) = rig.usb();
    ctrl.set_night_lock(true);
    darken_until_move(&ctrl, &rig);
    assert!(camera.requests.lock().is_empty());
    assert_eq!(ctrl.lock().cuts.len(), 3); // 측정은 계속
}

#[test]
fn 읽을_수_없는_사진은_경고하고_넘어간다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    let bad = rig.dir.path().join("bad.JPG");
    std::fs::write(&bad, b"not a jpeg").expect("쓰기");
    assert!(on(&ctrl, &bad).is_none());
    assert_eq!(last_warning_kind(&ctrl), Some(Kind::ImageUnreadable));
}

#[test]
fn 로그는_서버가_들고_있고_파일에도_남는다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    darken_until_move(&ctrl, &rig);
    let again = rig.bare(config(json!({"shutter_max": 15.0})), &rig.caps, Arc::default(), fixed(1000.0));
    let (a, b) = (again.lock(), ctrl.lock());
    assert!(a.running);
    assert_eq!(a.cut, 3);
    assert_eq!(a.cuts.len(), 3);
    assert_eq!(kinds(&a.log), kinds(&b.log));
    assert!(approx(a.state.reference.expect("기준"), b.state.reference.expect("기준"), 1e-9));
    assert_eq!(a.state.positions, b.state.positions);
}

#[test]
fn 촬영_전에는_미리보기만_갱신한다() {
    let rig = Rig::new();
    let ctrl = rig.bare(Config::default(), &rig.caps, Arc::default(), fixed(1.0));
    on(&ctrl, &rig.cut(1.0, EXIF));
    let brightness = ctrl.last_image().expect("사진").brightness;
    assert!(approx(brightness, 1.0, 0.1));
    assert_eq!(ctrl.cut(), 0);
}

#[test]
fn 사진_이름을_따로_준다_윈도우_경로도_화면이_안_쪼갠다() {
    let rig = Rig::new();
    let ctrl = rig.bare(Config::default(), &rig.caps, Arc::default(), fixed(1.0));
    let path = rig.cut(1.0, EXIF);
    on(&ctrl, &path);
    let name = path.file_name().expect("이름").to_string_lossy().into_owned();
    assert_eq!(ctrl.last_image().expect("사진").name, name);
}

fn jpg_count(rig: &Rig) -> usize {
    std::fs::read_dir(rig.images())
        .expect("폴더")
        .filter(|e| e.as_ref().is_ok_and(|e| e.path().extension().is_some_and(|x| x == "JPG")))
        .count()
}

#[test]
fn jpg는_설정한_장수만_남긴다() {
    let rig = Rig::new();
    let ctrl = rig.ctrl(Arc::default(), config(json!({"jpg_keep": 5, "trigger": "usb"})), fixed(1000.0));
    let paths: Vec<_> = (0..8).map(|_| rig.cut(0.0, EXIF)).collect();
    for path in &paths {
        on(&ctrl, path);
    }
    assert_eq!(jpg_count(&rig), 5);
}

#[test]
fn 예약_야간고정_시간창() {
    assert!(in_window("23:30", "23:00", "03:30"));
    assert!(in_window("02:00", "23:00", "03:30"));
    assert!(!in_window("12:00", "23:00", "03:30"));
    assert!(in_window("01:00", "00:30", "04:00"));
    assert!(!in_window("04:00", "00:30", "04:00"));
}

#[test]
fn 예약_야간고정이_켜지면_안_움직인다() {
    let rig = Rig::new();
    let camera = Arc::new(FakeCamera::default());
    let lock = json!({"shutter_max": 15.0, "trigger": "usb", "night_lock_scheduled": true,
                      "night_lock_start": "00:00", "night_lock_end": "23:59"});
    let ctrl = rig.ctrl(camera.clone(), config(lock), fixed(1000.0));
    at(&ctrl, 18, 12, 0);
    darken_until_move(&ctrl, &rig);
    assert!(camera.requests.lock().is_empty());
}

fn lock_all_day() -> Config {
    config(json!({"shutter_max": 15.0, "trigger": "usb", "night_lock_scheduled": true,
                  "night_lock_start": "23:00", "night_lock_end": "03:30"}))
}

#[test]
fn 예약_야간고정도_모니터에서_풀_수_있다() {
    let rig = Rig::new();
    let camera = Arc::new(FakeCamera::default());
    let ctrl = rig.ctrl(camera.clone(), lock_all_day(), fixed(1000.0));
    at(&ctrl, 18, 23, 30);
    assert!(ctrl.night_lock_active());
    ctrl.set_night_lock(false);
    assert!(!ctrl.night_lock_active());
    darken_until_move(&ctrl, &rig);
    assert!(!camera.requests.lock().is_empty());
}

#[test]
fn 풀어_둔_예약은_그_밤이_지나면_다시_걸린다() {
    let rig = Rig::new();
    let ctrl = rig.ctrl(Arc::default(), lock_all_day(), fixed(1000.0));
    at(&ctrl, 18, 23, 30);
    ctrl.set_night_lock(false);
    at(&ctrl, 19, 12, 0); // 예약 창 밖
    assert!(!ctrl.night_lock_active());
    at(&ctrl, 19, 23, 30); // 다음 날 밤
    assert!(ctrl.night_lock_active());
}

#[test]
fn 풀어_둔_예약을_다시_켤_수_있다() {
    let rig = Rig::new();
    let ctrl = rig.ctrl(Arc::default(), lock_all_day(), fixed(1000.0));
    at(&ctrl, 18, 23, 30);
    ctrl.set_night_lock(false);
    ctrl.set_night_lock(true);
    assert!(ctrl.night_lock_active());
    assert!(!ctrl.lock().manual_night_lock); // 예약으로 돌아간 것이다 — 예약이 끝나면 같이 풀린다
}

#[test]
fn 기준을_주고_시작하면_첫_컷_밝기로_안_바꾼다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    ctrl.start(Some(0.0)).expect("시작");
    let reasons: Vec<Reason> = (0..3).map(|_| on(&ctrl, &rig.cut(-1.5, EXIF)).expect("판단").reason).collect();
    assert!(approx(ctrl.lock().state.reference.expect("기준"), 0.0, 1e-9));
    assert_eq!(reasons, vec![Reason::Warmup, Reason::Warmup, Reason::Move]); // 어두우니 밝게 옮긴다
}

#[test]
fn usb_촬영이면_컷마다_오버헤드를_잰다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    ctrl.lock().timer = sequence(&[0.0, 1.34, 1.34 + 4.0]); // 누름, 완료(1초 노출+0.34), 도착 4초 뒤
    ctrl.on_capture_sent();
    ctrl.on_captured();
    on(&ctrl, &rig.cut(0.0, EXIF));
    let overhead = ctrl.lock().monitor.last_overhead.expect("오버헤드");
    assert!(approx(overhead, 0.34 + 4.0 + 0.40, 0.05));
    // 설정 2.74초보다 길지만 인터벌 19초 안에 들어간다 — 재는 오차라 경고하지 않는다
    assert!(!kinds(&ctrl.warnings()).contains(&Kind::OverheadExceeded));
}

#[test]
fn 노출과_오버헤드가_인터벌을_넘으면_경고한다() {
    // 인터벌은 촬영 시계와 셔터 상한도 같이 쓰므로 설정으로 준다 (간격 랩핑이면 칸마다 다르다)
    let rig = Rig::new();
    let short = config(json!({"shutter_max": 15.0, "trigger": "usb", "interval_s": 3}));
    let ctrl = rig.ctrl(Arc::default(), short, fixed(1000.0)); // 1초 노출 + 오버헤드 4.74초 > 3초
    ctrl.lock().timer = sequence(&[0.0, 1.34, 1.34 + 4.0]);
    ctrl.on_capture_sent();
    ctrl.on_captured();
    on(&ctrl, &rig.cut(0.0, EXIF));
    assert_eq!(last_warning_kind(&ctrl), Some(Kind::OverheadExceeded));
}

fn windows(camera: &FakeCamera) -> Vec<Value> {
    camera.sets().into_iter().filter(|a| a.get("window_ms").is_some()).collect()
}

fn prime(ctrl: &Controller, rig: &Rig) {
    for ev in [0.0, -1.0] {
        on(ctrl, &rig.cut(ev, EXIF));
    }
}

#[test]
fn 셔터가_코앞이어도_미루지_않고_바로_보낸다() {
    // 계획 9장 2026-09-21: 잠김이 풀리면 바로 보낸다. 다시 보내기는 셔터 차례 전에 멈춘다
    let rig = Rig::new();
    let (ctrl, camera) = rig.usb();
    ctrl.set_next_capture_in(Arc::new(|| Some(1.5)));
    prime(&ctrl, &rig);
    assert_eq!(on(&ctrl, &rig.cut(-1.0, EXIF)).expect("판단").reason, Reason::Move);
    assert_eq!(windows(&camera).last().expect("보냄")["window_ms"], 1300); // 1.5초 - 셔터 여유 0.2초
}

#[test]
fn 셔터가_멀면_다시_보내기_창은_3초_그대로() {
    let rig = Rig::new();
    let (ctrl, camera) = rig.usb();
    ctrl.set_next_capture_in(Arc::new(|| Some(16.0)));
    prime(&ctrl, &rig);
    assert_eq!(on(&ctrl, &rig.cut(-1.0, EXIF)).expect("판단").reason, Reason::Move);
    assert_eq!(windows(&camera).last().expect("보냄")["window_ms"], 3000);
}

#[test]
fn 셔터_차례가_이미_왔으면_보내지_않고_다음_컷에_맡긴다() {
    let rig = Rig::new();
    let (ctrl, camera) = rig.usb();
    ctrl.set_next_capture_in(Arc::new(|| Some(0.1)));
    prime(&ctrl, &rig);
    let before = windows(&camera).len();
    assert_eq!(on(&ctrl, &rig.cut(-1.0, EXIF)).expect("판단").reason, Reason::Move);
    assert_eq!(windows(&camera).len(), before);
    assert!(!ctrl.has_pending());
    assert_eq!(last_warning_kind(&ctrl), Some(Kind::SetFailed));
}

#[test]
fn 셔터를_바꾼_컷도_찍힌_셔터로_오버헤드를_잰다() {
    // 실기 2026-09-19: 15"->13" 바꾼 컷이 새 셔터(12.7초)를 빼서 3.3초 더 나왔다
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    ctrl.lock().timer = fixed(0.0);
    prime(&ctrl, &rig);
    ctrl.lock().timer = sequence(&[0.0, 1.34, 3.34, 3.74]); // 누름, 완료(1초 노출+0.34), 도착, 변경 끝
    ctrl.on_capture_sent();
    ctrl.on_captured();
    assert_eq!(on(&ctrl, &rig.cut(-1.0, EXIF)).expect("판단").reason, Reason::Move);
    assert!(approx(ctrl.lock().monitor.last_overhead.expect("오버헤드"), 0.34 + 2.40, 0.01));
}

// --- 값이 안 먹은 컷은 EXIF가 잡는다 (미루기 없음, 계획 9장 2026-09-21) ---

#[test]
fn 셔터가_코앞일_때_보낸_값도_다음_컷_exif로_판정한다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    ctrl.set_next_capture_in(Arc::new(|| Some(1.5)));
    prime(&ctrl, &rig);
    assert_eq!(on(&ctrl, &rig.cut(-1.0, EXIF)).expect("판단").reason, Reason::Move); // 셔터 1" -> 1.3"
    on(&ctrl, &rig.cut(-1.0, EXIF)); // 옛 셔터(1")로 찍힘 = 놓쳤다
    assert_eq!(last_warning_kind(&ctrl), Some(Kind::ExposureChangeFailed));
    assert_eq!(ctrl.current().shutter_speed, 1.0); // 실제 값으로 되돌아가 다시 보낸다
}

// --- M4: 사진 정리 ---

#[test]
fn 촬영_중이_아니어도_jpg를_정리한다() {
    let rig = Rig::new();
    let ctrl = rig.bare(config(json!({"trigger": "usb", "jpg_keep": 5})), &rig.caps, Arc::default(), fixed(1.0));
    for _ in 0..9 {
        on(&ctrl, &rig.cut(0.0, EXIF));
    }
    assert_eq!(jpg_count(&rig), 5);
}

#[test]
fn 읽을_수_없는_사진은_지운다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    let broken = rig.images().join("broken.JPG");
    std::fs::create_dir_all(rig.images()).expect("폴더");
    std::fs::write(&broken, b"not a jpeg").expect("쓰기");
    on(&ctrl, &broken);
    assert!(!broken.exists());
}

// --- H4: 조정 순서에 없는 항목은 값 목록이 없어도 된다 (수동 렌즈) ---

fn manual_lens(rig: &Rig) -> Value {
    let mut caps = rig.caps.clone();
    caps["f_number"] = json!({"current": null, "values": []});
    caps
}

#[test]
fn 수동_렌즈여도_촬영할_수_있다() {
    let rig = Rig::new();
    let order = config(json!({"trigger": "usb", "order": ["shutter_speed", "iso"]}));
    let ctrl = rig.bare(order, &manual_lens(&rig), Arc::default(), fixed(1.0));
    assert_eq!(ctrl.current_display().f_number, "f/--");
    assert_eq!(ctrl.sizes().f_number, 1);
}

#[test]
fn 수동_렌즈로도_셔터는_움직인다() {
    let rig = Rig::new();
    let order = config(json!({"trigger": "usb", "order": ["shutter_speed", "iso"], "shutter_max": 15.0}));
    let ctrl = rig.bare(order, &manual_lens(&rig), Arc::default(), fixed(1.0));
    ctrl.start(None).expect("시작");
    let no_f = Exif { f_number: None, ..EXIF };
    let mut decision = None;
    for ev in [0.0, -1.0, -1.0] {
        decision = on(&ctrl, &rig.cut(ev, no_f));
    }
    assert_eq!(decision.expect("판단").parameter(), Some(Param::ShutterSpeed));
}

#[test]
fn 조정_순서에_든_항목이_비면_거부한다() {
    let rig = Rig::new();
    let made = Controller::with_clock(
        config(json!({"trigger": "usb"})),
        &caps_of(&manual_lens(&rig)),
        Arc::new(FakeCamera::default()),
        &rig.data(),
        fixed(1.0),
    );
    assert!(made.is_err());
}

// --- M10: 같은 경고가 이어지면 합친다 ---

fn warning_entries(ctrl: &Controller) -> Vec<Entry> {
    ctrl.lock().log.iter().filter(|e| e.kind == Kind::Warning).cloned().collect()
}

#[test]
fn 같은_경고가_이어지면_한_줄로_합친다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    for _ in 0..5 {
        ctrl.note(Kind::Warning, "셔터 누르기 실패: 연결 끊김");
    }
    let warnings = warning_entries(&ctrl);
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].detail.count, Some(5));
}

#[test]
fn 다른_경고는_따로_남는다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    for text in ["가", "나", "가"] {
        ctrl.note(Kind::Warning, text);
    }
    let texts: Vec<String> = warning_entries(&ctrl).iter().map(|e| e.text.clone()).collect();
    assert_eq!(texts, vec![json!("가"), json!("나"), json!("가")]);
}

#[test]
fn 기록은_끝없이_쌓이지_않는다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    for i in 0..1200 {
        ctrl.note(Kind::Warning, &format!("경고 {i}"));
    }
    assert!(ctrl.lock().log.len() <= MAX_LOG_ENTRIES);
}

// --- M5: 오래된 시험 사진 ---

#[test]
fn 시험_사진의_노출도_같이_기억한다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    on(&ctrl, &rig.cut(0.0, EXIF));
    let image = ctrl.last_image().expect("사진");
    assert_eq!(image.exposure.iso, Some(200.0));
    assert_eq!(image.exposure.shutter_speed, Some(1.0));
}

#[test]
fn 촬영_중_시계를_맞춰도_컷_간격이_안_망가진다() {
    // 벽시계로 재면 시계를 맞추는 순간 간격에 음수가 섞인다 (검토 L1)
    let rig = Rig::new();
    let hands = Hands::at(1000.0);
    let ctrl = rig.ctrl(Arc::default(), config(json!({"trigger": "external", "interval_s": 19})), hands.clock());
    for step in [0.0, 19.0, 19.0, -3000.0, 19.0, 19.0] {
        hands.add(step); // 네 번째에 시계가 뒤로 점프
        on(&ctrl, &rig.cut(0.0, EXIF));
    }
    assert!(ctrl.lock().monitor.measured_interval.is_none_or(|m| m >= 0.0));
}

#[test]
fn 못_찍은_컷을_기록한다() {
    // 컨트롤러가 셔터를 누르는데 못 눌렀다 = 그 컷은 영영 없다. 영상에 구멍이 남는다
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    ctrl.note_missed(2, "셔터 누르기 실패");
    assert_eq!(ctrl.lock().missed_cuts, 2);
    let warning = ctrl.warnings().pop().expect("경고");
    assert_eq!(warning.kind, Kind::MissedCut);
    assert!(warning.text.contains("2컷"));
}

fn photo_times(ctrl: &Controller) -> Arc<parking_lot::Mutex<Vec<f64>>> {
    let seen = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let sink = seen.clone();
    ctrl.set_on_photo_time(Arc::new(move |t| sink.lock().push(t)));
    seen
}

fn local_epoch(text: &str) -> f64 {
    let naive = chrono::NaiveDateTime::parse_from_str(text, "%Y:%m:%d %H:%M:%S").expect("시각");
    naive.and_local_timezone(chrono::Local).single().expect("시간대").timestamp() as f64
}

#[test]
fn 사진에_적힌_시각을_알려준다() {
    // 컨트롤러에 시계가 없으면 이게 시각을 얻는 마지막 수단이다
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    let seen = photo_times(&ctrl);
    on(&ctrl, &rig.cut_at(0.0, EXIF, "2026:09:20 21:30:15"));
    assert_eq!(*seen.lock(), vec![local_epoch("2026:09:20 21:30:15")]);
}

#[test]
fn 버리는_첫_사진에서도_시각을_알려준다() {
    // 연결 후 첫 장은 램핑에 안 쓰고 버린다 — 시각만은 거기서 뽑아 쓴다
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    let seen = photo_times(&ctrl);
    ctrl.on_image(&rig.cut_at(0.0, EXIF, "2026:09:20 21:30:15"), true);
    assert_eq!(*seen.lock(), vec![local_epoch("2026:09:20 21:30:15")]);
}

#[test]
fn 시각이_없는_사진은_안_알린다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    let seen = photo_times(&ctrl);
    on(&ctrl, &rig.cut(0.0, EXIF));
    assert!(seen.lock().is_empty());
}

#[test]
fn 새로_시작하면_놓친_컷은_0이다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    ctrl.note_missed(3, "셔터 누르기 실패");
    ctrl.start(None).expect("시작");
    assert_eq!(ctrl.lock().missed_cuts, 0);
}

// --- A1: 화면이 흐려지는 것 (초점·이슬·구름) ---

fn sharp_base(ctrl: &Controller, rig: &Rig) {
    ctrl.start(None).expect("시작");
    for _ in 0..SHARPNESS_BASE_CUTS {
        on(ctrl, &rig.sky(Some(0.0)));
    }
}

#[test]
fn 처음_몇_컷으로_또렷함_기준을_잡는다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    sharp_base(&ctrl, &rig);
    assert!(ctrl.lock().sharpness_base.is_some_and(|b| b > 0.0));
    assert!(!ctrl.lock().blurred);
}

#[test]
fn 계속_흐려지면_알린다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    sharp_base(&ctrl, &rig);
    for _ in 0..SHARPNESS_STREAK {
        on(&ctrl, &rig.sky(Some(3.0)));
    }
    assert!(ctrl.lock().blurred);
    assert_eq!(last_warning_kind(&ctrl), Some(Kind::Blurred));
}

#[test]
fn 한_컷_흐린_것으로는_안_알린다() {
    // 구름 한 조각이 지나가는 것으로 밤새 경고가 뜨면 안 된다
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    sharp_base(&ctrl, &rig);
    on(&ctrl, &rig.sky(Some(3.0)));
    on(&ctrl, &rig.sky(Some(0.0)));
    assert!(!ctrl.lock().blurred);
}

#[test]
fn 다시_또렷해지면_풀린다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    sharp_base(&ctrl, &rig);
    for _ in 0..SHARPNESS_STREAK {
        on(&ctrl, &rig.sky(Some(3.0)));
    }
    on(&ctrl, &rig.sky(Some(0.0)));
    assert!(!ctrl.lock().blurred);
}

#[test]
fn 기준을_못_잡으면_흐리다고_안_한다() {
    // 벽처럼 결이 없는 장면은 처음부터 0이다 — 기준이 없으니 판단도 안 한다
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    ctrl.start(None).expect("시작");
    for _ in 0..SHARPNESS_BASE_CUTS + SHARPNESS_STREAK as usize {
        on(&ctrl, &rig.sky(None)); // 단색 사진
    }
    assert_eq!(ctrl.lock().sharpness_base, Some(0.0));
    assert!(!ctrl.lock().blurred);
}

#[test]
fn 새로_시작하면_또렷함_기준을_다시_잡는다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    sharp_base(&ctrl, &rig);
    ctrl.start(None).expect("시작");
    assert_eq!(ctrl.lock().sharpness_base, None);
    assert!(!ctrl.lock().blurred);
}

// --- 2차 시뮬레이션 P6: 값을 바꾼 만큼 옛 밝기 기록도 옮긴다 ---

fn move_once(ctrl: &Controller, rig: &Rig) {
    for ev in [0.0, -0.4] {
        on(ctrl, &rig.cut(ev, EXIF));
    }
    assert_eq!(on(ctrl, &rig.cut(-0.4, EXIF)).expect("판단").reason, Reason::Move); // 셔터 1" -> 1.3" (+1/3)
}

#[test]
fn 값을_바꾼_뒤_옛_밝기_때문에_한_번_더_바꾸지_않는다() {
    let rig = Rig::new();
    let high = config(json!({"trigger": "usb", "sensitivity": "high", "iso_min": 200})); // 맞바꾸기 없이 밝기 판단만
    let ctrl = rig.ctrl(Arc::default(), high, fixed(1000.0));
    move_once(&ctrl, &rig);
    let after = on(&ctrl, &rig.cut(-0.4 + 1.0 / 3.0, exif(200.0, 1.3, 8.0))).expect("판단");
    assert_eq!(after.reason, Reason::WithinThreshold);
}

#[test]
fn 값이_안_먹었으면_옮긴_기록을_되돌린다() {
    let rig = Rig::new();
    let ctrl = rig.ctrl(Arc::default(), config(json!({"trigger": "usb", "sensitivity": "high"})), fixed(1000.0));
    move_once(&ctrl, &rig);
    let missed = on(&ctrl, &rig.cut(-0.4, EXIF)).expect("판단"); // 옛 셔터로 찍힘
    assert_eq!(last_warning_kind(&ctrl), Some(Kind::ExposureChangeFailed));
    assert!(approx(missed.deviation.expect("편차"), -0.4, 0.05));
}

// --- N9: 찍는 중 한계를 확 좁히면 다음 사진이 튄다 ---

#[test]
fn 찍는_중_한계를_확_좁히면_밝기가_크게_바뀐다고_알린다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    let shutter = ctrl.current().shutter_speed;
    let narrow = config(json!({"shutter_max": shutter / 16.0, "trigger": "usb"})); // 4스톱 짧게
    ctrl.update_config(narrow, &caps_of(&rig.caps)).expect("설정");
    let warnings = warning_entries(&ctrl);
    let text = warnings.last().map(|w| w.text.clone()).unwrap_or_default();
    assert!(text.contains("다음 사진 밝기가 크게 바뀝니다"), "{text}");
}

#[test]
fn 지금_값이_그대로면_아무_말도_안_한다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    let wider = config(json!({"shutter_max": 15.0, "trigger": "usb", "interval_s": 30}));
    ctrl.update_config(wider, &caps_of(&rig.caps)).expect("설정");
    assert!(warning_entries(&ctrl).is_empty());
}

#[test]
fn 기록_폴더를_못_만들면_시작하지_않는다() {
    // 기록 없이 찍으면 밤중에 다시 켜졌을 때 이어 찍지 못한다 (검토 3)
    let rig = Rig::new();
    std::fs::write(rig.data(), "폴더 자리에 파일").expect("쓰기");
    let ctrl = rig.bare(usb(), &rig.caps, Arc::default(), fixed(1.0));
    assert!(ctrl.start(None).is_err());
    assert!(!ctrl.running());
}

#[test]
fn 설정이_바뀌면_골라_둔_다음_컷_노출을_버린다() {
    // 칸 번호는 옛 사다리 기준이다 — 새 사다리에서는 엉뚱한 값이거나 사다리 밖이다 (검토 6)
    let rig = Rig::new();
    let (ctrl, camera) = rig.usb();
    on(&ctrl, &rig.cut(0.0, EXIF));
    let top = ctrl.sizes().iso as i64 - 1;
    ctrl.request_exposure(&[(Param::Iso, top)]).expect("고름");
    ctrl.update_config(config(json!({"shutter_max": 15.0, "trigger": "usb", "iso_max": 400})), &caps_of(&rig.caps))
        .expect("설정");
    assert!(ctrl.lock().manual_exposure.is_empty());
    on(&ctrl, &rig.cut(0.0, EXIF)); // 옛 칸 번호(사다리 밖)로 보내다 죽지 않는다
    assert!(camera.sets().iter().all(|a| a["property"] != "iso" || ctrl.current().iso <= 400.0));
}
