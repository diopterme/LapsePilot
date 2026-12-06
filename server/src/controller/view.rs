//! 컨트롤러가 화면에 내놓는 값 — 마지막 사진, 마지막 확인, 직접 조정 창의 값.

use serde::{Deserialize, Serialize};

use crate::exif_verify::Exposure;

/// 마지막으로 받은 사진. 노출도 같이 남긴다 — 시험 사진을 찍은 뒤 다이얼을 돌렸는지 시작할 때 본다.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LastImage {
    pub path: String,
    pub name: String,
    pub t: f64,
    pub brightness: f64,
    pub exposure: Exposure,
}

/// 보낸 값이 먹었나. ok가 None이면 EXIF에 값이 없어 판정 못 했다.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Verify {
    pub cut: i64,
    pub ok: Option<bool>,
    pub text: String,
}

/// 직접 조정 창의 한 항목. ev는 사진이 밝아지는 쪽이 +다.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Choice {
    pub values: Vec<String>,
    pub evs: Vec<f64>,
    pub current: usize,
}
