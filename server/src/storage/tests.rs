use std::time::{Duration, UNIX_EPOCH};

use image::{DynamicImage, GrayImage, Luma};
use serde_json::Value;

use super::*;
use crate::controller::{Detail, Kind};
use crate::exposure_table::PerParam;
use crate::ramping::Reason;

fn make_jpgs(folder: &Path, count: u64) {
    for i in 0..count {
        let path = folder.join(format!("CAM{i:05}.JPG"));
        fs::write(&path, b"x").expect("파일");
        let file = fs::File::options().write(true).open(&path).expect("파일");
        file.set_modified(UNIX_EPOCH + Duration::from_secs(1000 + i)).expect("mtime");
    }
}

fn entry(kind: Kind, text: &str) -> Entry {
    Entry { t: 0.0, cut: 0, kind, text: text.into(), detail: Detail::default() }
}

fn texts(path: &Path) -> Vec<String> {
    read_log(path).into_iter().map(|e| e.text).collect()
}

fn names(paths: &[PathBuf]) -> Vec<String> {
    paths.iter().map(|p| p.file_name().expect("이름").to_string_lossy().into_owned()).collect()
}

#[test]
fn 로그는_파일에_남아_재시작해도_읽힌다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    let path = dir.path().join("log.jsonl");
    write_log(&path, &entry(Kind::Change, "a")).expect("쓰기");
    write_log(&path, &entry(Kind::Warning, "b")).expect("쓰기");
    assert_eq!(texts(&path), ["a", "b"]);
    assert_eq!(read_log(&path)[1].kind, Kind::Warning);
}

#[test]
fn 없는_로그는_빈_목록() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    assert!(read_log(&dir.path().join("none.jsonl")).is_empty());
}

#[test]
fn 깨진_줄은_건너뛴다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    let path = dir.path().join("log.jsonl");
    write_log(&path, &entry(Kind::Info, "a")).expect("쓰기");
    OpenOptions::new().append(true).open(&path).expect("열기").write_all(b"{half\n").expect("쓰기");
    write_log(&path, &entry(Kind::Info, "b")).expect("쓰기");
    assert_eq!(texts(&path), ["a", "b"]);
}

#[test]
fn 한글이_그대로_저장된다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    let path = dir.path().join("log.jsonl");
    write_log(&path, &entry(Kind::Info, "셔터")).expect("쓰기");
    let text = fs::read_to_string(&path).expect("읽기");
    assert!(text.contains("셔터"));
    assert_eq!(serde_json::from_str::<Value>(&text).expect("JSON")["text"], "셔터");
}

// 파이썬판이 사용자 파이에 남긴 기록 — null 칸, 모르는 칸, 모르는 종류, 틀린 칸이 섞여 있다
const OLD_LOG: &str = r#"{"t": 1789910000.5, "cut": 0, "kind": "start", "text": "촬영 시작 · 1/15 f/8 ISO 100", "config": {"trigger": "external", "interval_s": 19}, "reference": null}
{"t": 1789910019.0, "cut": 1, "kind": "cut", "text": "DSC00001.JPG", "brightness": -0.25, "smoothed": null, "deviation": null, "reference": -0.25, "reference_ramped": null, "reason": "reference_set", "positions": {"shutter_speed": 7, "f_number": 9, "iso": 0}, "cuts_since_change": null, "exposure": {"shutter_speed": "1/15", "f_number": "f/8", "iso": "ISO 100"}, "night_lock": false, "analysis_s": 0.0123, "pressed_at": null, "python_only": 1}
{"t": 1789910030.0, "cut": 1, "kind": "resumed_by_python", "text": "옛 판만 아는 줄"}
{"t": 1789910040.0, "cut": 1, "kind": "nudge", "text": "기준 밝기 +0.5 EV", "ev": "+0.5"}
"#;

