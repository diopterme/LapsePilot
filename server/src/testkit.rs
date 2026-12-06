//! 시험용 준비물 — 가짜 컷 사진과 별. 컨트롤러 시험이 쓴다.

use std::cell::Cell;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use exif::experimental::Writer;
use exif::{Field, In, Rational, Tag, Value};
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, GrayImage, ImageEncoder, Luma, Rgb, RgbImage, imageops};

/// 가짜 컷. 안 준 EXIF 항목은 안 적는다.
#[derive(Debug, Default, Clone)]
pub(crate) struct Cut {
    /// 단색 밝기 (EV). blur가 Some이면 별 하늘의 바탕 밝기
    pub ev: f64,
    pub iso: Option<f64>,
    /// EXIF ExposureTime (초)
    pub shutter: Option<f64>,
    pub f_number: Option<f64>,
    /// "2026:09:20 21:30:15"
    pub taken_at: Option<String>,
    /// Some(0.0)=또렷한 별 하늘, Some(3.0)=흐림, None=16x16 단색
    pub blur: Option<f64>,
}

/// 밝기(EV)와 EXIF를 지정해 가짜 컷 JPG를 만든다. CAM00001.JPG부터 차례로.
pub(crate) struct Cuts {
    folder: PathBuf,
    count: Cell<u32>,
}

impl Cuts {
    pub(crate) fn new(folder: &Path) -> Self {
        fs::create_dir_all(folder).expect("사진 폴더");
        Cuts { folder: folder.to_path_buf(), count: Cell::new(0) }
    }

    pub(crate) fn make(&self, cut: Cut) -> PathBuf {
        self.count.set(self.count.get() + 1);
        let level = (255.0 * (0.18 * 2f64.powf(cut.ev)).min(1.0).powf(1.0 / 2.2) - 0.5).round() as u8;
        let image = match cut.blur {
            Some(blur) => stars(level, blur),
            None => RgbImage::from_pixel(16, 16, Rgb([level; 3])),
        };
        let path = self.folder.join(format!("CAM{:05}.JPG", self.count.get()));
        save_jpeg(&path, &image.into(), 100, exif_tiff(&cut));
        path
    }
}

/// 선명도를 보려는 컷 — 밤하늘처럼 작고 밝은 점을 뿌리고 원하는 만큼 흐린다.
pub(crate) fn stars(level: u8, blur: f64) -> RgbImage {
    let mut img = GrayImage::from_pixel(240, 180, Luma([level]));
    for x in (10..235).step_by(19) {
        for y in (10..175).step_by(17) {
            img.put_pixel(x, y, Luma([250]));
        }
    }
    // image의 blur는 0을 받으면 0.8로 흐린다 — 0이면 안 부른다
    if blur > 0.0 {
        img = imageops::blur(&img, blur as f32);
    }
    DynamicImage::from(img).into_rgb8()
}

/// JPG로 저장한다. `exif`는 TIFF 모양 EXIF (APP1에 들어간다).
pub(crate) fn save_jpeg(path: &Path, image: &DynamicImage, quality: u8, exif: Option<Vec<u8>>) {
    let mut out = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut out, quality);
    if let Some(tiff) = exif {
        encoder.set_exif_metadata(tiff).expect("EXIF 넣기");
    }
    encoder.encode_image(image).expect("JPG 만들기");
    fs::write(path, out).expect("JPG 쓰기");
}

/// 컷의 EXIF 항목을 TIFF 바이트로. 적을 게 없으면 None.
pub(crate) fn exif_tiff(cut: &Cut) -> Option<Vec<u8>> {
    let rational = |v: f64| Value::Rational(vec![Rational { num: (v * 1e6).round() as u32, denom: 1_000_000 }]);
    let mut fields = Vec::new();
    if let Some(iso) = cut.iso {
        // Pillow처럼 정수는 SHORT, 넘치면 LONG
        let value = match u16::try_from(iso as u32) {
            Ok(short) => Value::Short(vec![short]),
            Err(_) => Value::Long(vec![iso as u32]),
        };
        fields.push((Tag::PhotographicSensitivity, value));
    }
    if let Some(shutter) = cut.shutter {
        fields.push((Tag::ExposureTime, rational(shutter)));
    }
    if let Some(f_number) = cut.f_number {
        fields.push((Tag::FNumber, rational(f_number)));
    }
    if let Some(taken_at) = &cut.taken_at {
        fields.push((Tag::DateTimeOriginal, Value::Ascii(vec![taken_at.as_bytes().to_vec()])));
    }
    if fields.is_empty() {
        return None;
    }
    let fields: Vec<Field> =
        fields.into_iter().map(|(tag, value)| Field { tag, ifd_num: In::PRIMARY, value }).collect();
    let mut writer = Writer::new();
    for field in &fields {
        writer.push_field(field);
    }
    let mut out = Cursor::new(Vec::new());
    writer.write(&mut out, true).expect("EXIF 만들기");
    Some(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exif_verify::read_photo;

    #[test]
    fn 가짜_컷은_준_밝기와_exif로_읽힌다() {
        let dir = tempfile::tempdir().expect("임시 폴더");
        let cuts = Cuts::new(&dir.path().join("images"));
        let cut = Cut { ev: -1.0, iso: Some(200.0), shutter: Some(1.3), f_number: Some(8.0), ..Cut::default() };
        let path = cuts.make(cut);
        assert_eq!(path.file_name().expect("이름"), "CAM00001.JPG");
        let photo = read_photo(&path).expect("사진");
        assert!((photo.brightness + 1.0).abs() < 0.05, "{}", photo.brightness);
        assert_eq!((photo.exposure.iso, photo.exposure.shutter_speed), (Some(200.0), Some(1.3)));
        assert_eq!(cuts.make(Cut::default()).file_name().expect("이름"), "CAM00002.JPG");
    }

    #[test]
    fn 흐린_별_하늘은_선명도가_낮다() {
        let dir = tempfile::tempdir().expect("임시 폴더");
        let cuts = Cuts::new(dir.path());
        let sharp = read_photo(&cuts.make(Cut { blur: Some(0.0), ..Cut::default() })).expect("사진");
        let blurred = read_photo(&cuts.make(Cut { blur: Some(3.0), ..Cut::default() })).expect("사진");
        assert!(sharp.sharpness > blurred.sharpness * 2.0, "{} {}", sharp.sharpness, blurred.sharpness);
    }
}
