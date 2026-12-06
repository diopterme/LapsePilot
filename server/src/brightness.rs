//! JPG -> 밝기 EV (계획 Phase 1-2).
//!
//! 방법 (ExpoFlow에서 검증된 것과 같다):
//!   회색조 히스토그램의 각 칸을 선형 밝기로 되돌려 가중 평균한다.
//!   0과 255 칸은 잘려서 실제 밝기를 모르므로 가중치를 낮춘다.
//!   18% 회색을 EV 0으로 두고 log2로 바꾼다.
//! 절대값이 아니라 기준값과의 차이로만 쓰는 숫자다.

use std::path::Path;

use image::GrayImage;

use crate::exif_verify::{self, PhotoError};

pub const GAMMA: f64 = 2.2; // sRGB 근사. 차이만 보므로 정밀 곡선은 필요 없다
pub const CLIP_WEIGHT: f64 = 0.25;
pub const MID_GRAY: f64 = 0.18;
// JPEG을 작게 풀어서 읽는다. 히스토그램 평균은 거의 안 변하고 컨트롤러에서 분석 시간이 크게 준다.
// JPEG이 아니면 원래 크기 그대로 읽는다
pub const DRAFT_DIVISOR: u32 = 8;

/// 전부 0 칸일 때 log2(0)을 막는 바닥 (0.5 레벨)
fn linear_floor() -> f64 {
    (0.5_f64 / 255.0).powf(GAMMA)
}

pub fn measure(gray: &GrayImage) -> f64 {
    measure_weighted(gray, CLIP_WEIGHT)
}

/// 파일에서 잰다. JPEG면 1/8 크기로만 푼다.
pub fn measure_file(path: &Path) -> Result<f64, PhotoError> {
    Ok(measure(&exif_verify::open_gray(path, DRAFT_DIVISOR)?))
}

fn measure_weighted(gray: &GrayImage, clip_weight: f64) -> f64 {
    let mut histogram = [0u64; 256];
    for pixel in gray.as_raw() {
        histogram[usize::from(*pixel)] += 1;
    }
    let mut total_weight = 0.0;
    let mut linear_sum = 0.0;
    for (level, &count) in histogram.iter().enumerate() {
        if count == 0 {
            continue;
        }
        let weight = count as f64 * if level == 0 || level == 255 { clip_weight } else { 1.0 };
        total_weight += weight;
        linear_sum += weight * ((level as f64 + 0.5) / 255.0).powf(GAMMA);
    }
    if total_weight <= 0.0 {
        return (linear_floor() / MID_GRAY).log2();
    }
    ((linear_sum / total_weight).max(linear_floor()) / MID_GRAY).log2()
}

#[cfg(test)]
mod tests {
    use image::{DynamicImage, Rgb, RgbImage};

    use super::*;
    use crate::exif_verify::to_gray;

    fn rgb(level: u8) -> RgbImage {
        RgbImage::from_pixel(32, 32, Rgb([level; 3]))
    }

    fn gray(level: u8) -> GrayImage {
        to_gray(rgb(level).into())
    }

    fn level(linear: f64) -> u8 {
        (255.0 * linear.powf(1.0 / 2.2)).round() as u8 // 선형 -> 감마 공간
    }

    #[test]
    fn 회색_18퍼센트는_ev_0_근처다() {
        assert!(measure(&gray(level(0.18))).abs() < 0.05);
    }

    #[test]
    fn 어두운_이미지가_더_낮다() {
        assert!(measure(&gray(30)) < measure(&gray(120)));
        assert!(measure(&gray(120)) < measure(&gray(220)));
    }

    #[test]
    fn 노출_두_배면_약_1ev_오른다() {
        let diff = measure(&gray(level(0.2))) - measure(&gray(level(0.1)));
        assert!((diff - 1.0).abs() <= 0.05, "{diff}");
    }

    #[test]
    fn 클리핑된_칸은_덜_반영한다() {
        let mut img = rgb(120);
        for y in 0..16 {
            for x in 0..32 {
                img.put_pixel(x, y, Rgb([255; 3])); // 절반 날아감
            }
        }
        let img = to_gray(img.into());
        assert!(measure(&img) < measure_weighted(&img, 1.0));
    }

    #[test]
    fn 전부_검은_이미지도_죽지_않는다() {
        assert!(measure(&gray(0)).is_finite());
    }

    #[test]
    fn 경로로도_읽는다() {
        let dir = tempfile::tempdir().expect("임시 폴더");
        let path = dir.path().join("a.jpg");
        rgb(120).save(&path).expect("JPG 저장");
        let from_file = measure_file(&path).expect("밝기");
        assert!((from_file - measure(&gray(120))).abs() <= 0.05, "{from_file}");
    }

    /// 컨트롤러에서 60MB JPG를 통째로 풀면 컷이 밀린다. 작게 풀어도 밝기는 거의 같아야 한다 (검토 A4).
    #[test]
    fn 큰_사진도_빠르게_잰다() {
        let dir = tempfile::tempdir().expect("임시 폴더");
        let path = dir.path().join("big.jpg");
        let big = DynamicImage::from(RgbImage::from_pixel(2400, 1600, Rgb([120; 3])));
        crate::testkit::save_jpeg(&path, &big, 90, None);
        let full = measure(&to_gray(image::open(&path).expect("JPG 열기")));
        assert!((measure_file(&path).expect("밝기") - full).abs() <= 0.05);
    }
}
