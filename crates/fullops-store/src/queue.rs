//! 레포 단위 검사 대기열(`docs/design-changes.md` 51절). 워크트리를 넘어 동시에 도는 검사의 수를 자리 수로 묶는다.
//! 표 하나는 `<seq>-<pid>.json`(내용)과 `.lock`(살아 있는 동안 쥐는 OS 잠금)이다. 프로세스가 죽거나 PC가 꺼지면 OS가 잠금을 풀고,
//! 잠금이 풀린 표는 다음에 보는 쪽이 치운다. PID나 시각으로 죽음을 가리지 않는다. 목록은 `lock`을 쥐고만 고친다.

use crate::files::{now, read_json, write_json};
use crate::lock::{CLI_WAIT, LockGuard, StoreError, acquire};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 이만큼 앞지름을 당한 표는 급한 표와 같은 줄에서 온 차례대로 선다. 급한 것이 이어져도 끝없이 밀리지 않는다.
const PASSED_MAX: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    pub seq: u64,
    /// 누구의 검사인가: 과제 키들. 과제가 없으면 브랜치.
    pub who: Vec<String>,
    /// 병합의 검사인가.
    pub merge: bool,
    pub at: i64,
    /// 자리를 얻은 시각. 없으면 기다리는 중이다.
    pub started_at: Option<i64>,
    /// 앞으로 옮긴 표.
    pub first: bool,
    /// 뒤에 온 표가 앞질러 시작한 횟수.
    pub passed: u32,
}

impl Ticket {
    /// 작을수록 먼저다.
    fn order(&self) -> (bool, u64) {
        (!(self.first || self.passed >= PASSED_MAX), self.seq)
    }
}

/// 줄에 선 표. 버리면 줄에서 빠지고, 시작했으면 자리가 빈다.
#[derive(Debug)]
pub struct Place {
    dir: PathBuf,
    name: String,
    alive: Option<LockGuard>,
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(file(&self.dir, &self.name, "json"));
        self.alive = None;
        let _ = std::fs::remove_file(file(&self.dir, &self.name, "lock"));
    }
}

fn file(dir: &Path, name: &str, kind: &str) -> PathBuf {
    dir.join(format!("{name}.{kind}"))
}

fn guard(dir: &Path) -> Result<LockGuard, StoreError> {
    acquire(&dir.join("lock"), CLI_WAIT)
}

/// 살아 있는 표(온 차례). `lock`을 쥐고 부른다. 죽은 표의 파일은 지운다.
fn alive(dir: &Path) -> Result<Vec<(String, Ticket)>, StoreError> {
    let mut names = BTreeSet::new();
    for entry in std::fs::read_dir(dir)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some((stem, "json" | "lock")) = name.rsplit_once('.') {
            names.insert(stem.to_string());
        }
    }
    let mut out = Vec::new();
    for name in names {
        match acquire(&file(dir, &name, "lock"), Duration::ZERO) {
            Ok(free) => {
                drop(free);
                let _ = std::fs::remove_file(file(dir, &name, "json"));
                let _ = std::fs::remove_file(file(dir, &name, "lock"));
            }
            Err(StoreError::LockBusy) => {
                if let Some(ticket) = read_json(&file(dir, &name, "json")).yes().flatten() {
                    out.push((name, ticket));
                }
            }
            // 열 수 없는 표가 줄을 영영 막지 않게 세지 않는다
            Err(_) => {}
        }
    }
    out.sort_by_key(|(_, t): &(String, Ticket)| t.seq);
    Ok(out)
}

/// 줄 끝에 선다.
pub fn join(dir: &Path, who: Vec<String>, merge: bool) -> Result<Place, StoreError> {
    let _guard = guard(dir)?;
    let seq = alive(dir)?.last().map_or(1, |(_, t)| t.seq + 1);
    let name = format!("{seq:06}-{}", std::process::id());
    let place = Place {
        dir: dir.to_path_buf(),
        alive: Some(acquire(&file(dir, &name, "lock"), CLI_WAIT)?),
        name,
    };
    let ticket = Ticket {
        seq,
        who,
        merge,
        at: now(),
        started_at: None,
        first: false,
        passed: 0,
    };
    write_json(&file(dir, &place.name, "json"), &ticket)?;
    Ok(place)
}

impl Place {
    /// 차례가 됐으면 자리를 얻는다. `None`이면 얻었다. 아니면 앞에 있는 표(도는 것과 먼저 시작할 것)다.
    pub fn start(&self, slots: usize) -> Result<Option<Vec<Ticket>>, StoreError> {
        let _guard = guard(&self.dir)?;
        let all = alive(&self.dir)?;
        let Some((_, mine)) = all.iter().find(|(name, _)| name == &self.name) else {
            return Err(std::io::Error::other("대기열의 표가 사라졌습니다").into());
        };
        let ahead = |t: &Ticket| t.started_at.is_some() || t.order() < mine.order();
        let before: Vec<Ticket> = all
            .iter()
            .map(|(_, t)| t)
            .filter(|t| ahead(t))
            .cloned()
            .collect();
        // 앞에 기다리는 표가 있으면 자리가 비어 있어도 그 표의 차례다
        if before.iter().any(|t| t.started_at.is_none()) || before.len() >= slots.max(1) {
            return Ok(Some(before));
        }
        let mut started = mine.clone();
        started.started_at = Some(now());
        write_json(&file(&self.dir, &self.name, "json"), &started)?;
        for (name, ticket) in &all {
            if ticket.started_at.is_none() && ticket.seq < mine.seq {
                let mut passed = ticket.clone();
                passed.passed += 1;
                write_json(&file(&self.dir, name, "json"), &passed)?;
            }
        }
        Ok(None)
    }
}

/// `key`의 기다리는 표를 앞으로 옮긴다. 옮긴 수를 돌려준다.
pub fn put_first(dir: &Path, key: &str) -> Result<usize, StoreError> {
    let _guard = guard(dir)?;
    let mut moved = 0;
    for (name, mut ticket) in alive(dir)? {
        if ticket.started_at.is_none() && ticket.who.iter().any(|w| w == key) {
            ticket.first = true;
            write_json(&file(dir, &name, "json"), &ticket)?;
            moved += 1;
        }
    }
    Ok(moved)
}

/// 지금 줄에 있는 표. 도는 것이 먼저고, 나머지는 시작할 차례다.
pub fn list(dir: &Path) -> Vec<Ticket> {
    if !dir.is_dir() {
        return Vec::new();
    }
    let Ok(_guard) = guard(dir) else {
        return Vec::new();
    };
    let mut all: Vec<Ticket> = alive(dir)
        .unwrap_or_default()
        .into_iter()
        .map(|(_, t)| t)
        .collect();
    all.sort_by_key(|t| (t.started_at.is_none(), t.order()));
    all
}
