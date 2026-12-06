//! 설정 비밀번호. 설정을 바꿀 때만 묻는다 — 화면 보기·촬영 시작·정지는 안 묻는다.
//!
//! 처음 설정 화면에서 정한다. 정하기 전에는 아무도 안 막는다.
//! 잊으면 파이에서 `sudo rm /var/lib/lapsepilot/data/password` — 지우면 처음 설정 화면이 다시 뜬다.
//! 들어온 표(쿠키)는 메모리에만 둔다 — 서버가 다시 켜지면(파이를 켤 때마다) 한 번 더 묻는다.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier, try_generate_salt};
use parking_lot::Mutex;

use crate::Invalid;

pub const COOKIE: &str = "lp_session";
const FILE_NAME: &str = "password";
const MIN_LEN: usize = 4;
const MAX_LEN: usize = 128;
// ponytail: 틀리면 1초 쉬고 한 번에 하나만 — 초당 1번 넘게 못 맞혀 본다. 사람 수가 늘면 주소별로 센다
const WRONG_DELAY: Duration = Duration::from_secs(1);

pub struct Auth {
    file: PathBuf,
    sessions: Mutex<HashSet<String>>,
    one_try: Mutex<()>,
}

impl Auth {
    pub fn new(data_dir: &Path) -> Self {
        Auth { file: data_dir.join(FILE_NAME), sessions: Mutex::default(), one_try: Mutex::default() }
    }

    pub fn is_set(&self) -> bool {
        self.file.is_file()
    }

    /// 이 요청이 설정을 바꿔도 되나. 비밀번호를 아직 안 정했으면 누구나.
    pub fn allows(&self, cookie_header: Option<&str>) -> bool {
        if !self.is_set() {
            return true;
        }
        cookie_header.and_then(session_of).is_some_and(|token| self.sessions.lock().contains(token))
    }

    /// 비밀번호를 정하거나 바꾼다. 들어와 있던 다른 기기는 다시 넣어야 한다. 새 표를 돌려준다.
    pub fn set(&self, password: &str) -> Result<String, Invalid> {
        let length = password.chars().count();
        if !(MIN_LEN..=MAX_LEN).contains(&length) {
            return Err(Invalid(format!("비밀번호는 {MIN_LEN}자 이상으로 정해 주세요")));
        }
        let hash = Argon2::default()
            .hash_password(password.as_bytes())
            .map_err(|exc| Invalid(format!("비밀번호를 못 만들었습니다: {exc}")))?
            .to_string();
        write_private(&self.file, &hash).map_err(|exc| Invalid(format!("비밀번호를 못 적었습니다: {exc}")))?;
        self.sessions.lock().clear();
        self.new_session()
    }

    /// 맞으면 새 표를 돌려준다.
    pub fn login(&self, password: &str) -> Result<String, Invalid> {
        // 기다리게 하면 몰아 보낸 시도가 서버 일꾼을 다 잡아 화면까지 멈춘다 — 바로 돌려보낸다
        let Some(_one) = self.one_try.try_lock() else {
            return Err(Invalid("잠시 뒤 다시 넣어 주세요".into()));
        };
        let stored =
            std::fs::read_to_string(&self.file).map_err(|_| Invalid("비밀번호를 아직 안 정했습니다".into()))?;
        let hash =
            PasswordHash::new(stored.trim()).map_err(|exc| Invalid(format!("비밀번호 파일이 깨졌습니다: {exc}")))?;
        if Argon2::default().verify_password(password.as_bytes(), &hash).is_err() {
            thread::sleep(WRONG_DELAY);
            return Err(Invalid("비밀번호가 틀렸습니다".into()));
        }
        self.new_session()
    }

    fn new_session(&self) -> Result<String, Invalid> {
        let bytes = try_generate_salt().map_err(|exc| Invalid(format!("표를 못 만들었습니다: {exc}")))?;
        let token = bytes.iter().fold(String::new(), |mut text, b| {
            let _ = write!(text, "{b:02x}");
            text
        });
        self.sessions.lock().insert(token.clone());
        Ok(token)
    }
}

/// `Cookie: a=1; lp_session=abcd` 에서 표만.
fn session_of(header: &str) -> Option<&str> {
    header.split(';').filter_map(|pair| pair.trim().split_once('=')).find(|(name, _)| *name == COOKIE).map(|(_, v)| v)
}

/// 브라우저에 줄 표. 다른 사이트에서 온 요청엔 안 붙고(SameSite), 화면 글(JS)이 못 읽는다(HttpOnly).
pub fn set_cookie(token: &str) -> String {
    format!("{COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age=31536000")
}

/// 해시라도 남이 못 읽게 주인만. 반쯤 적힌 파일이 남지 않게 옆에 적고 바꿔 끼운다.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    let temp = path.with_extension("new");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    std::io::Write::write_all(&mut options.open(&temp)?, text.as_bytes())?;
    std::fs::rename(&temp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_is_blocked_before_a_password_is_set() {
        let dir = tempfile::tempdir().unwrap();
        let auth = Auth::new(dir.path());
        assert!(!auth.is_set());
        assert!(auth.allows(None));
    }

    #[test]
    fn after_setting_only_the_session_cookie_is_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let auth = Auth::new(dir.path());
        let token = auth.set("abcd").unwrap();
        assert!(auth.is_set());
        assert!(!auth.allows(None));
        assert!(!auth.allows(Some("lp_session=wrong")));
        assert!(auth.allows(Some(&format!("theme=dark; {COOKIE}={token}"))));
    }

    #[test]
    fn login_checks_the_password_and_a_new_password_drops_old_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let auth = Auth::new(dir.path());
        let first = auth.set("abcd").unwrap();
        assert_eq!(auth.login("abce").unwrap_err().0, "비밀번호가 틀렸습니다");
        let second = auth.login("abcd").unwrap();
        assert!(auth.allows(Some(&format!("{COOKIE}={second}"))));
        auth.set("efgh").unwrap();
        assert!(!auth.allows(Some(&format!("{COOKIE}={first}"))));
        assert!(auth.login("efgh").is_ok());
    }

    #[test]
    fn too_short_password_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let auth = Auth::new(dir.path());
        assert!(auth.set("abc").is_err());
        assert!(!auth.is_set());
    }
}
