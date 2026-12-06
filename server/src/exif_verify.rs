//! 찍힌 사진의 EXIF에서 실제 노출 3요소를 읽고, 보낸 값과 비교한다 (계획 6장).
//!
//! ISO 태그는 a7R4 실기로 확인됐다. 셔터·조리개 태그는 Phase 3 카메라 세션에서 확인한다.
//! EXIF 값은 초 숫자로 비교하지 않고 사다리의 가장 가까운 칸으로 바꿔서 비교한다.
//!
//! 컨트롤러는 사진 한 장을 [`read_photo`]로 한 번만 열어 선명도·밝기·노출·찍은 시각을 다 읽는다.

use std::io::Cursor;
use std::path::Path;

use chrono::{Local, NaiveDateTime, TimeZone};
use exif::{Context, In, Tag, Value};
use image::{DynamicImage, GrayImage, Luma, RgbImage};
use jpeg_decoder::PixelFormat;

use crate::exposure_table::{Ladders, Param, PerParam, is_on_rung, nearest};
use crate::{brightness, sharpness};

const TAG_EXPOSURE_TIME: Tag = Tag(Context::Exif, 0x829A);
const TAG_F_NUMBER: Tag = Tag(Context::Exif, 0x829D);
const TAG_ISO: Tag = Tag(Context::Exif, 0x8827);
const TAG_DATE_TIME_ORIGINAL: Tag = Tag(Context::Exif, 0x9003);
pub const EXIF_TIME_FORMAT: &str = "%Y:%m:%d %H:%M:%S";
// Pillow가 JPEG로 알아보는 첫 세 바이트
const JPEG_MAGIC: [u8; 3] = [0xFF, 0xD8, 0xFF];

/// EXIF에 적힌 노출. 없는 항목은 None.
pub type Exposure = PerParam<Option<f64>>;

/// 사진 한 장에서 컨트롤러가 보는 것 전부.
#[derive(Debug, Clone, PartialEq)]
pub struct Photo {
    pub sharpness: f64,
    pub brightness: f64,
    pub exposure: Exposure,
    pub taken_at: Option<f64>,
}

