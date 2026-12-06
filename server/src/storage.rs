//! 촬영 로그(한 줄에 JSON 하나)와 컨트롤러에 받은 JPG 정리 (계획 8.2장 ④).
//!
//! 로그는 서버가 파일로 들고 있는다 — 태블릿을 새로고침하거나 서비스가 재시작해도 남는다.
//! JPG는 밝기 분석·원격 확인용이다. 원본은 카드의 RAW. 최근 몇 장만 남긴다.

use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use exif::{In, Tag};
use image::codecs::jpeg::JpegEncoder;
use image::metadata::Orientation;
use log::warn;
use parking_lot::Mutex;

use crate::controller::Entry;
use crate::exif_verify::{self, PhotoError};

pub const JPG_SUFFIXES: [&str; 2] = [".jpg", ".jpeg"];
// 화면 칸에 보이는 사진. 카메라가 보내는 작은 사진(1616x1080, ~150KB)을 폰 데이터로 매 컷 받으면 많다
pub const SMALL_PX: u32 = 800;
pub const SMALL_QUALITY: u8 = 80;
const SMALL_CACHE_SIZE: usize = 4;

type SmallKey = (PathBuf, SystemTime);
static SMALL_CACHE: Mutex<VecDeque<(SmallKey, Arc<[u8]>)>> = Mutex::new(VecDeque::new());

pub fn write_log(path: &Path, entry: &Entry) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all((serde_json::to_string(entry)? + "\n").as_bytes())
}

/// 로그의 항목들. 없거나 못 읽으면 빈 목록, 깨진 줄은 건너뛴다.
pub fn read_log(path: &Path) -> Vec<Entry> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(exc) if exc.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(exc) => {
            warn!("cannot read log {}: {}", path.display(), exc);
            return Vec::new();
        }
    };
    let mut entries = Vec::new();
    for (number, line) in String::from_utf8_lossy(&bytes).lines().enumerate() {
        match serde_json::from_str(line) {
            Ok(entry) => entries.push(entry),
            Err(exc) => warn!("log {} line {} is broken, skipped: {exc}", path.display(), number + 1),
        }
    }
    entries
}

fn jpgs_newest_first(folder: &Path) -> io::Result<Vec<PathBuf>> {
    if !folder.is_dir() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let suffix = path.extension().and_then(|e| e.to_str()).map(|e| format!(".{}", e.to_lowercase()));
        if !suffix.is_some_and(|s| JPG_SUFFIXES.contains(&s.as_str())) {
            continue;
        }
        // 고르는 사이 지워진 파일은 건너뛴다
        let Ok(meta) = fs::metadata(&path) else { continue };
        if meta.is_file() {
            files.push((meta.modified()?, path.file_name().unwrap_or_default().to_owned(), path));
        }
    }
    files.sort_by(|a, b| (&b.0, &b.1).cmp(&(&a.0, &a.1)));
    Ok(files.into_iter().map(|(_, _, path)| path).collect())
}

pub fn latest_images(folder: &Path, count: usize) -> io::Result<Vec<PathBuf>> {
    Ok(jpgs_newest_first(folder)?.into_iter().take(count).collect())
}

pub fn prune_jpgs(folder: &Path, keep: usize) -> io::Result<Vec<PathBuf>> {
    let removed = jpgs_newest_first(folder)?
        .into_iter()
        .skip(keep)
        .filter(|path| match fs::remove_file(path) {
            Ok(()) => true,
            Err(exc) => {
                warn!("cannot delete {}: {}", path.display(), exc);
                false
            }
        })
        .collect();
    Ok(removed)
}

/// 긴 변 SMALL_PX로 줄인 JPG. 같은 사진은 한 번만 줄인다 (여러 화면이 같은 컷을 물어도).
pub fn small_jpeg(path: &Path) -> Result<Arc<[u8]>, PhotoError> {
    let key = (path.to_path_buf(), fs::metadata(path)?.modified()?);
    {
        let mut cache = SMALL_CACHE.lock();
        if let Some(i) = cache.iter().position(|(k, _)| *k == key) {
            let hit = cache.remove(i).expect("방금 찾은 칸");
            cache.push_front(hit.clone());
            return Ok(hit.1);
        }
    }
    let small: Arc<[u8]> = shrink(&fs::read(path)?)?.into();
    let mut cache = SMALL_CACHE.lock();
    cache.retain(|(k, _)| *k != key);
    cache.push_front((key, small.clone()));
    cache.truncate(SMALL_CACHE_SIZE);
    Ok(small)
}

fn shrink(bytes: &[u8]) -> Result<Vec<u8>, PhotoError> {
    // JPEG을 처음부터 작게 풀어 파이 일을 던다
    let mut image = exif_verify::draft(bytes, |_, _| (SMALL_PX, SMALL_PX))?;
    if let Some(orientation) = orientation(bytes) {
        image.apply_orientation(orientation);
    }
    let mut image = image::DynamicImage::from(image.into_rgb8());
    // Pillow thumbnail처럼 줄이기만 한다
    if image.width() > SMALL_PX || image.height() > SMALL_PX {
        image = image.thumbnail(SMALL_PX, SMALL_PX);
    }
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, SMALL_QUALITY).encode_image(&image)?;
    Ok(out)
}

fn orientation(bytes: &[u8]) -> Option<Orientation> {
    let exif = exif_verify::read_exif(bytes)?;
    let value = exif.get_field(Tag::Orientation, In::PRIMARY)?.value.get_uint(0)?;
    Orientation::from_exif(u8::try_from(value).ok()?)
}

#[cfg(test)]
mod tests;
