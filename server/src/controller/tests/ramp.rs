//! 컷 루프 — 랩핑: 인터벌과 셔터 상한, 기준밝기 랩핑, 간격 랩핑, 새벽 창.

use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use crate::ramping::Reason;

fn merged(base: Value, changes: Value) -> Config {
    let mut map = base.as_object().cloned().unwrap_or_default();
    map.extend(changes.as_object().cloned().unwrap_or_default());
    config(Value::Object(map))
}

fn top_seconds(ctrl: &Controller) -> f64 {
    let inner = ctrl.lock();
    inner.ladders.shutter_speed[inner.sizes().shutter_speed - 1].seconds_true()
}

#[test]
fn 인터벌이_짧으면_램핑이_긴_셔터로_못_간다() {
    // 실제 a7R4 사다리로 확인. 인터벌 11초 - 오버헤드 2.74 = 8.26초까지만 쓸 수 있다
    let rig = Rig::new();
    let ctrl = rig.ctrl(
        Arc::default(),
        config(json!({"shutter_max": 15.0, "trigger": "usb", "interval_s": 11})),
        fixed(1000.0),
    );
    assert!(top_seconds(&ctrl) <= 11.0 - 2.74);
    let last = ctrl.ladders().shutter_speed.last().expect("칸").seconds_true();
    assert!(last > 11.0 - 2.74); // 설정 한도(15")는 더 위에 있다
}

#[test]
fn 인터벌이_넉넉하면_설정_한도까지_다_쓴다() {
    let rig = Rig::new();
    let ctrl = rig.ctrl(
        Arc::default(),
        config(json!({"shutter_max": 15.0, "trigger": "usb", "interval_s": 19})),
        fixed(1000.0),
    );
    assert_eq!(ctrl.sizes().shutter_speed, ctrl.ladders().shutter_speed.len());
}

// --- 기준밝기 랩핑 ---

fn ramp() -> Value {
    json!({"trigger": "usb", "shutter_max": 15.0, "reference_ramp": true,
           "reference_ramp_start": "18:30", "reference_ramp_end": "20:00", "reference_ramp_ev": -2.0})
}

fn clock_at(ctrl: &Controller, hm: &str) {
    let (hour, minute) = hm.split_once(':').expect("HH:MM");
    at(ctrl, 20, hour.parse().expect("시"), minute.parse().expect("분"));
}

#[test]
fn 랩핑_창_안에서_목표가_곧게_내려간다() {
    let rig = Rig::new();
    let ctrl = rig.ctrl(Arc::default(), config(ramp()), fixed(1000.0));
    for (hm, expected) in [("18:00", 0.0), ("18:30", 0.0), ("19:15", -1.0), ("20:00", -2.0), ("23:00", -2.0)] {
        clock_at(&ctrl, hm);
        assert!(approx(ctrl.reference_offset(), expected, 1e-9), "{hm}");
    }
}

#[test]
fn 랩핑을_끄면_목표가_안_움직인다() {
    let rig = Rig::new();
    let ctrl = rig.ctrl(Arc::default(), merged(ramp(), json!({"reference_ramp": false})), fixed(1000.0));
    clock_at(&ctrl, "19:15");
    assert_eq!(ctrl.reference_offset(), 0.0);
}

#[test]
fn 하늘이_그대로여도_랩핑이_화면을_어둡게_만든다() {
    // 랩핑의 핵심. 밝기가 하나도 안 변해도 목표가 내려가면 노출을 줄여야 한다
    let rig = Rig::new();
    let ctrl = rig.ctrl(Arc::default(), merged(ramp(), json!({"iso_min": 200})), fixed(1000.0)); // ISO가 바닥이라 맞바꾸기가 안 끼어든다
    clock_at(&ctrl, "18:30");
    for _ in 0..3 {
        on(&ctrl, &rig.cut(0.0, EXIF)); // 기준 잡고 준비 채움
    }
    clock_at(&ctrl, "19:15"); // 목표가 1스톱 내려감
    let decision = on(&ctrl, &rig.cut(0.0, EXIF)).expect("판단");
    assert_eq!(decision.reason, Reason::Move);
    assert!(approx(decision.deviation.expect("편차"), 1.0, 1e-6)); // 측정은 그대로인데 목표만 내려갔다
}