/// 사진을 못 읽었다 (깨진 JPG, 잘못 넘어온 RAW 등).
#[derive(Debug, thiserror::Error)]
pub enum PhotoError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Jpeg(#[from] jpeg_decoder::Error),
    #[error("{0}")]
    Image(#[from] image::ImageError),
}

/// 한 번 열어 다 읽는다.
pub fn read_photo(path: &Path) -> Result<Photo, PhotoError> {
    let bytes = std::fs::read(path)?;
    // 선명도 크기(1/2)로 푼다 — 1/8(밝기)로 풀면 별이 한 점보다 작아진다.
    // 밝기도 이 그림으로 잰다 — 한 번만 푼다
    let gray = gray_draft(&bytes, sharpness::DRAFT_DIVISOR)?;
    let exif = read_exif(&bytes);
    Ok(Photo {
        sharpness: sharpness::measure(&gray),
        brightness: brightness::measure(&gray),
        exposure: exposure_of(exif.as_ref()),
        taken_at: exif.as_ref().and_then(taken_at_of),
    })
}

pub fn read_exposure(path: &Path) -> Result<Exposure, PhotoError> {
    Ok(exposure_of(read_exif(&std::fs::read(path)?).as_ref()))
}

/// 사진에 적힌 촬영 시각(epoch 초). 컨트롤러에 시계가 없을 때 시각을 얻는 마지막 수단이다.
///
/// EXIF 시각에는 시간대가 없다 — 카메라 시계는 그 자리의 시각이므로 컨트롤러 시간대로 읽는다.
pub fn read_taken_at(path: &Path) -> Result<Option<f64>, PhotoError> {
    Ok(read_exif(&std::fs::read(path)?).as_ref().and_then(taken_at_of))
}

/// 보낸 값과 EXIF가 다른 항목만, 보낸 순서대로 (항목, 보낸 값의 칸, 실제 값의 칸). EXIF에 없는 항목은 건너뛴다.
pub fn compare(sent: &[(Param, f64)], exposure: &Exposure, ladders: &Ladders) -> Vec<(Param, f64, f64)> {
    sent.iter()
        .filter_map(|&(param, value)| {
            let actual = exposure[param]?;
            let sent_rung = nearest(&ladders[param], value, param);
            // 한도 밖 값은 가장 가까운 칸과 같아 보인다 -> 실제 값이 보낸 칸 그대로인지로 본다
            (ladders[param].len() > 1 && !is_on_rung(sent_rung, actual, param)).then_some((
                param,
                sent_rung.natural,
                actual,
            ))
        })
        .collect()
}

/// 회색으로 `1/divisor` 크기쯤 풀어 둔 그림 (밝기·선명도가 파일을 받을 때).
pub(crate) fn open_gray(path: &Path, divisor: u32) -> Result<GrayImage, PhotoError> {
    gray_draft(&std::fs::read(path)?, divisor)
}

fn gray_draft(bytes: &[u8], divisor: u32) -> Result<GrayImage, PhotoError> {
    let image = draft(bytes, |w, h| ((w / divisor).max(1), (h / divisor).max(1)))?;
    Ok(to_gray(image))
}

/// Pillow `draft()`처럼 JPEG를 처음부터 작게(1/2·1/4·1/8) 푼다.
/// JPEG가 아니면 원래 크기 그대로 (Pillow도 조용히 무시한다).
///
/// Pillow `draft("L")`은 Y 판만 풀지만 여기서는 RGB로 풀어 [`to_gray`]로 바꾼다 — jpeg-decoder 0.3.2는
/// 색 변환 없이 풀면 판을 줄마다 이어 붙여 내놓는다 (픽셀마다 섞지 않는다). 차이는 반올림 ±1 레벨이다.
pub(crate) fn draft(bytes: &[u8], size: impl FnOnce(u32, u32) -> (u32, u32)) -> Result<DynamicImage, PhotoError> {
    if !bytes.starts_with(&JPEG_MAGIC) {
        return Ok(image::load_from_memory(bytes)?);
    }
    let mut decoder = jpeg_decoder::Decoder::new(bytes);
    decoder.read_info()?;
    let info = decoder.info().expect("read_info가 성공하면 정보가 있다");
    let (width, height) = (u32::from(info.width), u32::from(info.height));
    let scale = draft_scale(width, height, size(width, height));
    decoder.scale(width.div_ceil(scale) as u16, height.div_ceil(scale) as u16)?;
    let pixels = decoder.decode()?;
    let info = decoder.info().expect("decode가 성공하면 정보가 있다");
    let (w, h) = (u32::from(info.width), u32::from(info.height));
    let image = match info.pixel_format {
        PixelFormat::L8 => GrayImage::from_raw(w, h, pixels).map(DynamicImage::from),
        PixelFormat::RGB24 => RgbImage::from_raw(w, h, pixels).map(DynamicImage::from),
        // 16비트·CMYK JPEG — 카메라는 안 만든다. 원래 크기로 푼다
        _ => None,
    };
    match image {
        Some(image) => Ok(image),
        None => Ok(image::load_from_memory(bytes)?),
    }
}

/// Pillow `draft()`가 고르는 줄임 배수: 바라는 크기보다 작아지지 않는 가장 큰 8·4·2·1.
fn draft_scale(width: u32, height: u32, (want_w, want_h): (u32, u32)) -> u32 {
    let ratio = (width / want_w.max(1)).min(height / want_h.max(1));
    [8, 4, 2, 1].into_iter().find(|&s| ratio >= s).unwrap_or(1)
}

/// Pillow `convert("L")`: ITU-R 601-2 (L = R*299/1000 + G*587/1000 + B*114/1000)를 16비트 고정소수점으로.
pub(crate) fn to_gray(image: DynamicImage) -> GrayImage {
    if let DynamicImage::ImageLuma8(gray) = image {
        return gray;
    }
    let rgb = image.into_rgb8();
    GrayImage::from_fn(rgb.width(), rgb.height(), |x, y| {
        let [r, g, b] = rgb.get_pixel(x, y).0.map(u32::from);
        Luma([((r * 19595 + g * 38470 + b * 7471 + 0x8000) >> 16) as u8])
    })
}

/// 사진의 EXIF. 없거나 못 읽으면 None — 읽을 수 있는 데까지는 읽는다.
pub(crate) fn read_exif(bytes: &[u8]) -> Option<exif::Exif> {
    exif::Reader::new()
        .continue_on_error(true)
        .read_from_container(&mut Cursor::new(bytes))
        .or_else(|e| e.distill_partial_result(|_| {}))
        .ok()
}

fn exposure_of(exif: Option<&exif::Exif>) -> Exposure {
    let read = |tag| exif.and_then(|e| e.get_field(tag, In::PRIMARY)).and_then(|f| number(&f.value));
    Exposure { shutter_speed: read(TAG_EXPOSURE_TIME), f_number: read(TAG_F_NUMBER), iso: read(TAG_ISO) }
}

fn number(value: &Value) -> Option<f64> {
    // 일부 파일은 ISO를 배열로 적는다 — 첫 값만 본다
    let number = match value {
        Value::Byte(v) => f64::from(*v.first()?),
        Value::Short(v) => f64::from(*v.first()?),
        Value::Long(v) => f64::from(*v.first()?),
        Value::SByte(v) => f64::from(*v.first()?),
        Value::SShort(v) => f64::from(*v.first()?),
        Value::SLong(v) => f64::from(*v.first()?),
        Value::Rational(v) => v.first()?.to_f64(),
        Value::SRational(v) => v.first()?.to_f64(),
        Value::Float(v) => f64::from(*v.first()?),
        Value::Double(v) => *v.first()?,
        Value::Ascii(v) => std::str::from_utf8(v.first()?).ok()?.trim().parse().ok()?,
        _ => return None,
    };
    // 분모가 0인 분수는 무한대·NaN이 된다
    (number.is_finite() && number > 0.0).then_some(number)
}

fn taken_at_of(exif: &exif::Exif) -> Option<f64> {
    let Value::Ascii(parts) = &exif.get_field(TAG_DATE_TIME_ORIGINAL, In::PRIMARY)?.value else {
        return None;
    };
    let text = std::str::from_utf8(parts.first()?).ok()?;
    // 시계를 한 번도 안 맞춘 카메라는 "0000:00:00 00:00:00"을 적는다 — 여기서 걸러진다
    let naive = NaiveDateTime::parse_from_str(text.trim(), EXIF_TIME_FORMAT).ok()?;
    Local.from_local_datetime(&naive).earliest().map(|t| t.timestamp() as f64)
}

#[cfg(test)]
mod tests;