#[test]
fn 옛_판이_쓴_기록도_읽힌다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    let path = dir.path().join("old.jsonl");
    fs::write(&path, OLD_LOG).expect("쓰기");
    let entries = read_log(&path);
    let kinds: Vec<Kind> = entries.iter().map(|e| e.kind).collect();
    assert_eq!(kinds, [Kind::Start, Kind::Cut, Kind::Other, Kind::Nudge]);
    assert_eq!(entries[0].t, 1789910000.5);
    assert_eq!(entries[0].detail.reference, None);
    let cut = &entries[1].detail;
    assert_eq!((entries[1].cut, cut.brightness, cut.reference), (1, Some(-0.25), Some(-0.25)));
    assert_eq!(cut.reason, Some(Reason::ReferenceSet));
    assert_eq!(cut.positions, Some(PerParam { shutter_speed: 7, f_number: 9, iso: 0 }));
    // 글자로 적힌 숫자 칸은 그 칸만 버린다 — 줄은 살아야 이어 찍는다
    assert_eq!((entries[3].text.as_str(), entries[3].detail.ev), ("기준 밝기 +0.5 EV", None));
}

#[test]
fn 기록_줄은_칸이_있는_것만_쓴다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    let path = dir.path().join("log.jsonl");
    let nudge = Entry { detail: Detail { ev: Some(0.5), ..Detail::default() }, ..entry(Kind::Nudge, "기준") };
    write_log(&path, &nudge).expect("쓰기");
    let line: Value = serde_json::from_str(fs::read_to_string(&path).expect("읽기").trim()).expect("JSON");
    assert_eq!(line, serde_json::json!({"t": 0.0, "cut": 0, "kind": "nudge", "text": "기준", "ev": 0.5}));
}

#[test]
fn jpg는_최근_20장만_남긴다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    make_jpgs(dir.path(), 25);
    let removed = prune_jpgs(dir.path(), 20).expect("정리");
    assert_eq!(fs::read_dir(dir.path()).expect("목록").count(), 20);
    assert_eq!(removed.len(), 5);
    assert!(!dir.path().join("CAM00000.JPG").exists());
    assert!(dir.path().join("CAM00024.JPG").exists());
}

#[test]
fn jpg_아닌_파일은_안_지운다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    make_jpgs(dir.path(), 25);
    fs::write(dir.path().join("CAM00000.ARW"), b"raw").expect("파일");
    prune_jpgs(dir.path(), 20).expect("정리");
    assert!(dir.path().join("CAM00000.ARW").exists());
}

#[test]
fn 최신_사진부터_준다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    make_jpgs(dir.path(), 3);
    assert_eq!(names(&latest_images(dir.path(), 2).expect("목록")), ["CAM00002.JPG", "CAM00001.JPG"]);
}

#[test]
fn 폴더가_없어도_죽지_않는다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    assert!(prune_jpgs(&dir.path().join("none"), 20).expect("정리").is_empty());
    assert!(latest_images(&dir.path().join("none"), 5).expect("목록").is_empty());
}

#[test]
fn 화면용_사진은_긴_변을_줄인다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    let path = dir.path().join("CAM00001.JPG");
    // Pillow effect_noise 대신 — 잘 안 줄어드는 거친 점들
    let mut seed = 1u32;
    let noise = GrayImage::from_fn(1616, 1080, |_, _| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        Luma([(seed >> 24) as u8])
    });
    crate::testkit::save_jpeg(&path, &DynamicImage::from(DynamicImage::from(noise).into_rgb8()), 95, None);
    let small = small_jpeg(&path).expect("작은 사진");
    let decoded = image::load_from_memory(&small).expect("JPG");
    assert_eq!(decoded.width().max(decoded.height()), SMALL_PX);
    assert!((small.len() as u64) < fs::metadata(&path).expect("크기").len() / 2);
    assert!(Arc::ptr_eq(&small_jpeg(&path).expect("작은 사진"), &small)); // 같은 사진은 한 번만 줄인다
}
