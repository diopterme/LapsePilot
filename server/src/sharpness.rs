//! JPG -> 선명도 (검토 A1).
//!
//! 이웃한 점끼리 밝기 차이가 클수록 또렷하다. 초점이 나가면 점이 뭉개져 차이가 준다.
//! 라플라시안(3x3) 응답의 분산을 쓴다 — 천체사진에서 흔히 쓰는 방법이다.
//!
//! **절대 크기는 아무 뜻이 없다.** 별이 많은 하늘과 구름 낀 하늘의 숫자가 아예 다르다.
//! 같은 촬영의 처음과 비교할 때만 뜻이 있다 (controller가 그렇게 쓴다).
//!
//! 초점만 잡는 게 아니다 — 렌즈에 이슬이 맺히거나 구름이 끼어도 같이 떨어진다.
//! 밤샘 촬영에서 셋 다 "화면이 흐려졌다"는 같은 사고다.

use std::path::Path;

use image::GrayImage;

use crate::exif_verify::{self, PhotoError};

// 가운데만 본다. 구석은 렌즈 때문에 원래 흐리고, 볼 넓이가 주는 만큼 컨트롤러에서 빨라진다
pub const CROP: f64 = 0.5;
// 절반 크기로만 푼다. 값은 거의 그대로고(실측 750 -> 717) 분석 시간이 절반이다.
// 1/8(brightness)까지 줄이면 별이 한 점보다 작아져 초점 차이가 안 보인다
pub const DRAFT_DIVISOR: u32 = 2;
const LAPLACIAN: [i32; 9] = [0, 1, 0, 1, -4, 1, 0, 1, 0];
// 8비트 그림이라 음수가 안 담긴다 -> 128을 더해 가운데로 옮기고 0~255로 자른다. 분산은 그대로다
const LAPLACIAN_OFFSET: i32 = 128;

/// 가운데가 얼마나 또렷한가. 클수록 또렷하다.
pub fn measure(gray: &GrayImage) -> f64 {
    let (width, height) = gray.dimensions();
    let margin_x = (f64::from(width) * (1.0 - CROP) / 2.0) as u32;
    let margin_y = (f64::from(height) * (1.0 - CROP) / 2.0) as u32;
    let (mut left, mut top, mut right, mut bottom) = (margin_x, margin_y, width - margin_x, height - margin_y);
    if right - left < 3 || bottom - top < 3 {
        (left, top, right, bottom) = (0, 0, width, height); // 3x3을 못 올릴 만큼 작은 그림
    }
    let raw = gray.as_raw();
    let at = |x: u32, y: u32| i32::from(raw[(y as usize) * (width as usize) + x as usize]);
    let mut histogram = [0u64; 256];
    // 테두리 1px는 안 거른다 — 안 버리면 원본 값 그대로인 그 띠가 분산을 통째로 먹는다
    for y in top + 1..bottom.saturating_sub(1) {
        for x in left + 1..right.saturating_sub(1) {
            let mut sum = LAPLACIAN_OFFSET;
            for (i, k) in LAPLACIAN.iter().enumerate() {
                sum += k * at(x + i as u32 % 3 - 1, y + i as u32 / 3 - 1);
            }
            histogram[sum.clamp(0, 255) as usize] += 1;
        }
    }
    variance(&histogram)
}

/// 파일에서 잰다. JPEG면 절반 크기로만 푼다.
pub fn measure_file(path: &Path) -> Result<f64, PhotoError> {
    Ok(measure(&exif_verify::open_gray(path, DRAFT_DIVISOR)?))
}

/// 모분산 (Pillow ImageStat과 같은 식).
fn variance(histogram: &[u64; 256]) -> f64 {
    let count: u64 = histogram.iter().sum();
    if count == 0 {
        return 0.0;
    }
    let (mut sum, mut sum2) = (0.0, 0.0);
    for (level, &n) in histogram.iter().enumerate() {
        sum += level as f64 * n as f64;
        sum2 += (level * level) as f64 * n as f64;
    }
    let count = count as f64;
    (sum2 - sum * sum / count) / count
}

#[cfg(test)]
mod tests {
    use image::{DynamicImage, Luma, imageops};

    use super::*;

    /// 밤하늘 흉내 — 검은 바탕에 작고 밝은 점들.
    fn star_field(blur: f32) -> GrayImage {
        let mut img = GrayImage::from_pixel(400, 300, Luma([4])); // 하늘도 완전한 검정은 아니다
        for x in (40..380).step_by(37) {
            for y in (30..280).step_by(31) {
                img.put_pixel(x, y, Luma([250]));
            }
        }
        if blur > 0.0 { imageops::blur(&img, blur) } else { img }
    }

    #[test]
    fn 또렷한_사진이_흐린_사진보다_크다() {
        assert!(measure(&star_field(0.0)) > measure(&star_field(3.0)));
    }

    #[test]
    fn 초점이_나갈수록_계속_작아진다() {
        let values: Vec<f64> = [0.0, 1.5, 3.0, 6.0].map(|b| measure(&star_field(b))).to_vec();
        assert!(values.windows(2).all(|w| w[0] >= w[1]), "{values:?}");
    }

    #[test]
    fn 아무것도_없는_화면은_0에_가깝다() {
        assert!(measure(&GrayImage::from_pixel(400, 300, Luma([12]))) < 1.0);
    }

    #[test]
    fn 파일_경로로도_읽는다() {
        let dir = tempfile::tempdir().expect("임시 폴더");
        let path = dir.path().join("star.jpg");
        let img = DynamicImage::from(DynamicImage::from(star_field(0.0)).into_rgb8());
        crate::testkit::save_jpeg(&path, &img, 95, None);
        assert!(measure_file(&path).expect("선명도") > 0.0);
    }
}
