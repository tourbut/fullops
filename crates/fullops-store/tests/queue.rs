//! 레포 단위 검사 대기열: 온 차례, 동시에 도는 수, 죽은 표, 앞당기기와 밀림의 상한.

use fullops_store::queue::{Place, Ticket, join, list, put_first};
use fullops_testkit::{Sandbox, Setup};
use std::path::{Path, PathBuf};

fn dir(sb: &Sandbox) -> PathBuf {
    sb.root.join("lint-queue")
}

fn stand(dir: &Path, key: &str) -> Place {
    join(dir, vec![key.to_string()], false).unwrap()
}

fn starts(place: &Place, slots: usize) -> bool {
    place.start(slots).unwrap().is_none()
}

fn names(tickets: &[Ticket]) -> Vec<&str> {
    tickets.iter().map(|t| t.who[0].as_str()).collect()
}

#[test]
fn checks_start_in_the_order_they_came_and_never_exceed_the_slots() {
    let sb = Sandbox::with(&Setup::default());
    let dir = dir(&sb);
    let (a, b, c) = (stand(&dir, "A"), stand(&dir, "B"), stand(&dir, "C"));
    // 자리가 비어 있어도 먼저 온 표가 먼저다
    assert_eq!(names(&b.start(1).unwrap().unwrap()), ["A"]);
    assert!(starts(&a, 1));
    assert!(!starts(&b, 1));
    // 자리가 둘이면 둘까지만 함께 돈다
    assert!(starts(&b, 2));
    assert!(!starts(&c, 2));
    assert_eq!(names(&list(&dir)), ["A", "B", "C"]);
    drop(a);
    // 0은 1로 본다: 영영 시작하지 못하는 설정은 없다
    assert!(!starts(&c, 0));
    drop(b);
    assert!(starts(&c, 0));
    drop(c);
    assert!(list(&dir).is_empty());
}

/// 죽은 프로세스의 표(잠금을 쥔 쪽이 없는 파일)는 다음에 보는 쪽이 치운다.
#[test]
fn a_dead_ticket_never_holds_a_seat() {
    let sb = Sandbox::with(&Setup::default());
    let dir = dir(&sb);
    let a = stand(&dir, "A");
    assert!(starts(&a, 1));
    let json = std::fs::read_dir(&dir).unwrap().flatten();
    let json = json
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "json"));
    let left = std::fs::read(json.unwrap()).unwrap();
    drop(a);
    std::fs::write(dir.join("000001-1.json"), &left).unwrap();
    std::fs::write(dir.join("000001-1.lock"), "").unwrap();
    std::fs::write(dir.join("000002-1.lock"), "").unwrap();
    let b = stand(&dir, "B");
    assert!(starts(&b, 1));
    assert_eq!(names(&list(&dir)), ["B"]);
    drop(b);
    // 표의 파일이 남지 않는다
    let left: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(left, ["lock"]);
}

#[test]
fn an_urgent_task_goes_first_but_nobody_waits_forever() {
    let sb = Sandbox::with(&Setup::default());
    let dir = dir(&sb);
    let running = stand(&dir, "RUN");
    assert!(starts(&running, 1));
    let patient = stand(&dir, "A");
    let mut last = running;
    for key in ["U-1", "U-2"] {
        let urgent = stand(&dir, key);
        assert_eq!(put_first(&dir, key).unwrap(), 1);
        drop(last);
        assert!(!starts(&patient, 1), "{key}");
        assert!(starts(&urgent, 1), "{key}");
        last = urgent;
    }
    // 두 번 앞지름을 당한 표는 세 번째 급한 것보다 먼저다
    let urgent = stand(&dir, "U-3");
    assert_eq!(put_first(&dir, "U-3").unwrap(), 1);
    drop(last);
    assert!(!starts(&urgent, 1));
    assert!(starts(&patient, 1));
    // 이미 도는 것이나 없는 과제는 옮길 것이 없다
    assert_eq!(put_first(&dir, "A").unwrap(), 0);
}
