use std::path::PathBuf;

use chrono::{Local, TimeZone};
use image::{DynamicImage, Rgb, RgbImage};
use tempfile::TempDir;

use super::*;
use crate::exposure_table::tests::a7r4;
use crate::exposure_table::{build_ladder, limit_ladder};
use crate::testkit::{Cut, exif_tiff, save_jpeg};

fn make_jpg(dir: &TempDir, name: &str, cut: Cut) -> PathBuf {
    let path = dir.path().join(name);
    let image = DynamicImage::from(RgbImage::from_pixel(8, 8, Rgb([100; 3])));
    save_jpeg(&path, &image, 75, exif_tiff(&cut));
    path
}

fn sample_jpg(dir: &TempDir) -> PathBuf {
    let cut = Cut { iso: Some(100.0), shutter: Some(15.0), f_number: Some(5.6), ..Cut::default() };
    make_jpg(dir, "s.jpg", cut)
}

fn plain_jpg(dir: &TempDir) -> PathBuf {
    let path = dir.path().join("p.jpg");
    save_jpeg(&path, &DynamicImage::from(RgbImage::new(8, 8)), 75, None);
    path
}

fn ladders() -> Ladders {
    let caps = a7r4();
    Ladders::from_fn(|p| build_ladder(&caps[p].as_ref().expect("값 목록").values, p))
}

fn exposure(shutter_speed: Option<f64>, f_number: Option<f64>, iso: Option<f64>) -> Exposure {
    Exposure { shutter_speed, f_number, iso }
}

#[test]
fn iso를_읽는다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    assert_eq!(read_exposure(&sample_jpg(&dir)).expect("EXIF").iso, Some(100.0));
}

#[test]
fn 셔터와_조리개도_읽는다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    let exposure = read_exposure(&sample_jpg(&dir)).expect("EXIF");
    assert_eq!(exposure.shutter_speed, Some(15.0));
    assert_eq!(exposure.f_number, Some(5.6));
}

#[test]
fn exif가_없으면_none() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    assert_eq!(read_exposure(&plain_jpg(&dir)).expect("EXIF"), exposure(None, None, None));
}

#[test]
fn 한_번_열어_다_읽는다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    let photo = read_photo(&sample_jpg(&dir)).expect("사진");
    assert_eq!(photo.exposure, exposure(Some(15.0), Some(5.6), Some(100.0)));
    assert_eq!(photo.taken_at, None);
}

#[test]
fn 못_읽는_파일은_오류다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    let raw = dir.path().join("CAM00001.ARW");
    std::fs::write(&raw, b"II*\0raw").expect("파일");
    assert!(read_photo(&raw).is_err());
    let broken = dir.path().join("CAM00002.JPG");
    std::fs::write(&broken, [0xFF, 0xD8, 0xFF, 0xE0, 0, 16]).expect("파일");
    assert!(read_photo(&broken).is_err());
}

#[test]
fn 보낸_값과_같으면_불일치가_없다() {
    assert_eq!(compare(&[(Param::Iso, 200.0)], &exposure(None, None, Some(200.0)), &ladders()), vec![]);
}

#[test]
fn 보낸_값과_다르면_실제_값을_알려준다() {
    let mismatches = compare(&[(Param::Iso, 200.0)], &exposure(None, None, Some(160.0)), &ladders());
    assert_eq!(mismatches, vec![(Param::Iso, 200.0, 160.0)]);
}

#[test]
fn 셔터는_표시값이든_실제값이든_같은_칸이면_일치() {
    let ladders = ladders();
    let sent = [(Param::ShutterSpeed, 15.0)];
    assert_eq!(compare(&sent, &exposure(Some(16.0), None, None), &ladders), vec![]);
    assert_eq!(compare(&sent, &exposure(Some(15.0), None, None), &ladders), vec![]);
}

#[test]
fn 한도_밖_값은_가장_가까운_칸이어도_불일치() {
    // a7R5 실기: 8"를 보냈는데 15"로 찍혔다. 한도 8"짜리 사다리에서 15"는 8" 칸과 가장 가깝다
    let caps = a7r4();
    let full = &caps[Param::ShutterSpeed].as_ref().expect("값 목록").values;
    let mut ladders = ladders();
    ladders[Param::ShutterSpeed] =
        limit_ladder(&build_ladder(full, Param::ShutterSpeed), Param::ShutterSpeed, 1.0, 8.0);
    let mismatches = compare(&[(Param::ShutterSpeed, 8.0)], &exposure(Some(15.0), None, None), &ladders);
    assert_eq!(mismatches, vec![(Param::ShutterSpeed, 8.0, 15.0)]);
}

#[test]
fn exif에_없는_값은_판정하지_않는다() {
    assert_eq!(compare(&[(Param::FNumber, 8.0)], &exposure(None, None, Some(100.0)), &ladders()), vec![]);
}

/// 컨트롤러에 시계가 없어 부팅하면 시각을 모른다 — 사진에 적힌 시각이 마지막 보루다.
#[test]
fn 찍은_시각을_읽는다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    let path = make_jpg(&dir, "t.jpg", Cut { taken_at: Some("2026:09:20 21:30:15".into()), ..Cut::default() });
    let expected = Local.with_ymd_and_hms(2026, 9, 20, 21, 30, 15).unwrap().timestamp() as f64;
    assert_eq!(read_taken_at(&path).expect("EXIF"), Some(expected));
}

#[test]
fn 찍은_시각이_없으면_모름이다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    assert_eq!(read_taken_at(&plain_jpg(&dir)).expect("EXIF"), None);
}

#[test]
fn 찍은_시각이_망가졌으면_모름이다() {
    let dir = tempfile::tempdir().expect("임시 폴더");
    // 시계를 한 번도 안 맞춘 카메라
    let path = make_jpg(&dir, "bad.jpg", Cut { taken_at: Some("0000:00:00 00:00:00".into()), ..Cut::default() });
    assert_eq!(read_taken_at(&path).expect("EXIF"), None);
}

#[test]
fn jpeg는_pillow_draft처럼_줄여_푼다() {
    assert_eq!(draft_scale(2400, 1600, (300, 200)), 8);
    assert_eq!(draft_scale(1616, 1080, (800, 800)), 1);
    assert_eq!(draft_scale(6000, 4000, (800, 800)), 4);
    let dir = tempfile::tempdir().expect("임시 폴더");
    let path = dir.path().join("big.jpg");
    save_jpeg(&path, &DynamicImage::from(RgbImage::new(2401, 1600)), 75, None);
    assert_eq!(open_gray(&path, 2).expect("그림").dimensions(), (1201, 800));
    assert_eq!(open_gray(&path, 8).expect("그림").dimensions(), (301, 200));
}

#[test]
fn 회색_변환은_pillow와_같다() {
    // Pillow 12.3 convert("L")로 잰 값
    let rgb = RgbImage::from_fn(4, 1, |x, _| {
        [Rgb([255, 0, 0]), Rgb([0, 255, 0]), Rgb([0, 0, 255]), Rgb([10, 200, 37])][x as usize]
    });
    let gray = to_gray(rgb.into());
    assert_eq!(gray.as_raw(), &vec![76, 150, 29, 125]);
}