#[test]
fn 랩핑한_목표를_그래프용으로_따로_남긴다() {
    let rig = Rig::new();
    let ctrl = rig.ctrl(Arc::default(), config(ramp()), fixed(1000.0));
    clock_at(&ctrl, "19:15");
    on(&ctrl, &rig.cut(0.0, EXIF));
    let inner = ctrl.lock();
    let cut = inner.cuts.last().expect("컷");
    // reference = 첫 컷에 잡은 기준 그대로 (다시 켤 때 쓴다), ramped = 랩핑이 옮긴 목표 (그래프가 그린다)
    let reference = cut.detail.reference.expect("기준");
    assert!(approx(reference, inner.state.reference.expect("기준"), 1e-9));
    assert!(approx(cut.detail.reference_ramped.expect("목표"), reference - 1.0, 1e-9));
}

// --- 간격 랩핑 ---

fn iramp() -> Value {
    json!({"trigger": "usb", "shutter_max": 15.0, "interval_s": 19, "interval_ramp": true,
           "interval_ramp_start": "18:30", "interval_ramp_end": "20:00", "interval_ramp_to_s": 30})
}

#[test]
fn 간격이_창_안에서_곧게_늘어난다() {
    let rig = Rig::new();
    let ctrl = rig.ctrl(Arc::default(), config(iramp()), fixed(1000.0));
    for (hm, expected) in [("18:00", 19.0), ("18:30", 19.0), ("19:15", 24.5), ("20:00", 30.0), ("23:00", 30.0)] {
        clock_at(&ctrl, hm);
        assert!(approx(ctrl.current_interval(), expected, 1e-9), "{hm}");
    }
}

#[test]
fn 간격이_줄어드는_쪽도_된다() {
    let rig = Rig::new();
    let ctrl = rig.ctrl(Arc::default(), merged(iramp(), json!({"interval_ramp_to_s": 10})), fixed(1000.0));
    clock_at(&ctrl, "19:15");
    assert!(approx(ctrl.current_interval(), 14.5, 1e-9));
}

#[test]
fn 간격이_늘면_셔터_상한도_같이_올라간다() {
    // 간격 랩핑의 진짜 이득 — 밤에 간격을 벌리면 더 긴 노출을 쓸 수 있다
    let rig = Rig::new();
    let ctrl =
        rig.ctrl(Arc::default(), merged(iramp(), json!({"interval_s": 11, "interval_ramp_to_s": 35})), fixed(1000.0));
    clock_at(&ctrl, "18:00");
    let day = top_seconds(&ctrl);
    clock_at(&ctrl, "20:00");
    let night = top_seconds(&ctrl);
    assert!(day <= 11.0 - 2.74 && night <= 35.0 - 2.74);
    assert!(night > day);
}

#[test]
fn 랩핑_중에는_오버헤드에_1초를_더해_셔터_상한을_잡는다() {
    // 랩핑은 간격을 0.1초 단위로 늘려 고정 간격의 1초 올림 여유가 없다 — 10/4 밤 노출 끝 1.4초 뒤 셔터가 무시됐다
    let rig = Rig::new();
    let ctrl = rig.ctrl(
        Arc::default(),
        merged(iramp(), json!({"interval_s": 8, "interval_ramp_to_s": 25, "overhead_s": 2})),
        fixed(1000.0),
    );
    clock_at(&ctrl, "19:23");
    assert_eq!(ctrl.current_interval(), 18.0);
    assert!(approx(top_seconds(&ctrl), 12.7, 0.01)); // 18 - 3 = 15 → 13"
    clock_at(&ctrl, "19:28");
    assert_eq!(ctrl.current_interval(), 19.0);
    assert!(approx(top_seconds(&ctrl), 16.0, 1e-9)); // 19 - 3 = 16 → 15"

    let fixed_interval = merged(iramp(), json!({"interval_s": 18, "interval_ramp": false, "overhead_s": 2}));
    let fixed_ctrl = rig.ctrl(Arc::default(), fixed_interval, fixed(1000.0));
    assert!(approx(top_seconds(&fixed_ctrl), 16.0, 1e-9)); // 고정 간격은 그대로 18 - 2 = 16 → 15"
}

#[test]
fn 랩핑을_끄면_간격이_설정값_그대로() {
    let rig = Rig::new();
    let ctrl = rig.ctrl(Arc::default(), merged(iramp(), json!({"interval_ramp": false})), fixed(1000.0));
    clock_at(&ctrl, "19:15");
    assert_eq!(ctrl.current_interval(), 19.0);
}

// --- 새벽 창 ---

#[test]
fn 새벽_창이_있으면_밤값을_지키다_낮값으로_돌아온다() {
    let rig = Rig::new();
    let dawn =
        json!({"reference_ramp_dawn": true, "reference_ramp_dawn_start": "04:30", "reference_ramp_dawn_end": "06:00"});
    let ctrl = rig.ctrl(Arc::default(), merged(ramp(), dawn), fixed(1000.0));
    let expected = [
        ("20:00", -2.0),
        ("23:59", -2.0),
        ("00:30", -2.0),
        ("04:30", -2.0),
        ("05:15", -1.0),
        ("06:00", 0.0),
        ("12:00", 0.0),
        ("19:15", -1.0),
    ];
    for (hm, offset) in expected {
        clock_at(&ctrl, hm);
        assert!(approx(ctrl.reference_offset(), offset, 1e-9), "{hm}");
    }
}

#[test]
fn 새벽_창을_끄면_자정에_값이_되돌아간다() {
    // 시:분만으로는 하루가 바뀐 걸 모른다. 그래서 새벽 창이 기본 켜짐이다
    let rig = Rig::new();
    let ctrl = rig.ctrl(Arc::default(), merged(ramp(), json!({"reference_ramp_dawn": false})), fixed(1000.0));
    clock_at(&ctrl, "23:59");
    assert!(approx(ctrl.reference_offset(), -2.0, 1e-9));
    clock_at(&ctrl, "00:01");
    assert_eq!(ctrl.reference_offset(), 0.0);
}

#[test]
fn 새벽_창은_기본으로_켜져_있다() {
    assert!(Config::default().reference_ramp_dawn && Config::default().interval_ramp_dawn);
}

#[test]
fn 새벽에는_간격도_원래대로_줄어든다() {
    let rig = Rig::new();
    let ctrl = rig.ctrl(Arc::default(), config(iramp()), fixed(1000.0)); // 새벽 창은 기본 켜짐 (04:30~06:00)
    for (hm, expected) in [("02:00", 30.0), ("05:15", 24.5), ("06:00", 19.0)] {
        clock_at(&ctrl, hm);
        assert_eq!(ctrl.current_interval(), expected, "{hm}");
    }
}

#[test]
fn 설정은_정수_초_사이만_0점1초() {
    let rig = Rig::new();
    let ctrl =
        rig.ctrl(Arc::default(), merged(iramp(), json!({"interval_s": 8, "interval_ramp_to_s": 25})), fixed(1000.0));
    for (hm, expected) in [("18:30", 8.0), ("20:00", 25.0), ("18:40", 9.9)] {
        clock_at(&ctrl, hm);
        assert_eq!(ctrl.current_interval(), expected, "{hm}"); // 0.1초 단위로 부드럽게
    }
}
